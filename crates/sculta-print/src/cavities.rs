//! SLA suction-cup and trapped-cavity detection.
//!
//! Implements the Tier-2 detector described in `contribute/sculta-print.md` ("SLA Suction-Cup &
//! Trapped-Cavity Detector"): track the inner hole loops of every horizontal slice across the
//! layer schedule, then classify each cavity by what lies directly below its lowest slice and
//! directly above its highest one.
//!
//! - open below + closed above -> suction cup (MSLA tilt-release vacuum)
//! - closed below + closed above -> trapped cavity (uncured resin / powder)
//! - open above with a wide mouth -> vented pocket or tunnel, not a defect
//!
//! The scan is geometric only. Drain-hole thresholds, severities and messages are policy and
//! live in [`crate::dfm`].
//!
//! Known limits, all visible in the reported numbers rather than hidden:
//! - cavity extents are sampled at the layer schedule, so a cavity thinner than one slice step
//!   can be missed, and `z_min_mm` / `z_max_mm` are accurate to one step;
//! - `volume_mm3` sums the enclosed slice areas, so the span of a cavity that opens laterally is
//!   not counted and the figure is a lower bound there;
//! - two cavities separated by a wall thinner than half a layer height can merge into one;
//! - a steeply slanted thin cavity can be split into two.

use crate::dfm::{extract_slice_loops, interior_point_of_loop, winding_number_loop, SliceLoop};
use sculta_core::PolyMesh;
use std::collections::{BTreeMap, BTreeSet};

/// Minimum drain/vent hole diameter the blueprint requires for MSLA (resin) parts.
pub(crate) const MSLA_DRAIN_HOLE_MM: f64 = 3.5;
/// Minimum drain/vent hole diameter the blueprint requires for SLS (powder) parts.
pub(crate) const SLS_DRAIN_HOLE_MM: f64 = 5.0;
/// Number of drain/vent holes the blueprint requires per cavity.
pub(crate) const REQUIRED_DRAIN_HOLES: usize = 2;

/// A cavity whose top mouth covers at least this share of its own cross-section is an open
/// pocket or tunnel rather than a cavity that needs venting.
const OPEN_MOUTH_RATIO: f64 = 0.5;
/// Upper bound on slices, and on loop-pair comparisons, so the scan stays bounded.
const MAX_SLICES: usize = 128;
const PAIR_BUDGET: usize = 2_000_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CavityKind {
    /// Open below, closed above: pulls a vacuum when a tilt-release vat lifts the part.
    SuctionCup,
    /// Closed on both ends: holds uncured resin (MSLA) or powder (SLS).
    Trapped,
}

#[derive(Debug, Clone)]
pub(crate) struct Cavity {
    pub kind: CavityKind,
    pub z_min_mm: f64,
    pub z_max_mm: f64,
    /// Midpoint-rule estimate from the enclosed slice areas; approximate by one slice step.
    pub volume_mm3: f64,
    pub max_area_mm2: f64,
    pub location_mm: [f64; 3],
    pub face_indices: Vec<usize>,
    /// Openings that reach open air above the cavity and whose diameter was measured from their
    /// slice loop. The mouth of a suction cup is not one of them.
    pub vent_diameters_mm: Vec<f64>,
    /// Openings that were detected but could not be sized (lateral tunnels between slices).
    pub unsized_openings: usize,
}

impl Cavity {
    /// Number of measured openings that meet `min_diameter_mm`.
    pub(crate) fn sized_vent_count(&self, min_diameter_mm: f64) -> usize {
        self.vent_diameters_mm
            .iter()
            .filter(|d| **d >= min_diameter_mm)
            .count()
    }
}

