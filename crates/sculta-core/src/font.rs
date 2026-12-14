//! Pure-Rust TrueType (`.ttf`) and OpenType (`.otf`) glyph outline extraction
//! and watertight 3D extrusion for `text3d(..., font=...)`.

use crate::curves::{make_extrude_2d_with_holes, pt_in_poly_2d};
use crate::math::Vec3;
use crate::mesh::PolyMesh;

const MAX_CURVE_SUBDIV_DEPTH: u8 = 5;
const MAX_GLYPH_CONTOURS: usize = 1_024;
const MAX_GLYPH_POINTS: usize = 65_536;
const MAX_GLYPH_SEGMENTS: usize = 65_536;
const MAX_TEXT3D_CONTOURS: usize = 4_096;
const MAX_TEXT3D_POINTS: usize = 262_144;
const MAX_TEXT3D_SEGMENTS: usize = 262_144;
const MAX_TEXT3D_FACES: usize = 200_000;

#[derive(Default)]
struct Text3DGeometryBudget {
    contours: usize,
    points: usize,
    segments: usize,
}

struct GlyphOutlineCollector<'a> {
    contours: Vec<Vec<(f64, f64)>>,
    current: Vec<(f64, f64)>,
    last: (f64, f64),
    tol: f64,
    in_contour: bool,
    contour_count: usize,
    point_count: usize,
    segment_count: usize,
    budget: &'a mut Text3DGeometryBudget,
    error: Option<String>,
}

impl<'a> GlyphOutlineCollector<'a> {
    fn new(tol: f64, budget: &'a mut Text3DGeometryBudget) -> Self {
        Self {
            contours: Vec::new(),
            current: Vec::new(),
            last: (0.0, 0.0),
            tol,
            in_contour: false,
            contour_count: 0,
            point_count: 0,
            segment_count: 0,
            budget,
            error: None,
        }
    }

    fn fail(&mut self, message: &str) {
        if self.error.is_none() {
            self.error = Some(format!("text3d: {message}"));
        }
    }

    fn begin_contour(&mut self) -> bool {
        if self.contour_count >= MAX_GLYPH_CONTOURS {
            self.fail(&format!(
                "glyph exceeds maximum of {MAX_GLYPH_CONTOURS} contours"
            ));
            return false;
        }
        if self.budget.contours >= MAX_TEXT3D_CONTOURS {
            self.fail(&format!(
                "text exceeds maximum of {MAX_TEXT3D_CONTOURS} contours"
            ));
            return false;
        }
        self.contour_count += 1;
        self.budget.contours += 1;
        true
    }

    fn push_point(&mut self, p: (f64, f64)) -> bool {
        if self.point_count >= MAX_GLYPH_POINTS {
            self.fail(&format!(
                "glyph exceeds maximum of {MAX_GLYPH_POINTS} points"
            ));
            return false;
        }
        if self.budget.points >= MAX_TEXT3D_POINTS {
            self.fail(&format!(
                "text exceeds maximum of {MAX_TEXT3D_POINTS} points"
            ));
            return false;
        }
        self.point_count += 1;
        self.budget.points += 1;
        self.current.push(p);
        true
    }

    fn push_segment_point(&mut self, p: (f64, f64)) -> bool {
        if self.segment_count >= MAX_GLYPH_SEGMENTS {
            self.fail(&format!(
                "glyph exceeds maximum of {MAX_GLYPH_SEGMENTS} segments"
            ));
            return false;
        }
        if self.budget.segments >= MAX_TEXT3D_SEGMENTS {
            self.fail(&format!(
                "text exceeds maximum of {MAX_TEXT3D_SEGMENTS} segments"
            ));
            return false;
        }
        self.segment_count += 1;
        self.budget.segments += 1;
        self.push_point(p)
    }

    fn finish_current(&mut self) {
        if !self.in_contour {
            return;
        }
        if self.current.len() >= 3 {
            let contour = std::mem::take(&mut self.current);
            self.contours.push(contour);
        } else {
            self.current.clear();
        }
        self.in_contour = false;
    }

