//! `collider()` decomposes a concave part into convex `_convcolonly` hull parts.
use sculta_core::Scene;
use sculta_lang::{eval_script, Dialect};

#[test]
fn l_shaped_part_becomes_tight_convex_pieces() {
    let mut s = Scene::new();
    eval_script(
        &mut s,
        Dialect::Pipe,
        "wall = box(2, 2, 1) | cut(box(1, 1, 2), at=(0.5, 0.5, 0))\ncollider(\"wall\", n=2)",
    )
    .expect("collider must evaluate");
    let a = s.get_part("wall_0_convcolonly").expect("piece 0").signed_volume();
    let b = s.get_part("wall_1_convcolonly").expect("piece 1").signed_volume();
    assert!(a + b >= 3.0 - 1e-6 && a + b < 3.6, "covered volume {}", a + b);
}

#[test]
fn collider_needs_a_name_for_anonymous_meshes_and_a_sane_n() {
    let mut s = Scene::new();
    assert!(eval_script(&mut s, Dialect::Pipe, "collider(box(1,1,1))").is_err());
    assert!(eval_script(&mut s, Dialect::Pipe, "collider(box(1,1,1), name=\"b\", n=0)").is_err());
    eval_script(&mut s, Dialect::Pipe, "collider(box(1,1,1), name=\"b\", n=3)").unwrap();
    assert!(s.get_part("b_0_convcolonly").is_ok());
}
