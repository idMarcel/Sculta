//! Convex hull and 2D outline offset: the two sketch ops behind issue #354.

use sculta_core::curves::offset_outline_2d;
use sculta_core::hull::{convex_hull, convex_hull_meshes};
use sculta_core::math::Vec3;
use sculta_core::primitives::make_box;
use sculta_core::MeshInvariants;

fn poly_area(pts: &[(f64, f64)]) -> f64 {
    let n = pts.len();
    let mut a = 0.0;
    for i in 0..n {
        let (x0, y0) = pts[i];
        let (x1, y1) = pts[(i + 1) % n];
        a += x0 * y1 - x1 * y0;
    }
    0.5 * a
}

fn cube_corners() -> Vec<Vec3> {
    let mut pts = Vec::new();
    for &x in &[-1.0, 1.0] {
        for &y in &[-1.0, 1.0] {
            for &z in &[-1.0, 1.0] {
                pts.push(Vec3::new(x, y, z));
            }
        }
    }
    pts
}

#[test]
fn hull_of_cube_corners_is_the_cube() {
    let m = convex_hull(&cube_corners(), 1).unwrap();
    let inv = MeshInvariants::compute(&m);
    assert!(inv.watertight, "hull must be watertight: {inv:?}");
    assert_eq!(inv.non_manifold_edges, 0);
    assert_eq!(inv.boundary_edges, 0);
    assert!(inv.consistent_winding);
    assert!((inv.volume - 8.0).abs() < 1e-9, "volume {}", inv.volume);
    let sz = m.aabb().size();
    assert!((sz.x - 2.0).abs() < 1e-12 && (sz.y - 2.0).abs() < 1e-12 && (sz.z - 2.0).abs() < 1e-12);
}

#[test]
fn hull_skips_interior_and_duplicate_points() {
    let mut pts = cube_corners();
    pts.push(Vec3::ZERO);
    pts.push(Vec3::new(0.5, 0.25, -0.5));
    pts.push(Vec3::new(1.0, 1.0, 1.0)); // duplicate corner
    let m = convex_hull(&pts, 1).unwrap();
    let inv = MeshInvariants::compute(&m);
    assert!(inv.watertight && inv.non_manifold_edges == 0);
    assert!((inv.volume - 8.0).abs() < 1e-9, "volume {}", inv.volume);
}

#[test]
fn hull_of_meshes_uses_every_vertex() {
    let a = make_box(1.0, 1.0, 1.0, 1);
    let mut b = make_box(1.0, 1.0, 1.0, 2);
    b.translate(Vec3::new(2.0, 0.0, 0.0));
    let m = convex_hull_meshes(&[&a, &b], 3).unwrap();
    let inv = MeshInvariants::compute(&m);
    assert!(inv.watertight, "{inv:?}");
    assert!((inv.volume - 3.0).abs() < 1e-9, "volume {}", inv.volume);
    let sz = m.aabb().size();
    assert!((sz.x - 3.0).abs() < 1e-9 && (sz.y - 1.0).abs() < 1e-9 && (sz.z - 1.0).abs() < 1e-9);
}

#[test]
fn hull_of_sphere_samples_is_convex_and_closed() {
    let mut pts = Vec::new();
    for i in 0..32 {
        for j in 1..16 {
            let th = 2.0 * std::f64::consts::PI * i as f64 / 32.0;
            let ph = std::f64::consts::PI * j as f64 / 16.0;
            pts.push(Vec3::new(ph.sin() * th.cos(), ph.sin() * th.sin(), ph.cos()));
        }
    }
    pts.push(Vec3::ZERO);
    let m = convex_hull(&pts, 1).unwrap();
    let inv = MeshInvariants::compute(&m);
    assert!(inv.watertight && inv.non_manifold_edges == 0 && inv.boundary_edges == 0);
    assert!(inv.volume > 3.5 && inv.volume <= 4.18879 + 1e-6, "volume {}", inv.volume);
    // Every vertex sits on or behind every face plane: the result is convex.
    for fi in 0..m.faces.len() {
        let n = m.face_normal(fi);
        let p0 = m.verts[m.faces[fi].verts[0]];
        for &v in &m.verts {
            assert!(n.dot(v - p0) <= 1e-9, "vertex outside face {fi} plane");
        }
    }
}

