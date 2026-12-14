use sculta_core::import::read_obj_bytes;

#[test]
fn imports_face_records_with_inline_comments() {
    let obj = b"# triangle\nv 0 0 0\nv 1 0 0 # right\nv 0 1 0\nf -3 -2 -1 # face\n";
    let mesh = read_obj_bytes(obj).expect("import OBJ");
    assert_eq!(mesh.verts.len(), 3);
    assert_eq!(mesh.faces.len(), 1);
}

#[test]
fn imports_continued_obj_records_as_one_face() {
    let obj = b"v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0 # corner \\\n\
                f -4 -3 \\\r\n -2 \\\r\n -1 # quad\n";
    let mesh = read_obj_bytes(obj).expect("import OBJ");
    assert_eq!(mesh.faces.len(), 1);
    assert_eq!(mesh.faces[0].verts.as_slice(), &[0, 1, 2, 3]);
}

#[test]
fn imports_vertex_split_across_lines() {
    let obj = b"v 0 0 \\\n0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n";
    let mesh = read_obj_bytes(obj).expect("import OBJ");
    assert_eq!(mesh.verts.len(), 3);
}

#[test]
fn rejects_unfinished_obj_continuation() {
    let obj = b"v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3 \\\n";
    assert!(read_obj_bytes(obj).is_err());
}

#[test]
fn obj_errors_name_the_line_of_the_record() {
    let error = |obj: &str| read_obj_bytes(obj.as_bytes()).unwrap_err();
    assert_eq!(
        error("v 0 0 0\nv 1 0 0\nv 0,5 1 0\nf 1 2 3\n"),
        "OBJ line 3: v x: invalid float literal"
    );
    assert_eq!(
        error("v 0 0 0\nv 1 0 0\n# a comment\nf 1 2 4\n"),
        "OBJ line 4: vertex index 4 out of range (2 vertices so far)"
    );
    assert_eq!(
        error("v 0 0 0\nv 1 0 0\nv 0 1 0\nf 0 1 2\n"),
        "OBJ line 4: vertex index 0 is invalid"
    );
    assert_eq!(error("v 0 0 \\\n"), "OBJ line 1: unfinished line continuation");
    // A record continued over two lines is named by the line it starts on.
    assert_eq!(
        error("v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 \\\n2 x\n"),
        "OBJ line 4: face index 'x': invalid digit found in string"
    );
}