#[derive(Debug, Clone)]
pub(crate) struct CavityScan {
    pub cavities: Vec<Cavity>,
    /// `false` when a budget stopped the scan before every loop pair was compared.
    pub complete: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Cell {
    Solid,
    Hole,
    Outside,
}

struct Node {
    slice: usize,
    loop_idx: usize,
    area: f64,
    rep: (f64, f64),
}

/// One tracked cavity before lateral merges, used to pair cavities across an air gap.
struct Comp {
    k_lo: usize,
    k_hi: usize,
    top_node: usize,
    bottom_node: usize,
    top_open: bool,
    bottom_open: bool,
}

/// Slice heights: a regular step plus both sides of every horizontal face, because cavity
/// floors and roofs are almost always horizontal.
fn build_schedule(
    mesh: &PolyMesh,
    z_lo: f64,
    z_hi: f64,
    layer_h: f64,
    slice_step_mm: Option<f64>,
) -> Vec<f64> {
    let step = slice_step_mm
        .unwrap_or_else(|| ((z_hi - z_lo) / 48.0).clamp(layer_h * 2.0, 2.5))
        .max(0.05);
    let mut zs = vec![z_lo + 0.25 * layer_h];
    let mut z = z_lo + step;
    while z < z_hi - 1e-4 && zs.len() < 96 {
        zs.push(z);
        z += step;
    }
    for fi in 0..mesh.faces.len() {
        let face = &mesh.faces[fi];
        if face.verts.iter().any(|&vi| vi >= mesh.verts.len()) {
            continue;
        }
        if mesh.face_normal(fi).z.abs() <= 0.98 {
            continue;
        }
        let z_face = face
            .verts
            .iter()
            .map(|&vi| mesh.verts[vi].z)
            .fold(f64::INFINITY, f64::min);
        for cand in [z_face - 0.25 * layer_h, z_face + 0.25 * layer_h] {
            if cand > z_lo + 1e-4 && cand < z_hi - 1e-4 {
                zs.push(cand);
            }
        }
    }
    zs.sort_by(|a, b| a.total_cmp(b));
    let mut out: Vec<f64> = Vec::with_capacity(zs.len());
    for z in zs {
        if out.last().is_none_or(|prev| (z - prev).abs() > 1e-3) {
            out.push(z);
        }
        if out.len() >= MAX_SLICES {
            break;
        }
    }
    out
}

fn polygon_area(pts: &[(f64, f64)]) -> f64 {
    let mut area2 = 0.0;
    for i in 0..pts.len() {
        let a = pts[i];
        let b = pts[(i + 1) % pts.len()];
        area2 += a.0 * b.1 - b.0 * a.1;
    }
    0.5 * area2
}

fn equiv_diameter(area: f64) -> f64 {
    2.0 * (area / std::f64::consts::PI).sqrt()
}

fn bbox_overlap(a: &SliceLoop, b: &SliceLoop) -> bool {
    a.min_x <= b.max_x && b.min_x <= a.max_x && a.min_y <= b.max_y && b.min_y <= a.max_y
}

fn classify(q: (f64, f64), loops: &[SliceLoop]) -> Cell {
    let mut all = 0i32;
    let mut outer = 0i32;
    for lp in loops {
        let w = winding_number_loop(q, lp);
        all += w;
        if !lp.is_hole {
            outer += w;
        }
    }
    if all > 0 {
        Cell::Solid
    } else if outer > 0 {
        Cell::Hole
    } else {
        Cell::Outside
    }
}

fn find(parent: &mut [usize], mut x: usize) -> usize {
    while parent[x] != x {
        parent[x] = parent[parent[x]];
        x = parent[x];
    }
    x
}

fn union(parent: &mut [usize], a: usize, b: usize) {
    let ra = find(parent, a);
    let rb = find(parent, b);
    if ra != rb {
        parent[rb] = ra;
    }
}

fn slice_span(schedule: &[f64], k: usize) -> f64 {
    let last = schedule.len() - 1;
    if last == 0 {
        0.0
    } else if k == 0 {
        schedule[1] - schedule[0]
    } else if k == last {
        schedule[last] - schedule[last - 1]
    } else {
        0.5 * (schedule[k + 1] - schedule[k - 1])
    }
}

/// Scan `mesh` for suction cups and trapped cavities.
///
/// `layer_h` and `slice_step_mm` follow [`crate::dfm::DfmOptions`]; face indices must be in
/// range, which `audit_mesh` guarantees before any check runs.
pub(crate) fn scan_cavities(
    mesh: &PolyMesh,
    layer_h: f64,
    slice_step_mm: Option<f64>,
) -> CavityScan {
    let mut scan = CavityScan {
        cavities: Vec::new(),
        complete: true,
    };
    if mesh.verts.is_empty() || mesh.faces.is_empty() {
        return scan;
    }
    let bb = mesh.aabb();
    if !bb.is_valid() {
        return scan;
    }
    let (z_lo, z_hi) = (bb.min.z, bb.max.z);
    let sz = z_hi - z_lo;
    if !sz.is_finite() || sz <= 0.0 {
        return scan;
    }
    let schedule = build_schedule(mesh, z_lo, z_hi, layer_h, slice_step_mm);
    if schedule.is_empty() {
        return scan;
    }

    let mut slices: Vec<Vec<SliceLoop>> = Vec::with_capacity(schedule.len());
    let mut nodes: Vec<Node> = Vec::new();
    for (k, &z) in schedule.iter().enumerate() {
        let loops = extract_slice_loops(mesh, z);
        for (li, lp) in loops.iter().enumerate() {
            if !lp.is_hole {
                continue;
            }
            let area = polygon_area(&lp.pts).abs();
            if area <= 1e-6 {
                continue;
            }
            if let Some(rep) = interior_point_of_loop(lp) {
                nodes.push(Node {
                    slice: k,
                    loop_idx: li,
                    area,
                    rep,
                });
            }
        }
        slices.push(loops);
    }
    if nodes.is_empty() {
        return scan;
    }

    let mut by_slice: Vec<Vec<usize>> = vec![Vec::new(); slices.len()];
    for (i, n) in nodes.iter().enumerate() {
        by_slice[n.slice].push(i);
    }
    // Sort every slice's hole loops by their min_x and keep a running max of max_x, so a loop
    // only visits the neighbours it can actually overlap. Perforated plates carry hundreds of
    // hole loops per slice, and comparing every pair would be quadratic.
    for list in by_slice.iter_mut() {
        list.sort_by(|a, b| {
            let la = &slices[nodes[*a].slice][nodes[*a].loop_idx];
            let lb = &slices[nodes[*b].slice][nodes[*b].loop_idx];
            la.min_x.total_cmp(&lb.min_x)
        });
    }
    let prefix_max_x: Vec<Vec<f64>> = by_slice
        .iter()
        .map(|list| {
            let mut acc = f64::NEG_INFINITY;
            list.iter()
                .map(|&i| {
                    acc = acc.max(slices[nodes[i].slice][nodes[i].loop_idx].max_x);
                    acc
                })
                .collect()
        })
        .collect();

    // Adjacent slices: one cavity continues when the smaller footprint still lies inside the
    // larger one.
    let mut parent: Vec<usize> = (0..nodes.len()).collect();
    let mut budget = PAIR_BUDGET;
    'pairs: for k in 0..slices.len().saturating_sub(1) {
        let upper = &by_slice[k + 1];
        let prefix = &prefix_max_x[k + 1];
        for &ia in &by_slice[k] {
            let na = &nodes[ia];
            let la = &slices[k][na.loop_idx];
            let end = upper.partition_point(|&ib| {
                slices[k + 1][nodes[ib].loop_idx].min_x <= la.max_x
            });
            let start = prefix.partition_point(|&m| m < la.min_x);
            for &ib in upper.get(start..end).unwrap_or_default() {
                if budget == 0 {
                    scan.complete = false;
                    break 'pairs;
                }
                budget -= 1;
                let nb = &nodes[ib];
                let lb = &slices[k + 1][nb.loop_idx];
                if !bbox_overlap(la, lb) {
                    continue;
                }
                let (small_rep, large) = if na.area <= nb.area {
                    (na.rep, lb)
                } else {
                    (nb.rep, la)
                };
                if winding_number_loop(small_rep, large) != 0 {
                    union(&mut parent, ia, ib);
                }
            }
        }
    }

