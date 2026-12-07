//! Editing operations built on notebook ops: erase, lasso, transform, clipboard, markup.

use std::collections::HashSet;
use std::path::Path;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

use crate::error::{CoreError, Result};
use crate::geometry::{self, dist2_point_segment};
use crate::model::*;
use crate::notebook::{Changes, Notebook, Op};
use crate::scene;

#[derive(Deserialize, Clone, Copy, PartialEq, Debug)]
#[serde(rename_all = "lowercase")]
pub enum EraseMode {
    Stroke,
    Pixel,
}

fn hit_object(o: &Object, x: f32, y: f32, r: f32) -> bool {
    match o {
        Object::Stroke(s) => geometry::stroke_hit(s, x, y, r),
        Object::Shape(s) => {
            let pts = &s.points;
            let reach = (r + s.width / 2.0).powi(2);
            match s.shape {
                ShapeKind::Line | ShapeKind::Arrow => pts.len() >= 2 && dist2_point_segment(x, y, pts[0][0], pts[0][1], pts[1][0], pts[1][1]) <= reach,
                _ => {
                    if s.fill.is_some() && geometry::point_in_polygon(x, y, pts) {
                        return true;
                    }
                    (0..pts.len()).any(|i| {
                        let (a, b) = (pts[i], pts[(i + 1) % pts.len()]);
                        dist2_point_segment(x, y, a[0], a[1], b[0], b[1]) <= reach
                    })
                }
            }
        }
        Object::Markup(m) => m.rects.iter().any(|q| Rect { l: q[0], t: q[1], r: q[2], b: q[3] }.outset(r).contains(x, y)),
        _ => scene::object_bounds(o).outset(r).contains(x, y),
    }
}

/// Eraser samples along the eraser path, spaced at most radius/2 apart.
fn densify(path: &[[f32; 2]], step: f32) -> Vec<[f32; 2]> {
    let mut out = vec![];
    for w in path.windows(2) {
        let (a, b) = (w[0], w[1]);
        let n = (((b[0] - a[0]).hypot(b[1] - a[1]) / step).ceil() as usize).clamp(1, 512);
        for i in 0..n {
            let t = i as f32 / n as f32;
            out.push([a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]);
        }
    }
    if let Some(l) = path.last() {
        out.push(*l);
    }
    out
}

fn densify_stroke(s: &Stroke, step: f32) -> Vec<Pt> {
    let pts = &s.points.0;
    let mut out = Vec::with_capacity(pts.len() * 2);
    for w in pts.windows(2) {
        let (a, b) = (w[0], w[1]);
        let n = (((b.x - a.x).hypot(b.y - a.y) / step).ceil() as usize).clamp(1, 256);
        for i in 0..n {
            let t = i as f32 / n as f32;
            out.push(Pt { x: a.x + (b.x - a.x) * t, y: a.y + (b.y - a.y) * t, p: a.p + (b.p - a.p) * t, t: a.t + (b.t - a.t) * t });
        }
    }
    if let Some(l) = pts.last() {
        out.push(*l);
    }
    out
}

/// Erase along `path` (page space). Stroke mode removes whole objects; pixel mode splits strokes.
pub fn erase(nb: &mut Notebook, page: &str, path: &[[f32; 2]], radius: f32, mode: EraseMode, highlighter_only: bool) -> Result<Changes> {
    let content = nb.content(page)?;
    let samples = densify(path, (radius / 2.0).max(0.5));
    let mut bounds = Rect::EMPTY;
    for p in &samples {
        bounds.add(p[0], p[1]);
    }
    let bounds = bounds.outset(radius);
    let mut remove = vec![];
    let mut inserts: Vec<(usize, Object)> = vec![];
    for (idx, o) in content.objects.iter().enumerate() {
        if highlighter_only && !o.is_highlight() {
            continue;
        }
        // text boxes, images and notes are removed with the lasso, not the eraser
        if matches!(o, Object::Text(_) | Object::Image(_) | Object::Note(_)) {
            continue;
        }
        if !scene::object_bounds(o).intersects(&bounds) {
            continue;
        }
        let touched = samples.iter().any(|p| hit_object(o, p[0], p[1], radius));
        if !touched {
            continue;
        }
        match (mode, o) {
            (EraseMode::Pixel, Object::Stroke(s)) => {
                let dense = densify_stroke(s, (radius / 3.0).max(0.3));
                let r2 = radius * radius;
                let keep: Vec<bool> = dense.iter().map(|p| !samples.iter().any(|e| (e[0] - p.x).powi(2) + (e[1] - p.y).powi(2) <= r2)).collect();
                let mut run: Vec<Pt> = vec![];
                let mut pieces = vec![];
                for (p, k) in dense.iter().zip(keep) {
                    if k {
                        run.push(*p);
                    } else if !run.is_empty() {
                        pieces.push(std::mem::take(&mut run));
                    }
                }
                if !run.is_empty() {
                    pieces.push(run);
                }
                remove.push(s.id.clone());
                for (k, piece) in pieces.into_iter().enumerate() {
                    // tiny fragments left at the cut edges look like dirt
                    let len: f32 = piece.windows(2).map(|w| (w[1].x - w[0].x).hypot(w[1].y - w[0].y)).sum();
                    if len < s.width * 0.5 && piece.len() < 3 {
                        continue;
                    }
                    let mut ns = s.clone();
                    ns.id = new_id();
                    ns.points = Points(piece);
                    inserts.push((idx + k, Object::Stroke(ns)));
                }
            }
            _ => remove.push(o.id().to_string()),
        }
    }
    if remove.is_empty() {
        return Ok(Changes::default());
    }
    let mut ops = vec![Op::Remove { page: page.to_string(), ids: remove }];
    if !inserts.is_empty() {
        ops.push(Op::Insert { page: page.to_string(), items: inserts });
    }
    nb.edit(ops)
}

