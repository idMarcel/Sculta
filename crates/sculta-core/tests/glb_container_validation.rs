use sculta_core::import::read_glb_bytes;
use serde_json::{json, Value};

fn triangle_doc_and_bin() -> (Value, Vec<u8>) {
    let doc = json!({
        "asset": {"version": "2.0"},
        "scene": 0,
        "scenes": [{"nodes": [0]}],
        "nodes": [{"mesh": 0}],
        "meshes": [{"primitives": [{"attributes": {"POSITION": 0}, "indices": 1}]}],
        "accessors": [
            {"bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3"},
            {"bufferView": 1, "componentType": 5123, "count": 3, "type": "SCALAR"}
        ],
        "bufferViews": [
            {"buffer": 0, "byteOffset": 0, "byteLength": 36},
            {"buffer": 0, "byteOffset": 36, "byteLength": 6}
        ],
        "buffers": [{"byteLength": 42}]
    });
    let mut bin = Vec::new();
    for value in [0.0f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0] {
        bin.extend_from_slice(&value.to_le_bytes());
    }
    for value in [0u16, 1, 2] {
        bin.extend_from_slice(&value.to_le_bytes());
    }
    while bin.len() % 4 != 0 {
        bin.push(0);
    }
    (doc, bin)
}

fn triangle_glb() -> Vec<u8> {
    let (doc, bin) = triangle_doc_and_bin();
    assemble_glb(&doc, &bin)
}

fn assemble_glb(doc: &Value, bin: &[u8]) -> Vec<u8> {
    let mut json = serde_json::to_vec(doc).expect("serialize glTF JSON");
    while json.len() % 4 != 0 {
        json.push(b' ');
    }
    let total = 12 + 8 + json.len() + 8 + bin.len();
    let mut out = Vec::with_capacity(total);
    out.extend_from_slice(b"glTF");
    out.extend_from_slice(&2u32.to_le_bytes());
    out.extend_from_slice(&u32::try_from(total).expect("GLB length").to_le_bytes());
    out.extend_from_slice(
        &u32::try_from(json.len())
            .expect("JSON length")
            .to_le_bytes(),
    );
    out.extend_from_slice(b"JSON");
    out.extend_from_slice(&json);
    out.extend_from_slice(&u32::try_from(bin.len()).expect("BIN length").to_le_bytes());
    out.extend_from_slice(b"BIN\0");
    out.extend_from_slice(bin);
    out
}

fn set_declared_len(bytes: &mut [u8], len: u32) {
    bytes[8..12].copy_from_slice(&len.to_le_bytes());
}

#[test]
fn valid_triangle_glb_is_the_control() {
    let mesh = read_glb_bytes(&triangle_glb()).expect("valid control GLB");
    assert_eq!(mesh.faces.len(), 1);
}

#[test]
fn rejects_declared_length_smaller_than_file() {
    let mut bytes = triangle_glb();
    let actual = bytes.len() as u32;
    set_declared_len(&mut bytes, actual - 4);
    let error = read_glb_bytes(&bytes).expect_err("truncated declared length must be rejected");
    assert!(error.contains("length"), "{error}");
}

#[test]
fn rejects_declared_length_larger_than_file() {
    let mut bytes = triangle_glb();
    let actual = bytes.len() as u32;
    set_declared_len(&mut bytes, actual + 4);
    let error = read_glb_bytes(&bytes).expect_err("oversized declared length must be rejected");
    assert!(error.contains("length"), "{error}");
}

#[test]
fn rejects_trailing_bytes_outside_chunks() {
    let mut bytes = triangle_glb();
    bytes.extend_from_slice(&[0, 0, 0]);
    let len = bytes.len() as u32;
    set_declared_len(&mut bytes, len);
    let error = read_glb_bytes(&bytes).expect_err("trailing partial chunk header must be rejected");
    assert!(error.contains("trailing"), "{error}");
}

#[test]
fn rejects_non_scalar_index_accessor() {
    let (mut doc, bin) = triangle_doc_and_bin();
    doc["accessors"][1]["type"] = json!("VEC2");
    let error = read_glb_bytes(&assemble_glb(&doc, &bin))
        .expect_err("a VEC2 index accessor must not be read as packed scalars");
    assert!(error.contains("SCALAR"), "{error}");
}

#[test]
fn rejects_non_vec3_position_accessor() {
    let (mut doc, bin) = triangle_doc_and_bin();
    doc["accessors"][0]["type"] = json!("VEC4");
    let error = read_glb_bytes(&assemble_glb(&doc, &bin))
        .expect_err("a VEC4 POSITION accessor must not be read as VEC3");
    assert!(error.contains("VEC3"), "{error}");
}

#[test]
fn rejects_triangle_index_count_not_divisible_by_three() {
    let (mut doc, mut bin) = triangle_doc_and_bin();
    doc["accessors"][1]["count"] = json!(4);
    doc["bufferViews"][1]["byteLength"] = json!(8);
    doc["buffers"][0]["byteLength"] = json!(44);
    bin.extend_from_slice(&0u16.to_le_bytes());
    while bin.len() % 4 != 0 {
        bin.push(0);
    }
    let error = read_glb_bytes(&assemble_glb(&doc, &bin))
        .expect_err("a partial triangle must not be silently dropped");
    assert!(error.contains("multiple of 3"), "{error}");
}

