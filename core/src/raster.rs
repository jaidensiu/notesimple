//! Tile rasterizer: PDF content (PDFium) + template + annotations (tiny-skia) into RGBA.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use tiny_skia::{BlendMode, Color, FillRule, LineCap, LineJoin, Paint as SkPaint, PathBuilder, Pixmap, PixmapMut, Stroke as SkStroke, Transform};

use crate::error::{CoreError, Result};
use crate::model::*;
use crate::scene::{self, Cmd, Item, Paint, PathItem};

#[derive(Clone, Copy, Debug)]
pub struct TileSpec {
    /// Pixels per point.
    pub scale: f32,
    /// Tile origin in display pixels (page display space * scale).
    pub x: f32,
    pub y: f32,
    pub w: u32,
    pub h: u32,
    /// Invert PDF content colours (dark reading mode). Annotations keep their colours.
    pub dark: bool,
    pub highlights_on_top: bool,
    /// Draw only the annotations on a transparent background (selection drag preview).
    pub objects_only: bool,
}

pub struct PageInput<'a> {
    pub page: &'a PageRef,
    pub content: &'a PageContent,
    /// Path of the source PDF for PDF pages.
    pub pdf_path: Option<&'a str>,
    pub assets_dir: &'a Path,
}

fn sk_color(argb: u32) -> Color {
    Color::from_rgba8((argb >> 16) as u8, (argb >> 8) as u8, argb as u8, (argb >> 24) as u8)
}

fn sk_transform(m: &Affine) -> Transform {
    let a = &m.0;
    Transform::from_row(a[0], a[1], a[2], a[3], a[4], a[5])
}

fn build_path(cmds: &[Cmd]) -> Option<tiny_skia::Path> {
    let mut pb = PathBuilder::new();
    for c in cmds {
        match *c {
            Cmd::M(x, y) => pb.move_to(x, y),
            Cmd::L(x, y) => pb.line_to(x, y),
            Cmd::C(a, b, c, d, e, f) => pb.cubic_to(a, b, c, d, e, f),
            Cmd::Z => pb.close(),
        }
    }
    pb.finish()
}

fn draw_path(pm: &mut PixmapMut, item: &PathItem, t: Transform) {
    let Some(path) = build_path(&item.cmds) else { return };
    let mut paint = SkPaint::default();
    paint.anti_alias = true;
    if item.multiply {
        paint.blend_mode = BlendMode::Multiply;
    }
    match item.paint {
        Paint::Fill(c) => {
            paint.set_color(sk_color(c));
            pm.fill_path(&path, &paint, FillRule::Winding, t, None);
        }
        Paint::Stroke { color, width } => {
            paint.set_color(sk_color(color));
            let stroke = SkStroke { width, line_cap: LineCap::Round, line_join: LineJoin::Round, ..Default::default() };
            pm.stroke_path(&path, &paint, &stroke, t, None);
        }
    }
}

// ---------------------------------------------------------------- decoded image cache

struct ImageCache {
    map: HashMap<PathBuf, (Arc<Pixmap>, u64)>,
    bytes: usize,
    tick: u64,
}

const IMAGE_CACHE_BYTES: usize = 48 * 1024 * 1024;
const MAX_IMAGE_SIDE: u32 = 4096;

fn image_cache() -> &'static Mutex<ImageCache> {
    static C: OnceLock<Mutex<ImageCache>> = OnceLock::new();
    C.get_or_init(|| Mutex::new(ImageCache { map: HashMap::new(), bytes: 0, tick: 0 }))
}