/// Objects selected by a freehand loop: strokes when most of their points are inside,
/// other objects when their centre is inside.
pub fn lasso(nb: &mut Notebook, page: &str, poly: &[[f32; 2]]) -> Result<Vec<Id>> {
    if poly.len() < 3 {
        return Ok(vec![]);
    }
    let content = nb.content(page)?;
    Ok(content
        .objects
        .iter()
        .filter(|o| match o {
            Object::Stroke(s) => {
                let n = s.points.0.len().max(1);
                let inside = s.points.0.iter().filter(|p| geometry::point_in_polygon(p.x, p.y, poly)).count();
                inside * 10 >= n * 6
            }
            _ => {
                let b = scene::object_bounds(o);
                geometry::point_in_polygon((b.l + b.r) / 2.0, (b.t + b.b) / 2.0, poly)
            }
        })
        .map(|o| o.id().to_string())
        .collect())
}

pub fn bounds_of(nb: &mut Notebook, page: &str, ids: &[Id]) -> Result<Rect> {
    let content = nb.content(page)?;
    let set: HashSet<&str> = ids.iter().map(|s| s.as_str()).collect();
    let mut r = Rect::EMPTY;
    for o in content.objects.iter().filter(|o| set.contains(o.id())) {
        r.union(&scene::object_bounds(o));
    }
    Ok(r)
}

/// Topmost object under a point.
pub fn hit(nb: &mut Notebook, page: &str, x: f32, y: f32, r: f32) -> Result<Option<Object>> {
    let content = nb.content(page)?;
    Ok(content.objects.iter().rev().find(|o| hit_object(o, x, y, r)).cloned())
}

pub fn transform_object(o: &Object, m: &Affine) -> Object {
    let sf = m.scale_factor();
    let rot = m.rotation_deg();
    let mut o = o.clone();
    match &mut o {
        Object::Stroke(s) => {
            for p in &mut s.points.0 {
                (p.x, p.y) = m.apply(p.x, p.y);
            }
            s.width *= sf;
        }
        Object::Shape(s) => {
            for p in &mut s.points {
                let (x, y) = m.apply(p[0], p[1]);
                *p = [x, y];
            }
            s.width *= sf;
        }
        Object::Text(t) => {
            let (cx, cy) = m.apply(t.x + t.w / 2.0, t.y + t.h / 2.0);
            t.w *= sf;
            t.h *= sf;
            t.size *= sf;
            t.x = cx - t.w / 2.0;
            t.y = cy - t.h / 2.0;
            t.rotation = (t.rotation + rot) % 360.0;
        }
        Object::Image(i) => {
            let (cx, cy) = m.apply(i.x + i.w / 2.0, i.y + i.h / 2.0);
            i.w *= sf;
            i.h *= sf;
            i.x = cx - i.w / 2.0;
            i.y = cy - i.h / 2.0;
            i.rotation = (i.rotation + rot) % 360.0;
        }
        Object::Note(n) => {
            (n.x, n.y) = m.apply(n.x, n.y);
        }
        Object::Markup(mk) => {
            for q in &mut mk.rects {
                let (a, b) = m.apply(q[0], q[1]);
                let (c, d) = m.apply(q[2], q[3]);
                *q = [a.min(c), b.min(d), a.max(c), b.max(d)];
            }
        }
    }
    o
}

