use sculta_core::export::{
    export_mesh_bytes, export_mesh_bytes_with_unit, validate_export_path, write_usda_bytes,
    write_usda_bytes_with_unit, write_usda_with_unit,
};
use sculta_core::{Material, PolyMesh, Scene, Unit};
use std::path::Path;

/// A 100 x 50 x 20 box centred on the origin.
fn slab() -> PolyMesh {
    sculta_core::primitives::make_box(100.0, 50.0, 20.0, 1)
}

fn text(bytes: Vec<u8>) -> String {
    String::from_utf8(bytes).expect("USDA is UTF-8 text")
}

/// The raw contents of the first `key = [ ... ]` array.
fn array(text: &str, key: &str) -> String {
    let start = text.find(key).unwrap_or_else(|| panic!("missing {key}")) + key.len();
    let rest = &text[start..];
    let open = rest.find('[').expect("array open");
    let close = rest[open..].find(']').expect("array close") + open;
    rest[open + 1..close].to_string()
}

/// Comma-separated scalar items (not tuples, whose commas are internal).
fn items(s: &str) -> Vec<&str> {
    s.split(',')
        .map(str::trim)
        .filter(|x| !x.is_empty())
        .collect()
}

#[test]
fn stage_declares_z_up_and_model_units() {
    let usda = text(write_usda_bytes_with_unit(&slab(), Unit::Millimeter).unwrap());
    assert!(usda.starts_with("#usda 1.0\n"), "{usda}");
    assert!(usda.contains("defaultPrim = \"Root\""), "{usda}");
    assert!(usda.contains("metersPerUnit = 0.001"), "{usda}");
    assert!(usda.contains("upAxis = \"Z\""), "{usda}");
    assert!(usda.contains("def Xform \"Root\" ("), "{usda}");
    assert!(usda.contains("kind = \"component\""), "{usda}");
    assert!(usda.contains("def Mesh \"sculta_mesh\""), "{usda}");
    assert!(
        usda.contains("uniform token subdivisionScheme = \"none\""),
        "{usda}"
    );
    assert!(
        usda.contains("uniform token orientation = \"rightHanded\""),
        "{usda}"
    );
    // Coordinates stay in model units: the 100 x 50 x 20 box spans +/-50, +/-25, +/-10.
    assert!(
        usda.contains("float3[] extent = [(-50, -25, -10), (50, 25, 10)]"),
        "{usda}"
    );
}

#[test]
fn every_face_is_triangulated_with_face_varying_normals() {
    let usda = text(write_usda_bytes(&slab()).unwrap());
    let counts = array(&usda, "int[] faceVertexCounts");
    let counts = items(&counts);
    assert_eq!(counts.len(), 12, "6 box quads -> 12 triangles");
    assert!(counts.iter().all(|c| *c == "3"), "{counts:?}");
    assert_eq!(items(&array(&usda, "int[] faceVertexIndices")).len(), 36);
    let normals = array(&usda, "normal3f[] normals");
    assert_eq!(normals.matches('(').count(), 36);
    assert!(usda.contains("interpolation = \"faceVarying\""), "{usda}");
    // A plain box carries no UVs, so no `primvars:st` array is written.
    assert!(!usda.contains("primvars:st"), "{usda}");
}

