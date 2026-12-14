//! `hull()` builds a convex collision proxy usable as a Godot `_convcolonly` part.
use sculta_core::Scene;
use sculta_lang::{eval_script, Dialect};

#[test]
fn hull_of_a_notched_box_is_the_full_box() {
    let mut s = Scene::new();
    eval_script(
        &mut s,
        Dialect::Pipe,
        "_b = box(2, 2, 2)\n_n = box(1, 1, 1)\nprop_convcolonly = _b | cut(_n, at=(1, 0, 0)) | hull()",
    )
    .expect("hull must evaluate");
    let m = s.get_part("prop_convcolonly").expect("part");
    assert!((m.signed_volume() - 8.0).abs() < 1e-9, "vol {}", m.signed_volume());
    assert_eq!(m.faces.len(), 6, "box hull merges coplanar triangles into 6 quads");
}

#[test]
fn hull_rejects_flat_input() {
    let mut s = Scene::new();
    let e = eval_script(&mut s, Dialect::Pipe, "p = box(1, 1, 0.0001) | scale(1,1,0) | hull()");
    assert!(e.is_err());
}
