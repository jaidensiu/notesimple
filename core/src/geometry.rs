//! Ink geometry. One deterministic function turns stored points into outline polygons,
//! used for wet ink, committed tiles and PDF export alike, so all three look identical.

use crate::model::{Pt, Rect, Stroke, Tool};

#[derive(Clone, Copy, Debug)]
pub struct StrokeStyle {
    pub tool: Tool,
    pub width: f32,
    pub pressure: bool,
    pub smoothing: f32,
}

impl From<&Stroke> for StrokeStyle {
    fn from(s: &Stroke) -> Self {
        StrokeStyle { tool: s.tool, width: s.width, pressure: s.pressure, smoothing: s.smoothing }
    }
}

/// Subdivision step in points for on-screen and export geometry (fine enough to stay smooth at 10x zoom).
pub const STEP: f32 = 0.2;
const MAX_SUBDIV: usize = 64;

pub type Polygon = Vec<[f32; 2]>;

fn radius_factor(style: &StrokeStyle, p: f32) -> f32 {
    let p = p.clamp(0.0, 1.0);
    if !style.pressure {
        return 1.0;
    }
    match style.tool {
        Tool::Ballpoint => 0.75 + 0.5 * p,
        Tool::Fountain => 0.25 + 1.5 * p,
        Tool::Pencil => 0.6 + 0.8 * p,
        Tool::Marker | Tool::Highlighter => 1.0,
    }
}

/// Circle with negative signed area, matching the orientation of the stroke band.
fn circle(cx: f32, cy: f32, r: f32, segments: usize) -> Polygon {
    (0..segments)
        .map(|i| {
            let a = -(i as f32) / segments as f32 * std::f32::consts::TAU;
            [cx + r * a.cos(), cy + r * a.sin()]
        })
        .collect()
}

/// Enough segments that facets stay sub-pixel when zoomed in.
fn circle_segments(r: f32) -> usize { ((r * 12.0).ceil() as usize).clamp(24, 96) }

/// Subdivided points per frozen band chunk handed out while drawing.
const CHUNK: usize = 96;
/// Points closer than this (pt) are merged.
const DEDUPE: f32 = 0.05;

fn catmull(p0: Pt, p1: Pt, p2: Pt, p3: Pt, out: &mut Vec<Pt>) {
    let len = (p2.x - p1.x).hypot(p2.y - p1.y);
    let steps = ((len / STEP).ceil() as usize).clamp(1, MAX_SUBDIV);
    for j in 0..steps {
        let t = j as f32 / steps as f32;
        let (t2, t3) = (t * t, t * t * t);
        let cr = |a: f32, b: f32, c: f32, d: f32| 0.5 * ((2.0 * b) + (-a + c) * t + (2.0 * a - 5.0 * b + 4.0 * c - d) * t2 + (-a + 3.0 * b - 3.0 * c + d) * t3);
        out.push(Pt { x: cr(p0.x, p1.x, p2.x, p3.x), y: cr(p0.y, p1.y, p2.y, p3.y), p: p1.p + (p2.p - p1.p) * t, t: p1.t + (p2.t - p1.t) * t });
    }
}

/// Exponential stabilization step; `k` = 0 keeps raw input.
fn stab_step(state: Option<Pt>, p: Pt, k: f32) -> Pt {
    match state {
        Some(s) if k > 0.0 => Pt { x: s.x * k + p.x * (1.0 - k), y: s.y * k + p.y * (1.0 - k), p: s.p * (k * 0.5) + p.p * (1.0 - k * 0.5), t: p.t },
        _ => p,
    }
}

fn dedupe_push(pts: &mut Vec<Pt>, p: Pt) {
    match pts.last_mut() {
        // keep the higher pressure so taps with jitter still show
        Some(l) if (l.x - p.x).hypot(l.y - p.y) < DEDUPE => l.p = l.p.max(p.p),
        _ => pts.push(p),
    }
}

