//! OpenUSD ASCII (`.usda`) export.
//!
//! Writes a `Root` Xform with one `UsdGeomMesh` per part, `UsdPreviewSurface`
//! materials in `Root/Materials`, and a `GeomSubset` material partition per
//! multi-material mesh. Coordinates stay in model units and the stage declares
//! `metersPerUnit` and `upAxis = "Z"`.

use super::{gltf_material_dedup_key, srgb_rgba_to_linear, srgb_to_linear};
use crate::mesh::{Material, PolyMesh};
use crate::units::Unit;
use std::collections::{BTreeMap, HashMap};
use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::Path;

const ROOT_PRIM: &str = "Root";
const MATERIALS_SCOPE: &str = "Materials";

/// Coerce a part or material name into a USD identifier (`[A-Za-z_][A-Za-z0-9_]*`).
fn usd_identifier(name: &str) -> String {
    let mut out: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    if out.is_empty() {
        out.push_str("Item");
    }
    if out.as_bytes()[0].is_ascii_digit() {
        out.insert(0, '_');
    }
    out
}

/// Sanitize `base` and append a numeric suffix until it is unique in `used`.
fn unique_identifier(base: &str, used: &mut Vec<String>) -> String {
    let base = usd_identifier(base);
    if !used.iter().any(|n| n == &base) {
        used.push(base.clone());
        return base;
    }
    let mut i = 2;
    loop {
        let candidate = format!("{base}_{i}");
        if !used.iter().any(|n| n == &candidate) {
            used.push(candidate.clone());
            return candidate;
        }
        i += 1;
    }
}

/// Format an `f32` as a USD literal. Non-finite attribute values degrade to `0`.
fn num_f32(v: f32) -> String {
    if !v.is_finite() || v == 0.0 {
        "0".into()
    } else {
        format!("{v}")
    }
}

/// Format an `f64` as a USD literal.
fn num_f64(v: f64) -> String {
    if !v.is_finite() || v == 0.0 {
        "0".into()
    } else {
        format!("{v}")
    }
}

fn tuple3(v: [f32; 3]) -> String {
    format!("({}, {}, {})", num_f32(v[0]), num_f32(v[1]), num_f32(v[2]))
}

fn tuple2(v: [f32; 2]) -> String {
    format!("({}, {})", num_f32(v[0]), num_f32(v[1]))
}

/// Write `key = [ ... ]`, wrapping every `per_line` items, with an optional
/// `( interpolation = "..." )` metadata block.
fn array_block<I: Iterator<Item = String>>(
    out: &mut String,
    indent: &str,
    key: &str,
    items: I,
    per_line: usize,
    interpolation: Option<&str>,
) {
    out.push_str(indent);
    out.push_str(key);
    out.push_str(" = [");
    let mut n = 0usize;
    for item in items {
        if n == 0 {
            out.push('\n');
            out.push_str(indent);
            out.push_str("    ");
        } else if n % per_line == 0 {
            out.push_str(",\n");
            out.push_str(indent);
            out.push_str("    ");
        } else {
            out.push_str(", ");
        }
        out.push_str(&item);
        n += 1;
    }
    if n > 0 {
        out.push('\n');
        out.push_str(indent);
    }
    out.push(']');
    if let Some(interpolation) = interpolation {
        out.push_str(" (\n");
        out.push_str(indent);
        out.push_str("    interpolation = \"");
        out.push_str(interpolation);
        out.push_str("\"\n");
        out.push_str(indent);
        out.push_str(")\n");
    } else {
        out.push('\n');
    }
}

/// Triangulated mesh attributes ready to be written as one `UsdGeomMesh` prim.
struct UsdaMesh {
    name: String,
    points: Vec<[f32; 3]>,
    extent_min: [f32; 3],
    extent_max: [f32; 3],
    counts: Vec<usize>,
    indices: Vec<usize>,
    normals: Vec<[f32; 3]>,
    uvs: Option<Vec<[f32; 2]>>,
    /// Material id -> triangle indices, in ascending material-id order.
    subsets: BTreeMap<usize, Vec<usize>>,
    double_sided: bool,
}