    // A cavity that opens to the air at one end and continues in another cavity across that air
    // is one cavity with a lateral opening, such as a drain tunnel.
    let mut comps: Vec<Comp> = Vec::new();
    let mut comp_root: Vec<usize> = Vec::new();
    {
        let mut groups: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        for i in 0..nodes.len() {
            let root = find(&mut parent, i);
            groups.entry(root).or_default().push(i);
        }
        for (root, idxs) in groups {
            let k_lo = idxs.iter().map(|&i| nodes[i].slice).min().unwrap_or(0);
            let k_hi = idxs.iter().map(|&i| nodes[i].slice).max().unwrap_or(0);
            let largest_at = |k: usize| -> usize {
                idxs.iter()
                    .copied()
                    .filter(|&i| nodes[i].slice == k)
                    .max_by(|a, b| nodes[*a].area.total_cmp(&nodes[*b].area))
                    .unwrap_or(idxs[0])
            };
            let top_node = largest_at(k_hi);
            let bottom_node = largest_at(k_lo);
            let top_open = k_hi + 1 >= slices.len()
                || classify(nodes[top_node].rep, &slices[k_hi + 1]) == Cell::Outside;
            let bottom_open =
                k_lo == 0 || classify(nodes[bottom_node].rep, &slices[k_lo - 1]) == Cell::Outside;
            comps.push(Comp {
                k_lo,
                k_hi,
                top_node,
                bottom_node,
                top_open,
                bottom_open,
            });
            comp_root.push(root);
        }
    }