/// Incremental stroke outliner: stabilize -> dedupe -> Catmull-Rom subdivision -> variable-width band with
/// round caps and round joints at sharp turns (fill with the non-zero rule).
///
/// Everything whose inputs can no longer change is computed once and handed out as frozen polygons;
/// `tail` recomputes only the last few points. Feeding all points then calling [`finish`](Self::finish)
/// is the batch outline, so wet ink, tiles and export are geometrically identical.
pub struct OutlineBuilder {
    style: StrokeStyle,
    base: f32,
    k: f32,
    stab: Option<Pt>,
    last_raw: Option<Pt>,
    /// Stabilized, deduplicated points; the last one may still absorb duplicates.
    pts: Vec<Pt>,
    /// Subdivided points of segments [0, segs).
    q: Vec<Pt>,
    radii: Vec<f32>,
    dist: f32,
    segs: usize,
    /// Band offsets for q[0..off).
    left: Vec<[f32; 2]>,
    right: Vec<[f32; 2]>,
    off: usize,
    prev_dir: Option<(f32, f32)>,
    /// Start of the band not yet emitted as a chunk.
    emitted: usize,
    frozen: Vec<Polygon>,
    taken: usize,
}

impl OutlineBuilder {
    pub fn new(style: StrokeStyle) -> Self {
        OutlineBuilder {
            style,
            base: style.width.max(0.05) / 2.0,
            k: (style.smoothing.clamp(0.0, 1.0) * 0.85).min(0.85),
            stab: None,
            last_raw: None,
            pts: vec![],
            q: vec![],
            radii: vec![],
            dist: 0.0,
            segs: 0,
            left: vec![],
            right: vec![],
            off: 0,
            prev_dir: None,
            emitted: 0,
            frozen: vec![],
            taken: 0,
        }
    }

    fn radius_at(&self, p: Pt, dist: f32) -> f32 {
        let mut r = self.base * radius_factor(&self.style, p.p);
        if self.style.tool == Tool::Fountain && self.style.pressure {
            r *= 0.35 + 0.65 * (dist / (2.0 * self.style.width.max(0.5))).min(1.0);
        }
        r.max(0.1)
    }

    /// Adds real input points (never predictions).
    pub fn push(&mut self, raw: &[Pt]) {
        for &p in raw {
            if !(p.x.is_finite() && p.y.is_finite() && p.p.is_finite()) {
                continue;
            }
            let s = stab_step(self.stab, p, self.k);
            self.stab = Some(s);
            self.last_raw = Some(p);
            dedupe_push(&mut self.pts, s);
        }
        // a segment is final once the point after its end exists and is itself final (not the last point)
        while self.segs + 3 < self.pts.len() {
            let i = self.segs;
            let start = self.q.len();
            catmull(self.pts[i.saturating_sub(1)], self.pts[i], self.pts[i + 1], self.pts[i + 2], &mut self.q);
            for j in start..self.q.len() {
                if j > 0 {
                    self.dist += (self.q[j].x - self.q[j - 1].x).hypot(self.q[j].y - self.q[j - 1].y);
                }
                let r = self.radius_at(self.q[j], self.dist);
                self.radii.push(r);
            }
            self.segs += 1;
        }
        // offsets need the next point for the tangent
        while self.off + 1 < self.q.len() {
            let j = self.off;
            let (l, r, joint) = offset_at(&self.q, &self.radii, j, self.q.len(), &mut self.prev_dir);
            self.left.push(l);
            self.right.push(r);
            if let Some(c) = joint {
                self.frozen.push(c);
            }
            self.off += 1;
        }
        while self.emitted + CHUNK < self.off {
            let (a, b) = (self.emitted, self.emitted + CHUNK);
            let mut poly: Polygon = self.left[a..=b].to_vec();
            poly.extend(self.right[a..=b].iter().rev());
            if a == 0 {
                cap(&mut poly, &self.q, &self.radii, 0, self.q.len(), -std::f32::consts::FRAC_PI_2);
            }
            self.frozen.push(poly);
            self.emitted = b;
        }
    }

