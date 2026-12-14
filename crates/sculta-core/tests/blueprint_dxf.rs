//! DXF R12 engineering-blueprint export (#338).
//!
//! The blueprint sheet is the same 1200x900 four-view layout as the SVG
//! blueprint, emitted as ASCII DXF R12 (AC1009) so CAM, laser and CAD
//! toolchains can consume it without an SVG conversion step.

use sculta_core::primitives::make_box;
use sculta_core::render::{
    render_blueprint_dxf_string, render_blueprint_dxf_string_with_unit, write_blueprint_dxf,
};
use sculta_core::scene::Scene;
use sculta_core::units::Unit;

fn sample_box() -> sculta_core::mesh::PolyMesh {
    make_box(2.0, 1.5, 0.75, 1)
}

#[test]
fn dxf_blueprint_is_ascii_r12_with_sections_and_entities() {
    let dxf = render_blueprint_dxf_string(&sample_box(), "flange").unwrap();
    assert!(dxf.starts_with("0\nSECTION\n2\nHEADER\n"), "missing DXF R12 header: {}", &dxf[..dxf.len().min(80)]);
    assert!(dxf.contains("$ACADVER\n1\nAC1009\n"), "DXF must declare R12 (AC1009)");
    assert!(dxf.contains("0\nSECTION\n2\nTABLES\n"), "missing TABLES section");
    assert!(dxf.contains("0\nSECTION\n2\nENTITIES\n"), "missing ENTITIES section");
    assert!(dxf.trim_end().ends_with("0\nEOF"), "DXF must end with an EOF marker");
    assert_eq!(
        dxf.matches("0\nSECTION").count(),
        dxf.matches("0\nENDSEC").count(),
        "every SECTION must be closed by an ENDSEC"
    );
    assert!(dxf.contains("0\nLINE\n"), "blueprint must contain LINE entities");
    assert!(dxf.contains("0\nTEXT\n"), "blueprint must contain TEXT entities");
    // ASCII only: DXF R12 has no unicode escape in the base format.
    assert!(dxf.is_ascii(), "DXF R12 output must be ASCII");
}

#[test]
fn dxf_blueprint_declares_the_engineering_layers() {
    let dxf = render_blueprint_dxf_string(&sample_box(), "flange").unwrap();
    for layer in ["OUTLINE", "DIM", "TEXT", "TITLE"] {
        assert!(
            dxf.contains(&format!("0\nLAYER\n2\n{layer}\n")),
            "missing {layer} layer table entry"
        );
        assert!(dxf.contains(&format!("8\n{layer}\n")), "no entity uses the {layer} layer");
    }
    assert!(dxf.contains("0\nLTYPE\n2\nCONTINUOUS\n"), "missing CONTINUOUS linetype");
}

#[test]
fn dxf_blueprint_header_units_follow_the_model_unit() {
    let cases = [
        (Unit::Meter, "6"),
        (Unit::Millimeter, "4"),
        (Unit::Centimeter, "5"),
        (Unit::Micrometer, "13"),
        (Unit::Inch, "1"),
        (Unit::Foot, "2"),
    ];
    for (unit, code) in cases {
        let dxf = render_blueprint_dxf_string_with_unit(&sample_box(), "part", unit).unwrap();
        assert!(
            dxf.contains(&format!("$INSUNITS\n70\n{code}\n")),
            "expected $INSUNITS {code} for {unit:?}"
        );
    }
    let mm = render_blueprint_dxf_string_with_unit(&sample_box(), "part", Unit::Millimeter).unwrap();
    assert!(mm.contains(" mm"), "dimension text should carry the mm unit symbol");
}

#[test]
fn dxf_blueprint_title_block_reports_size_volume_and_mesh_counts() {
    let dxf = render_blueprint_dxf_string(&sample_box(), "flange").unwrap();
    assert!(dxf.contains("flange"), "part title missing from title block");
    assert!(dxf.contains("SIZE: 2.000 x 1.500 x 0.750 m"), "missing size callout");
    assert!(dxf.contains("VOL:"), "missing volume callout");
    assert!(dxf.contains("GENUS:"), "missing genus callout");
    assert!(dxf.contains("MESH: V="), "missing mesh counts");
    assert!(dxf.contains("WATERTIGHT"), "missing watertightness callout");
}

#[test]
fn dxf_blueprint_is_deterministic_and_finite() {
    let a = render_blueprint_dxf_string(&sample_box(), "flange").unwrap();
    let b = render_blueprint_dxf_string(&sample_box(), "flange").unwrap();
    assert_eq!(a, b, "DXF export must be deterministic");
    let lower = a.to_ascii_lowercase();
    assert!(!lower.contains("nan") && !lower.contains("inf"), "non-finite number leaked into DXF");
}

#[test]
fn dxf_blueprint_sanitizes_multiline_titles() {
    let dxf = render_blueprint_dxf_string(&sample_box(), "two\nlines").unwrap();
    assert!(!dxf.contains("two\nlines"), "a newline would break the DXF group-code stream");
    assert!(dxf.contains("two lines"), "expected the title on one line");
}

#[test]
fn dxf_blueprint_rejects_empty_mesh() {
    let empty = sculta_core::mesh::PolyMesh::default();
    let err = render_blueprint_dxf_string(&empty, "empty").unwrap_err();
    assert!(err.contains("empty mesh"), "unexpected error: {err}");
}

#[test]
fn dxf_blueprint_scene_spans_all_parts() {
    let mut scene = Scene::new();
    scene.set_part("base", make_box(2.0, 2.0, 2.0, 1)).unwrap();
    scene.set_part("cap", make_box(1.0, 1.0, 1.0, 2)).unwrap();
    let dxf = scene.export_blueprint_dxf_scene_string().unwrap();
    assert!(dxf.contains("sculta_scene"), "expected scene title in DXF blueprint");
    assert!(dxf.contains("SIZE: 2.000 x 2.000 x 2.000 m"), "expected combined bbox in DXF blueprint");

    let tmp = std::env::temp_dir().join(format!("sculta_blueprint_dxf_{}.dxf", std::process::id()));
    scene.export_blueprint_dxf_scene(&tmp).unwrap();
    let disk = std::fs::read_to_string(&tmp).unwrap();
    let _ = std::fs::remove_file(&tmp);
    assert_eq!(disk, dxf, "disk and in-memory DXF blueprint must match");
}

#[test]
fn dxf_blueprint_write_matches_in_memory_render() {
    let mesh = sample_box();
    let expected = render_blueprint_dxf_string(&mesh, "flange").unwrap();
    let tmp = std::env::temp_dir().join(format!("sculta_blueprint_write_{}.dxf", std::process::id()));
    write_blueprint_dxf(&mesh, "flange", &tmp).unwrap();
    let disk = std::fs::read_to_string(&tmp).unwrap();
    let _ = std::fs::remove_file(&tmp);
    assert_eq!(disk, expected);
}
