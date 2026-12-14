//! `scale` and `target_height` resize a model to game units before the pivot is applied.

use sculta_core::primitives::make_box;
use sculta_gamedev::{compile_game_mesh, CompileOptions, GameEngine};

fn opts() -> CompileOptions {
    let mut o = CompileOptions::for_engine(GameEngine::Godot, "scaled");
    o.collider = None;
    o
}

#[test]
fn scale_multiplies_extent() {
    let mesh = make_box(2.0, 2.0, 4.0, 0);
    let base = compile_game_mesh(&mesh, &opts()).expect("compile").report.lod0_extent;
    let mut o = opts();
    o.scale = 0.5;
    let half = compile_game_mesh(&mesh, &o).expect("compile").report.lod0_extent;
    assert!((half / base - 0.5).abs() < 1e-9, "{half} vs {base}");
}

#[test]
fn target_height_fits_the_z_extent() {
    let mesh = make_box(2.0, 2.0, 4.0, 0);
    let mut o = opts();
    o.target_height = Some(2.0); // half the Z height, so the whole box halves
    let fitted = compile_game_mesh(&mesh, &o).expect("compile").report.lod0_extent;
    let base = compile_game_mesh(&mesh, &opts()).expect("compile").report.lod0_extent;
    assert!((fitted / base - 0.5).abs() < 1e-9);
}

#[test]
fn rejects_bad_scale() {
    let mesh = make_box(1.0, 1.0, 1.0, 0);
    let mut o = opts();
    o.scale = -1.0;
    assert!(compile_game_mesh(&mesh, &o).is_err());
}
