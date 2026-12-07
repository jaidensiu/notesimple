//! PDF and image export. The source PDF is never modified: pages are imported into a new
//! document as-is (text, fonts, links and existing annotations kept) and annotations are added
//! on top as vector page objects (flattened) or as standard PDF annotations.

use std::ffi::c_void;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use pdfium_render::prelude::*;
use serde::{Deserialize, Serialize};

use crate::error::{CoreError, Result};
use crate::library::{JobHandle, ensure_space};
use crate::model::*;
use crate::pdf::{self, to_wide};
use crate::scene::{self, Cmd, Item, Paint, PathItem};

#[derive(Deserialize, Clone, Copy, Debug, PartialEq, Default)]
#[serde(rename_all = "lowercase")]
pub enum Content {
    #[default]
    Both,
    Annotations,
    Background,
}

#[derive(Deserialize, Clone, Copy, Debug, PartialEq, Default)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    #[default]
    Flattened,
    Standard,
    Hybrid,
}

#[derive(Deserialize, Clone, Copy, Debug, PartialEq, Default)]
#[serde(rename_all = "lowercase")]
pub enum Quality {
    Original,
    #[default]
    Balanced,
    Small,
}

impl Quality {
    /// Max image resolution in pixels per point (None = keep original).
    fn image_ppp(&self) -> Option<f32> {
        match self {
            Quality::Original => None,
            Quality::Balanced => Some(220.0 / 72.0),
            Quality::Small => Some(150.0 / 72.0),
        }
    }
}

#[derive(Deserialize, Clone, Debug, Default)]
pub struct ExportOptions {
    /// Page indices; empty = all pages.
    #[serde(default)]
    pub pages: Vec<usize>,
    #[serde(default)]
    pub content: Content,
    #[serde(default)]
    pub mode: Mode,
    #[serde(default)]
    pub quality: Quality,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub author: Option<String>,
    #[serde(default)]
    pub highlights_on_top: bool,
}

#[derive(Serialize, Debug, Default)]
pub struct ExportResult {
    pub path: String,
    pub size: u64,
    pub pages: usize,
    pub warnings: Vec<String>,
}

/// Everything export needs, captured from the notebook so export runs without holding its lock.
pub struct Snapshot {
    pub title: String,
    pub pages: Vec<(PageRef, Arc<PageContent>)>,
    pub dir: PathBuf,
    pub sources: Vec<SourceInfo>,
}

impl Snapshot {
    fn source_path(&self, hash: &str) -> String { crate::notebook::source_path(&self.dir, hash).to_string_lossy().to_string() }
}

fn rgba(c: u32) -> (u32, u32, u32, u32) { ((c >> 16) & 0xFF, (c >> 8) & 0xFF, c & 0xFF, (c >> 24) & 0xFF) }

struct Writer<'a> {
    lib: &'a dyn PdfiumLibraryBindings,
    doc: FPDF_DOCUMENT,
    /// Loaded on first use so exports without text boxes don't embed the font.
    font: std::cell::Cell<FPDF_FONT>,
}