    let mut lateral_merges: Vec<(usize, usize)> = Vec::new();
    if scan.complete {
        'merges: for a in 0..comps.len() {
            if !comps[a].top_open {
                continue;
            }
            for b in 0..comps.len() {
                if a == b || !comps[b].bottom_open || comps[b].k_lo <= comps[a].k_hi + 1 {
                    continue;
                }
                if budget == 0 {
                    scan.complete = false;
                    break 'merges;
                }
                budget -= 1;
                let top_rep = nodes[comps[a].top_node].rep;
                let bottom_loop = &slices[comps[b].k_lo][nodes[comps[b].bottom_node].loop_idx];
                if winding_number_loop(top_rep, bottom_loop) == 0 {
                    continue;
                }
                let air_gap = (comps[a].k_hi + 1..comps[b].k_lo)
                    .all(|g| classify(top_rep, &slices[g]) == Cell::Outside);
                if !air_gap {
                    continue;
                }
                union(&mut parent, comp_root[a], comp_root[b]);
                lateral_merges.push((comps[a].top_node, comps[b].bottom_node));
            }
        }
    }

    let mut final_groups: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for i in 0..nodes.len() {
        let root = find(&mut parent, i);
        final_groups.entry(root).or_default().push(i);
    }

    for idxs in final_groups.values() {
        let mut per_slice: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        for &i in idxs {
            per_slice.entry(nodes[i].slice).or_default().push(i);
        }
        let k_lo = *per_slice.keys().next().unwrap_or(&0);
        let k_hi = *per_slice.keys().next_back().unwrap_or(&0);

        let mut max_area = 0.0f64;
        let mut volume = 0.0f64;
        let mut faces: BTreeSet<usize> = BTreeSet::new();
        for (&k, members) in &per_slice {
            let area: f64 = members.iter().map(|&i| nodes[i].area).sum();
            max_area = max_area.max(area);
            volume += area * slice_span(&schedule, k);
            for &i in members {
                faces.extend(slices[k][nodes[i].loop_idx].face_indices.iter().copied());
            }
        }

        let mut vent_diameters_mm = Vec::new();
        let mut top_exit_area = 0.0f64;
        for &i in &per_slice[&k_hi] {
            let rep = nodes[i].rep;
            let open = k_hi + 1 >= slices.len()
                || classify(rep, &slices[k_hi + 1]) == Cell::Outside;
            if open {
                top_exit_area += nodes[i].area;
                vent_diameters_mm.push(equiv_diameter(nodes[i].area));
            }
        }
        let mut bottom_exit_area = 0.0f64;
        for &i in &per_slice[&k_lo] {
            let rep = nodes[i].rep;
            let open = k_lo == 0 || classify(rep, &slices[k_lo - 1]) == Cell::Outside;
            if open {
                bottom_exit_area += nodes[i].area;
            }
        }

        // An open pocket or a tunnel is vented by its own mouth.
        if top_exit_area >= OPEN_MOUTH_RATIO * max_area {
            continue;
        }

        let largest = idxs
            .iter()
            .copied()
            .max_by(|a, b| nodes[*a].area.total_cmp(&nodes[*b].area))
            .unwrap_or(idxs[0]);
        let mid_k = (k_lo + k_hi) / 2;
        let anchor = per_slice
            .get(&mid_k)
            .and_then(|members| {
                members
                    .iter()
                    .copied()
                    .max_by(|a, b| nodes[*a].area.total_cmp(&nodes[*b].area))
            })
            .unwrap_or(largest);

        let unsized_openings = lateral_merges
            .iter()
            .filter(|(a, b)| find(&mut parent, *a) == find(&mut parent, *b))
            .count();

        scan.cavities.push(Cavity {
            kind: if bottom_exit_area > 0.0 {
                CavityKind::SuctionCup
            } else {
                CavityKind::Trapped
            },
            z_min_mm: schedule[k_lo],
            z_max_mm: schedule[k_hi],
            volume_mm3: volume,
            max_area_mm2: max_area,
            location_mm: [nodes[anchor].rep.0, nodes[anchor].rep.1, schedule[nodes[anchor].slice]],
            face_indices: faces.into_iter().collect(),
            vent_diameters_mm,
            unsized_openings,
        });
    }

    scan
}