fn selected(nb: &mut Notebook, page: &str, ids: &[Id]) -> Result<Vec<(usize, Object)>> {
    let content = nb.content(page)?;
    let set: HashSet<&str> = ids.iter().map(|s| s.as_str()).collect();
    Ok(content.objects.iter().enumerate().filter(|(_, o)| set.contains(o.id())).map(|(i, o)| (i, o.clone())).collect())
}

pub fn transform(nb: &mut Notebook, page: &str, ids: &[Id], m: &Affine) -> Result<Changes> {
    let objects: Vec<Object> = selected(nb, page, ids)?.iter().map(|(_, o)| transform_object(o, m)).collect();
    nb.edit(vec![Op::Replace { page: page.into(), objects }])
}

pub fn recolor(nb: &mut Notebook, page: &str, ids: &[Id], color: u32) -> Result<Changes> {
    let objects = selected(nb, page, ids)?
        .into_iter()
        .map(|(_, mut o)| {
            match &mut o {
                Object::Stroke(s) => {
                    // highlighters keep their translucency
                    s.color = if s.tool == Tool::Highlighter { (s.color & 0xFF00_0000) | (color & 0x00FF_FFFF) } else { color };
                }
                Object::Shape(s) => s.color = color,
                Object::Text(t) => t.color = color,
                Object::Note(n) => n.color = color,
                Object::Markup(m) => m.color = (m.color & 0xFF00_0000) | (color & 0x00FF_FFFF),
                Object::Image(_) => {}
            }
            o
        })
        .collect();
    nb.edit(vec![Op::Replace { page: page.into(), objects }])
}

/// Replace objects wholesale (text box edits, shape style changes).
pub fn replace(nb: &mut Notebook, page: &str, objects: Vec<Object>) -> Result<Changes> { nb.edit(vec![Op::Replace { page: page.into(), objects }]) }

pub fn delete(nb: &mut Notebook, page: &str, ids: &[Id]) -> Result<Changes> { nb.edit(vec![Op::Remove { page: page.into(), ids: ids.to_vec() }]) }

pub fn reorder(nb: &mut Notebook, page: &str, ids: &[Id], to_front: bool) -> Result<Changes> {
    let sel = selected(nb, page, ids)?;
    let len = nb.content(page)?.objects.len();
    let base = if to_front { len } else { 0 };
    let items: Vec<(usize, Object)> = sel.iter().enumerate().map(|(k, (_, o))| (if to_front { base + k } else { k }, o.clone())).collect();
    nb.edit(vec![Op::Remove { page: page.into(), ids: ids.to_vec() }, Op::Insert { page: page.into(), items }])
}

pub fn add_objects(nb: &mut Notebook, page: &str, objects: Vec<Object>) -> Result<Changes> {
    let len = nb.content(page)?.objects.len();
    let items = objects.into_iter().enumerate().map(|(k, o)| (len + k, o)).collect();
    nb.edit(vec![Op::Insert { page: page.into(), items }])
}

pub fn duplicate(nb: &mut Notebook, page: &str, ids: &[Id], dx: f32, dy: f32) -> Result<(Changes, Vec<Id>)> {
    let m = Affine::translate(dx, dy);
    let copies: Vec<Object> = selected(nb, page, ids)?
        .into_iter()
        .map(|(_, o)| {
            let mut c = transform_object(&o, &m);
            c.set_id(new_id());
            c
        })
        .collect();
    let new_ids = copies.iter().map(|o| o.id().to_string()).collect();
    Ok((add_objects(nb, page, copies)?, new_ids))
}

// ---------------------------------------------------------------- clipboard

#[derive(Serialize, Deserialize, Clone)]
pub struct Clip {
    pub objects: Vec<Object>,
    pub bounds: Rect,
    /// Assets referenced by images, copied along when pasting into another notebook.
    pub assets_dir: String,
}

static CLIPBOARD: Mutex<Option<Clip>> = Mutex::new(None);

pub fn copy(nb: &mut Notebook, page: &str, ids: &[Id]) -> Result<usize> {
    let objects: Vec<Object> = selected(nb, page, ids)?.into_iter().map(|(_, o)| o).collect();
    let mut bounds = Rect::EMPTY;
    for o in &objects {
        bounds.union(&scene::object_bounds(o));
    }
    let n = objects.len();
    *CLIPBOARD.lock().unwrap() = Some(Clip { objects, bounds, assets_dir: nb.assets_dir().to_string_lossy().to_string() });
    Ok(n)
}

pub fn has_clip() -> bool { CLIPBOARD.lock().unwrap().is_some() }