impl Writer<'_> {
    unsafe fn font(&self) -> FPDF_FONT {
        if self.font.get().is_null() {
            let f = unsafe { self.lib.FPDFText_LoadFont(self.doc, scene::FONT_BYTES.as_ptr(), scene::FONT_BYTES.len() as u32, 2, 1) };
            self.font.set(f);
        }
        self.font.get()
    }

    unsafe fn path_object(&self, item: &PathItem, m: &Affine) -> FPDF_PAGEOBJECT {
        unsafe {
            let lib = self.lib;
            let mut obj: FPDF_PAGEOBJECT = std::ptr::null_mut();
            for c in &item.cmds {
                match *c {
                    Cmd::M(x, y) => {
                        let (x, y) = m.apply(x, y);
                        if obj.is_null() {
                            obj = lib.FPDFPageObj_CreateNewPath(x, y);
                        } else {
                            lib.FPDFPath_MoveTo(obj, x, y);
                        }
                    }
                    Cmd::L(x, y) if !obj.is_null() => {
                        let (x, y) = m.apply(x, y);
                        lib.FPDFPath_LineTo(obj, x, y);
                    }
                    Cmd::C(a, b, c2, d, e, f) if !obj.is_null() => {
                        let (a, b) = m.apply(a, b);
                        let (c2, d) = m.apply(c2, d);
                        let (e, f) = m.apply(e, f);
                        lib.FPDFPath_BezierTo(obj, a, b, c2, d, e, f);
                    }
                    Cmd::Z if !obj.is_null() => {
                        lib.FPDFPath_Close(obj);
                    }
                    _ => {}
                }
            }
            if obj.is_null() {
                return obj;
            }
            match item.paint {
                Paint::Fill(c) => {
                    let (r, g, b, a) = rgba(c);
                    lib.FPDFPageObj_SetFillColor(obj, r, g, b, a);
                    lib.FPDFPath_SetDrawMode(obj, 2, 0); // non-zero winding fill
                }
                Paint::Stroke { color, width } => {
                    let (r, g, b, a) = rgba(color);
                    lib.FPDFPageObj_SetStrokeColor(obj, r, g, b, a);
                    lib.FPDFPageObj_SetStrokeWidth(obj, width * m.scale_factor());
                    lib.FPDFPageObj_SetLineJoin(obj, 1);
                    lib.FPDFPageObj_SetLineCap(obj, 1);
                    lib.FPDFPath_SetDrawMode(obj, 0, 1);
                }
            }
            if item.multiply {
                lib.FPDFPageObj_SetBlendMode(obj, "Multiply");
            }
            obj
        }
    }

    unsafe fn text_objects(&self, page: FPDF_PAGE, to_page: &Affine, size: f32, color: u32, lines: &[scene::TextLine], m: &Affine) {
        unsafe {
            let (r, g, b, a) = rgba(color);
            for line in lines {
                let text = line.text.trim_end();
                if text.is_empty() {
                    continue;
                }
                let obj = self.lib.FPDFPageObj_CreateTextObj(self.doc, self.font(), size);
                if obj.is_null() {
                    continue;
                }
                let w = to_wide(text);
                self.lib.FPDFText_SetText(obj, w.as_ptr());
                self.lib.FPDFPageObj_SetFillColor(obj, r, g, b, a);
                // text space is y-up: flip into box-local, then box -> page -> PDF user space
                let full = Affine([1.0, 0.0, 0.0, -1.0, line.x, line.y]).then(to_page).then(m).0;
                self.lib.FPDFPageObj_Transform(obj, full[0] as f64, full[1] as f64, full[2] as f64, full[3] as f64, full[4] as f64, full[5] as f64);
                self.lib.FPDFPage_InsertObject(page, obj);
            }
        }
    }

    unsafe fn image_object(&self, page: FPDF_PAGE, assets: &Path, asset: &str, to_page: &Affine, crop: Option<[f32; 4]>, m: &Affine, quality: Quality) -> Result<()> {
        unsafe {
            let lib = self.lib;
            let path = assets.join(asset);
            let img = image::open(&path).map_err(|e| CoreError::corrupt(format!("image {asset}: {e}")))?;
            let img = match crop {
                Some([x, y, w, h]) => img.crop_imm(x.max(0.0) as u32, y.max(0.0) as u32, w.max(1.0) as u32, h.max(1.0) as u32),
                None => img,
            };
            // target size on the page in points
            let (ox, oy) = to_page.apply(0.0, 0.0);
            let (px, py) = to_page.apply(1.0, 0.0);
            let (qx, qy) = to_page.apply(0.0, 1.0);
            let (pw, ph) = ((px - ox).hypot(py - oy), (qx - ox).hypot(qy - oy));
            let img = match quality.image_ppp() {
                Some(ppp) if img.width() as f32 > pw * ppp * 1.05 || img.height() as f32 > ph * ppp * 1.05 => {
                    img.resize(((pw * ppp) as u32).max(1), ((ph * ppp) as u32).max(1), image::imageops::FilterType::Triangle)
                }
                _ => img,
            };
            let rgba_img = img.to_rgba8();
            let (w, h) = rgba_img.dimensions();
            let bmp = lib.FPDFBitmap_Create(w as i32, h as i32, 1);
            if bmp.is_null() {
                return Err(CoreError::pdf("image bitmap allocation failed"));
            }
            let stride = lib.FPDFBitmap_GetStride(bmp) as usize;
            let buf = lib.FPDFBitmap_GetBuffer(bmp) as *mut u8;
            for y in 0..h as usize {
                let row = std::slice::from_raw_parts_mut(buf.add(y * stride), w as usize * 4);
                for x in 0..w as usize {
                    let p = rgba_img.get_pixel(x as u32, y as u32).0;
                    // PDFium bitmaps are BGRA
                    row[x * 4..x * 4 + 4].copy_from_slice(&[p[2], p[1], p[0], p[3]]);
                }
            }
            let obj = lib.FPDFPageObj_NewImageObj(self.doc);
            let mut pages = [page];
            lib.FPDFImageObj_SetBitmap(pages.as_mut_ptr(), 1, obj, bmp);
            lib.FPDFBitmap_Destroy(bmp);
            // image space is the unit square with y up
            let full = Affine([1.0, 0.0, 0.0, -1.0, 0.0, 1.0]).then(to_page).then(m).0;
            let fm = FS_MATRIX { a: full[0], b: full[1], c: full[2], d: full[3], e: full[4], f: full[5] };
            lib.FPDFPageObj_SetMatrix(obj, &fm);
            lib.FPDFPage_InsertObject(page, obj);
            Ok(())
        }
    }

    unsafe fn draw_items(&self, page: FPDF_PAGE, items: Vec<Item>, m: &Affine, assets: &Path, quality: Quality, warnings: &mut Vec<String>) {
        unsafe {
            for item in items {
                match item {
                    Item::Path(p) => {
                        let obj = self.path_object(&p, m);
                        if !obj.is_null() {
                            self.lib.FPDFPage_InsertObject(page, obj);
                        }
                    }
                    Item::Text { to_page, size, color, lines } => self.text_objects(page, &to_page, size, color, &lines, m),
                    Item::Image { asset, to_page, crop } => {
                        if let Err(e) = self.image_object(page, assets, &asset, &to_page, crop, m, quality) {
                            warnings.push(format!("image skipped: {}", e.message));
                        }
                    }
                }
            }
        }
    }
}

