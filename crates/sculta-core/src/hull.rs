//! 3D convex hull of point sets and meshes (pure Rust, no external crates).
//!
//! Incremental hull: start from an extreme tetrahedron, then add each remaining point by
//! removing the faces it can see and stitching a cone from the horizon loop back to the point.
//! Collinear fan triangles are merged into one polygon so the result never contains degenerate
//! faces, and the finished mesh is checked for watertightness, convexity and containment of
//! every input point before it is returned.

use crate::analytic::{AnalyticSurface, SurfaceRef};
use crate::invariants::MeshInvariants;
use crate::math::Vec3;
use crate::mesh::PolyMesh;
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// Upper bound on the points one hull may consider, keeping a single eval bounded.
const MAX_HULL_POINTS: usize = 100_000;
/// Below this many face x vertex products the hull is verified globally against every point.
const MAX_VERIFY_PRODUCTS: usize = 25_000_000;

struct Face {
    v: Vec<usize>,
    alive: bool,
}

/// Area-vector of a planar polygon (Newell), twice the face area.
fn newell_normal(pts: &[Vec3], f: &[usize]) -> Vec3 {
    let mut n = Vec3::ZERO;
    for i in 0..f.len() {
        let a = pts[f[i]];
        let b = pts[f[(i + 1) % f.len()]];
        n.x += (a.y - b.y) * (a.z + b.z);
        n.y += (a.z - b.z) * (a.x + b.x);
        n.z += (a.x - b.x) * (a.y + b.y);
    }
    n
}

fn dist_point_line(p: Vec3, a: Vec3, b: Vec3) -> f64 {
    let ab = b - a;
    let l = ab.len();
    if l <= f64::MIN_POSITIVE {
        (p - a).len()
    } else {
        (p - a).cross(ab).len() / l
    }
}