    fn flatten_quad(&mut self, p0: (f64, f64), p1: (f64, f64), p2: (f64, f64), depth: u8) {
        if self.error.is_some() {
            return;
        }
        // Max deviation of a quadratic Bezier from its chord p0..p2 is
        // 0.5 * dist(p1, midpoint(p0, p2)).
        let mx = 0.5 * (p0.0 + p2.0);
        let my = 0.5 * (p0.1 + p2.1);
        let dx = p1.0 - mx;
        let dy = p1.1 - my;
        if depth >= MAX_CURVE_SUBDIV_DEPTH
            || (dx * dx + dy * dy) <= (2.0 * self.tol) * (2.0 * self.tol)
        {
            self.push_segment_point(p2);
            return;
        }
        let p01 = (0.5 * (p0.0 + p1.0), 0.5 * (p0.1 + p1.1));
        let p12 = (0.5 * (p1.0 + p2.0), 0.5 * (p1.1 + p2.1));
        let mid = (0.5 * (p01.0 + p12.0), 0.5 * (p01.1 + p12.1));
        self.flatten_quad(p0, p01, mid, depth + 1);
        self.flatten_quad(mid, p12, p2, depth + 1);
    }

    fn flatten_cubic(
        &mut self,
        p0: (f64, f64),
        p1: (f64, f64),
        p2: (f64, f64),
        p3: (f64, f64),
        depth: u8,
    ) {
        if self.error.is_some() {
            return;
        }
        let d1 = point_to_line_dist_sq(p1, p0, p3);
        let d2 = point_to_line_dist_sq(p2, p0, p3);
        let tol_sq = self.tol * self.tol;
        if depth >= MAX_CURVE_SUBDIV_DEPTH || d1.max(d2) <= tol_sq {
            self.push_segment_point(p3);
            return;
        }
        let p01 = (0.5 * (p0.0 + p1.0), 0.5 * (p0.1 + p1.1));
        let p12 = (0.5 * (p1.0 + p2.0), 0.5 * (p1.1 + p2.1));
        let p23 = (0.5 * (p2.0 + p3.0), 0.5 * (p2.1 + p3.1));
        let p012 = (0.5 * (p01.0 + p12.0), 0.5 * (p01.1 + p12.1));
        let p123 = (0.5 * (p12.0 + p23.0), 0.5 * (p12.1 + p23.1));
        let mid = (0.5 * (p012.0 + p123.0), 0.5 * (p012.1 + p123.1));
        self.flatten_cubic(p0, p01, p012, mid, depth + 1);
        self.flatten_cubic(mid, p123, p23, p3, depth + 1);
    }
}

impl ttf_parser::OutlineBuilder for GlyphOutlineCollector<'_> {
    fn move_to(&mut self, x: f32, y: f32) {
        self.finish_current();
        if self.error.is_some() || !self.begin_contour() {
            return;
        }
        let p = (f64::from(x), f64::from(y));
        if self.push_point(p) {
            self.last = p;
            self.in_contour = true;
        }
    }

    fn line_to(&mut self, x: f32, y: f32) {
        if self.error.is_some() {
            return;
        }
        if !self.in_contour {
            self.fail("glyph outline has a segment before move_to");
            return;
        }
        let p = (f64::from(x), f64::from(y));
        if self.push_segment_point(p) {
            self.last = p;
        }
    }

    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        if self.error.is_some() {
            return;
        }
        if !self.in_contour {
            self.fail("glyph outline has a curve before move_to");
            return;
        }
        let p0 = self.last;
        let p1 = (f64::from(x1), f64::from(y1));
        let p2 = (f64::from(x), f64::from(y));
        self.flatten_quad(p0, p1, p2, 0);
        self.last = p2;
    }

    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        if self.error.is_some() {
            return;
        }
        if !self.in_contour {
            self.fail("glyph outline has a curve before move_to");
            return;
        }
        let p0 = self.last;
        let p1 = (f64::from(x1), f64::from(y1));
        let p2 = (f64::from(x2), f64::from(y2));
        let p3 = (f64::from(x), f64::from(y));
        self.flatten_cubic(p0, p1, p2, p3, 0);
        self.last = p3;
    }

    fn close(&mut self) {
        self.finish_current();
    }
}

fn point_to_line_dist_sq(p: (f64, f64), a: (f64, f64), b: (f64, f64)) -> f64 {
    let abx = b.0 - a.0;
    let aby = b.1 - a.1;
    let len_sq = abx * abx + aby * aby;
    if len_sq <= 1e-18 {
        let dx = p.0 - a.0;
        let dy = p.1 - a.1;
        return dx * dx + dy * dy;
    }
    let cross = (p.0 - a.0) * aby - (p.1 - a.1) * abx;
    (cross * cross) / len_sq
}

fn signed_area_2d(pts: &[(f64, f64)]) -> f64 {
    let n = pts.len();
    if n < 3 {
        return 0.0;
    }
    let mut sum = 0.0;
    for i in 0..n {
        let (x0, y0) = pts[i];
        let (x1, y1) = pts[(i + 1) % n];
        sum += x0 * y1 - x1 * y0;
    }
    0.5 * sum
}