// ---------------------------------------------------------------- standard annotations

fn ap_path(cmds: &[Cmd], m: &Affine) -> String {
    let mut s = String::new();
    for c in cmds {
        match *c {
            Cmd::M(x, y) => {
                let (x, y) = m.apply(x, y);
                s += &format!("{x:.2} {y:.2} m ");
            }
            Cmd::L(x, y) => {
                let (x, y) = m.apply(x, y);
                s += &format!("{x:.2} {y:.2} l ");
            }
            Cmd::C(a, b, c2, d, e, f) => {
                let (a, b) = m.apply(a, b);
                let (c2, d) = m.apply(c2, d);
                let (e, f) = m.apply(e, f);
                s += &format!("{a:.2} {b:.2} {c2:.2} {d:.2} {e:.2} {f:.2} c ");
            }
            Cmd::Z => s += "h ",
        }
    }
    s
}

fn ap_items(items: &[PathItem], m: &Affine) -> String {
    let mut s = String::new();
    for it in items {
        match it.paint {
            Paint::Fill(c) => {
                let (r, g, b, _) = rgba(c);
                s += &format!("q {:.3} {:.3} {:.3} rg {} f Q ", r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0, ap_path(&it.cmds, m));
            }
            Paint::Stroke { color, width } => {
                let (r, g, b, _) = rgba(color);
                s += &format!(
                    "q {:.3} {:.3} {:.3} RG {:.2} w 1 J 1 j {} S Q ",
                    r as f32 / 255.0,
                    g as f32 / 255.0,
                    b as f32 / 255.0,
                    width * m.scale_factor(),
                    ap_path(&it.cmds, m)
                );
            }
        }
    }
    s
}

fn pdf_rect(r: &Rect, m: &Affine) -> FS_RECTF {
    let mut b = Rect::EMPTY;
    for (x, y) in [(r.l, r.t), (r.r, r.t), (r.l, r.b), (r.r, r.b)] {
        let (a, c) = m.apply(x, y);
        b.add(a, c);
    }
    // PDF rects are bottom-up
    FS_RECTF { left: b.l, top: b.b, right: b.r, bottom: b.t }
}

