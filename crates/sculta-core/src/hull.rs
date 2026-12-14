//! 3D convex hull of a mesh's vertices.
//!
//! Intended for simple game-engine collision proxies (Godot `-convcolonly`, Unreal `UCX_`,
//! Bullet/Jolt convex shapes): `body_convcolonly = body | hull()`.
//! Incremental horizon-edge algorithm, O(n * f); coplanar triangles are merged back into
//! polygon faces so a box hulls to 6 quads.

use crate::math::Vec3;
use crate::mesh::PolyMesh;
use smallvec::SmallVec;
use std::collections::{HashMap, HashSet};

struct Tri {
    v: [usize; 3],
    n: Vec3,
    d: f64,
    alive: bool,
}

fn make_tri(pts: &[Vec3], v: [usize; 3]) -> Tri {
    let [a, b, c] = v.map(|i| pts[i]);
    let n = (b - a).cross(c - a);
    let l = n.len();
    let n = if l > 0.0 { n * (1.0 / l) } else { n };
    Tri { v, n, d: n.dot(a), alive: true }
}

/// Convex hull of all vertices of `mesh` as a watertight, outward-wound polyhedron.
/// Faces are tagged `hull`. Errors if the points are degenerate (coplanar/collinear/coincident).
pub fn convex_hull(mesh: &PolyMesh, op_id: u32) -> Result<PolyMesh, String> {
    let pts: Vec<Vec3> = mesh.verts.clone();
    if pts.len() < 4 {
        return Err("hull: needs at least 4 vertices".into());
    }
    let (mut lo, mut hi) = (pts[0], pts[0]);
    for p in &pts {
        lo = Vec3 { x: lo.x.min(p.x), y: lo.y.min(p.y), z: lo.z.min(p.z) };
        hi = Vec3 { x: hi.x.max(p.x), y: hi.y.max(p.y), z: hi.z.max(p.z) };
    }
    let diag = (hi - lo).len();
    if !diag.is_finite() || diag <= 0.0 {
        return Err("hull: degenerate input (all points coincide or non-finite)".into());
    }
    let eps = 1e-9 * diag;

    // Initial tetrahedron from extreme points.
    let i0 = (0..pts.len()).min_by(|&a, &b| pts[a].x.total_cmp(&pts[b].x)).unwrap();
    let i1 = (0..pts.len())
        .max_by(|&a, &b| (pts[a] - pts[i0]).len_sq().total_cmp(&(pts[b] - pts[i0]).len_sq()))
        .unwrap();
    if (pts[i1] - pts[i0]).len() <= eps {
        return Err("hull: degenerate input (all points coincide)".into());
    }
    let dir = (pts[i1] - pts[i0]) * (1.0 / (pts[i1] - pts[i0]).len());
    let line_dist = |p: Vec3| {
        let r = p - pts[i0];
        (r - dir * r.dot(dir)).len()
    };
    let i2 = (0..pts.len())
        .max_by(|&a, &b| line_dist(pts[a]).total_cmp(&line_dist(pts[b])))
        .unwrap();
    if line_dist(pts[i2]) <= eps {
        return Err("hull: degenerate input (all points collinear)".into());
    }
    let pn = (pts[i1] - pts[i0]).cross(pts[i2] - pts[i0]);
    let pn = pn * (1.0 / pn.len());
    let plane_dist = |p: Vec3| (p - pts[i0]).dot(pn).abs();
    let i3 = (0..pts.len())
        .max_by(|&a, &b| plane_dist(pts[a]).total_cmp(&plane_dist(pts[b])))
        .unwrap();
    if plane_dist(pts[i3]) <= eps {
        return Err("hull: degenerate input (all points coplanar; a hull needs volume)".into());
    }
    let centroid = (pts[i0] + pts[i1] + pts[i2] + pts[i3]) * 0.25;
    let mut tris: Vec<Tri> = Vec::new();
    for v in [[i0, i1, i2], [i0, i1, i3], [i0, i2, i3], [i1, i2, i3]] {
        let mut t = make_tri(&pts, v);
        if t.n.dot(centroid) - t.d > 0.0 {
            t.v.swap(1, 2);
            t = make_tri(&pts, t.v);
        }
        tris.push(t);
    }

    let seed = [i0, i1, i2, i3];
    for pi in 0..pts.len() {
        if seed.contains(&pi) {
            continue;
        }
        let p = pts[pi];
        let visible: Vec<usize> = (0..tris.len())
            .filter(|&i| tris[i].alive && tris[i].n.dot(p) - tris[i].d > eps)
            .collect();
        if visible.is_empty() {
            continue;
        }
        let mut edges: HashSet<(usize, usize)> = HashSet::new();
        for &i in &visible {
            let [a, b, c] = tris[i].v;
            edges.insert((a, b));
            edges.insert((b, c));
            edges.insert((c, a));
        }
        let horizon: Vec<(usize, usize)> =
            edges.iter().copied().filter(|&(a, b)| !edges.contains(&(b, a))).collect();
        for &i in &visible {
            tris[i].alive = false;
        }
        for (a, b) in horizon {
            tris.push(make_tri(&pts, [a, b, pi]));
        }
        // Keep the work list from growing without bound on large inputs.
        if tris.len() > 4 * pts.len() + 64 {
            tris.retain(|t| t.alive);
        }
    }
    tris.retain(|t| t.alive);

    // Merge coplanar triangles into polygons.
    let n = tris.len();
    let mut group = vec![usize::MAX; n];
    let mut groups: Vec<Vec<usize>> = Vec::new();
    for i in 0..n {
        if group[i] != usize::MAX {
            continue;
        }
        let g = groups.len();
        let mut members = vec![i];
        group[i] = g;
        for j in i + 1..n {
            if group[j] == usize::MAX
                && tris[i].n.dot(tris[j].n) > 1.0 - 1e-10
                && (tris[i].d - tris[j].d).abs() < eps * 10.0
            {
                group[j] = g;
                members.push(j);
            }
        }
        groups.push(members);
    }

    let mut out = PolyMesh::new();
    let mut remap: HashMap<usize, usize> = HashMap::new();
    let mut vid = |out: &mut PolyMesh, i: usize| -> usize {
        *remap.entry(i).or_insert_with(|| out.add_vert(pts[i]))
    };
    for members in groups {
        let set: HashSet<(usize, usize)> = members
            .iter()
            .flat_map(|&t| {
                let [a, b, c] = tris[t].v;
                [(a, b), (b, c), (c, a)]
            })
            .collect();
        let mut next: HashMap<usize, usize> = HashMap::new();
        let mut simple = true;
        for &(a, b) in set.iter().filter(|&&(a, b)| !set.contains(&(b, a))) {
            if next.insert(a, b).is_some() {
                simple = false;
            }
        }
        let mut poly: Vec<usize> = Vec::new();
        if simple && !next.is_empty() {
            let start = *next.keys().min().unwrap();
            let mut cur = start;
            loop {
                poly.push(cur);
                cur = match next.get(&cur) {
                    Some(&c) => c,
                    None => break,
                };
                if cur == start || poly.len() > next.len() {
                    break;
                }
            }
            if poly.len() != next.len() || cur != start {
                simple = false;
            }
        } else {
            simple = false;
        }
        if simple {
            let vs: SmallVec<[usize; 4]> = poly.iter().map(|&i| vid(&mut out, i)).collect();
            out.add_face(vs, op_id, Some("hull"));
        } else {
            for &t in &members {
                let vs: SmallVec<[usize; 4]> =
                    tris[t].v.iter().map(|&i| vid(&mut out, i)).collect();
                out.add_face(vs, op_id, Some("hull"));
            }
        }
    }
    out.smooth_angle_deg = None;
    out.weighted_normals = false;
    Ok(out)
}