/// Convex hull of `points` as a watertight, outward-wound polyhedron.
///
/// Fails with a `hull:`-prefixed error when the points are fewer than four, collinear or
/// coplanar (no 3D volume), or when the constructed mesh does not verify as a closed convex
/// solid containing every input point.
pub fn convex_hull(points: &[Vec3], op_id: u32) -> Result<PolyMesh, String> {
    if points.len() > MAX_HULL_POINTS {
        return Err(format!(
            "hull: {} points exceeds the limit ({MAX_HULL_POINTS})",
            points.len()
        ));
    }
    if points.iter().any(|p| !p.is_finite()) {
        return Err("hull: points must be finite".into());
    }
    let mut pts = points.to_vec();
    pts.sort_by(|a, b| {
        a.x.total_cmp(&b.x)
            .then(a.y.total_cmp(&b.y))
            .then(a.z.total_cmp(&b.z))
    });
    let mut lo = Vec3::splat(f64::INFINITY);
    let mut hi = Vec3::splat(f64::NEG_INFINITY);
    for &p in &pts {
        lo = lo.min(p);
        hi = hi.max(p);
    }
    let extent = (hi - lo).len();
    if extent <= 0.0 {
        return Err("hull: needs at least 4 non-coplanar points".into());
    }
    let eps = extent * 1e-9;

    // Tolerance dedupe: shared mesh corners and repeated input points become one hull input.
    let mut uniq: Vec<Vec3> = Vec::with_capacity(pts.len());
    for p in pts {
        match uniq.last() {
            Some(q) if (*q - p).len() <= eps => {}
            _ => uniq.push(p),
        }
    }
    let pts = uniq;
    if pts.len() < 4 {
        return Err(format!(
            "hull: needs at least 4 distinct points, got {}",
            pts.len()
        ));
    }

    // Extreme seed tetrahedron: farthest from a point, a line, then a plane.
    let i0 = 0usize;
    let mut i1 = 1usize;
    let mut best = (pts[1] - pts[0]).len_sq();
    for i in 2..pts.len() {
        let d = (pts[i] - pts[0]).len_sq();
        if d > best {
            best = d;
            i1 = i;
        }
    }
    if best.sqrt() <= eps {
        return Err("hull: needs at least 4 distinct points".into());
    }
    let dir = (pts[i1] - pts[i0]).normalized();
    let mut i2 = usize::MAX;
    let mut best2 = 0.0f64;
    for i in 0..pts.len() {
        if i == i0 || i == i1 {
            continue;
        }
        let d = (pts[i] - pts[i0]).cross(dir).len();
        if d > best2 {
            best2 = d;
            i2 = i;
        }
    }
    if i2 == usize::MAX || best2 <= eps {
        return Err("hull: points are collinear".into());
    }
    let n = (pts[i1] - pts[i0]).cross(pts[i2] - pts[i0]).normalized();
    let mut i3 = usize::MAX;
    let mut best3 = 0.0f64;
    for i in 0..pts.len() {
        if i == i0 || i == i1 || i == i2 {
            continue;
        }
        let d = (pts[i] - pts[i0]).dot(n).abs();
        if d > best3 {
            best3 = d;
            i3 = i;
        }
    }
    if i3 == usize::MAX || best3 <= eps {
        return Err("hull: points are coplanar (no 3D volume)".into());
    }

    let seed = [i0, i1, i2, i3];
    let centroid = (pts[i0] + pts[i1] + pts[i2] + pts[i3]) * 0.25;
    let mut faces: Vec<Face> = Vec::new();
    for t in [[0usize, 1, 2], [0, 1, 3], [0, 2, 3], [1, 2, 3]] {
        let a = seed[t[0]];
        let (mut b, mut c) = (seed[t[1]], seed[t[2]]);
        let nrm = (pts[b] - pts[a]).cross(pts[c] - pts[a]);
        if nrm.dot(centroid - pts[a]) > 0.0 {
            std::mem::swap(&mut b, &mut c);
        }
        faces.push(Face { v: vec![a, b, c], alive: true });
    }
    let mut is_seed = vec![false; pts.len()];
    for &s in &seed {
        is_seed[s] = true;
    }

    for pi in 0..pts.len() {
        if is_seed[pi] {
            continue;
        }
        let p = pts[pi];
        let mut visible: Vec<usize> = Vec::new();
        for (fi, f) in faces.iter().enumerate() {
            if !f.alive {
                continue;
            }
            let nrm = newell_normal(&pts, &f.v);
            let nl = nrm.len();
            if nl <= f64::MIN_POSITIVE {
                continue;
            }
            if nrm.dot(p - pts[f.v[0]]) / nl > eps {
                visible.push(fi);
            }
        }
        if visible.is_empty() {
            continue;
        }

        let mut vis_edges: BTreeSet<(usize, usize)> = BTreeSet::new();
        for &fi in &visible {
            let fv = &faces[fi].v;
            for i in 0..fv.len() {
                vis_edges.insert((fv[i], fv[(i + 1) % fv.len()]));
            }
        }
        let mut horizon: Vec<(usize, usize)> = Vec::new();
        for &fi in &visible {
            let fv = &faces[fi].v;
            for i in 0..fv.len() {
                let (u, v) = (fv[i], fv[(i + 1) % fv.len()]);
                if !vis_edges.contains(&(v, u)) {
                    horizon.push((u, v));
                }
            }
        }
        for &fi in &visible {
            faces[fi].alive = false;
        }

        // Horizon edges form directed loops; each loop closes with `p` as a fan.
        let mut next: BTreeMap<usize, usize> = BTreeMap::new();
        for (u, v) in horizon {
            if next.insert(u, v).is_some() {
                return Err("hull: internal error (non-manifold horizon)".into());
            }
        }
        while let Some(&start) = next.keys().next() {
            let mut loop_v = vec![start];
            let mut cur = start;
            loop {
                let nxt = next
                    .remove(&cur)
                    .ok_or_else(|| "hull: internal error (open horizon loop)".to_string())?;
                if nxt == start {
                    break;
                }
                loop_v.push(nxt);
                cur = nxt;
            }
            let m = loop_v.len();
            let degenerate = |i: usize| -> bool {
                dist_point_line(p, pts[loop_v[i]], pts[loop_v[(i + 1) % m]]) <= eps
            };
            let Some(start_i) = (0..m).find(|&i| !degenerate(i)) else {
                return Err("hull: internal error (flat horizon loop)".into());
            };
            // Merge runs of collinear fan triangles into one planar polygon.
            let mut poly: Vec<usize> = vec![loop_v[start_i]];
            for step in 1..=m {
                let i = (start_i + step - 1) % m;
                poly.push(loop_v[(i + 1) % m]);
                if step == m || !degenerate((i + 1) % m) {
                    poly.push(pi);
                    if newell_normal(&pts, &poly).len_sq() <= 0.0 {
                        return Err("hull: internal error (degenerate hull face)".into());
                    }
                    faces.push(Face { v: std::mem::take(&mut poly), alive: true });
                    poly = vec![loop_v[(i + 1) % m]];
                }
            }
        }
    }

    let mut m = PolyMesh::new();
    let mut remap: HashMap<usize, usize> = HashMap::new();
    for f in faces.iter().filter(|f| f.alive) {
        let mut idx: Vec<usize> = Vec::with_capacity(f.v.len());
        for &old in &f.v {
            let new = match remap.get(&old) {
                Some(&n) => n,
                None => {
                    let n = m.add_vert(pts[old]);
                    remap.insert(old, n);
                    n
                }
            };
            idx.push(new);
        }
        let fi = m.add_face(idx, op_id, Some("hull"));
        let nrm = m.face_normal(fi);
        if nrm.len_sq() > 0.5 {
            let p0 = m.verts[m.faces[fi].verts[0]];
            let sid = m.add_surface(AnalyticSurface::plane(p0, nrm));
            m.faces[fi].surface = Some(SurfaceRef::new(sid, true));
        }
    }
    if m.faces.len() < 4 {
        return Err("hull: could not build a closed hull".into());
    }
    if m.signed_volume() < 0.0 {
        m.ensure_outward_winding();
    }
    verify_hull(&m, points, eps)?;
    Ok(m)
}