/// Write one object as a standard annotation. Returns false when it must be flattened instead.
unsafe fn write_annotation(lib: &dyn PdfiumLibraryBindings, page: FPDF_PAGE, obj: &Object, m: &Affine, mode: Mode) -> bool {
    unsafe {
        // annotation subtypes (fpdf_annot.h)
        const TEXT: i32 = 1;
        const FREETEXT: i32 = 3;
        const SQUARE: i32 = 5;
        const CIRCLE: i32 = 6;
        const HIGHLIGHT: i32 = 9;
        const UNDERLINE: i32 = 10;
        const STRIKEOUT: i32 = 12;
        const INK: i32 = 15;
        const PRINT_FLAG: i32 = 4;

        let bounds = scene::object_bounds(obj);
        let create = |subtype: i32, color: u32, contents: &str, ap: Option<String>| -> FPDF_ANNOTATION {
            let a = lib.FPDFPage_CreateAnnot(page, subtype);
            if a.is_null() {
                return a;
            }
            let (r, g, b, al) = rgba(color);
            lib.FPDFAnnot_SetColor(a, 0, r, g, b, al);
            let rect = pdf_rect(&bounds, m);
            lib.FPDFAnnot_SetRect(a, &rect);
            lib.FPDFAnnot_SetFlags(a, PRINT_FLAG);
            if !contents.is_empty() {
                let w = to_wide(contents);
                lib.FPDFAnnot_SetStringValue(a, "Contents", w.as_ptr());
            }
            if let Some(ap) = ap {
                let w = to_wide(&ap);
                lib.FPDFAnnot_SetAP(a, 0, w.as_ptr());
            }
            a
        };
        match obj {
            Object::Markup(mk) => {
                let sub = match mk.kind {
                    MarkupKind::Highlight => HIGHLIGHT,
                    MarkupKind::Underline => UNDERLINE,
                    MarkupKind::Strikeout => STRIKEOUT,
                };
                let ap = ap_items(&scene::markup_items(mk), m);
                let a = create(sub, mk.color, &mk.text, Some(ap));
                if a.is_null() {
                    return false;
                }
                for r in &mk.rects {
                    let (x1, y1) = m.apply(r[0], r[1]);
                    let (x2, y2) = m.apply(r[2], r[1]);
                    let (x3, y3) = m.apply(r[0], r[3]);
                    let (x4, y4) = m.apply(r[2], r[3]);
                    let q = FS_QUADPOINTSF { x1, y1, x2, y2, x3, y3, x4, y4 };
                    lib.FPDFAnnot_AppendAttachmentPoints(a, &q);
                }
                lib.FPDFPage_CloseAnnot(a);
                true
            }
            Object::Note(n) => {
                let ap = ap_items(&scene::note_items(n), m);
                let a = create(TEXT, n.color, &n.text, Some(ap));
                if a.is_null() {
                    return false;
                }
                lib.FPDFPage_CloseAnnot(a);
                true
            }
            Object::Text(t) if t.rotation == 0.0 => {
                let a = create(FREETEXT, t.color, &t.text, None);
                if a.is_null() {
                    return false;
                }
                let (r, g, b, _) = rgba(t.color);
                let da = format!("/Helv {:.1} Tf {:.3} {:.3} {:.3} rg", t.size, r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0);
                let w = to_wide(&da);
                lib.FPDFAnnot_SetStringValue(a, "DA", w.as_ptr());
                lib.FPDFAnnot_SetBorder(a, 0.0, 0.0, 0.0);
                lib.FPDFPage_CloseAnnot(a);
                true
            }
            // pressure-sensitive pen strokes stay faithful in hybrid mode by flattening
            Object::Stroke(s) if mode == Mode::Standard || (s.tool == Tool::Highlighter && s.group.is_none()) => {
                if s.group.is_some() {
                    return false; // grouped strokes (old placed signatures) are flattened
                }
                // the appearance is the exact filled outline; InkList carries the centreline for editors
                let ap = ap_items(&[scene::stroke_item(s)], m);
                let a = create(INK, s.color, "", Some(ap));
                if a.is_null() {
                    return false;
                }
                let pts: Vec<FS_POINTF> = s.points.0.iter().map(|p| {
                    let (x, y) = m.apply(p.x, p.y);
                    FS_POINTF { x, y }
                }).collect();
                lib.FPDFAnnot_AddInkStroke(a, pts.as_ptr(), pts.len());
                lib.FPDFAnnot_SetBorder(a, 0.0, 0.0, s.width);
                lib.FPDFPage_CloseAnnot(a);
                true
            }
            Object::Shape(sh) => {
                let axis_aligned = sh.points.len() == 4 && (sh.points[0][1] - sh.points[1][1]).abs() < 0.01;
                let sub = match sh.shape {
                    ShapeKind::Rect if axis_aligned => SQUARE,
                    ShapeKind::Ellipse if axis_aligned => CIRCLE,
                    _ => INK,
                };
                let ap = ap_items(&scene::shape_items(sh), m);
                let a = create(sub, sh.color, "", Some(ap));
                if a.is_null() {
                    return false;
                }
                if sub == INK {
                    let pts: Vec<FS_POINTF> = sh.points.iter().map(|p| {
                        let (x, y) = m.apply(p[0], p[1]);
                        FS_POINTF { x, y }
                    }).collect();
                    lib.FPDFAnnot_AddInkStroke(a, pts.as_ptr(), pts.len());
                }
                lib.FPDFAnnot_SetBorder(a, 0.0, 0.0, sh.width);
                lib.FPDFPage_CloseAnnot(a);
                true
            }
            _ => false,
        }
    }
}

// ---------------------------------------------------------------- file writing

#[repr(C)]
struct FileWriter {
    base: FPDF_FILEWRITE,
    file: fs::File,
    failed: bool,
}

unsafe extern "C" fn write_block(this: *mut FPDF_FILEWRITE, data: *const c_void, size: std::os::raw::c_ulong) -> std::os::raw::c_int {
    unsafe {
        // SAFETY: `base` is the first field of the #[repr(C)] FileWriter
        let w = &mut *(this as *mut FileWriter);
        let slice = std::slice::from_raw_parts(data as *const u8, size as usize);
        if w.file.write_all(slice).is_err() {
            w.failed = true;
            return 0;
        }
        1
    }
}

fn pdf_date() -> String {
    // seconds since epoch -> D:YYYYMMDDHHmmSSZ (UTC)
    let secs = now_ms() / 1000;
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    // civil-from-days (Howard Hinnant)
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let mo = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if mo <= 2 { y + 1 } else { y };
    format!("D:{y:04}{mo:02}{d:02}{:02}{:02}{:02}Z", rem / 3600, rem % 3600 / 60, rem % 60)
}

fn pdf_text_string(s: &str) -> String {
    let mut hex = String::from("<FEFF");
    for u in s.encode_utf16() {
        hex += &format!("{u:04X}");
    }
    hex + ">"
}