#[cfg(test)]
mod tests {
    use super::*;
    use sculta_core::boolean::{boolean_op, BoolOp};
    use sculta_core::math::Vec3;
    use sculta_core::primitives::{make_box, make_cylinder};

    const LAYER_H: f64 = 0.05;

    fn diff(a: &PolyMesh, b: &PolyMesh) -> PolyMesh {
        boolean_op(a, b, BoolOp::Difference, None, 9).expect("boolean difference")
    }

    /// 40 x 40 x 20 mm block standing on the bed (z 0..20).
    fn block() -> PolyMesh {
        let mut m = make_box(40.0, 40.0, 20.0, 1);
        m.translate(Vec3::new(0.0, 0.0, 10.0));
        m
    }

    /// Vertical cylinder spanning `z0..z1` on the block axis.
    fn bore(radius: f64, z0: f64, z1: f64) -> PolyMesh {
        let mut c = make_cylinder(radius, z1 - z0, 24, 2);
        c.translate(Vec3::new(0.0, 0.0, 0.5 * (z0 + z1)));
        c
    }

    /// Vertical cylinder spanning `z0..z1` at `(x, y)`.
    fn bore_at(radius: f64, x: f64, y: f64, z0: f64, z1: f64) -> PolyMesh {
        let mut c = make_cylinder(radius, z1 - z0, 24, 2);
        c.translate(Vec3::new(x, y, 0.5 * (z0 + z1)));
        c
    }

    #[test]
    fn solid_block_has_no_cavities() {
        let scan = scan_cavities(&block(), LAYER_H, None);
        assert!(scan.complete);
        assert!(scan.cavities.is_empty(), "got {:?}", scan.cavities);
    }

    #[test]
    fn blind_hole_from_the_top_is_not_a_cavity() {
        let m = diff(&block(), &bore(5.0, 10.0, 20.0));
        let scan = scan_cavities(&m, LAYER_H, None);
        assert!(scan.complete);
        assert!(scan.cavities.is_empty(), "got {:?}", scan.cavities);
    }

    #[test]
    fn through_hole_is_not_a_cavity() {
        let m = diff(&block(), &bore(5.0, 0.0, 20.0));
        let scan = scan_cavities(&m, LAYER_H, None);
        assert!(scan.complete);
        assert!(scan.cavities.is_empty(), "got {:?}", scan.cavities);
    }

    #[test]
    fn pocket_open_at_the_bed_is_a_suction_cup() {
        let m = diff(&block(), &bore(6.0, 0.0, 12.0));
        let scan = scan_cavities(&m, LAYER_H, None);
        assert!(scan.complete);
        assert_eq!(scan.cavities.len(), 1, "got {:?}", scan.cavities);
        let cav = &scan.cavities[0];
        assert_eq!(cav.kind, CavityKind::SuctionCup);
        assert!(cav.vent_diameters_mm.is_empty(), "got {:?}", cav.vent_diameters_mm);
        assert_eq!(cav.unsized_openings, 0);
        assert!(cav.z_min_mm < 1.0 && cav.z_max_mm > 11.0, "z range {:?}", cav);
        assert!(cav.max_area_mm2 > 100.0, "area {:?}", cav.max_area_mm2);
        assert!(cav.volume_mm3 > 1000.0, "volume {:?}", cav.volume_mm3);
        assert!(!cav.face_indices.is_empty());
    }

    #[test]
    fn enclosed_void_is_trapped() {
        let m = diff(&block(), &bore(6.0, 6.0, 14.0));
        let scan = scan_cavities(&m, LAYER_H, None);
        assert!(scan.complete);
        assert_eq!(scan.cavities.len(), 1, "got {:?}", scan.cavities);
        let cav = &scan.cavities[0];
        assert_eq!(cav.kind, CavityKind::Trapped);
        assert!(cav.vent_diameters_mm.is_empty());
        assert_eq!(cav.unsized_openings, 0);
    }