/// Triangulate `mesh` and collect face-varying normals, UVs and material subsets.
///
/// `mat_paths` maps a face `mat_id` to its bound material prim path (empty when the
/// mesh has no materials).
fn build_mesh(
    name: &str,
    mesh: &PolyMesh,
    mat_paths: &[Option<String>],
) -> Result<UsdaMesh, String> {
    if mesh.verts.is_empty() || mesh.faces.is_empty() {
        return Err(format!("cannot export empty mesh '{name}' to USDA"));
    }
    let mut points = Vec::with_capacity(mesh.verts.len());
    let mut extent_min = [f32::INFINITY; 3];
    let mut extent_max = [f32::NEG_INFINITY; 3];
    for v in &mesh.verts {
        let p = v.to_f32_array();
        if !p.iter().all(|c| c.is_finite()) {
            return Err(format!(
                "cannot export non-finite vertex positions in '{name}' to USDA"
            ));
        }
        for a in 0..3 {
            extent_min[a] = extent_min[a].min(p[a]);
            extent_max[a] = extent_max[a].max(p[a]);
        }
        points.push(p);
    }

    let (corner_normals, corner_offsets) = mesh.compute_corner_normals_flat();
    let any_uvs = mesh
        .faces
        .iter()
        .any(|f| !f.uvs.is_empty() && f.uvs.len() == f.verts.len());
    let mut counts = Vec::new();
    let mut indices = Vec::new();
    let mut normals = Vec::new();
    let mut uvs = any_uvs.then(Vec::new);
    let mut subsets: BTreeMap<usize, Vec<usize>> = BTreeMap::new();

    for (fi, f) in mesh.faces.iter().enumerate() {
        let cn = &corner_normals[corner_offsets[fi]..corner_offsets[fi + 1]];
        let has_uvs = !f.uvs.is_empty() && f.uvs.len() == f.verts.len();
        for tri in mesh.triangulate_face_corners(fi) {
            let tri_index = counts.len();
            for ci in tri {
                indices.push(f.verts[ci]);
                normals.push(cn[ci].to_f32_array());
                if let Some(uvs) = uvs.as_mut() {
                    let uv = if has_uvs { f.uvs[ci] } else { [0.0, 0.0] };
                    uvs.push([
                        if uv[0].is_finite() { uv[0] } else { 0.0 },
                        if uv[1].is_finite() { uv[1] } else { 0.0 },
                    ]);
                }
            }
            counts.push(3);
            if !mat_paths.is_empty() {
                let gid = (f.mat_id as usize).min(mat_paths.len() - 1);
                subsets.entry(gid).or_default().push(tri_index);
            }
        }
    }

    let double_sided = mesh.materials.iter().any(|m| m.double_sided)
        && mesh.faces.iter().any(|f| {
            mesh.materials
                .get(f.mat_id as usize)
                .is_some_and(|m| m.double_sided)
        });

    Ok(UsdaMesh {
        name: usd_identifier(name),
        points,
        extent_min,
        extent_max,
        counts,
        indices,
        normals,
        uvs,
        subsets,
        double_sided,
    })
}