/// Append an incremental update that sets the document info dictionary. Best effort: if the
/// trailer is not in the expected classic form, the file is left as is.
fn append_info(path: &Path, title: &str, author: Option<&str>) -> Result<bool> {
    let data = fs::read(path)?;
    let tail_start = data.len().saturating_sub(4096);
    let tail = String::from_utf8_lossy(&data[tail_start..]);
    let Some(sx) = tail.rfind("startxref") else { return Ok(false) };
    let prev: u64 = match tail[sx + 9..].split_whitespace().next().and_then(|n| n.parse().ok()) {
        Some(v) => v,
        None => return Ok(false),
    };
    let Some(tr) = tail[..sx].rfind("trailer") else { return Ok(false) };
    let trailer = &tail[tr..sx];
    let grab = |key: &str| -> Option<String> {
        let i = trailer.find(key)? + key.len();
        let rest = trailer[i..].trim_start();
        let end = rest.find(['/', '>']).unwrap_or(rest.len());
        Some(rest[..end].trim().to_string())
    };
    let (Some(size), Some(root)) = (grab("/Size").and_then(|s| s.parse::<u64>().ok()), grab("/Root")) else { return Ok(false) };
    let obj_offset = data.len() as u64 + 1;
    let mut info = format!("<< /Title {} /Producer (Notesimple) /CreationDate ({}) ", pdf_text_string(title), pdf_date());
    if let Some(a) = author.filter(|a| !a.is_empty()) {
        info += &format!("/Author {} ", pdf_text_string(a));
    }
    info += ">>";
    let body = format!("\n{size} 0 obj\n{info}\nendobj\n");
    let xref_offset = obj_offset - 1 + body.len() as u64;
    let update = format!(
        "{body}xref\n0 1\n0000000000 65535 f \n{size} 1\n{obj_offset:010} 00000 n \ntrailer\n<< /Size {} /Root {root} /Info {size} 0 R /Prev {prev} >>\nstartxref\n{xref_offset}\n%%EOF\n",
        size + 1
    );
    let mut f = fs::OpenOptions::new().append(true).open(path)?;
    f.write_all(update.as_bytes())?;
    f.sync_all()?;
    Ok(true)
}

