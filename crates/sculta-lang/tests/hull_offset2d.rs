//! `hull(...)` / `part | hull()` and `offset2d(...)` through Sculta-Pipe (issue #354).

use sculta_core::{MeshInvariants, Scene};
use sculta_lang::{eval_script, Dialect};

fn eval_strict(script: &str) -> (Scene, sculta_core::Observation) {
    let mut s = Scene::new();
    s.strict_manifold = true;
    let obs = eval_script(&mut s, Dialect::Pipe, script)
        .unwrap_or_else(|e| panic!("script failed:\n{script}\nerr: {e}"));
    assert!(obs.ok, "expected ok observation, got: {}", obs.text);
    (s, obs)
}

#[test]
fn hull_call_on_parts_and_lists() {
    let (s, _) = eval_strict(
        r#"
a = box(1, 1, 1)
b = box(1, 1, 1, at=(2, 0, 0))
h = hull(a, b)
hl = hull([a, b])
"#,
    );
    for name in ["h", "hl"] {
        let m = s.get_part(name).unwrap();
        let inv = MeshInvariants::compute(m);
        assert!(inv.watertight, "{name}: {inv:?}");
        assert!((inv.volume - 3.0).abs() < 1e-9, "{name}: volume {}", inv.volume);
        let sz = m.aabb().size();
        assert!((sz.x - 3.0).abs() < 1e-9 && (sz.y - 1.0).abs() < 1e-9 && (sz.z - 1.0).abs() < 1e-9);
    }
}

#[test]
fn hull_pipe_op_and_point_list() {
    let (s, _) = eval_strict(
        r#"
p = box(2, 1, 1) | hull()
t = hull([(0, 0, 0), (1, 0, 0), (0, 1, 0), (0, 0, 1)])
"#,
    );
    let p = s.get_part("p").unwrap();
    assert!(MeshInvariants::compute(p).watertight);
    assert!((p.aabb().size().x - 2.0).abs() < 1e-9);

    let t = s.get_part("t").unwrap();
    let inv = MeshInvariants::compute(t);
    assert!(inv.watertight, "{inv:?}");
    assert!((inv.volume - 1.0 / 6.0).abs() < 1e-9, "volume {}", inv.volume);
}

#[test]
fn offset2d_feeds_extrude2d() {
    let (s, _) = eval_strict(
        r#"
o = offset2d([(0, 0), (2, 0), (2, 2), (0, 2)], 0.5)
e = extrude2d(o, 0, 1)
m = offset2d([(0, 0), (2, 0), (2, 2), (0, 2)], 0.5, join="miter")
em = extrude2d(m, 0, 1)
n = offset2d([(0, 0), (1, 0), (1, 1), (0, 1)], -0.1)
en = extrude2d(n, 0, 1)
"#,
    );
    let e = s.get_part("e").unwrap();
    let sz = e.aabb().size();
    assert!((sz.x - 3.0).abs() < 1e-9 && (sz.y - 3.0).abs() < 1e-9);
    let expected = 4.0 + 8.0 * 0.5 + std::f64::consts::PI * 0.25;
    let vol = MeshInvariants::compute(e).volume;
    assert!((vol - expected).abs() < 0.02, "round volume {vol} expected {expected}");

    assert!((MeshInvariants::compute(s.get_part("em").unwrap()).volume - 9.0).abs() < 1e-9);
    assert!((MeshInvariants::compute(s.get_part("en").unwrap()).volume - 0.64).abs() < 1e-9);
}

fn eval_err(src: &str) -> String {
    let mut s = Scene::new();
    match eval_script(&mut s, Dialect::Pipe, src) {
        Ok(_) => panic!("expected an error for: {src}"),
        Err(e) => e,
    }
}

#[test]
fn hull_and_offset2d_errors_are_named() {
    for src in [
        "h = hull()",
        "o = offset2d([(0, 0), (1, 0), (2, 0)], 0.1)",
        "o = offset2d([(0, 0), (1, 0), (1, 1)], 0.1, join=\"bevel\")",
    ] {
        let err = eval_err(src);
        let named = if src.contains("hull") { "hull" } else { "offset2d" };
        assert!(err.contains(named), "{src}: {err}");
    }
}