    /// Frozen polygons produced since the last call.
    pub fn take_new(&mut self) -> Vec<Polygon> {
        let v = self.frozen[self.taken..].to_vec();
        self.taken = self.frozen.len();
        v
    }

    /// The not-yet-final end of the stroke, including [predicted] points (drawn, never stored).
    pub fn tail(&self, predicted: &[Pt]) -> Vec<Polygon> {
        if self.pts.is_empty() {
            return vec![];
        }
        let base = self.segs.saturating_sub(1);
        let mut t: Vec<Pt> = self.pts[base..].to_vec();
        let mut stab = self.stab;
        let mut last_raw = self.last_raw;
        for &p in predicted.iter().filter(|p| p.x.is_finite() && p.y.is_finite() && p.p.is_finite()) {
            let s = stab_step(stab, p, self.k);
            stab = Some(s);
            last_raw = Some(p);
            dedupe_push(&mut t, s);
        }
        // the stabilized path lags the pen: end exactly where the pen is
        if let (Some(s), Some(raw)) = (stab, last_raw) {
            if (s.x - raw.x).hypot(s.y - raw.y) > DEDUPE {
                dedupe_push(&mut t, Pt { p: s.p, ..raw });
            }
        }
        let n = base + t.len();
        if n == 1 {
            let r = (self.base * radius_factor(&self.style, t[0].p)).max(0.1);
            return vec![circle(t[0].x, t[0].y, r, circle_segments(r))];
        }
        let g = |i: usize| t[i.min(n - 1) - base];
        let mut q = self.q.clone();
        let mut radii = self.radii.clone();
        let mut dist = self.dist;
        let fq = q.len();
        for i in self.segs..n - 1 {
            catmull(g(i.saturating_sub(1).max(base)), g(i), g(i + 1), g(i + 2), &mut q);
        }
        q.push(g(n - 1));
        for j in fq..q.len() {
            if j > 0 {
                dist += (q[j].x - q[j - 1].x).hypot(q[j].y - q[j - 1].y);
            }
            radii.push(self.radius_at(q[j], dist));
        }
        let total = q.len();
        let mut prev_dir = self.prev_dir;
        let mut left = self.left[self.emitted..].to_vec();
        let mut right = self.right[self.emitted..].to_vec();
        let mut out = vec![];
        for j in self.off..total {
            let (l, r, joint) = offset_at(&q, &radii, j, total, &mut prev_dir);
            left.push(l);
            right.push(r);
            out.extend(joint);
        }
        let mut poly: Polygon = left;
        cap(&mut poly, &q, &radii, total - 1, total, std::f32::consts::FRAC_PI_2);
        poly.extend(right.iter().rev());
        if self.emitted == 0 {
            cap(&mut poly, &q, &radii, 0, total, -std::f32::consts::FRAC_PI_2);
        }
        out.insert(0, poly);
        out
    }

    /// The complete outline: every frozen polygon plus the final tail.
    pub fn finish(&self) -> Vec<Polygon> {
        let mut v = self.frozen.clone();
        v.extend(self.tail(&[]));
        v
    }
}

fn tangent(q: &[Pt], i: usize, n: usize) -> (f32, f32) {
    let (a, b) = (q[i.saturating_sub(1)], q[(i + 1).min(n - 1)]);
    let (dx, dy) = (b.x - a.x, b.y - a.y);
    let l = dx.hypot(dy);
    if l < 1e-6 { (1.0, 0.0) } else { (dx / l, dy / l) }
}