pub fn export_pdf(snap: &Snapshot, dest: &Path, opts: &ExportOptions, job: &JobHandle) -> Result<ExportResult> {
    let indices: Vec<usize> = if opts.pages.is_empty() { (0..snap.pages.len()).collect() } else { opts.pages.iter().copied().filter(|i| *i < snap.pages.len()).collect() };
    if indices.is_empty() {
        return Err(CoreError::invalid("no pages to export"));
    }
    // rough upper bound: every referenced source plus annotations
    let src_bytes: u64 = snap.sources.iter().map(|s| s.size).sum();
    ensure_space(dest.parent().unwrap_or(Path::new(".")), src_bytes + 2 * 1024 * 1024)?;
    let mut warnings = vec![];
    if snap.sources.iter().any(|s| s.signed) && opts.content != Content::Annotations {
        warnings.push("signature_invalidated".into());
    }
    let missing: Vec<char> = snap
        .pages
        .iter()
        .flat_map(|(_, c)| c.objects.iter())
        .filter_map(|o| if let Object::Text(t) = o { Some(t.text.chars().collect::<Vec<_>>()) } else { None })
        .flatten()
        .filter(|c| !c.is_whitespace() && ab_glyph::Font::glyph_id(scene::font(), *c).0 == 0)
        .collect();
    if !missing.is_empty() {
        let mut uniq: Vec<char> = missing;
        uniq.sort();
        uniq.dedup();
        warnings.push(format!("glyphs_missing:{}", uniq.into_iter().take(20).collect::<String>()));
    }

    if let Some(dir) = dest.parent() {
        fs::create_dir_all(dir)?;
    }
    if !pdf::is_ready() {
        if indices.iter().any(|&i| matches!(snap.pages[i].0.kind, PageKind::Pdf { .. })) {
            return Err(CoreError::pdf("the PDF engine isn't available, so pages from PDFs can't be exported"));
        }
        // notebooks without PDF pages stay exportable: one rendered image per page
        warnings.push("rasterized".into());
        return export_raster_pdf(snap, &indices, dest, opts, job, warnings);
    }
    let tmp = dest.with_extension("partial.pdf");
    let result = (|| -> Result<usize> {
        let lib = pdf::lib()?;
        // own document handles, not the render cache, so concurrent rendering cannot evict them
        let doc = pdf::with_state(|lib, _| unsafe {
            let doc = lib.FPDF_CreateNewDocument();
            if doc.is_null() { Err(CoreError::pdf("cannot create document")) } else { Ok(doc) }
        })?;
        let mut src_docs = std::collections::HashMap::<String, FPDF_DOCUMENT>::new();
        let w = Writer { lib, doc, font: std::cell::Cell::new(std::ptr::null_mut()) };

        // 1) import every PDF page per source in one call, so shared resources (fonts) are copied once
        let mut positions: Vec<Option<usize>> = vec![None; indices.len()];
        let mut count = 0usize;
        let use_bg = opts.content != Content::Annotations;
        if use_bg {
            let mut by_source: Vec<(String, Vec<(usize, u32)>)> = vec![];
            for (k, &i) in indices.iter().enumerate() {
                if let PageKind::Pdf { source, index, .. } = &snap.pages[i].0.kind {
                    match by_source.iter_mut().find(|(s, _)| s == source) {
                        Some((_, v)) => v.push((k, *index)),
                        None => by_source.push((source.clone(), vec![(k, *index)])),
                    }
                }
            }
            for (source, list) in &by_source {
                job.check()?;
                let path = snap.source_path(source);
                let pw = pdf::password_for(&path);
                let src = pdf::with_state(|lib, _| unsafe {
                    let d = lib.FPDF_LoadDocument(&path, pw.as_deref());
                    if d.is_null() { Err(CoreError::new("password", "the source PDF could not be opened (locked?)")) } else { Ok(d) }
                })?;
                src_docs.insert(source.clone(), src);
                let idx: Vec<i32> = list.iter().map(|(_, i)| *i as i32).collect();
                let ok = pdf::with_state(|lib, _| unsafe { Ok(lib.FPDF_ImportPagesByIndex(doc, src, idx.as_ptr(), idx.len() as _, count as i32)) })?;
                if ok == 0 {
                    return Err(CoreError::pdf("importing source pages failed"));
                }
                for (j, (k, _)) in list.iter().enumerate() {
                    positions[*k] = Some(count + j);
                }
                count += list.len();
            }
        }
        // 2) blank pages (and every page in annotations-only mode) appended after
        for (k, &i) in indices.iter().enumerate() {
            if positions[k].is_none() {
                let (bw, bh) = snap.pages[i].0.base_size();
                pdf::with_state(|lib, _| unsafe {
                    let p = lib.FPDFPage_New(doc, count as i32, bw as f64, bh as f64);
                    if p.is_null() {
                        return Err(CoreError::pdf("creating page failed"));
                    }
                    // reloaded by index in step 4
                    lib.FPDF_ClosePage(p);
                    Ok(())
                })?;
                positions[k] = Some(count);
                count += 1;
            }
        }
        // 3) reorder into notebook order
        let mut current: Vec<usize> = (0..count).collect(); // current[pos] = original position
        for (target, pos) in positions.iter().map(|p| p.unwrap()).enumerate() {
            let at = current.iter().position(|&o| o == pos).unwrap();
            if at != target {
                let ok = pdf::with_state(|lib, _| unsafe { Ok(lib.FPDF_MovePages(doc, [at as i32].as_ptr(), 1, target as i32)) })?;
                if ok == 0 {
                    return Err(CoreError::pdf("reordering pages failed"));
                }
                let v = current.remove(at);
                current.insert(target, v);
            }
        }
        // 4) draw annotations page by page
        let assets = crate::notebook::assets_dir(&snap.dir);
        for (k, &i) in indices.iter().enumerate() {
            if !job.progress("export", k as u64, indices.len() as u64) {
                return Err(CoreError::cancelled());
            }
            let (pref, content) = &snap.pages[i];
            pdf::with_state(|lib, _| unsafe {
                let page = lib.FPDF_LoadPage(doc, k as i32);
                if page.is_null() {
                    return Err(CoreError::pdf("loading export page failed"));
                }
                let (bw, bh) = pref.base_size();
                let (m, _, _) = if positions[k].is_some() && matches!(pref.kind, PageKind::Pdf { .. }) && use_bg {
                    pdf::base_to_pdf(lib, page)
                } else {
                    (Affine([1.0, 0.0, 0.0, -1.0, 0.0, bh]), bw, bh)
                };
                let mut ws = vec![];
                if let PageKind::Blank { template, width, height } = &pref.kind {
                    if use_bg {
                        for it in scene::template_items(template, *width, *height) {
                            let obj = w.path_object(&it, &m);
                            if !obj.is_null() {
                                lib.FPDFPage_InsertObject(page, obj);
                            }
                        }
                    }
                }
                if opts.content != Content::Background {
                    for obj in scene::ordered_objects(&content.objects, opts.highlights_on_top) {
                        if opts.mode != Mode::Flattened && write_annotation(lib, page, obj, &m, opts.mode) {
                            continue;
                        }
                        w.draw_items(page, scene::object_items(obj), &m, &assets, opts.quality, &mut ws);
                    }
                }
                if pref.rotation != 0 {
                    let base = lib.FPDFPage_GetRotation(page);
                    lib.FPDFPage_SetRotation(page, (base + pref.rotation as i32 / 90) % 4);
                }
                lib.FPDFPage_GenerateContent(page);
                lib.FPDF_ClosePage(page);
                warnings.extend(ws);
                Ok(())
            })?;
        }
        // 5) save, streaming to disk
        job.progress("save", indices.len() as u64, indices.len() as u64);
        let file = fs::File::create(&tmp)?;
        let mut fw = FileWriter { base: FPDF_FILEWRITE { version: 1, WriteBlock: Some(write_block) }, file, failed: false };
        let saved = pdf::with_state(|lib, _| unsafe {
            let ok = lib.FPDF_SaveAsCopy(doc, &mut fw.base, 2);
            if !w.font.get().is_null() {
                lib.FPDFFont_Close(w.font.get());
            }
            lib.FPDF_CloseDocument(doc);
            for (_, d) in src_docs.drain() {
                lib.FPDF_CloseDocument(d);
            }
            Ok(ok)
        })?;
        if saved == 0 || fw.failed {
            return Err(CoreError::new("io", "writing the PDF failed (storage full?)"));
        }
        fw.file.sync_all()?;
        Ok(indices.len())
    })();
    match result {
        Ok(n) => {
            let title = opts.title.clone().unwrap_or_else(|| snap.title.clone());
            if !append_info(&tmp, &title, opts.author.as_deref()).unwrap_or(false) {
                warnings.push("metadata_skipped".into());
            }
            if dest.exists() {
                // callers confirm overwrites; the old file is only replaced once the new one is complete
                fs::remove_file(dest)?;
            }
            fs::rename(&tmp, dest)?;
            let size = fs::metadata(dest)?.len();
            Ok(ExportResult { path: dest.to_string_lossy().to_string(), size, pages: n, warnings })
        }
        Err(e) => {
            let _ = fs::remove_file(&tmp);
            Err(e)
        }
    }
}