/// Write one `UsdGeomMesh` prim at `indent`.
fn write_mesh(out: &mut String, mesh: &UsdaMesh, mat_paths: &[Option<String>], indent: &str) {
    let inner = format!("{indent}    ");
    out.push_str(&format!("{indent}def Mesh \"{}\"\n{indent}{{\n", mesh.name));
    out.push_str(&format!(
        "{inner}uniform token subdivisionScheme = \"none\"\n"
    ));
    out.push_str(&format!(
        "{inner}uniform token orientation = \"rightHanded\"\n"
    ));
    if mesh.double_sided {
        out.push_str(&format!("{inner}uniform bool doubleSided = 1\n"));
    }
    out.push_str(&format!(
        "{inner}float3[] extent = [({}, {}, {}), ({}, {}, {})]\n",
        num_f32(mesh.extent_min[0]),
        num_f32(mesh.extent_min[1]),
        num_f32(mesh.extent_min[2]),
        num_f32(mesh.extent_max[0]),
        num_f32(mesh.extent_max[1]),
        num_f32(mesh.extent_max[2]),
    ));
    array_block(
        out,
        &inner,
        "point3f[] points",
        mesh.points.iter().map(|p| tuple3(*p)),
        4,
        None,
    );
    array_block(
        out,
        &inner,
        "int[] faceVertexCounts",
        mesh.counts.iter().map(|c| c.to_string()),
        12,
        None,
    );
    array_block(
        out,
        &inner,
        "int[] faceVertexIndices",
        mesh.indices.iter().map(|i| i.to_string()),
        12,
        None,
    );
    array_block(
        out,
        &inner,
        "normal3f[] normals",
        mesh.normals.iter().map(|n| tuple3(*n)),
        4,
        Some("faceVarying"),
    );
    if let Some(uvs) = &mesh.uvs {
        array_block(
            out,
            &inner,
            "texCoord2f[] primvars:st",
            uvs.iter().map(|uv| tuple2(*uv)),
            4,
            Some("faceVarying"),
        );
    }

    let used: Vec<(usize, &str)> = mesh
        .subsets
        .keys()
        .filter_map(|gid| {
            mat_paths
                .get(*gid)
                .and_then(|p| p.as_deref())
                .map(|p| (*gid, p))
        })
        .collect();
    if used.len() == 1 {
        out.push_str(&format!("{inner}rel material:binding = {}\n", used[0].1));
    } else if used.len() > 1 {
        out.push_str(&format!(
            "{inner}uniform token family:materialBind:familyType = \"partition\"\n"
        ));
        for (gid, path) in used {
            let prim = path
                .trim_end_matches('>')
                .rsplit('/')
                .next()
                .unwrap_or("material");
            out.push_str(&format!(
                "{inner}def GeomSubset \"{prim}_faces\"\n{inner}{{\n"
            ));
            out.push_str(&format!(
                "{inner}    uniform token elementType = \"face\"\n"
            ));
            out.push_str(&format!(
                "{inner}    uniform token familyName = \"materialBind\"\n"
            ));
            let indices = mesh.subsets.get(&gid).map(Vec::as_slice).unwrap_or(&[]);
            array_block(
                out,
                &format!("{inner}    "),
                "int[] indices",
                indices.iter().map(|i| i.to_string()),
                12,
                None,
            );
            out.push_str(&format!("{inner}    rel material:binding = {path}\n"));
            out.push_str(&format!("{inner}}}\n"));
        }
    }
    out.push_str(&format!("{indent}}}\n"));
}

/// Write one `UsdPreviewSurface` material prim.
fn write_material(out: &mut String, prim_name: &str, mat: &Material) {
    let color = srgb_rgba_to_linear(mat.color);
    let strength = mat.emissive_strength.max(0.0);
    let emissive = [
        srgb_to_linear(mat.emissive[0]) * strength,
        srgb_to_linear(mat.emissive[1]) * strength,
        srgb_to_linear(mat.emissive[2]) * strength,
    ];
    out.push_str(&format!(
        "        def Material \"{prim_name}\"\n        {{\n"
    ));
    out.push_str(&format!(
        "            token outputs:surface.connect = </{ROOT_PRIM}/{MATERIALS_SCOPE}/{prim_name}/PreviewSurface.outputs:surface>\n\n"
    ));
    out.push_str("            def Shader \"PreviewSurface\"\n            {\n");
    out.push_str("                uniform token info:id = \"UsdPreviewSurface\"\n");
    out.push_str(&format!(
        "                color3f inputs:diffuseColor = {}\n",
        tuple3([color[0], color[1], color[2]])
    ));
    out.push_str(&format!(
        "                float inputs:metallic = {}\n",
        num_f32(mat.metallic.clamp(0.0, 1.0))
    ));
    out.push_str(&format!(
        "                float inputs:roughness = {}\n",
        num_f32(mat.roughness.clamp(0.0, 1.0))
    ));
    out.push_str(&format!(
        "                float inputs:opacity = {}\n",
        num_f32(color[3])
    ));
    if (mat.ior - 1.5).abs() > 1e-4 {
        out.push_str(&format!(
            "                float inputs:ior = {}\n",
            num_f32(mat.ior.clamp(1.0, 3.0))
        ));
    }
    out.push_str(&format!(
        "                color3f inputs:emissiveColor = {}\n",
        tuple3(emissive)
    ));
    out.push_str("                token outputs:surface\n");
    out.push_str("            }\n");
    out.push_str("        }\n");
}