/// Left/right band points at q[i], plus a round joint if the path turns sharply there.
fn offset_at(q: &[Pt], radii: &[f32], i: usize, n: usize, prev_dir: &mut Option<(f32, f32)>) -> ([f32; 2], [f32; 2], Option<Polygon>) {
    let (tx, ty) = tangent(q, i, n);
    let (nx, ny) = (-ty, tx);
    let r = radii[i];
    let mut joint = None;
    if i + 1 < n {
        let (dx, dy) = (q[i + 1].x - q[i].x, q[i + 1].y - q[i].y);
        let l = dx.hypot(dy);
        if l > 1e-6 {
            let d = (dx / l, dy / l);
            if let Some(p) = *prev_dir {
                // sharp turn: the offset band can fold, so add a round joint
                if p.0 * d.0 + p.1 * d.1 < 0.64 {
                    joint = Some(circle(q[i].x, q[i].y, r, circle_segments(r)));
                }
            }
            *prev_dir = Some(d);
        }
    }
    ([q[i].x + nx * r, q[i].y + ny * r], [q[i].x - nx * r, q[i].y - ny * r], joint)
}

fn cap(poly: &mut Polygon, q: &[Pt], radii: &[f32], i: usize, n: usize, from: f32) {
    let (tx, ty) = tangent(q, i, n);
    let (nx, ny) = (-ty, tx);
    let r = radii[i];
    let segs = (circle_segments(r) / 2).max(12);
    for s in 1..segs {
        let phi = from - std::f32::consts::PI * s as f32 / segs as f32;
        let (c, sn) = (phi.cos(), phi.sin());
        poly.push([q[i].x + r * (c * tx + sn * nx), q[i].y + r * (c * ty + sn * ny)]);
    }
}

/// Stroke outline as polygons to fill with the non-zero rule.
pub fn outline(points: &[Pt], style: &StrokeStyle) -> Vec<Polygon> {
    let mut b = OutlineBuilder::new(*style);
    b.push(points);
    b.finish()
}

/// Bounds of a stroke including its maximum possible width.
pub fn stroke_bounds(s: &Stroke) -> Rect {
    let mut r = Rect::EMPTY;
    for p in &s.points.0 {
        r.add(p.x, p.y);
    }
    r.outset(s.width * 1.75 / 2.0 + 1.0)
}

/// Squared distance from point to segment.
pub fn dist2_point_segment(px: f32, py: f32, ax: f32, ay: f32, bx: f32, by: f32) -> f32 {
    let (dx, dy) = (bx - ax, by - ay);
    let l2 = dx * dx + dy * dy;
    let t = if l2 < 1e-12 { 0.0 } else { (((px - ax) * dx + (py - ay) * dy) / l2).clamp(0.0, 1.0) };
    let (cx, cy) = (ax + t * dx, ay + t * dy);
    (px - cx).powi(2) + (py - cy).powi(2)
}

/// Does a circle of radius `r` at (x, y) touch the stroke's centerline (inflated by half width)?
pub fn stroke_hit(s: &Stroke, x: f32, y: f32, r: f32) -> bool {
    let pts = &s.points.0;
    let reach = r + s.width / 2.0;
    let reach2 = reach * reach;
    if pts.len() == 1 {
        return (pts[0].x - x).powi(2) + (pts[0].y - y).powi(2) <= reach2;
    }
    pts.windows(2).any(|w| dist2_point_segment(x, y, w[0].x, w[0].y, w[1].x, w[1].y) <= reach2)
}

pub fn point_in_polygon(x: f32, y: f32, poly: &[[f32; 2]]) -> bool {
    let mut inside = false;
    let n = poly.len();
    let mut j = n.wrapping_sub(1);
    for i in 0..n {
        let (xi, yi, xj, yj) = (poly[i][0], poly[i][1], poly[j][0], poly[j][1]);
        if (yi > y) != (yj > y) && x < (xj - xi) * (y - yi) / (yj - yi) + xi {
            inside = !inside;
        }
        j = i;
    }
    inside
}