/// Split a (possibly concave) mesh into up to `pieces` convex hulls that together cover it.
///
/// Greedy axis-aligned decomposition: repeatedly take the piece with the largest hull volume,
/// try cut planes at several quantiles of its vertex coordinates on each axis (triangles that
/// straddle the plane are clipped), and keep the cut whose two hulls have the smallest total
/// volume. Every point of the mesh lands in exactly one piece, so the union of the hulls always
/// contains the mesh. Returns fewer than `pieces` hulls when no piece can be usefully split.
pub fn convex_decompose(mesh: &PolyMesh, pieces: usize, op_id: u32) -> Result<Vec<PolyMesh>, String> {
    type Tri = [Vec3; 3];
    if pieces == 0 {
        return Err("collider: n must be at least 1".into());
    }
    let tris: Vec<Tri> = (0..mesh.faces.len())
        .flat_map(|fi| mesh.triangulate_face(fi))
        .filter(|t| t[0] != t[1] && t[1] != t[2] && t[2] != t[0])
        .map(|t| t.map(|i| mesh.verts[i]))
        .collect();
    if tris.is_empty() {
        return Err("collider: empty mesh".into());
    }
    let hull_of = |ts: &[Tri]| -> Result<PolyMesh, String> {
        let mut cloud = PolyMesh::new();
        for p in ts.iter().flatten() {
            cloud.add_vert(*p);
        }
        convex_hull(&cloud, op_id)
    };
    let coord = |p: Vec3, axis: usize| [p.x, p.y, p.z][axis];
    // Clip one triangle to the half-space `coord <= t` (keep_low) or `coord >= t`, fan-triangulated.
    let clip = |tri: &Tri, axis: usize, t: f64, keep_low: bool, out: &mut Vec<Tri>| {
        let inside = |p: Vec3| if keep_low { coord(p, axis) <= t } else { coord(p, axis) >= t };
        let mut poly: Vec<Vec3> = Vec::with_capacity(4);
        for k in 0..3 {
            let (a, b) = (tri[k], tri[(k + 1) % 3]);
            let (ia, ib) = (inside(a), inside(b));
            if ia {
                poly.push(a);
            }
            if ia != ib {
                let (ca, cb) = (coord(a, axis), coord(b, axis));
                let u = (t - ca) / (cb - ca);
                poly.push(a + (b - a) * u);
            }
        }
        for k in 1..poly.len().saturating_sub(1) {
            out.push([poly[0], poly[k], poly[k + 1]]);
        }
    };
    struct Piece {
        tris: Vec<Tri>,
        hull: PolyMesh,
        vol: f64,
        splittable: bool,
    }
    let root = hull_of(&tris)?;
    let vol = root.signed_volume();
    let mut set = vec![Piece { tris, hull: root, vol, splittable: true }];
    while set.len() < pieces {
        let mut order: Vec<usize> = (0..set.len()).filter(|&i| set[i].splittable).collect();
        order.sort_by(|&a, &b| set[b].vol.total_cmp(&set[a].vol));
        let mut done = false;
        for i in order {
            let mut best: Option<(f64, Vec<Tri>, PolyMesh, Vec<Tri>, PolyMesh)> = None;
            for axis in 0..3 {
                let mut cs: Vec<f64> = set[i].tris.iter().flatten().map(|&p| coord(p, axis)).collect();
                cs.sort_by(f64::total_cmp);
                let (lo, hi) = (cs[0], cs[cs.len() - 1]);
                if hi - lo < 1e-9 {
                    continue;
                }
                let mut planes: Vec<f64> = (1..8).map(|q| cs[cs.len() * q / 8]).collect();
                planes.push(0.5 * (lo + hi));
                planes.dedup_by(|a, b| (*a - *b).abs() < 1e-9);
                for t in planes {
                    if t <= lo + 1e-9 || t >= hi - 1e-9 {
                        continue;
                    }
                    let (mut a, mut b) = (Vec::new(), Vec::new());
                    for tri in &set[i].tris {
                        clip(tri, axis, t, true, &mut a);
                        // Pieces lying on the cut plane belong to the low side only.
                        let mut hi_part = Vec::new();
                        clip(tri, axis, t, false, &mut hi_part);
                        b.extend(hi_part.into_iter().filter(|q| q.iter().any(|&p| coord(p, axis) > t + 1e-9)));
                    }
                    let (Ok(ha), Ok(hb)) = (hull_of(&a), hull_of(&b)) else { continue };
                    let total = ha.signed_volume() + hb.signed_volume();
                    if best.as_ref().is_none_or(|x| total < x.0) {
                        best = Some((total, a, ha, b, hb));
                    }
                }
            }
            match best {
                Some((_, a, ha, b, hb)) => {
                    let (va, vb) = (ha.signed_volume(), hb.signed_volume());
                    set[i] = Piece { tris: a, hull: ha, vol: va, splittable: true };
                    set.push(Piece { tris: b, hull: hb, vol: vb, splittable: true });
                    done = true;
                    break;
                }
                None => set[i].splittable = false,
            }
        }
        if !done {
            break;
        }
    }
    Ok(set.into_iter().map(|p| p.hull).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cloud(pts: &[(f64, f64, f64)]) -> PolyMesh {
        let mut m = PolyMesh::new();
        for &(x, y, z) in pts {
            m.add_vert(Vec3 { x, y, z });
        }
        m
    }

    #[test]
    fn cube_with_interior_points_hulls_to_six_quads() {
        let mut p = vec![];
        for x in [0.0, 1.0] {
            for y in [0.0, 1.0] {
                for z in [0.0, 1.0] {
                    p.push((x, y, z));
                }
            }
        }
        p.push((0.5, 0.5, 0.5));
        p.push((0.5, 0.5, 1.0)); // on a face
        let h = convex_hull(&cloud(&p), 1).unwrap();
        assert_eq!(h.verts.len(), 8);
        assert_eq!(h.faces.len(), 6);
        assert!((h.signed_volume() - 1.0).abs() < 1e-9, "vol {}", h.signed_volume());
    }

    #[test]
    fn tetra_and_degenerate() {
        let t = cloud(&[(0., 0., 0.), (1., 0., 0.), (0., 1., 0.), (0., 0., 1.)]);
        let h = convex_hull(&t, 1).unwrap();
        assert_eq!(h.faces.len(), 4);
        assert!((h.signed_volume() - 1.0 / 6.0).abs() < 1e-12);
        let flat = cloud(&[(0., 0., 0.), (1., 0., 0.), (0., 1., 0.), (1., 1., 0.)]);
        assert!(convex_hull(&flat, 1).is_err());
    }

    #[test]
    fn l_shape_decomposes_tighter_than_one_hull() {
        // L-shaped prism: 2x2 footprint minus a 1x1 corner, height 1 (volume 3).
        let l = [(0., 0.), (2., 0.), (2., 1.), (1., 1.), (1., 2.), (0., 2.)];
        let mut m = PolyMesh::new();
        for z in [0.0, 1.0] {
            for &(x, y) in &l {
                m.add_vert(Vec3 { x, y, z });
            }
        }
        let tri = |m: &mut PolyMesh, a: usize, b: usize, c: usize| {
            m.add_face(vec![a, b, c], 1, None);
        };
        for (a, b, c) in [(0, 1, 2), (0, 2, 3), (0, 3, 5), (3, 4, 5)] {
            tri(&mut m, a, b, c);
            tri(&mut m, a + 6, b + 6, c + 6);
        }
        for i in 0..6 {
            let j = (i + 1) % 6;
            tri(&mut m, i, j, j + 6);
            tri(&mut m, i, j + 6, i + 6);
        }
        let one = convex_decompose(&m, 1, 1).unwrap();
        let two = convex_decompose(&m, 2, 1).unwrap();
        assert_eq!(one.len(), 1);
        assert_eq!(two.len(), 2);
        let v1: f64 = one.iter().map(|h| h.signed_volume()).sum();
        let v2: f64 = two.iter().map(|h| h.signed_volume()).sum();
        assert!(v1 > 3.4 && v2 < 3.0 + 1e-6, "one {v1} two {v2}");
        assert!(v2 >= 3.0 - 1e-9, "must still cover the L (vol 3): {v2}");
    }
}