pub fn decode_image(path: &Path) -> Result<Arc<Pixmap>> {
    {
        let mut c = image_cache().lock().unwrap_or_else(|p| p.into_inner());
        c.tick += 1;
        let tick = c.tick;
        if let Some(e) = c.map.get_mut(path) {
            e.1 = tick;
            return Ok(e.0.clone());
        }
    }
    let img = image::open(path).map_err(|e| CoreError::corrupt(format!("image {}: {e}", path.display())))?;
    let img = if img.width() > MAX_IMAGE_SIDE || img.height() > MAX_IMAGE_SIDE {
        img.resize(MAX_IMAGE_SIDE, MAX_IMAGE_SIDE, image::imageops::FilterType::Triangle)
    } else {
        img
    };
    let rgba = img.to_rgba8();
    let (w, h) = rgba.dimensions();
    let mut pm = Pixmap::new(w, h).ok_or_else(|| CoreError::corrupt("empty image"))?;
    for (dst, src) in pm.pixels_mut().iter_mut().zip(rgba.pixels()) {
        *dst = tiny_skia::ColorU8::from_rgba(src[0], src[1], src[2], src[3]).premultiply();
    }
    let pm = Arc::new(pm);
    let mut c = image_cache().lock().unwrap_or_else(|p| p.into_inner());
    let size = (w * h * 4) as usize;
    while c.bytes + size > IMAGE_CACHE_BYTES && !c.map.is_empty() {
        let oldest = c.map.iter().min_by_key(|(_, v)| v.1).map(|(k, _)| k.clone()).unwrap();
        let (old, _) = c.map.remove(&oldest).unwrap();
        c.bytes -= (old.width() * old.height() * 4) as usize;
    }
    c.bytes += size;
    let tick = c.tick;
    c.map.insert(path.to_path_buf(), (pm.clone(), tick));
    Ok(pm)
}

fn draw_image(pm: &mut PixmapMut, assets: &Path, asset: &str, to_page: &Affine, crop: Option<[f32; 4]>, base_to_px: &Affine) {
    let Ok(img) = decode_image(&assets.join(asset)) else {
        return; // missing assets render as nothing rather than failing the tile
    };
    let (iw, ih) = (img.width() as f32, img.height() as f32);
    let [cx, cy, cw, ch] = crop.unwrap_or([0.0, 0.0, iw, ih]);
    // image pixel space -> unit square (crop region) -> page -> pixels
    let m = Affine::translate(-cx, -cy).then(&Affine::scale(1.0 / cw.max(1.0), 1.0 / ch.max(1.0))).then(to_page).then(base_to_px);
    let paint = tiny_skia::PixmapPaint { quality: tiny_skia::FilterQuality::Bilinear, ..Default::default() };
    if crop.is_some() {
        let Some(rect) = tiny_skia::Rect::from_xywh(cx, cy, cw, ch) else { return };
        let path = PathBuilder::from_rect(rect);
        let pattern = tiny_skia::Pattern::new(img.as_ref().as_ref(), tiny_skia::SpreadMode::Pad, tiny_skia::FilterQuality::Bilinear, 1.0, Transform::identity());
        let p = SkPaint { shader: pattern, anti_alias: true, ..Default::default() };
        pm.fill_path(&path, &p, FillRule::Winding, sk_transform(&m), None);
    } else {
        pm.draw_pixmap(0, 0, img.as_ref().as_ref(), &paint, sk_transform(&m), None);
    }
}

fn draw_text(pm: &mut PixmapMut, to_page: &Affine, size: f32, color: u32, lines: &[scene::TextLine], base_to_px: &Affine) {
    let t = sk_transform(&to_page.then(base_to_px));
    for line in lines {
        let mut cmds = vec![];
        for (g, x) in &line.glyphs {
            cmds.extend(scene::glyph_cmds(*g, *x, line.y, size));
        }
        draw_path(pm, &PathItem { cmds, paint: Paint::Fill(color), multiply: false }, t);
    }
}

/// Base page space -> tile pixel space.
pub fn base_to_tile(page: &PageRef, spec: &TileSpec) -> Affine {
    let (bw, bh) = page.base_size();
    display_transform(bw, bh, page.rotation)
        .then(&Affine::scale(spec.scale, spec.scale))
        .then(&Affine::translate(-spec.x, -spec.y))
}