/// Flatten polygons for the FFI: [count, len0, x, y, ..., len1, x, y, ...].
pub fn encode_polygons(polys: &[Polygon]) -> Vec<f32> {
    let mut out = Vec::with_capacity(1 + polys.iter().map(|p| 1 + p.len() * 2).sum::<usize>());
    out.push(polys.len() as f32);
    for p in polys {
        out.push(p.len() as f32);
        for v in p {
            out.push(v[0]);
            out.push(v[1]);
        }
    }
    out
}

// ---------------------------------------------------------------- shape recognition

use crate::model::{Shape, ShapeKind};

/// Fit a rough stroke to a clean line, rectangle or ellipse. Returns None when nothing fits well.
pub fn recognize_shape(s: &Stroke) -> Option<Shape> {
    let pts = &s.points.0;
    if pts.len() < 4 {
        return None;
    }
    let (first, last) = (pts[0], pts[pts.len() - 1]);
    let path_len: f32 = pts.windows(2).map(|w| (w[1].x - w[0].x).hypot(w[1].y - w[0].y)).sum();
    if path_len < 12.0 {
        return None;
    }
    let mk = |shape, points| Shape { id: s.id.clone(), shape, points, color: s.color, width: s.width, fill: None };

    // line: every point close to the chord
    let chord = (last.x - first.x).hypot(last.y - first.y);
    if chord > 0.8 * path_len {
        let max_dev = pts
            .iter()
            .map(|p| dist2_point_segment(p.x, p.y, first.x, first.y, last.x, last.y).sqrt())
            .fold(0.0f32, f32::max);
        if max_dev < (0.06 * chord).max(2.0) {
            return Some(mk(ShapeKind::Line, vec![[first.x, first.y], [last.x, last.y]]));
        }
    }

    // closed shapes: end returns near the start
    if chord > 0.2 * path_len {
        return None;
    }
    let mut b = Rect::EMPTY;
    for p in pts {
        b.add(p.x, p.y);
    }
    if b.width() < 8.0 || b.height() < 8.0 {
        return None;
    }
    let (cx, cy, rx, ry) = ((b.l + b.r) / 2.0, (b.t + b.b) / 2.0, b.width() / 2.0, b.height() / 2.0);
    let mut rect_err = 0.0f32;
    let mut ell_err = 0.0f32;
    for p in pts {
        let d_rect = (p.x - b.l).abs().min((p.x - b.r).abs()).min((p.y - b.t).abs()).min((p.y - b.b).abs());
        rect_err += d_rect;
        let (nx, ny) = ((p.x - cx) / rx, (p.y - cy) / ry);
        let r = nx.hypot(ny);
        ell_err += (r - 1.0).abs() * rx.min(ry);
    }
    let n = pts.len() as f32;
    let (rect_err, ell_err) = (rect_err / n, ell_err / n);
    let tolerance = 0.1 * rx.min(ry) + 1.5;
    let corners = vec![[b.l, b.t], [b.r, b.t], [b.r, b.b], [b.l, b.b]];
    if rect_err < ell_err && rect_err < tolerance {
        Some(mk(ShapeKind::Rect, corners))
    } else if ell_err < tolerance {
        Some(mk(ShapeKind::Ellipse, corners))
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Points;

    fn style(tool: Tool) -> StrokeStyle { StrokeStyle { tool, width: 4.0, pressure: true, smoothing: 0.0 } }

    fn signed_area(p: &Polygon) -> f32 {
        let n = p.len();
        (0..n).map(|i| p[i][0] * p[(i + 1) % n][1] - p[(i + 1) % n][0] * p[i][1]).sum::<f32>() / 2.0
    }

    #[test]
    fn dot_becomes_circle() {
        let polys = outline(&[Pt { x: 10.0, y: 10.0, p: 0.5, t: 0.0 }], &style(Tool::Marker));
        assert_eq!(polys.len(), 1);
        assert!(signed_area(&polys[0]) < 0.0);
    }

    #[test]
    fn band_and_joints_share_orientation() {
        // a hairpin turn forces a joint circle
        let pts: Vec<Pt> = [(0.0, 0.0), (50.0, 0.0), (0.0, 1.0)]
            .iter()
            .map(|&(x, y)| Pt { x, y, p: 0.5, t: 0.0 })
            .collect();
        let polys = outline(&pts, &style(Tool::Ballpoint));
        assert!(polys.len() >= 2, "expected a joint circle");
        for p in &polys[1..] {
            assert!(signed_area(p) < 0.0);
        }
    }

    #[test]
    fn outline_is_deterministic_for_prefix_independent_part() {
        // committing must not change geometry: same input gives the same output
        let pts: Vec<Pt> = (0..40).map(|i| Pt { x: i as f32 * 2.0, y: (i as f32 * 0.3).sin() * 10.0, p: 0.6, t: i as f32 }).collect();
        assert_eq!(outline(&pts, &style(Tool::Fountain)), outline(&pts, &style(Tool::Fountain)));
    }

    #[test]
    fn recognizes_line_and_rect() {
        let mut s = Stroke { id: "a".into(), tool: Tool::Ballpoint, color: 0xFF000000, width: 2.0, smoothing: 0.0, pressure: true, group: None, points: Points(vec![]) };
        s.points.0 = (0..20).map(|i| Pt { x: i as f32 * 5.0, y: 0.3 * ((i % 2) as f32), p: 0.5, t: 0.0 }).collect();
        assert_eq!(recognize_shape(&s).unwrap().shape, ShapeKind::Line);
        let mut pts = vec![];
        for i in 0..20 { pts.push((i as f32 * 5.0, 0.0)); }
        for i in 0..20 { pts.push((100.0, i as f32 * 3.0)); }
        for i in 0..20 { pts.push((100.0 - i as f32 * 5.0, 60.0)); }
        for i in 0..20 { pts.push((0.0, 60.0 - i as f32 * 3.0)); }
        s.points.0 = pts.into_iter().map(|(x, y)| Pt { x, y, p: 0.5, t: 0.0 }).collect();
        assert_eq!(recognize_shape(&s).unwrap().shape, ShapeKind::Rect);
    }

    #[test]
    fn smoothed_stroke_ends_at_lift_point() {
        let pts: Vec<Pt> = (0..20).map(|i| Pt { x: i as f32 * 2.0, y: 0.0, p: 0.5, t: i as f32 }).collect();
        let style = StrokeStyle { tool: Tool::Ballpoint, width: 2.0, pressure: false, smoothing: 1.0 };
        let maxx = outline(&pts, &style).iter().flatten().map(|v| v[0]).fold(f32::MIN, f32::max);
        assert!(maxx >= 38.0 + 0.9, "stroke stops short at x={maxx}");
    }

    #[test]
    fn incremental_outline_matches_batch() {
        // wet ink (point by point, chunks handed out as they freeze) must equal the stored stroke's outline
        let pts: Vec<Pt> = (0..400)
            .map(|i| {
                let a = i as f32 * 0.05;
                Pt { x: 100.0 + a.cos() * (20.0 + a * 3.0), y: 100.0 + a.sin() * 15.0, p: 0.3 + (a * 2.0).sin().abs() * 0.6, t: i as f32 * 4.0 }
            })
            .collect();
        for tool in [Tool::Ballpoint, Tool::Fountain, Tool::Highlighter] {
            let st = StrokeStyle { tool, width: 3.0, pressure: true, smoothing: 0.35 };
            let mut b = OutlineBuilder::new(st);
            let mut got = vec![];
            for p in &pts {
                b.push(std::slice::from_ref(p));
                got.extend(b.take_new());
                let _ = b.tail(&[Pt { x: p.x + 1.0, y: p.y, p: p.p, t: p.t + 8.0 }]);
            }
            assert!(got.len() > 3, "long strokes must freeze chunks");
            got.extend(b.tail(&[]));
            assert_eq!(got, outline(&pts, &st), "{tool:?}");
        }
    }
}

