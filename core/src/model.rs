//! Document model. Coordinates are "page space": points (1/72 in), origin at the
//! top-left of the page as displayed with the user's page rotation at 0, y down.
//! See docs/FORMAT.md for the on-disk encoding.

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::{Map, Value};

pub const FORMAT_VERSION: u32 = 1;

pub type Id = String;

pub fn new_id() -> Id {
    uuid::Uuid::new_v4().simple().to_string()
}

pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// Small, library-level metadata. Kept separate from the page list so the library
/// can scan hundreds of notebooks quickly.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct NotebookMeta {
    pub format: u32,
    pub id: Id,
    pub title: String,
    pub created: i64,
    pub modified: i64,
    #[serde(default)]
    pub folder: String,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub favorite: bool,
    #[serde(default)]
    pub trashed: Option<i64>,
    #[serde(default)]
    pub opened: Option<i64>,
    #[serde(default)]
    pub page_count: usize,
    #[serde(default)]
    pub cover_page: Option<Id>,
    /// Incremented on every flush; used to detect edits made on another device.
    #[serde(default)]
    pub revision: u64,
    #[serde(default)]
    pub device: String,
    #[serde(default)]
    pub last_page: usize,
    #[serde(default)]
    pub last_zoom: f32,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Manifest {
    pub format: u32,
    pub pages: Vec<PageRef>,
    #[serde(default)]
    pub sources: Vec<SourceInfo>,
    #[serde(default)]
    pub bookmarks: Vec<Bookmark>,
    #[serde(default)]
    pub page_trash: Vec<TrashedPage>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct PageRef {
    pub id: Id,
    #[serde(flatten)]
    pub kind: PageKind,
    /// Extra user rotation in degrees (0, 90, 180, 270), applied on top of the PDF's /Rotate.
    #[serde(default)]
    pub rotation: u16,
    /// Bumped whenever the page's content changes; keys thumbnail caches.
    #[serde(default)]
    pub rev: u64,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum PageKind {
    Blank { width: f32, height: f32, template: Template },
    Pdf { source: String, index: u32, width: f32, height: f32 },
}

impl PageRef {
    /// Unrotated page size in page space.
    pub fn base_size(&self) -> (f32, f32) {
        match &self.kind {
            PageKind::Blank { width, height, .. } | PageKind::Pdf { width, height, .. } => (*width, *height),
        }
    }
    /// Size as displayed, after the user rotation.
    pub fn display_size(&self) -> (f32, f32) {
        let (w, h) = self.base_size();
        if self.rotation % 180 == 90 { (h, w) } else { (w, h) }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Template {
    /// blank | ruled | ruled-wide | grid | grid-large | dotted | isometric | cornell | music | planner
    pub style: String,
    /// Paper colour, ARGB.
    #[serde(default = "white")]
    pub paper: u32,
    /// Line colour, ARGB.
    #[serde(default = "line_grey")]
    pub line: u32,
}

fn white() -> u32 { 0xFFFF_FFFF }
fn line_grey() -> u32 { 0xFFC8_CDD3 }

impl Default for Template {
    fn default() -> Self { Template { style: "blank".into(), paper: white(), line: line_grey() } }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct SourceInfo {
    pub hash: String,
    pub filename: String,
    pub size: u64,
    pub imported: i64,
    pub page_count: u32,
    #[serde(default)]
    pub has_text: bool,
    #[serde(default)]
    pub signed: bool,
    #[serde(default)]
    pub encrypted: bool,
    #[serde(default)]
    pub has_forms: bool,
    #[serde(default)]
    pub restricts_annotation: bool,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub author: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Bookmark {
    pub page: Id,
    pub name: String,
    pub created: i64,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct TrashedPage {
    pub page: PageRef,
    pub index: usize,
    pub deleted: i64,
}

// ---------------------------------------------------------------- page content

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct PageContent {
    pub format: u32,
    /// In draw order (later = on top).
    pub objects: Vec<Object>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum Object {
    Stroke(Stroke),
    Shape(Shape),
    Text(TextBox),
    Image(ImageObj),
    Note(Note),
    Markup(Markup),
}

impl Object {
    pub fn id(&self) -> &str {
        match self {
            Object::Stroke(o) => &o.id,
            Object::Shape(o) => &o.id,
            Object::Text(o) => &o.id,
            Object::Image(o) => &o.id,
            Object::Note(o) => &o.id,
            Object::Markup(o) => &o.id,
        }
    }
    pub fn set_id(&mut self, id: Id) {
        match self {
            Object::Stroke(o) => o.id = id,
            Object::Shape(o) => o.id = id,
            Object::Text(o) => o.id = id,
            Object::Image(o) => o.id = id,
            Object::Note(o) => o.id = id,
            Object::Markup(o) => o.id = id,
        }
    }
    /// Highlight-type objects render beneath ink with a multiply blend.
    pub fn is_highlight(&self) -> bool {
        match self {
            Object::Stroke(s) => s.tool == Tool::Highlighter,
            Object::Markup(m) => m.kind == MarkupKind::Highlight,
            _ => false,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Tool {
    Ballpoint,
    Fountain,
    Marker,
    Pencil,
    Highlighter,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Stroke {
    pub id: Id,
    pub tool: Tool,
    /// ARGB.
    pub color: u32,
    /// Nominal width in points.
    pub width: f32,
    /// Stabilization 0..1 (0 = raw).
    #[serde(default)]
    pub smoothing: f32,
    /// Whether pressure modulates width.
    #[serde(default = "yes")]
    pub pressure: bool,
    /// Optional group (e.g. a placed signature).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<Id>,
    pub points: Points,
}

fn yes() -> bool { true }

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Pt {
    pub x: f32,
    pub y: f32,
    /// Pressure 0..1 (already mapped through the user's pressure curve).
    pub p: f32,
    /// Milliseconds since stroke start.
    pub t: f32,
}

/// Points are stored delta-encoded and quantized: x,y at 1/100 pt, pressure at 1/1000, t in ms.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Points(pub Vec<Pt>);

impl Serialize for Points {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let mut out: Vec<i64> = Vec::with_capacity(self.0.len() * 4);
        let (mut px, mut py, mut pp, mut pt) = (0i64, 0i64, 0i64, 0i64);
        for p in &self.0 {
            let (x, y, pr, t) = (
                (p.x * 100.0).round() as i64,
                (p.y * 100.0).round() as i64,
                (p.p * 1000.0).round() as i64,
                p.t.round() as i64,
            );
            out.extend_from_slice(&[x - px, y - py, pr - pp, t - pt]);
            (px, py, pp, pt) = (x, y, pr, t);
        }
        out.serialize(s)
    }
}

impl<'de> Deserialize<'de> for Points {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let raw: Vec<i64> = Vec::deserialize(d)?;
        if raw.len() % 4 != 0 {
            return Err(serde::de::Error::custom("points length must be a multiple of 4"));
        }
        let (mut x, mut y, mut p, mut t) = (0i64, 0i64, 0i64, 0i64);
        let pts = raw
            .chunks_exact(4)
            .map(|c| {
                x += c[0];
                y += c[1];
                p += c[2];
                t += c[3];
                Pt { x: x as f32 / 100.0, y: y as f32 / 100.0, p: p as f32 / 1000.0, t: t as f32 }
            })
            .collect();
        Ok(Points(pts))
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum ShapeKind {
    Line,
    Arrow,
    Rect,
    Ellipse,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Shape {
    pub id: Id,
    pub shape: ShapeKind,
    /// line/arrow: [start, end]; rect/ellipse: the 4 corners of the (possibly rotated) box, in order.
    pub points: Vec<[f32; 2]>,
    pub color: u32,
    pub width: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fill: Option<u32>,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum Align {
    #[default]
    Start,
    Center,
    End,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct TextBox {
    pub id: Id,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    /// Rotation in degrees around the box centre.
    #[serde(default)]
    pub rotation: f32,
    pub text: String,
    pub size: f32,
    pub color: u32,
    #[serde(default)]
    pub align: Align,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background: Option<u32>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct ImageObj {
    pub id: Id,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    #[serde(default)]
    pub rotation: f32,
    /// assets/<asset>
    pub asset: String,
    /// Optional crop in source-image pixels: [x, y, w, h].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crop: Option<[f32; 4]>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Note {
    pub id: Id,
    pub x: f32,
    pub y: f32,
    pub text: String,
    pub color: u32,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum MarkupKind {
    Highlight,
    Underline,
    Strikeout,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Markup {
    pub id: Id,
    pub kind: MarkupKind,
    pub color: u32,
    /// Line rectangles in page space: [left, top, right, bottom].
    pub rects: Vec<[f32; 4]>,
    #[serde(default)]
    pub text: String,
}

// ---------------------------------------------------------------- geometry helpers

#[derive(Clone, Copy, Debug, PartialEq, Default, Serialize, Deserialize)]
pub struct Rect {
    pub l: f32,
    pub t: f32,
    pub r: f32,
    pub b: f32,
}

impl Rect {
    pub const EMPTY: Rect = Rect { l: f32::MAX, t: f32::MAX, r: f32::MIN, b: f32::MIN };
    pub fn is_empty(&self) -> bool { self.l > self.r || self.t > self.b }
    pub fn add(&mut self, x: f32, y: f32) {
        self.l = self.l.min(x);
        self.t = self.t.min(y);
        self.r = self.r.max(x);
        self.b = self.b.max(y);
    }
    pub fn union(&mut self, o: &Rect) {
        if !o.is_empty() {
            self.add(o.l, o.t);
            self.add(o.r, o.b);
        }
    }
    pub fn outset(&self, d: f32) -> Rect { Rect { l: self.l - d, t: self.t - d, r: self.r + d, b: self.b + d } }
    pub fn intersects(&self, o: &Rect) -> bool { self.l <= o.r && o.l <= self.r && self.t <= o.b && o.t <= self.b }
    pub fn contains(&self, x: f32, y: f32) -> bool { x >= self.l && x <= self.r && y >= self.t && y <= self.b }
    pub fn width(&self) -> f32 { self.r - self.l }
    pub fn height(&self) -> f32 { self.b - self.t }
}

/// 2D affine transform [a b c d e f]: x' = a*x + c*y + e, y' = b*x + d*y + f.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Affine(pub [f32; 6]);

impl Affine {
    pub const IDENTITY: Affine = Affine([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);
    pub fn apply(&self, x: f32, y: f32) -> (f32, f32) {
        let m = &self.0;
        (m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5])
    }
    /// Uniform-ish scale factor, used for stroke widths.
    pub fn scale_factor(&self) -> f32 {
        let m = &self.0;
        (m[0] * m[3] - m[1] * m[2]).abs().sqrt()
    }
    pub fn rotation_deg(&self) -> f32 { self.0[1].atan2(self.0[0]).to_degrees() }
    pub fn then(&self, o: &Affine) -> Affine {
        // o ∘ self
        let (a, b) = (&self.0, &o.0);
        Affine([
            b[0] * a[0] + b[2] * a[1],
            b[1] * a[0] + b[3] * a[1],
            b[0] * a[2] + b[2] * a[3],
            b[1] * a[2] + b[3] * a[3],
            b[0] * a[4] + b[2] * a[5] + b[4],
            b[1] * a[4] + b[3] * a[5] + b[5],
        ])
    }
    pub fn invert(&self) -> Option<Affine> {
        let m = &self.0;
        let det = m[0] * m[3] - m[1] * m[2];
        if det.abs() < 1e-12 {
            return None;
        }
        let (a, b, c, d) = (m[3] / det, -m[1] / det, -m[2] / det, m[0] / det);
        Some(Affine([a, b, c, d, -(a * m[4] + c * m[5]), -(b * m[4] + d * m[5])]))
    }
    pub fn translate(x: f32, y: f32) -> Affine { Affine([1.0, 0.0, 0.0, 1.0, x, y]) }
    pub fn scale(sx: f32, sy: f32) -> Affine { Affine([sx, 0.0, 0.0, sy, 0.0, 0.0]) }
    pub fn rotate_deg(deg: f32) -> Affine {
        let (s, c) = deg.to_radians().sin_cos();
        Affine([c, s, -s, c, 0.0, 0.0])
    }
}

/// Transform from base page space to display space for a page with user rotation `rot`.
pub fn display_transform(base_w: f32, base_h: f32, rot: u16) -> Affine {
    match rot % 360 {
        90 => Affine([0.0, 1.0, -1.0, 0.0, base_h, 0.0]),
        180 => Affine([-1.0, 0.0, 0.0, -1.0, base_w, base_h]),
        270 => Affine([0.0, -1.0, 1.0, 0.0, 0.0, base_w]),
        _ => Affine::IDENTITY,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn points_roundtrip_quantized() {
        let pts = Points(vec![
            Pt { x: 10.123, y: 20.456, p: 0.5, t: 0.0 },
            Pt { x: 11.0, y: 19.0, p: 0.75, t: 8.0 },
        ]);
        let json = serde_json::to_string(&pts).unwrap();
        let back: Points = serde_json::from_str(&json).unwrap();
        for (a, b) in pts.0.iter().zip(back.0.iter()) {
            assert!((a.x - b.x).abs() < 0.006 && (a.y - b.y).abs() < 0.006);
            assert!((a.p - b.p).abs() < 0.001 && (a.t - b.t).abs() < 0.5);
        }
    }

    #[test]
    fn unknown_fields_are_preserved() {
        let json = r#"{"format":1,"objects":[],"futureField":{"a":1}}"#;
        let pc: PageContent = serde_json::from_str(json).unwrap();
        let out = serde_json::to_value(&pc).unwrap();
        assert_eq!(out["futureField"]["a"], 1);
    }

    #[test]
    fn affine_invert_and_display_rotation() {
        let t = display_transform(100.0, 200.0, 90);
        assert_eq!(t.apply(0.0, 0.0), (200.0, 0.0));
        let inv = t.invert().unwrap();
        let (x, y) = inv.apply(150.0, 30.0);
        let (bx, by) = t.apply(x, y);
        assert!((bx - 150.0).abs() < 1e-4 && (by - 30.0).abs() < 1e-4);
    }
}