/// Premultiplied RGBA composited over white, as RGB.
fn rgb_over_white(rgba: &[u8]) -> Vec<u8> {
    rgba.chunks_exact(4).flat_map(|p| { let w = 255 - p[3]; [p[0].saturating_add(w), p[1].saturating_add(w), p[2].saturating_add(w)] }).collect()
}

fn render_page_rgb(snap: &Snapshot, i: usize, scale: f32) -> Result<(Vec<u8>, u32, u32)> {
    let (pref, content) = snap.pages.get(i).ok_or_else(|| CoreError::not_found("page"))?;
    let (dw, dh) = pref.display_size();
    let (w, h) = (((dw * scale).round() as u32).clamp(1, 8192), ((dh * scale).round() as u32).clamp(1, 8192));
    let mut buf = vec![0u8; (w * h * 4) as usize];
    let assets = crate::notebook::assets_dir(&snap.dir);
    let pdf_path = if let PageKind::Pdf { source, .. } = &pref.kind { Some(snap.source_path(source)) } else { None };
    let input = crate::raster::PageInput { page: pref, content, pdf_path: pdf_path.as_deref(), assets_dir: &assets };
    let spec = crate::raster::TileSpec { scale, x: 0.0, y: 0.0, w, h, dark: false, highlights_on_top: false, objects_only: false };
    crate::raster::render_tile(&input, &spec, &mut buf)?;
    Ok((rgb_over_white(&buf), w, h))
}

fn jpeg(rgb: &[u8], w: u32, h: u32, quality: u8) -> Result<Vec<u8>> {
    let mut v = vec![];
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut v, quality)
        .encode(rgb, w, h, image::ExtendedColorType::Rgb8)
        .map_err(|e| CoreError::new("io", e.to_string()))?;
    Ok(v)
}