/// Paste at the same position, or centred on `at`.
pub fn paste(nb: &mut Notebook, page: &str, at: Option<(f32, f32)>) -> Result<(Changes, Vec<Id>)> {
    let Some(clip) = CLIPBOARD.lock().unwrap().clone() else { return Ok((Changes::default(), vec![])) };
    let (dx, dy) = match at {
        Some((x, y)) => (x - (clip.bounds.l + clip.bounds.r) / 2.0, y - (clip.bounds.t + clip.bounds.b) / 2.0),
        None => (0.0, 0.0),
    };
    let m = Affine::translate(dx, dy);
    let dst_assets = nb.assets_dir();
    let mut objects = vec![];
    for o in &clip.objects {
        if let Object::Image(i) = o {
            let src = Path::new(&clip.assets_dir).join(&i.asset);
            let dst = dst_assets.join(&i.asset);
            if !dst.exists() && src.exists() {
                std::fs::create_dir_all(&dst_assets)?;
                std::fs::copy(&src, &dst)?;
            }
        }
        let mut c = transform_object(o, &m);
        c.set_id(new_id());
        objects.push(c);
    }
    let ids = objects.iter().map(|o| o.id().to_string()).collect();
    Ok((add_objects(nb, page, objects)?, ids))
}

// ---------------------------------------------------------------- strokes, markup, assets

/// Commit a finished stroke. With `recognize`, a stroke that fits a clean shape becomes that shape.
pub fn add_stroke(nb: &mut Notebook, page: &str, mut stroke: Stroke, recognize: bool) -> Result<(Changes, Object)> {
    if stroke.points.0.is_empty() {
        return Err(CoreError::invalid("empty stroke"));
    }
    if stroke.id.is_empty() {
        stroke.id = new_id();
    }
    // drop non-finite input: a bad sample must never poison the page file
    stroke.points.0.retain(|p| p.x.is_finite() && p.y.is_finite() && p.p.is_finite() && p.t.is_finite());
    let obj = match recognize.then(|| geometry::recognize_shape(&stroke)).flatten() {
        Some(shape) => Object::Shape(shape),
        None => Object::Stroke(stroke),
    };
    let ch = add_objects(nb, page, vec![obj.clone()])?;
    Ok((ch, obj))
}

pub fn text_markup(nb: &mut Notebook, page: &str, from: (f32, f32), to: (f32, f32), kind: MarkupKind, color: u32) -> Result<Option<(Changes, Object)>> {
    let Some(span) = text_span(nb, page, from, to)? else { return Ok(None) };
    if span.rects.is_empty() {
        return Ok(None);
    }
    let obj = Object::Markup(Markup { id: new_id(), kind, color, rects: span.rects, text: span.text });
    Ok(Some((add_objects(nb, page, vec![obj.clone()])?, obj)))
}

/// Text under a drag from `from` to `to`, in base page space, for PDF pages with a text layer.
pub fn text_span(nb: &mut Notebook, page: &str, from: (f32, f32), to: (f32, f32)) -> Result<Option<crate::pdf::TextSpan>> {
    let Some(pref) = nb.page_ref(page).cloned() else { return Err(CoreError::not_found("page")) };
    let PageKind::Pdf { source, index, .. } = &pref.kind else { return Ok(None) };
    let path = nb.source_path(source).to_string_lossy().to_string();
    crate::pdf::span_between(&path, *index as i32, from, to)
}

/// Copy an image file into the notebook's assets (named by hash) and place it.
pub fn insert_image(nb: &mut Notebook, page: &str, src: &Path, x: f32, y: f32, max_w: f32) -> Result<(Changes, Object)> {
    let data = std::fs::read(src)?;
    let fmt = image::guess_format(&data).map_err(|_| CoreError::invalid("unsupported image format"))?;
    let ext = match fmt {
        image::ImageFormat::Png => "png",
        image::ImageFormat::Jpeg => "jpg",
        _ => return Err(CoreError::invalid("only PNG and JPEG images are supported")),
    };
    let dims = image::load_from_memory(&data).map_err(|e| CoreError::corrupt(e.to_string()))?;
    let (iw, ih) = (dims.width() as f32, dims.height() as f32);
    let name = format!("{}.{ext}", crate::storage::sha256_hex(&data));
    let dst = nb.assets_dir().join(&name);
    if !dst.exists() {
        crate::storage::atomic_write(&dst, &data)?;
    }
    let w = max_w.min(iw);
    let h = w * ih / iw.max(1.0);
    let obj = Object::Image(ImageObj { id: new_id(), x: x - w / 2.0, y: y - h / 2.0, w, h, rotation: 0.0, asset: name, crop: None });
    Ok((add_objects(nb, page, vec![obj.clone()])?, obj))
}