#[test]
fn materials_bind_and_partition_into_geom_subsets() {
    let mut mesh = slab();
    mesh.materials.push(Material::default());
    mesh.materials.push(Material {
        name: "accent".into(),
        color: [1.0, 0.0, 0.0, 1.0],
        metallic: 0.5,
        roughness: 0.2,
        ..Material::default()
    });
    for (i, f) in mesh.faces.iter_mut().enumerate() {
        f.mat_id = if i == 0 { 1 } else { 0 };
    }
    let usda = text(write_usda_bytes(&mesh).unwrap());
    assert!(usda.contains("def Scope \"Materials\""), "{usda}");
    assert!(usda.contains("def Material \"default\""), "{usda}");
    assert!(usda.contains("def Material \"accent\""), "{usda}");
    assert!(
        usda.contains("uniform token info:id = \"UsdPreviewSurface\""),
        "{usda}"
    );
    assert!(
        usda.contains("rel material:binding = </Root/Materials/accent>"),
        "{usda}"
    );
    assert!(
        usda.contains("uniform token family:materialBind:familyType = \"partition\""),
        "{usda}"
    );
    assert!(usda.contains("def GeomSubset \"accent_faces\""), "{usda}");
    assert!(usda.contains("def GeomSubset \"default_faces\""), "{usda}");
    assert!(
        usda.contains("uniform token elementType = \"face\""),
        "{usda}"
    );
    assert!(
        usda.contains("uniform token familyName = \"materialBind\""),
        "{usda}"
    );
    // The first quad's two triangles are the accent subset.
    let accent = usda
        .split("def GeomSubset \"accent_faces\"")
        .nth(1)
        .expect("accent subset");
    assert_eq!(items(&array(accent, "int[] indices")), ["0", "1"]);

    // A single material binds on the mesh itself and needs no subset partition.
    let mut single = slab();
    single.materials.push(Material {
        double_sided: true,
        ..Material::default()
    });
    let usda = text(write_usda_bytes(&single).unwrap());
    assert!(
        usda.contains("rel material:binding = </Root/Materials/default>"),
        "{usda}"
    );
    assert!(!usda.contains("GeomSubset"), "{usda}");
    assert!(usda.contains("uniform bool doubleSided = 1"), "{usda}");
}

#[test]
fn scene_exports_one_mesh_prim_per_named_part() {
    let mut scene = Scene::new();
    scene.set_part("base plate", slab()).unwrap();
    scene
        .set_part(
            "pin 2",
            sculta_core::primitives::make_box(10.0, 10.0, 30.0, 2),
        )
        .unwrap();
    let usda = text(scene.export_scene_bytes("usda").unwrap());
    assert!(usda.contains("def Mesh \"base_plate\""), "{usda}");
    assert!(usda.contains("def Mesh \"pin_2\""), "{usda}");
    assert_eq!(usda.matches("def Mesh ").count(), 2, "{usda}");
    assert!(usda.contains("metersPerUnit = 1"), "{usda}");
}

#[test]
fn non_finite_points_and_empty_meshes_are_rejected() {
    let mut mesh = slab();
    mesh.verts[0].x = f64::NAN;
    let err = write_usda_bytes(&mesh).unwrap_err();
    assert!(err.contains("non-finite"), "{err}");

    let mut empty = slab();
    empty.verts.clear();
    empty.faces.clear();
    let err = write_usda_bytes(&empty).unwrap_err();
    assert!(err.contains("empty mesh"), "{err}");
}

#[test]
fn usda_dispatches_by_extension_like_the_other_exporters() {
    let mesh = slab();
    assert_eq!(
        export_mesh_bytes(&mesh, "usda").unwrap(),
        export_mesh_bytes_with_unit(&mesh, "usda", Unit::Meter).unwrap()
    );
    assert_eq!(
        export_mesh_bytes(&mesh, "USDA").unwrap(),
        export_mesh_bytes(&mesh, ".usda").unwrap()
    );
    assert!(validate_export_path(Path::new("part.usda"), false).is_ok());
    assert!(validate_export_path(Path::new("scene.USDA"), true).is_ok());
    // `.usd` is still not written, and now points at the ASCII `.usda` spelling.
    let err = export_mesh_bytes(&mesh, "usd").unwrap_err();
    assert!(err.contains("Closest supported format is .usda"), "{err}");
}

#[test]
fn usda_writes_a_file() {
    let path = std::env::temp_dir().join(format!("sculta-usda-{}.usda", std::process::id()));
    write_usda_with_unit(&slab(), &path, Unit::Meter).unwrap();
    let written = std::fs::read_to_string(&path).expect("USDA file is text");
    assert!(written.starts_with("#usda 1.0\n"));
    assert!(written.ends_with("}\n"));
    let _ = std::fs::remove_file(path);
}