#[test]
fn hull_rejects_degenerate_inputs_with_named_errors() {
    assert!(convex_hull(&[], 1).is_err());
    assert!(convex_hull(&[Vec3::ZERO, Vec3::X, Vec3::Y], 1).is_err());
    let line = [Vec3::ZERO, Vec3::X, Vec3::new(2.0, 0.0, 0.0), Vec3::new(3.0, 0.0, 0.0)];
    let err = convex_hull(&line, 1).unwrap_err();
    assert!(err.contains("hull"), "named error: {err}");
    let plane: Vec<Vec3> = [(0.0, 0.0, 0.0), (1.0, 0.0, 0.0), (0.0, 1.0, 0.0), (1.0, 1.0, 0.0), (0.5, 0.5, 0.0)]
        .into_iter()
        .map(|(x, y, z)| Vec3::new(x, y, z))
        .collect();
    let err = convex_hull(&plane, 1).unwrap_err();
    assert!(err.contains("hull"), "named error: {err}");
    let nan = [Vec3::ZERO, Vec3::X, Vec3::Y, Vec3::new(f64::NAN, 0.0, 0.0)];
    assert!(convex_hull(&nan, 1).is_err());
}

#[test]
fn offset_square_round_and_miter() {
    let sq = [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)];
    let round = offset_outline_2d(&sq, 0.1, 8, "round").unwrap();
    let expected = 1.0 + 4.0 * 0.1 + std::f64::consts::PI * 0.01;
    assert!(
        (poly_area(&round) - expected).abs() < 0.01,
        "round area {} expected {}",
        poly_area(&round),
        expected
    );

    let miter = offset_outline_2d(&sq, 0.1, 8, "miter").unwrap();
    assert_eq!(miter.len(), 4);
    assert!((poly_area(&miter) - 1.44).abs() < 1e-9, "miter area {}", poly_area(&miter));

    let inner = offset_outline_2d(&sq, -0.1, 8, "round").unwrap();
    assert_eq!(inner.len(), 4);
    assert!((poly_area(&inner) - 0.64).abs() < 1e-9, "inner area {}", poly_area(&inner));
}

#[test]
fn offset_preserves_clockwise_orientation() {
    let sq = [(0.0, 0.0), (0.0, 1.0), (1.0, 1.0), (1.0, 0.0)]; // clockwise
    let out = offset_outline_2d(&sq, 0.1, 8, "miter").unwrap();
    assert!(poly_area(&out) < 0.0, "clockwise input must stay clockwise");
    assert!((poly_area(&out).abs() - 1.44).abs() < 1e-9);
}

#[test]
fn offset_circle_grows_and_shrinks_uniformly() {
    let n = 64;
    let circle: Vec<(f64, f64)> = (0..n)
        .map(|i| {
            let a = 2.0 * std::f64::consts::PI * i as f64 / n as f64;
            (a.cos(), a.sin())
        })
        .collect();
    let out = offset_outline_2d(&circle, 0.25, 8, "round").unwrap();
    assert!((poly_area(&out) - std::f64::consts::PI * 1.25 * 1.25).abs() < 0.01);
    let inn = offset_outline_2d(&circle, -0.25, 8, "round").unwrap();
    assert!((poly_area(&inn) - std::f64::consts::PI * 0.75 * 0.75).abs() < 0.01);
}

#[test]
fn offset_rejects_bad_inputs_and_collapse() {
    assert!(offset_outline_2d(&[(0.0, 0.0), (1.0, 0.0)], 0.1, 8, "round").is_err());
    let err = offset_outline_2d(&[(0.0, 0.0), (1.0, 0.0), (2.0, 0.0)], 0.1, 8, "round").unwrap_err();
    assert!(err.contains("offset2d"), "named error: {err}");
    let bow = [(0.0, 0.0), (1.0, 1.0), (1.0, 0.0), (0.0, 1.0)];
    let err = offset_outline_2d(&bow, 0.1, 8, "round").unwrap_err();
    assert!(err.contains("offset2d"), "named error: {err}");
    let err = offset_outline_2d(&[(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)], -2.0, 8, "round")
        .unwrap_err();
    assert!(err.contains("offset2d"), "named error: {err}");
    assert!(offset_outline_2d(&[(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)], 0.1, 8, "bevel")
        .is_err());
}