#[test]
fn rejects_non_indexed_triangle_with_partial_vertex_triplet() {
    let (mut doc, bin) = triangle_doc_and_bin();
    doc["meshes"][0]["primitives"][0]
        .as_object_mut()
        .expect("primitive")
        .remove("indices");
    doc["accessors"][0]["count"] = json!(4);
    doc["bufferViews"][0]["byteLength"] = json!(48);
    doc["buffers"][0]["byteLength"] = json!(54);
    let mut bin = bin;
    bin.extend_from_slice(&[0.0f32, 0.0, 0.0].map(f32::to_le_bytes).concat());
    while bin.len() % 4 != 0 {
        bin.push(0);
    }
    let error = read_glb_bytes(&assemble_glb(&doc, &bin))
        .expect_err("a partial non-indexed triangle must not be silently dropped");
    assert!(error.contains("multiple of 3"), "{error}");
}

fn assemble_glb_chunks(chunks: &[(u32, Vec<u8>)]) -> Vec<u8> {
    let total = 12 + chunks.iter().map(|(_, data)| 8 + data.len()).sum::<usize>();
    let mut out = Vec::with_capacity(total);
    out.extend_from_slice(b"glTF");
    out.extend_from_slice(&2u32.to_le_bytes());
    out.extend_from_slice(&u32::try_from(total).expect("GLB length").to_le_bytes());
    for (kind, data) in chunks {
        out.extend_from_slice(
            &u32::try_from(data.len())
                .expect("chunk length")
                .to_le_bytes(),
        );
        out.extend_from_slice(&kind.to_le_bytes());
        out.extend_from_slice(data);
    }
    out
}

fn triangle_chunks() -> (Vec<u8>, Vec<u8>) {
    let (doc, bin) = triangle_doc_and_bin();
    let mut json = serde_json::to_vec(&doc).expect("serialize glTF JSON");
    while json.len() % 4 != 0 {
        json.push(b' ');
    }
    (json, bin)
}

#[test]
fn rejects_position_accessor_past_buffer_view_length() {
    let (mut doc, bin) = triangle_doc_and_bin();
    doc["bufferViews"][0]["byteLength"] = json!(12);
    let error = read_glb_bytes(&assemble_glb(&doc, &bin))
        .expect_err("POSITION must not read beyond its declared bufferView");
    assert!(
        error.contains("POSITION buffer slice out of bounds"),
        "{error}"
    );
}

#[test]
fn rejects_index_accessor_past_buffer_view_length() {
    let (mut doc, bin) = triangle_doc_and_bin();
    doc["bufferViews"][1]["byteLength"] = json!(2);
    let error = read_glb_bytes(&assemble_glb(&doc, &bin))
        .expect_err("indices must not read beyond their declared bufferView");
    assert!(error.contains("indices buffer out of bounds"), "{error}");
}

#[test]
fn rejects_duplicate_json_chunk() {
    let (json, bin) = triangle_chunks();
    let error = read_glb_bytes(&assemble_glb_chunks(&[
        (0x4E4F_534A, json.clone()),
        (0x004E_4942, bin),
        (0x4E4F_534A, json),
    ]))
    .expect_err("duplicate JSON chunks are ambiguous");
    assert!(error.contains("duplicate JSON"), "{error}");
}

#[test]
fn rejects_duplicate_bin_chunk() {
    let (json, bin) = triangle_chunks();
    let error = read_glb_bytes(&assemble_glb_chunks(&[
        (0x4E4F_534A, json),
        (0x004E_4942, bin.clone()),
        (0x004E_4942, bin),
    ]))
    .expect_err("duplicate BIN chunks are ambiguous");
    assert!(error.contains("duplicate BIN"), "{error}");
}

#[test]
fn rejects_bin_chunk_before_json() {
    let (json, bin) = triangle_chunks();
    let error = read_glb_bytes(&assemble_glb_chunks(&[
        (0x004E_4942, bin),
        (0x4E4F_534A, json),
    ]))
    .expect_err("GLB requires JSON as the first chunk");
    assert!(error.contains("JSON chunk must be first"), "{error}");
}

#[test]
fn rejects_vertex_budget_after_instances_are_welded() {
    const POSITIONS: usize = 200_001; // Three translated instances exceed 600,000 vertices.
    let mut bin = Vec::with_capacity(POSITIONS * 12 + 8);
    for i in 0..POSITIONS {
        bin.extend_from_slice(&(i as f32).to_le_bytes());
        bin.extend_from_slice(&[0.0f32, 0.0].map(f32::to_le_bytes).concat());
    }
    let index_offset = bin.len();
    bin.extend_from_slice(&[0u16, 0, 0].map(u16::to_le_bytes).concat());
    while bin.len() % 4 != 0 {
        bin.push(0);
    }
    let doc = json!({
        "asset": {"version": "2.0"},
        "scene": 0,
        "scenes": [{"nodes": [0, 1, 2]}],
        "nodes": [
            {"mesh": 0, "translation": [0.0, 0.0, 0.0]},
            {"mesh": 0, "translation": [1000000.0, 0.0, 0.0]},
            {"mesh": 0, "translation": [2000000.0, 0.0, 0.0]}
        ],
        "meshes": [{"primitives": [{"attributes": {"POSITION": 0}, "indices": 1}]}],
        "accessors": [
            {"bufferView": 0, "componentType": 5126, "count": POSITIONS, "type": "VEC3"},
            {"bufferView": 1, "componentType": 5123, "count": 3, "type": "SCALAR"}
        ],
        "bufferViews": [
            {"buffer": 0, "byteOffset": 0, "byteLength": POSITIONS * 12},
            {"buffer": 0, "byteOffset": index_offset, "byteLength": 6}
        ],
        "buffers": [{"byteLength": bin.len()}]
    });
    let error = read_glb_bytes(&assemble_glb(&doc, &bin))
        .expect_err("degenerate faces must not bypass the welded vertex budget");
    assert!(error.contains("vertex budget"), "{error}");
}