fn clean_contour(raw: &[(f64, f64)], eps: f64, min_area: f64) -> Option<Vec<(f64, f64)>> {
    let eps_sq = eps * eps;
    let mut pts: Vec<(f64, f64)> = Vec::with_capacity(raw.len());
    for &p in raw {
        if !p.0.is_finite() || !p.1.is_finite() {
            continue;
        }
        if let Some(&prev) = pts.last() {
            let dx = p.0 - prev.0;
            let dy = p.1 - prev.1;
            if dx * dx + dy * dy <= eps_sq {
                continue;
            }
        }
        pts.push(p);
    }
    while pts.len() >= 2 {
        let first = pts[0];
        let last = pts[pts.len() - 1];
        let dx = last.0 - first.0;
        let dy = last.1 - first.1;
        if dx * dx + dy * dy <= eps_sq {
            pts.pop();
        } else {
            break;
        }
    }
    if pts.len() < 3 {
        return None;
    }

    // Remove near-collinear forward vertices to prevent zero-area ear-clipping triangles.
    let col_tol = eps * 0.25;
    let mut simplified: Vec<(f64, f64)> = Vec::with_capacity(pts.len());
    let n = pts.len();
    for i in 0..n {
        let prev = pts[(i + n - 1) % n];
        let curr = pts[i];
        let next = pts[(i + 1) % n];
        let v1x = curr.0 - prev.0;
        let v1y = curr.1 - prev.1;
        let v2x = next.0 - curr.0;
        let v2y = next.1 - curr.1;
        let dot = v1x * v2x + v1y * v2y;
        if dot > 0.0 && point_to_line_dist_sq(curr, prev, next) <= col_tol * col_tol {
            continue;
        }
        simplified.push(curr);
    }

    if simplified.len() < 3 || signed_area_2d(&simplified).abs() < min_area {
        return None;
    }
    Some(simplified)
}

/// Find a sample point on a contour for containment testing.
/// Prefers the midpoint of the longest edge nudged slightly inward so shared vertices
/// between contours don't trip ray-casting boundary cases.
fn contour_sample_point(pts: &[(f64, f64)]) -> (f64, f64) {
    let n = pts.len();
    let area = signed_area_2d(pts);
    let sign = if area >= 0.0 { 1.0 } else { -1.0 };
    let mut best_i = 0usize;
    let mut best_len_sq = -1.0;
    for i in 0..n {
        let a = pts[i];
        let b = pts[(i + 1) % n];
        let dx = b.0 - a.0;
        let dy = b.1 - a.1;
        let len_sq = dx * dx + dy * dy;
        if len_sq > best_len_sq {
            best_len_sq = len_sq;
            best_i = i;
        }
    }
    let a = pts[best_i];
    let b = pts[(best_i + 1) % n];
    let mx = 0.5 * (a.0 + b.0);
    let my = 0.5 * (a.1 + b.1);
    let len = best_len_sq.sqrt();
    if len > 1e-12 {
        // For CCW (sign > 0), inward normal is (-dy, dx) / len; for CW, (dy, -dx) / len.
        let nx = sign * (-(b.1 - a.1)) / len;
        let ny = sign * (b.0 - a.0) / len;
        let nudge = (len * 1e-4).min(1e-2);
        let candidate = (mx + nx * nudge, my + ny * nudge);
        if pt_in_poly_2d(candidate, pts) {
            return candidate;
        }
    }
    pts[0]
}

fn kerning_advance(
    face: &ttf_parser::Face<'_>,
    left: ttf_parser::GlyphId,
    right: ttf_parser::GlyphId,
) -> f64 {
    let Some(kern) = face.tables().kern else {
        return 0.0;
    };
    let mut delta = 0.0;
    for sub in kern.subtables {
        if sub.horizontal && !sub.variable {
            if let Some(val) = sub.glyphs_kerning(left, right) {
                delta += f64::from(val);
            }
        }
    }
    delta
}