/// Convex hull of every vertex of `meshes`, e.g. `hull(a, b)` in Sculta-Pipe.
pub fn convex_hull_meshes(meshes: &[&PolyMesh], op_id: u32) -> Result<PolyMesh, String> {
    if meshes.is_empty() {
        return Err("hull: requires at least one mesh".into());
    }
    let total: usize = meshes.iter().map(|m| m.verts.len()).sum();
    if total > MAX_HULL_POINTS {
        return Err(format!(
            "hull: {total} mesh vertices exceeds the limit ({MAX_HULL_POINTS})"
        ));
    }
    let mut pts: Vec<Vec3> = Vec::with_capacity(total);
    for m in meshes {
        pts.extend_from_slice(&m.verts);
    }
    convex_hull(&pts, op_id)
}

fn verify_hull(m: &PolyMesh, input: &[Vec3], eps: f64) -> Result<(), String> {
    let inv = MeshInvariants::compute(m);
    if !inv.is_valid_solid() {
        return Err(format!(
            "hull: result is not a valid solid (WT={} NM={} B={} CW={} vol={})",
            inv.watertight, inv.non_manifold_edges, inv.boundary_edges, inv.consistent_winding, inv.volume
        ));
    }
    let v = m.verts.len();
    let f = m.faces.len();
    let tol = eps * 8.0;
    if v.saturating_mul(f) <= MAX_VERIFY_PRODUCTS {
        // Every vertex and every input point lies on or behind every face plane.
        for fi in 0..f {
            let n = m.face_normal(fi);
            if n.len_sq() < 0.5 {
                return Err("hull: result has a degenerate face".into());
            }
            let p0 = m.verts[m.faces[fi].verts[0]];
            for &q in &m.verts {
                if n.dot(q - p0) > tol {
                    return Err("hull: result is not convex".into());
                }
            }
            for &q in input {
                if n.dot(q - p0) > tol {
                    return Err("hull: an input point lies outside the result".into());
                }
            }
        }
    } else {
        // Too large for the global pass: convexity across every edge still catches dents.
        let mut edge_face: HashMap<(usize, usize), usize> = HashMap::new();
        for fi in 0..f {
            let fv = m.faces[fi].verts.clone();
            for i in 0..fv.len() {
                let (a, b) = (fv[i], fv[(i + 1) % fv.len()]);
                let key = if a < b { (a, b) } else { (b, a) };
                match edge_face.get(&key) {
                    Some(&g) => {
                        let n = m.face_normal(fi);
                        let p0 = m.verts[fv[0]];
                        if m.faces[g]
                            .verts
                            .iter()
                            .any(|&w| n.dot(m.verts[w] - p0) > tol)
                        {
                            return Err("hull: result is not convex".into());
                        }
                        let ng = m.face_normal(g);
                        let pg = m.verts[m.faces[g].verts[0]];
                        if fv.iter().any(|&w| ng.dot(m.verts[w] - pg) > tol) {
                            return Err("hull: result is not convex".into());
                        }
                    }
                    None => {
                        edge_face.insert(key, fi);
                    }
                }
            }
        }
    }
    Ok(())
}
