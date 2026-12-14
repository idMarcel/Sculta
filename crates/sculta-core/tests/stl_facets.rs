use sculta_core::import::read_stl_bytes;

#[test]
fn export_binary_stl_normals_match_each_triangle_of_nonplanar_quads() {
    use sculta_core::math::Vec3;
    let cube = sculta_core::primitives::make_box(1., 1., 1., 1);
    let rounded = sculta_core::ops::subsurf_catmull_clark(&cube, 1, 2);
    let bytes = sculta_core::export::write_stl_binary_bytes(&rounded).unwrap();
    let count = u32::from_le_bytes(bytes[80..84].try_into().unwrap()) as usize;
    assert_eq!(count, 48);
    assert_eq!(bytes.len(), 84 + count * 50);
    for facet in bytes[84..].chunks_exact(50) {
        let [normal, a, b, c] = [0, 12, 24, 36].map(|start| {
            Vec3::from_array([start, start + 4, start + 8].map(|i| {
                f64::from(f32::from_le_bytes(facet[i..i + 4].try_into().unwrap()))
            }))
        });
        let expected = (b - a).cross(c - a).normalized();
        assert!((normal - expected).len() < 1e-6, "{normal:?} vs {expected:?}");
    }
}

#[test]
fn ascii_stl_does_not_join_vertices_across_facets() {
    let input = b"solid demo\nfacet normal 0 0 1\nouter loop\nvertex 0 0 0\nvertex 1 0 0\nendloop\nendfacet\nfacet normal 0 0 1\nouter loop\nvertex 0 1 0\nendloop\nendfacet\nendsolid demo";
    assert_eq!(
        read_stl_bytes(input).unwrap_err(),
        "ASCII STL facet must contain three vertices"
    );
}

#[test]
fn ascii_stl_ignores_triangles_with_repeated_vertices_like_binary_stl() {
    let input = b"solid demo\nfacet normal 0 0 1\nouter loop\nvertex 0 0 0\nvertex 0 0 0\nvertex 1 0 0\nendloop\nendfacet\nfacet normal 0 0 1\nouter loop\nvertex 0 0 0\nvertex 1 0 0\nvertex 0 1 0\nendloop\nendfacet\nendsolid demo";
    assert_eq!(read_stl_bytes(input).unwrap().faces.len(), 1);
}

#[test]
fn ascii_stl_accepts_mixed_case_keywords_and_welds_shared_edges() {
    let input = b"solid tile\nFACET normal 0 0 1\nouter loop\nVertex 0 0 0\nvertex 1 0 0\nVERTEX 0 1 0\nendloop\nendfacet\nfacet normal 0 0 1\nouter loop\nvertex 1 0 0\nvertex 1 1 0\nvertex 0 1 0\nendloop\nENDFACET\nendsolid tile";
    let mesh = read_stl_bytes(input).unwrap();
    assert_eq!((mesh.faces.len(), mesh.verts.len()), (2, 4));
}

#[test]
fn ascii_stl_rejects_misplaced_or_incomplete_facets_even_after_a_valid_face() {
    let valid = "facet normal 0 0 1\nouter loop\nvertex 0 0 0\nvertex 1 0 0\nvertex 0 1 0\nendloop\nendfacet\n";
    for tail in [
        "endfacet",
        "vertex 1 2 3",
        "facet normal 0 0 1\nfacet normal 0 0 1",
        "facet normal 0 0 1\nvertex 0 0 0\nendsolid tile",
        "facet normal 0 0 1\nvertex 0 0 0\nvertex 1 0 0\nvertex 0 1 0",
        "facet normal 0 0 1\nvertex 0 0 0\nvertex 1 0 0\nvertex 0 1 0\nvertex 1 1 1\nendfacet",
    ] {
        let input = format!("solid tile\n{valid}{tail}");
        let error = read_stl_bytes(input.as_bytes()).unwrap_err();
        assert!(error.contains("facet"), "{tail}: {error}");
    }
}