/// PDF of page images, written without PDFium (used when the engine failed to load).
fn export_raster_pdf(snap: &Snapshot, indices: &[usize], dest: &Path, opts: &ExportOptions, job: &JobHandle, warnings: Vec<String>) -> Result<ExportResult> {
    let dpi = match opts.quality {
        Quality::Small => 150.0,
        Quality::Balanced => 220.0,
        Quality::Original => 300.0,
    };
    let tmp = dest.with_extension("partial.pdf");
    let result = (|| -> Result<()> {
        struct Out {
            f: std::io::BufWriter<fs::File>,
            pos: u64,
        }
        impl Out {
            fn put(&mut self, bytes: &[u8]) -> Result<()> {
                self.f.write_all(bytes)?;
                self.pos += bytes.len() as u64;
                Ok(())
            }
        }
        let mut o = Out { f: std::io::BufWriter::new(fs::File::create(&tmp)?), pos: 0 };
        let mut offsets: Vec<u64> = vec![];
        o.put(b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n")?;
        // objects: 1 catalog, 2 pages, then (page, content, image) per page, then info
        let n = indices.len();
        let info = 3 + 3 * n;
        let kids: String = (0..n).map(|k| format!("{} 0 R ", 3 + 3 * k)).collect();
        offsets.push(o.pos);
        o.put(b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n")?;
        offsets.push(o.pos);
        o.put(format!("2 0 obj\n<< /Type /Pages /Kids [{kids}] /Count {n} >>\nendobj\n").as_bytes())?;
        for (k, &i) in indices.iter().enumerate() {
            if !job.progress("export", k as u64, n as u64) {
                return Err(CoreError::cancelled());
            }
            let (dw, dh) = snap.pages[i].0.display_size();
            let (rgb, w, h) = render_page_rgb(snap, i, dpi / 72.0)?;
            let img = jpeg(&rgb, w, h, 90)?;
            let (po, co, io) = (3 + 3 * k, 4 + 3 * k, 5 + 3 * k);
            offsets.push(o.pos);
            o.put(format!("{po} 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {dw} {dh}] /Resources << /XObject << /Im0 {io} 0 R >> >> /Contents {co} 0 R >>\nendobj\n").as_bytes())?;
            let content = format!("q {dw} 0 0 {dh} 0 0 cm /Im0 Do Q");
            offsets.push(o.pos);
            o.put(format!("{co} 0 obj\n<< /Length {} >>\nstream\n{content}\nendstream\nendobj\n", content.len()).as_bytes())?;
            offsets.push(o.pos);
            o.put(format!("{io} 0 obj\n<< /Type /XObject /Subtype /Image /Width {w} /Height {h} /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /DCTDecode /Length {} >>\nstream\n", img.len()).as_bytes())?;
            o.put(&img)?;
            o.put(b"\nendstream\nendobj\n")?;
        }
        let title = opts.title.clone().unwrap_or_else(|| snap.title.clone());
        offsets.push(o.pos);
        o.put(format!("{info} 0 obj\n<< /Title {} /Producer (Notesimple) /CreationDate ({}) >>\nendobj\n", pdf_text_string(&title), pdf_date()).as_bytes())?;
        let xref = o.pos;
        let mut table = format!("xref\n0 {}\n0000000000 65535 f \n", offsets.len() + 1);
        for o in &offsets {
            table += &format!("{o:010} 00000 n \n");
        }
        table += &format!("trailer\n<< /Size {} /Root 1 0 R /Info {info} 0 R >>\nstartxref\n{xref}\n%%EOF\n", offsets.len() + 1);
        o.put(table.as_bytes())?;
        o.f.into_inner().map_err(|e| CoreError::new("io", e.to_string()))?.sync_all()?;
        Ok(())
    })();
    match result {
        Ok(()) => {
            fs::rename(&tmp, dest)?;
            let size = fs::metadata(dest)?.len();
            Ok(ExportResult { path: dest.to_string_lossy().to_string(), size, pages: indices.len(), warnings })
        }
        Err(e) => {
            let _ = fs::remove_file(&tmp);
            Err(e)
        }
    }
}

/// One image per page at `dpi`. Returns the written paths.
pub fn export_images(snap: &Snapshot, dir: &Path, base_name: &str, pages: &[usize], dpi: f32, jpeg: bool, job: &JobHandle) -> Result<Vec<String>> {
    fs::create_dir_all(dir)?;
    let indices: Vec<usize> = if pages.is_empty() { (0..snap.pages.len()).collect() } else { pages.to_vec() };
    let scale = (dpi / 72.0).clamp(0.5, 600.0 / 72.0);
    let assets = crate::notebook::assets_dir(&snap.dir);
    let mut out = vec![];
    for (k, &i) in indices.iter().enumerate() {
        if !job.progress("export", k as u64, indices.len() as u64) {
            return Err(CoreError::cancelled());
        }
        let Some((pref, content)) = snap.pages.get(i) else { continue };
        let path = dir.join(format!("{base_name}-{:03}.{}", i + 1, if jpeg { "jpg" } else { "png" }));
        let data = if jpeg {
            let (rgb, w, h) = render_page_rgb(snap, i, scale)?;
            self::jpeg(&rgb, w, h, 88)?
        } else {
            let (dw, dh) = pref.display_size();
            let (w, h) = (((dw * scale).round() as u32).max(1), ((dh * scale).round() as u32).max(1));
            let mut buf = vec![0u8; (w * h * 4) as usize];
            let pdf_path = if let PageKind::Pdf { source, .. } = &pref.kind { Some(snap.source_path(source)) } else { None };
            let input = crate::raster::PageInput { page: pref, content, pdf_path: pdf_path.as_deref(), assets_dir: &assets };
            let spec = crate::raster::TileSpec { scale, x: 0.0, y: 0.0, w, h, dark: false, highlights_on_top: false, objects_only: false };
            crate::raster::render_tile(&input, &spec, &mut buf)?;
            crate::raster::encode_png(&buf, w, h)?
        };
        crate::storage::atomic_write(&path, &data)?;
        out.push(path.to_string_lossy().to_string());
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pdf_date_format() {
        let d = pdf_date();
        assert!(d.starts_with("D:20") && d.ends_with('Z') && d.len() == 17, "{d}");
    }

    #[test]
    fn unicode_title_is_hex_utf16() {
        assert_eq!(pdf_text_string("é"), "<FEFF00E9>");
    }

    #[test]
    fn raster_pdf_is_well_formed() {
        let dir = tempfile::tempdir().unwrap();
        let page = PageRef { id: "p1".into(), kind: PageKind::Blank { width: 200.0, height: 100.0, template: Template::default() }, rotation: 0, rev: 0 };
        let snap = Snapshot { title: "T".into(), pages: vec![(page, Arc::new(PageContent::default()))], dir: dir.path().to_path_buf(), sources: vec![] };
        let dest = dir.path().join("out.pdf");
        let r = export_raster_pdf(&snap, &[0], &dest, &ExportOptions::default(), &JobHandle::new(None), vec![]).unwrap();
        let data = fs::read(&dest).unwrap();
        assert_eq!(r.size as usize, data.len());
        assert!(data.starts_with(b"%PDF-1.4") && data.ends_with(b"%%EOF\n"));
        // every xref offset must point at its object header (byte offsets: the JPEG data is binary)
        let xref = data.windows(5).rposition(|w| w == b"xref\n").unwrap();
        let table = std::str::from_utf8(&data[xref..]).unwrap();
        for (n, line) in table.lines().skip(3).take_while(|l| l.ends_with(" n ")).enumerate() {
            let off: usize = line[..10].parse().unwrap();
            assert!(data[off..].starts_with(format!("{} 0 obj", n + 1).as_bytes()), "object {} offset wrong", n + 1);
        }
    }
}