/// Watertight 3D extruded typography from a TrueType (`.ttf`) or OpenType (`.otf`) font,
/// centered in XY and resting on `z in [0, depth]`.
pub fn make_text_3d_with_font(
    text: &str,
    height: f64,
    depth: f64,
    font_bytes: &[u8],
    op_id: u32,
) -> Result<PolyMesh, String> {
    if text.trim().is_empty() {
        return Err("text3d requires non-empty text".into());
    }
    if text.chars().count() > 64 {
        return Err("text3d exceeds maximum of 64 characters".into());
    }
    if !height.is_finite() || !depth.is_finite() || height <= 1e-5 || depth <= 1e-5 {
        return Err("text3d height and depth must be positive".into());
    }

    let face = ttf_parser::Face::parse(font_bytes, 0)
        .map_err(|e| format!("text3d: failed to parse font: {e}"))?;

    let upem = f64::from(face.units_per_em()).max(1.0);

    // Reference cap height so `height` matches the visual height of capital letters
    // (consistent with the built-in 5x7 font).
    let ref_h = face
        .capital_height()
        .filter(|&h| h > 0)
        .map(f64::from)
        .or_else(|| {
            let gid = face.glyph_index('H')?;
            let bb = face.glyph_bounding_box(gid)?;
            let h = i32::from(bb.y_max) - i32::from(bb.y_min);
            (h > 0).then_some(f64::from(h))
        })
        .or_else(|| {
            let asc = face.ascender();
            (asc > 0).then_some(f64::from(asc))
        })
        .unwrap_or(upem);
    let scale = height / ref_h;

    let chars: Vec<char> = text.chars().collect();
    let mut missing: Vec<char> = Vec::new();
    let mut glyph_ids: Vec<Option<ttf_parser::GlyphId>> = Vec::with_capacity(chars.len());
    for &ch in &chars {
        if ch.is_whitespace() {
            // Glyph 0 is .notdef, not a space. Fall back to a fixed spacing advance
            // when the font has no dedicated whitespace glyph.
            glyph_ids.push(face.glyph_index(ch).filter(|gid| gid.0 != 0));
            continue;
        }
        match face.glyph_index(ch) {
            Some(gid) if gid.0 != 0 => glyph_ids.push(Some(gid)),
            _ => {
                if !missing.contains(&ch) {
                    missing.push(ch);
                }
                glyph_ids.push(None);
            }
        }
    }
    if !missing.is_empty() {
        let list: Vec<String> = missing
            .iter()
            .map(|c| {
                if c.is_control() {
                    format!("'{}'", c.escape_default())
                } else {
                    format!("'{c}'")
                }
            })
            .collect();
        return Err(format!(
            "text3d: font does not contain glyph(s) for {}",
            list.join(" ")
        ));
    }

    let tol = upem * 0.003;
    let eps = upem * 1e-4;
    let min_area = upem * upem * 1e-7;

    let mut out = PolyMesh::new();
    let mut cursor_x = 0.0_f64;
    let mut prev_gid: Option<ttf_parser::GlyphId> = None;
    let mut geometry_budget = Text3DGeometryBudget::default();

    for (idx, &ch) in chars.iter().enumerate() {
        let gid_opt = glyph_ids[idx];
        if let (Some(prev), Some(curr)) = (prev_gid, gid_opt) {
            cursor_x += kerning_advance(&face, prev, curr);
        }

        if let Some(gid) = gid_opt {
            if !ch.is_whitespace() {
                let mut collector = GlyphOutlineCollector::new(tol, &mut geometry_budget);
                let outline = face.outline_glyph(gid, &mut collector);
                collector.finish_current();
                if let Some(err) = collector.error.take() {
                    return Err(err);
                }
                if outline.is_none() {
                    return Err(format!(
                        "text3d: failed to read outline for glyph '{ch}' (U+{:04X})",
                        ch as u32
                    ));
                }
                let contours: Vec<Vec<(f64, f64)>> = collector
                    .contours
                    .iter()
                    .filter_map(|c| clean_contour(c, eps, min_area))
                    .collect();
                if contours.is_empty() {
                    return Err(format!("text3d: glyph '{ch}' has no visible outline"));
                }
                extrude_glyph_contours(&contours, cursor_x, scale, depth, op_id, &mut out)?;
            }
            let adv = face
                .glyph_hor_advance(gid)
                .map(f64::from)
                .unwrap_or(upem * 0.25);
            cursor_x += adv;
            prev_gid = Some(gid);
        } else {
            // Whitespace character without an explicit glyph entry.
            cursor_x += upem * 0.25;
            prev_gid = None;
        }
    }

    if out.faces.is_empty() {
        return Err("text3d produced no visible glyphs".into());
    }

    let bb = out.aabb();
    if bb.is_valid() {
        let cx = 0.5 * (bb.min.x + bb.max.x);
        let cy = 0.5 * (bb.min.y + bb.max.y);
        out.translate(Vec3::new(-cx, -cy, 0.0));
    }
    out.tag_all_faces("text");
    Ok(out)
}

