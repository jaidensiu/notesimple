//! Turns a page into an ordered list of drawing primitives. The tile rasterizer and the
//! PDF exporter both consume this list, so on-screen and exported output match.

use std::sync::OnceLock;

use ab_glyph::{Font, FontRef, GlyphId, ScaleFont};

use crate::geometry::{self, Polygon, StrokeStyle};
use crate::model::*;

pub static FONT_BYTES: &[u8] = include_bytes!("../assets/fonts/NotoSans-Regular.ttf");

pub fn font() -> &'static FontRef<'static> {
    static F: OnceLock<FontRef<'static>> = OnceLock::new();
    F.get_or_init(|| FontRef::try_from_slice(FONT_BYTES).expect("bundled font is valid"))
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Cmd {
    M(f32, f32),
    L(f32, f32),
    C(f32, f32, f32, f32, f32, f32),
    Z,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Paint {
    Fill(u32),
    Stroke { color: u32, width: f32 },
}

#[derive(Clone, Debug)]
pub struct PathItem {
    pub cmds: Vec<Cmd>,
    pub paint: Paint,
    pub multiply: bool,
}

#[derive(Clone, Debug)]
pub struct TextLine {
    /// Baseline origin in box-local space.
    pub x: f32,
    pub y: f32,
    pub text: String,
    pub glyphs: Vec<(GlyphId, f32)>,
}

#[derive(Clone, Debug)]
pub enum Item {
    Path(PathItem),
    Text { to_page: Affine, size: f32, color: u32, lines: Vec<TextLine> },
    /// `to_page` maps the unit square (0..1, 0..1) onto the page.
    Image { asset: String, to_page: Affine, crop: Option<[f32; 4]> },
}

fn polys_to_cmds(polys: &[Polygon]) -> Vec<Cmd> {
    let mut cmds = Vec::with_capacity(polys.iter().map(|p| p.len() + 1).sum());
    for p in polys {
        if let Some(first) = p.first() {
            cmds.push(Cmd::M(first[0], first[1]));
            cmds.extend(p[1..].iter().map(|v| Cmd::L(v[0], v[1])));
            cmds.push(Cmd::Z);
        }
    }
    cmds
}

pub fn stroke_item(s: &Stroke) -> PathItem {
    let polys = geometry::outline(&s.points.0, &StrokeStyle::from(s));
    PathItem { cmds: polys_to_cmds(&polys), paint: Paint::Fill(s.color), multiply: s.tool == Tool::Highlighter }
}

const KAPPA: f32 = 0.552_284_8;

fn ellipse_cmds(c: &[[f32; 2]]) -> Vec<Cmd> {
    let (cx, cy) = ((c[0][0] + c[2][0]) / 2.0, (c[0][1] + c[2][1]) / 2.0);
    // half-axis vectors from the box edges
    let a = ((c[1][0] - c[0][0]) / 2.0, (c[1][1] - c[0][1]) / 2.0);
    let b = ((c[3][0] - c[0][0]) / 2.0, (c[3][1] - c[0][1]) / 2.0);
    let pt = |u: f32, v: f32| (cx + a.0 * u + b.0 * v, cy + a.1 * u + b.1 * v);
    let quads = [((1.0, 0.0), (0.0, 1.0)), ((0.0, 1.0), (-1.0, 0.0)), ((-1.0, 0.0), (0.0, -1.0)), ((0.0, -1.0), (1.0, 0.0))];
    let mut cmds = vec![];
    let start = pt(1.0, 0.0);
    cmds.push(Cmd::M(start.0, start.1));
    for ((u0, v0), (u1, v1)) in quads {
        let c1 = pt(u0 + KAPPA * u1, v0 + KAPPA * v1);
        let c2 = pt(u1 + KAPPA * u0, v1 + KAPPA * v0);
        let e = pt(u1, v1);
        cmds.push(Cmd::C(c1.0, c1.1, c2.0, c2.1, e.0, e.1));
    }
    cmds.push(Cmd::Z);
    cmds
}

pub fn shape_items(s: &Shape) -> Vec<PathItem> {
    let p = &s.points;
    let stroke = Paint::Stroke { color: s.color, width: s.width };
    let mut out = vec![];
    match s.shape {
        ShapeKind::Line | ShapeKind::Arrow if p.len() >= 2 => {
            out.push(PathItem { cmds: vec![Cmd::M(p[0][0], p[0][1]), Cmd::L(p[1][0], p[1][1])], paint: stroke, multiply: false });
            if s.shape == ShapeKind::Arrow {
                let (dx, dy) = (p[1][0] - p[0][0], p[1][1] - p[0][1]);
                let len = dx.hypot(dy).max(1e-3);
                let head = (4.0 * s.width).max(10.0).min(len * 0.6);
                let (ux, uy) = (dx / len, dy / len);
                let ang = 0.45f32;
                let wing = |sgn: f32| {
                    let (c, sn) = (ang.cos(), sgn * ang.sin());
                    (p[1][0] - head * (ux * c - uy * sn), p[1][1] - head * (uy * c + ux * sn))
                };
                let (l, r) = (wing(1.0), wing(-1.0));
                out.push(PathItem {
                    cmds: vec![Cmd::M(l.0, l.1), Cmd::L(p[1][0], p[1][1]), Cmd::L(r.0, r.1)],
                    paint: stroke,
                    multiply: false,
                });
            }
        }
        ShapeKind::Rect | ShapeKind::Ellipse if p.len() >= 4 => {
            let cmds = if s.shape == ShapeKind::Rect {
                vec![Cmd::M(p[0][0], p[0][1]), Cmd::L(p[1][0], p[1][1]), Cmd::L(p[2][0], p[2][1]), Cmd::L(p[3][0], p[3][1]), Cmd::Z]
            } else {
                ellipse_cmds(p)
            };
            if let Some(fill) = s.fill {
                out.push(PathItem { cmds: cmds.clone(), paint: Paint::Fill(fill), multiply: false });
            }
            out.push(PathItem { cmds, paint: stroke, multiply: false });
        }
        _ => {}
    }
    out
}

fn rect_cmds(l: f32, t: f32, r: f32, b: f32) -> Vec<Cmd> {
    vec![Cmd::M(l, t), Cmd::L(r, t), Cmd::L(r, b), Cmd::L(l, b), Cmd::Z]
}

pub fn markup_items(m: &Markup) -> Vec<PathItem> {
    m.rects
        .iter()
        .map(|r| {
            let h = r[3] - r[1];
            let cmds = match m.kind {
                MarkupKind::Highlight => rect_cmds(r[0], r[1], r[2], r[3]),
                MarkupKind::Underline => {
                    let th = (h * 0.07).max(0.75);
                    rect_cmds(r[0], r[3] - th, r[2], r[3])
                }
                MarkupKind::Strikeout => {
                    let th = (h * 0.07).max(0.75);
                    let mid = r[1] + h * 0.55;
                    rect_cmds(r[0], mid - th / 2.0, r[2], mid + th / 2.0)
                }
            };
            PathItem { cmds, paint: Paint::Fill(m.color), multiply: m.kind == MarkupKind::Highlight }
        })
        .collect()
}

pub const NOTE_SIZE: f32 = 18.0;

pub fn note_items(n: &Note) -> Vec<PathItem> {
    let (x, y, s) = (n.x, n.y, NOTE_SIZE);
    let fold = s * 0.3;
    vec![
        PathItem {
            cmds: vec![Cmd::M(x, y), Cmd::L(x + s, y), Cmd::L(x + s, y + s - fold), Cmd::L(x + s - fold, y + s), Cmd::L(x, y + s), Cmd::Z],
            paint: Paint::Fill(n.color),
            multiply: false,
        },
        PathItem {
            cmds: vec![Cmd::M(x + s, y + s - fold), Cmd::L(x + s - fold, y + s - fold), Cmd::L(x + s - fold, y + s)],
            paint: Paint::Stroke { color: 0x66000000, width: 0.75 },
            multiply: false,
        },
        PathItem {
            cmds: [0.3f32, 0.5, 0.7]
                .iter()
                .flat_map(|f| [Cmd::M(x + s * 0.2, y + s * f), Cmd::L(x + s * 0.75, y + s * f)])
                .collect(),
            paint: Paint::Stroke { color: 0x88000000, width: 0.9 },
            multiply: false,
        },
    ]
}

/// Map a box (x, y, w, h, rotation about centre) to an affine from box-local space.
pub fn box_transform(x: f32, y: f32, w: f32, h: f32, rotation: f32) -> Affine {
    let (cx, cy) = (x + w / 2.0, y + h / 2.0);
    Affine::translate(-w / 2.0, -h / 2.0).then(&Affine::rotate_deg(rotation)).then(&Affine::translate(cx, cy))
}

pub fn layout_text(t: &TextBox) -> Vec<TextLine> {
    let f = font().as_scaled(t.size.max(1.0));
    let line_h = t.size * 1.3;
    let ascent = f.ascent();
    let advance = |c: char| f.h_advance(f.glyph_id(c));
    let mut lines: Vec<(String, f32)> = vec![];
    for para in t.text.split('\n') {
        let mut cur = String::new();
        let mut cur_w = 0.0f32;
        for word in para.split_inclusive(' ') {
            let ww: f32 = word.chars().map(advance).sum();
            if cur_w + ww > t.w && !cur.is_empty() {
                lines.push((std::mem::take(&mut cur), cur_w));
                cur_w = 0.0;
            }
            // hard-break words longer than the box
            for ch in word.chars() {
                let a = advance(ch);
                if cur_w + a > t.w && !cur.is_empty() && cur_w > 0.0 && ww > t.w {
                    lines.push((std::mem::take(&mut cur), cur_w));
                    cur_w = 0.0;
                }
                cur.push(ch);
                cur_w += a;
            }
        }
        lines.push((cur, cur_w));
    }
    lines
        .into_iter()
        .enumerate()
        .map(|(i, (text, w))| {
            let trimmed_w = w - text.chars().rev().take_while(|c| *c == ' ').map(advance).sum::<f32>();
            let x = match t.align {
                Align::Start => 0.0,
                Align::Center => (t.w - trimmed_w) / 2.0,
                Align::End => t.w - trimmed_w,
            };
            let mut gx = x;
            let glyphs = text
                .chars()
                .map(|c| {
                    let g = f.glyph_id(c);
                    let out = (g, gx);
                    gx += f.h_advance(g);
                    out
                })
                .collect();
            TextLine { x, y: ascent + i as f32 * line_h, text, glyphs }
        })
        .collect()
}

/// Glyph outline commands in box-local space.
pub fn glyph_cmds(g: GlyphId, x: f32, baseline: f32, size: f32) -> Vec<Cmd> {
    let Some(outline) = font().outline(g) else { return vec![] };
    let scale = size / font().height_unscaled();
    let tx = |p: ab_glyph::Point| (x + p.x * scale, baseline - p.y * scale);
    let mut cmds = vec![];
    let mut last: Option<(f32, f32)> = None;
    for c in &outline.curves {
        use ab_glyph::OutlineCurve::*;
        let start = match c {
            Line(a, _) | Quad(a, _, _) | Cubic(a, _, _, _) => tx(*a),
        };
        if last.map_or(true, |l| (l.0 - start.0).abs() > 1e-4 || (l.1 - start.1).abs() > 1e-4) {
            if last.is_some() {
                cmds.push(Cmd::Z);
            }
            cmds.push(Cmd::M(start.0, start.1));
        }
        let end = match c {
            Line(_, b) => {
                let b = tx(*b);
                cmds.push(Cmd::L(b.0, b.1));
                b
            }
            Quad(a, c1, b) => {
                let (a, c1, b) = (tx(*a), tx(*c1), tx(*b));
                // elevate quadratic to cubic
                let q1 = (a.0 + 2.0 / 3.0 * (c1.0 - a.0), a.1 + 2.0 / 3.0 * (c1.1 - a.1));
                let q2 = (b.0 + 2.0 / 3.0 * (c1.0 - b.0), b.1 + 2.0 / 3.0 * (c1.1 - b.1));
                cmds.push(Cmd::C(q1.0, q1.1, q2.0, q2.1, b.0, b.1));
                b
            }
            Cubic(_, c1, c2, b) => {
                let (c1, c2, b) = (tx(*c1), tx(*c2), tx(*b));
                cmds.push(Cmd::C(c1.0, c1.1, c2.0, c2.1, b.0, b.1));
                b
            }
        };
        last = Some(end);
    }
    if last.is_some() {
        cmds.push(Cmd::Z);
    }
    cmds
}

pub fn text_items(t: &TextBox) -> Vec<Item> {
    let to_page = box_transform(t.x, t.y, t.w, t.h, t.rotation);
    let mut out = vec![];
    if let Some(bg) = t.background {
        let corners = [(0.0, 0.0), (t.w, 0.0), (t.w, t.h), (0.0, t.h)].map(|(x, y)| to_page.apply(x, y));
        out.push(Item::Path(PathItem {
            cmds: vec![
                Cmd::M(corners[0].0, corners[0].1),
                Cmd::L(corners[1].0, corners[1].1),
                Cmd::L(corners[2].0, corners[2].1),
                Cmd::L(corners[3].0, corners[3].1),
                Cmd::Z,
            ],
            paint: Paint::Fill(bg),
            multiply: false,
        }));
    }
    out.push(Item::Text { to_page, size: t.size, color: t.color, lines: layout_text(t) });
    out
}

pub fn image_item(i: &ImageObj) -> Item {
    let to_page = Affine::scale(i.w, i.h).then(&box_transform(i.x, i.y, i.w, i.h, i.rotation));
    Item::Image { asset: i.asset.clone(), to_page, crop: i.crop }
}

pub fn object_items(o: &Object) -> Vec<Item> {
    match o {
        Object::Stroke(s) => vec![Item::Path(stroke_item(s))],
        Object::Shape(s) => shape_items(s).into_iter().map(Item::Path).collect(),
        Object::Markup(m) => markup_items(m).into_iter().map(Item::Path).collect(),
        Object::Note(n) => note_items(n).into_iter().map(Item::Path).collect(),
        Object::Text(t) => text_items(t),
        Object::Image(i) => vec![image_item(i)],
    }
}

/// Template background as vector lines, in base page space.
pub fn template_items(t: &Template, w: f32, h: f32) -> Vec<PathItem> {
    let mut out = vec![PathItem { cmds: rect_cmds(0.0, 0.0, w, h), paint: Paint::Fill(t.paper), multiply: false }];
    let line = |cmds: Vec<Cmd>, width: f32| PathItem { cmds, paint: Paint::Stroke { color: t.line, width }, multiply: false };
    let mm = 72.0 / 25.4;
    let hlines = |spacing: f32, top: f32, left: f32, right: f32, bottom: f32| {
        let mut c = vec![];
        let mut y = top;
        while y < bottom {
            c.push(Cmd::M(left, y));
            c.push(Cmd::L(right, y));
            y += spacing;
        }
        c
    };
    let vlines = |spacing: f32| {
        let mut c = vec![];
        let mut x = spacing;
        while x < w {
            c.push(Cmd::M(x, 0.0));
            c.push(Cmd::L(x, h));
            x += spacing;
        }
        c
    };
    match t.style.as_str() {
        "ruled" | "ruled-wide" => {
            let sp = if t.style == "ruled" { 7.1 * mm } else { 8.7 * mm };
            out.push(line(hlines(sp, 25.0 * mm, 0.0, w, h - 10.0 * mm), 0.5));
            out.push(PathItem { cmds: vec![Cmd::M(25.0 * mm, 0.0), Cmd::L(25.0 * mm, h)], paint: Paint::Stroke { color: 0xFFE8A0A0, width: 0.75 }, multiply: false });
        }
        "grid" | "grid-large" => {
            let sp = if t.style == "grid" { 5.0 * mm } else { 10.0 * mm };
            let mut c = hlines(sp, sp, 0.0, w, h);
            c.extend(vlines(sp));
            out.push(line(c, 0.4));
        }
        "dotted" => {
            let sp = 5.0 * mm;
            let mut c = vec![];
            let mut y = sp;
            while y < h {
                let mut x = sp;
                while x < w {
                    c.extend(rect_cmds(x - 0.6, y - 0.6, x + 0.6, y + 0.6));
                    x += sp;
                }
                y += sp;
            }
            out.push(PathItem { cmds: c, paint: Paint::Fill(t.line), multiply: false });
        }
        "isometric" => {
            let sp = 5.0 * mm;
            let mut c = vlines(sp * 3f32.sqrt());
            let slope = (30f32).to_radians().tan();
            let span = w * slope;
            let mut k = -span;
            while k < h + span {
                c.push(Cmd::M(0.0, k));
                c.push(Cmd::L(w, k + span));
                c.push(Cmd::M(0.0, k + span));
                c.push(Cmd::L(w, k));
                k += sp * 2.0;
            }
            out.push(line(c, 0.35));
        }
        "cornell" => {
            let (cue, summary) = (2.5 * 72.0, 2.0 * 72.0);
            out.push(line(hlines(7.1 * mm, 1.5 * 72.0, 0.0, w, h - summary), 0.5));
            out.push(line(vec![Cmd::M(cue, 1.2 * 72.0), Cmd::L(cue, h - summary), Cmd::M(0.0, h - summary), Cmd::L(w, h - summary), Cmd::M(0.0, 1.2 * 72.0), Cmd::L(w, 1.2 * 72.0)], 1.0));
        }
        "music" => {
            let (gap, staff_gap) = (2.0 * mm, 12.0 * mm);
            let mut c = vec![];
            let mut y = 20.0 * mm;
            while y + 4.0 * gap < h - 15.0 * mm {
                for i in 0..5 {
                    let ly = y + i as f32 * gap;
                    c.push(Cmd::M(12.0 * mm, ly));
                    c.push(Cmd::L(w - 12.0 * mm, ly));
                }
                y += 4.0 * gap + staff_gap;
            }
            out.push(line(c, 0.6));
        }
        "planner" => {
            let (top, margin) = (20.0 * mm, 10.0 * mm);
            let rows = 4.0;
            let col_w = (w - 2.0 * margin) / 2.0;
            let row_h = (h - top - margin) / rows;
            let mut c = vec![];
            for r in 0..=4 {
                let y = top + r as f32 * row_h;
                c.push(Cmd::M(margin, y));
                c.push(Cmd::L(w - margin, y));
            }
            for k in 0..=2 {
                let x = margin + k as f32 * col_w;
                c.push(Cmd::M(x, top));
                c.push(Cmd::L(x, h - margin));
            }
            out.push(line(c, 0.75));
        }
        _ => {}
    }
    out
}

/// Draw order: highlight-type objects first (beneath ink) unless `highlights_on_top`.
pub fn ordered_objects(objects: &[Object], highlights_on_top: bool) -> Vec<&Object> {
    let (hl, rest): (Vec<&Object>, Vec<&Object>) = objects.iter().partition(|o| o.is_highlight());
    if highlights_on_top { rest.into_iter().chain(hl).collect() } else { hl.into_iter().chain(rest).collect() }
}

/// Bounds of an object in page space, used for culling and hit testing.
pub fn object_bounds(o: &Object) -> Rect {
    let mut r = Rect::EMPTY;
    match o {
        Object::Stroke(s) => return geometry::stroke_bounds(s),
        Object::Shape(s) => {
            for p in &s.points {
                r.add(p[0], p[1]);
            }
            let pad = s.width * 2.0 + if s.shape == ShapeKind::Arrow { (4.0 * s.width).max(10.0) } else { 0.0 };
            return r.outset(pad);
        }
        Object::Markup(m) => {
            for q in &m.rects {
                r.add(q[0], q[1]);
                r.add(q[2], q[3]);
            }
        }
        Object::Note(n) => {
            r.add(n.x, n.y);
            r.add(n.x + NOTE_SIZE, n.y + NOTE_SIZE);
        }
        Object::Text(t) => {
            let m = box_transform(t.x, t.y, t.w, t.h, t.rotation);
            for (x, y) in [(0.0, 0.0), (t.w, 0.0), (t.w, t.h), (0.0, t.h)] {
                let (a, b) = m.apply(x, y);
                r.add(a, b);
            }
        }
        Object::Image(i) => {
            let m = box_transform(i.x, i.y, i.w, i.h, i.rotation);
            for (x, y) in [(0.0, 0.0), (i.w, 0.0), (i.w, i.h), (0.0, i.h)] {
                let (a, b) = m.apply(x, y);
                r.add(a, b);
            }
        }
    }
    r.outset(1.0)
}