/// Place a saved signature as grouped vector strokes, `width` points wide, centred at (x, y).
pub fn place_signature(nb: &mut Notebook, page: &str, sig: &crate::library::Signature, x: f32, y: f32, width: f32) -> Result<(Changes, Vec<Id>)> {
    let s = width / sig.width.max(1.0);
    let m = Affine::scale(s, s).then(&Affine::translate(x - width / 2.0, y - sig.height * s / 2.0));
    let group = new_id();
    let objects: Vec<Object> = sig
        .strokes
        .iter()
        .map(|st| {
            let mut o = transform_object(&Object::Stroke(st.clone()), &m);
            o.set_id(new_id());
            if let Object::Stroke(s) = &mut o {
                s.group = Some(group.clone());
            }
            o
        })
        .collect();
    let ids = objects.iter().map(|o| o.id().to_string()).collect();
    Ok((add_objects(nb, page, objects)?, ids))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::notebook::Notebook;

    fn stroke_obj(id: &str, pts: &[(f32, f32)]) -> Object {
        Object::Stroke(Stroke {
            id: id.into(),
            tool: Tool::Ballpoint,
            color: 0xFF000000,
            width: 2.0,
            smoothing: 0.0,
            pressure: false,
            group: None,
            points: Points(pts.iter().map(|&(x, y)| Pt { x, y, p: 0.5, t: 0.0 }).collect()),
        })
    }

    fn nb() -> (tempfile::TempDir, Notebook) {
        let d = tempfile::tempdir().unwrap();
        let dir = d.path().join("n");
        let page = PageRef { id: "p".into(), kind: PageKind::Blank { width: 500.0, height: 500.0, template: Template::default() }, rotation: 0, rev: 0 };
        Notebook::create(&dir, "t", "", vec![page], vec![], "test").unwrap();
        let mut nb = Notebook::open(&dir, "test").unwrap();
        add_objects(&mut nb, "p", vec![stroke_obj("a", &[(0.0, 50.0), (100.0, 50.0)]), stroke_obj("b", &[(0.0, 200.0), (100.0, 200.0)])]).unwrap();
        (d, nb)
    }

    #[test]
    fn pixel_erase_splits_stroke_in_two() {
        let (_d, mut nb) = nb();
        erase(&mut nb, "p", &[[50.0, 40.0], [50.0, 60.0]], 5.0, EraseMode::Pixel, false).unwrap();
        let c = nb.content("p").unwrap();
        assert_eq!(c.objects.len(), 3, "a split in two, b untouched");
        assert!(c.objects.iter().any(|o| o.id() == "b"));
        nb.undo().unwrap();
        assert_eq!(nb.content("p").unwrap().objects.len(), 2);
    }

    #[test]
    fn stroke_erase_and_lasso() {
        let (_d, mut nb) = nb();
        let ids = lasso(&mut nb, "p", &[[-10.0, 0.0], [120.0, 0.0], [120.0, 100.0], [-10.0, 100.0]]).unwrap();
        assert_eq!(ids, vec!["a".to_string()]);
        erase(&mut nb, "p", &[[50.0, 195.0], [50.0, 205.0]], 3.0, EraseMode::Stroke, false).unwrap();
        assert_eq!(nb.content("p").unwrap().objects.len(), 1);
    }

    #[test]
    fn copy_then_paste_centers_new_objects_and_undoes() {
        let (_d, mut nb) = nb();
        assert_eq!(copy(&mut nb, "p", &["a".into()]).unwrap(), 1);
        let (_, ids) = paste(&mut nb, "p", Some((250.0, 400.0))).unwrap();
        assert_eq!(ids.len(), 1);
        assert_ne!(ids[0], "a", "a paste gets new ids");
        let b = bounds_of(&mut nb, "p", &ids).unwrap();
        assert!(((b.l + b.r) / 2.0 - 250.0).abs() < 1e-3 && ((b.t + b.b) / 2.0 - 400.0).abs() < 1e-3, "centered on the paste point");
        assert_eq!(nb.content("p").unwrap().objects.len(), 3);
        nb.undo().unwrap();
        assert_eq!(nb.content("p").unwrap().objects.len(), 2);
    }

    #[test]
    fn transform_moves_and_scales() {
        let (_d, mut nb) = nb();
        transform(&mut nb, "p", &["a".into()], &Affine::scale(2.0, 2.0)).unwrap();
        let c = nb.content("p").unwrap();
        let Object::Stroke(s) = &c.objects[0] else { panic!() };
        assert_eq!(s.points.0[1].x, 200.0);
        assert!((s.width - 4.0).abs() < 1e-4);
    }
}