    #[test]
    fn cup_with_two_roof_vents_reports_two_sized_vents() {
        // Pocket open at the bed, plus two 4 mm channels from its roof to the top face.
        let mut m = diff(&block(), &bore(6.0, 0.0, 12.0));
        m = diff(&m, &bore_at(2.0, -3.0, 0.0, 11.0, 20.0));
        m = diff(&m, &bore_at(2.0, 3.0, 0.0, 11.0, 20.0));
        let scan = scan_cavities(&m, LAYER_H, None);
        assert!(scan.complete);
        assert_eq!(scan.cavities.len(), 1, "got {:?}", scan.cavities);
        let cav = &scan.cavities[0];
        assert_eq!(cav.kind, CavityKind::SuctionCup);
        assert_eq!(cav.vent_diameters_mm.len(), 2, "got {:?}", cav.vent_diameters_mm);
        assert_eq!(cav.sized_vent_count(MSLA_DRAIN_HOLE_MM), 2);
        assert_eq!(cav.sized_vent_count(SLS_DRAIN_HOLE_MM), 0);
    }

    #[test]
    fn cup_with_one_undersized_vent_reports_it() {
        let mut m = diff(&block(), &bore(6.0, 0.0, 12.0));
        m = diff(&m, &bore_at(1.0, 0.0, 0.0, 11.0, 20.0));
        let scan = scan_cavities(&m, LAYER_H, None);
        assert_eq!(scan.cavities.len(), 1, "got {:?}", scan.cavities);
        let cav = &scan.cavities[0];
        assert_eq!(cav.kind, CavityKind::SuctionCup);
        assert_eq!(cav.vent_diameters_mm.len(), 1, "got {:?}", cav.vent_diameters_mm);
        assert!(cav.vent_diameters_mm[0] < MSLA_DRAIN_HOLE_MM);
        assert_eq!(cav.sized_vent_count(MSLA_DRAIN_HOLE_MM), 0);
    }

    #[test]
    fn lateral_drain_keeps_one_cavity_and_marks_it_unsized() {
        // Enclosed void plus a horizontal channel from the void to the right face.
        let mut m = diff(&block(), &bore(6.0, 6.0, 14.0));
        let mut channel = make_box(20.0, 4.0, 4.0, 3);
        channel.translate(Vec3::new(10.0, 0.0, 10.0));
        m = diff(&m, &channel);
        let scan = scan_cavities(&m, LAYER_H, None);
        assert!(scan.complete);
        assert_eq!(scan.cavities.len(), 1, "got {:?}", scan.cavities);
        let cav = &scan.cavities[0];
        assert_eq!(cav.kind, CavityKind::Trapped);
        assert!(cav.vent_diameters_mm.is_empty(), "got {:?}", cav.vent_diameters_mm);
        assert_eq!(cav.unsized_openings, 1);
    }

    #[test]
    fn empty_mesh_scans_clean() {
        let scan = scan_cavities(&PolyMesh::new(), LAYER_H, None);
        assert!(scan.complete);
        assert!(scan.cavities.is_empty());
    }

    #[test]
    fn perforated_plate_stays_complete_and_reports_no_cavities() {
        use sculta_core::boolean::boolean_batch;

        let mut plate = make_box(120.0, 120.0, 6.0, 1);
        plate.translate(Vec3::new(0.0, 0.0, 3.0));
        let mut tools = Vec::new();
        for ix in 0..10 {
            for iy in 0..10 {
                let mut c = make_cylinder(2.5, 12.0, 16, 2);
                c.translate(Vec3::new(
                    -45.0 + ix as f64 * 10.0,
                    -45.0 + iy as f64 * 10.0,
                    3.0,
                ));
                tools.push(c);
            }
        }
        let m = boolean_batch(&plate, &tools, BoolOp::Difference, None, 9).expect("batch boolean");
        let scan = scan_cavities(&m, LAYER_H, None);
        assert!(scan.complete, "the pair budget must not run out on 100 holes");
        assert!(scan.cavities.is_empty(), "got {:?}", scan.cavities);
    }
}