/// Export named parts to OpenUSD ASCII (`.usda`) bytes, declaring `unit` as `metersPerUnit`.
///
/// Part and material names are sanitized to USD identifiers and deduplicated, triangles
/// keep the Sculta winding, normals and UVs are face-varying, and a mesh with more than
/// one material gets a `GeomSubset` partition per material.
pub fn write_scene_usda_bytes_with_unit(
    parts: &[(&str, &PolyMesh)],
    unit: Unit,
) -> Result<Vec<u8>, String> {
    if parts.is_empty() {
        return Err("cannot export empty scene to USDA".into());
    }

    struct Entry {
        prim_name: String,
        material: Material,
    }
    let mut materials: Vec<Entry> = Vec::new();
    let mut material_index: HashMap<String, usize> = HashMap::new();
    let mut used_material_names: Vec<String> = Vec::new();
    let mut part_mat_paths: Vec<Vec<Option<String>>> = Vec::with_capacity(parts.len());
    for (_, mesh) in parts {
        let mut paths = Vec::with_capacity(mesh.materials.len());
        for mat in &mesh.materials {
            let key = gltf_material_dedup_key(mat);
            let idx = match material_index.get(&key) {
                Some(&i) => i,
                None => {
                    let prim_name = unique_identifier(&mat.name, &mut used_material_names);
                    materials.push(Entry {
                        prim_name,
                        material: mat.clone(),
                    });
                    let i = materials.len() - 1;
                    material_index.insert(key, i);
                    i
                }
            };
            paths.push(Some(format!(
                "</{ROOT_PRIM}/{MATERIALS_SCOPE}/{}>",
                materials[idx].prim_name
            )));
        }
        part_mat_paths.push(paths);
    }

    let mut used_part_names: Vec<String> = Vec::new();
    let mut meshes = Vec::with_capacity(parts.len());
    for (i, (name, mesh)) in parts.iter().enumerate() {
        let prim_name = unique_identifier(name, &mut used_part_names);
        meshes.push(build_mesh(&prim_name, mesh, &part_mat_paths[i])?);
    }

    let mut out = String::new();
    out.push_str("#usda 1.0\n(\n");
    out.push_str(&format!("    defaultPrim = \"{ROOT_PRIM}\"\n"));
    out.push_str("    doc = \"Exported by sculta-core 0.4\"\n");
    out.push_str(&format!(
        "    metersPerUnit = {}\n",
        num_f64(unit.meters_per_unit())
    ));
    out.push_str("    upAxis = \"Z\"\n");
    out.push_str(")\n\n");
    out.push_str(&format!(
        "def Xform \"{ROOT_PRIM}\" (\n    kind = \"component\"\n)\n{{\n"
    ));
    if !materials.is_empty() {
        out.push_str(&format!("    def Scope \"{MATERIALS_SCOPE}\"\n    {{\n"));
        for m in &materials {
            write_material(&mut out, &m.prim_name, &m.material);
        }
        out.push_str("    }\n\n");
    }
    for (i, mesh) in meshes.iter().enumerate() {
        write_mesh(&mut out, mesh, &part_mat_paths[i], "    ");
        out.push('\n');
    }
    out.pop();
    out.push_str("}\n");
    Ok(out.into_bytes())
}

/// Export one mesh to OpenUSD ASCII (`.usda`) bytes.
pub fn write_usda_bytes(mesh: &PolyMesh) -> Result<Vec<u8>, String> {
    write_usda_bytes_with_unit(mesh, Unit::Meter)
}

/// Export one mesh to OpenUSD ASCII (`.usda`) bytes declaring `unit`.
pub fn write_usda_bytes_with_unit(mesh: &PolyMesh, unit: Unit) -> Result<Vec<u8>, String> {
    write_scene_usda_bytes_with_unit(&[("sculta_mesh", mesh)], unit)
}

fn write_usda_file(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let f = File::create(path).map_err(|e| format!("create {}: {e}", path.display()))?;
    let mut w = BufWriter::new(f);
    w.write_all(bytes).map_err(|e| e.to_string())?;
    w.flush().map_err(|e| e.to_string())
}

/// Export a mesh to an OpenUSD ASCII `.usda` file, treating model coordinates as metres.
pub fn write_usda(mesh: &PolyMesh, path: &Path) -> Result<(), String> {
    write_usda_with_unit(mesh, path, Unit::Meter)
}

/// Export a mesh to an OpenUSD ASCII `.usda` file declaring `unit`.
pub fn write_usda_with_unit(mesh: &PolyMesh, path: &Path, unit: Unit) -> Result<(), String> {
    let bytes = write_usda_bytes_with_unit(mesh, unit)?;
    write_usda_file(path, &bytes)
}
