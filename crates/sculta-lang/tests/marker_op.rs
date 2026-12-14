//! `marker()` exports a named empty node in scene GLBs (Godot `Node3D`).
use sculta_core::Scene;
use sculta_lang::{eval_script, Dialect};

fn nodes(glb: &[u8]) -> Vec<serde_json::Value> {
    let n = u32::from_le_bytes([glb[12], glb[13], glb[14], glb[15]]) as usize;
    let root: serde_json::Value = serde_json::from_slice(&glb[20..20 + n]).unwrap();
    root["nodes"].as_array().unwrap().clone()
}

#[test]
fn marker_exports_as_empty_yup_node_in_meters() {
    let mut s = Scene::new();
    eval_script(
        &mut s,
        Dialect::Pipe,
        "units(\"cm\")\nbody = box(10, 10, 10)\nmarker(\"muzzle\", at=(100, 200, 300))",
    )
    .unwrap();
    let glb = s.export_scene_glb_bytes(true).unwrap();
    let ns = nodes(&glb);
    let m = ns.iter().find(|n| n["name"] == "muzzle").expect("marker node");
    assert!(m.get("mesh").is_none());
    // cm -> m (x1, y=z_up*0.01, z=-y*0.01)
    assert_eq!(m["translation"], serde_json::json!([1.0, 3.0, -2.0]));
}

#[test]
fn marker_rotation_is_converted_and_name_clash_is_rejected() {
    let mut s = Scene::new();
    eval_script(&mut s, Dialect::Pipe, "body = box(1, 1, 1)\nmarker(\"m\", rot=(0, 0, 90))").unwrap();
    let ns = nodes(&s.export_scene_glb_bytes(true).unwrap());
    let q = ns.iter().find(|n| n["name"] == "m").unwrap()["rotation"].as_array().unwrap().clone();
    // 90 deg about Z-up is 90 deg about glTF +Y: (0, sin45, 0, cos45)
    let v: Vec<f64> = q.iter().map(|x| x.as_f64().unwrap()).collect();
    assert!(v[0].abs() < 1e-6 && (v[1].abs() - 0.70710678).abs() < 1e-5 && v[2].abs() < 1e-6, "{v:?}");
    assert!(eval_script(&mut s, Dialect::Pipe, "marker(\"body\")").is_err());
}