fn extrude_glyph_contours(
    contours: &[Vec<(f64, f64)>],
    cursor_x: f64,
    scale: f64,
    depth: f64,
    op_id: u32,
    out: &mut PolyMesh,
) -> Result<(), String> {
    let n = contours.len();
    let signed_areas: Vec<f64> = contours.iter().map(|c| signed_area_2d(c)).collect();
    let areas: Vec<f64> = signed_areas.iter().map(|a| a.abs()).collect();
    let signs: Vec<i32> = signed_areas
        .iter()
        .map(|&a| if a > 0.0 { 1 } else { -1 })
        .collect();
    let samples: Vec<(f64, f64)> = contours.iter().map(|c| contour_sample_point(c)).collect();
    let bounds: Vec<(f64, f64, f64, f64)> = contours
        .iter()
        .map(|c| {
            c.iter().fold(
                (
                    f64::INFINITY,
                    f64::INFINITY,
                    f64::NEG_INFINITY,
                    f64::NEG_INFINITY,
                ),
                |(min_x, min_y, max_x, max_y), &(x, y)| {
                    (min_x.min(x), min_y.min(y), max_x.max(x), max_y.max(y))
                },
            )
        })
        .collect();

    // Build the containment tree first. Font outlines use the nonzero winding rule,
    // so nesting depth alone is not enough: a same-direction child is an internal
    // redundant contour, while an opposite-direction child closes the winding to zero
    // and becomes a hole.
    let mut parents: Vec<Option<usize>> = vec![None; n];
    for i in 0..n {
        let p = samples[i];
        let mut best_parent: Option<(usize, f64)> = None;
        for j in 0..n {
            if i == j || areas[j] <= areas[i] {
                continue;
            }
            let (min_x, min_y, max_x, max_y) = bounds[j];
            if p.0 < min_x || p.0 > max_x || p.1 < min_y || p.1 > max_y {
                continue;
            }
            if pt_in_poly_2d(p, &contours[j]) && best_parent.is_none_or(|(_, ba)| areas[j] < ba) {
                best_parent = Some((j, areas[j]));
            }
        }
        parents[i] = best_parent.map(|(j, _)| j);
    }

    // Parents always have larger area, so descending area order is a topological order.
    let mut order: Vec<usize> = (0..n).collect();
    order.sort_by(|&a, &b| areas[b].total_cmp(&areas[a]));
    let mut winding_before = vec![0i32; n];
    let mut child_owner = vec![None; n];
    let mut outers = Vec::new();
    let mut holes: Vec<Vec<usize>> = vec![Vec::new(); n];
    for i in order {
        let before = parents[i].map_or(0, |p| winding_before[p] + signs[p]);
        let owner = parents[i].map_or(None, |p| child_owner[p]);
        winding_before[i] = before;
        let after = before + signs[i];
        if before == 0 {
            outers.push(i);
            child_owner[i] = Some(i);
        } else if after == 0 {
            let outer = owner.ok_or_else(|| "text3d: inconsistent glyph winding".to_string())?;
            holes[outer].push(i);
            child_owner[i] = None;
        } else {
            child_owner[i] = owner;
        }
    }

    let transform = |pts: &[(f64, f64)]| -> Vec<(f64, f64)> {
        pts.iter()
            .map(|&(x, y)| ((x + cursor_x) * scale, y * scale))
            .collect()
    };

    for i in outers {
        let hole_indices = std::mem::take(&mut holes[i]);
        let total_points = contours[i].len()
            + hole_indices
                .iter()
                .map(|&j| contours[j].len())
                .sum::<usize>();
        // Side walls contribute one face per edge; the two caps contribute at most
        // two triangles per edge plus bridge faces. Keep a conservative pre-allocation
        // estimate so a pathological font cannot build a huge mesh before Scene's
        // post-construction max_faces_per_part check runs.
        let estimated_faces = total_points
            .saturating_mul(3)
            .saturating_add(hole_indices.len().saturating_mul(4))
            .saturating_add(4);
        if out.faces.len().saturating_add(estimated_faces) > MAX_TEXT3D_FACES {
            return Err(format!(
                "text3d: estimated {} faces exceeds maximum of {MAX_TEXT3D_FACES}",
                out.faces.len().saturating_add(estimated_faces)
            ));
        }
        let outer = transform(&contours[i]);
        let hole_contours: Vec<Vec<(f64, f64)>> = hole_indices
            .iter()
            .map(|&j| transform(&contours[j]))
            .collect();
        let solid = make_extrude_2d_with_holes(&outer, &hole_contours, 0.0, depth, op_id)?;
        out.append_mesh(&solid);
        if out.faces.len() > MAX_TEXT3D_FACES {
            return Err(format!(
                "text3d: produced {} faces, exceeding maximum of {MAX_TEXT3D_FACES}",
                out.faces.len()
            ));
        }
    }
    Ok(())
}