/// Render one tile into `out` (premultiplied RGBA, w*h*4 bytes).
pub fn render_tile(input: &PageInput, spec: &TileSpec, out: &mut [u8]) -> Result<()> {
    let need = (spec.w * spec.h * 4) as usize;
    if out.len() < need || spec.w == 0 || spec.h == 0 {
        return Err(CoreError::invalid("tile buffer too small"));
    }
    let out = &mut out[..need];
    let m = base_to_tile(input.page, spec);
    let t = sk_transform(&m);
    let inv = m.invert().unwrap_or(Affine::IDENTITY);
    // tile rect in base space for culling
    let mut cull = Rect::EMPTY;
    for (x, y) in [(0.0, 0.0), (spec.w as f32, 0.0), (0.0, spec.h as f32), (spec.w as f32, spec.h as f32)] {
        let (a, b) = inv.apply(x, y);
        cull.add(a, b);
    }

    match &input.page.kind {
        _ if spec.objects_only => out.fill(0),
        PageKind::Pdf { index, .. } => {
            out.fill(255);
            let path = input.pdf_path.ok_or_else(|| CoreError::not_found("PDF source missing"))?;
            crate::pdf::render(path, *index as i32, &m, out, spec.w, spec.h, true)?;
            if spec.dark {
                for px in out.chunks_exact_mut(4) {
                    // invert lightness but keep hue roughly: simple RGB invert with a soft floor
                    px[0] = 255 - px[0];
                    px[1] = 255 - px[1];
                    px[2] = 255 - px[2];
                }
            }
        }
        PageKind::Blank { template, width, height } => {
            out.fill(0);
            let mut pm = PixmapMut::from_bytes(out, spec.w, spec.h).ok_or_else(|| CoreError::invalid("bad tile size"))?;
            for item in scene::template_items(template, *width, *height) {
                draw_path(&mut pm, &item, t);
            }
        }
    }

    let mut pm = PixmapMut::from_bytes(out, spec.w, spec.h).ok_or_else(|| CoreError::invalid("bad tile size"))?;
    for obj in scene::ordered_objects(&input.content.objects, spec.highlights_on_top) {
        if !scene::object_bounds(obj).intersects(&cull) {
            continue;
        }
        for item in scene::object_items(obj) {
            match item {
                Item::Path(p) => draw_path(&mut pm, &p, t),
                Item::Text { to_page, size, color, lines } => draw_text(&mut pm, &to_page, size, color, &lines, &m),
                Item::Image { asset, to_page, crop } => draw_image(&mut pm, input.assets_dir, &asset, &to_page, crop, &m),
            }
        }
    }
    Ok(())
}

/// Encode premultiplied RGBA as PNG (un-premultiplying).
pub fn encode_png(rgba: &[u8], w: u32, h: u32) -> Result<Vec<u8>> {
    let mut data = rgba.to_vec();
    for px in data.chunks_exact_mut(4) {
        let a = px[3] as u32;
        if a > 0 && a < 255 {
            for c in &mut px[..3] {
                *c = ((*c as u32 * 255 + a / 2) / a).min(255) as u8;
            }
        }
    }
    let mut out = vec![];
    {
        let mut enc = png::Encoder::new(&mut out, w, h);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        let mut wr = enc.write_header().map_err(|e| CoreError::new("io", e.to_string()))?;
        wr.write_image_data(&data).map_err(|e| CoreError::new("io", e.to_string()))?;
    }
    Ok(out)
}

pub fn decode_png(bytes: &[u8]) -> Result<(Vec<u8>, u32, u32)> {
    let img = image::load_from_memory_with_format(bytes, image::ImageFormat::Png).map_err(|e| CoreError::corrupt(e.to_string()))?;
    let rgba = img.to_rgba8();
    let (w, h) = rgba.dimensions();
    let mut data = rgba.into_raw();
    for px in data.chunks_exact_mut(4) {
        let a = px[3] as u32;
        if a < 255 {
            for c in &mut px[..3] {
                *c = ((*c as u32 * a + 127) / 255) as u8;
            }
        }
    }
    Ok((data, w, h))
}
