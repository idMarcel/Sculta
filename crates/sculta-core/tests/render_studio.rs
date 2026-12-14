//! Pixel-level verification tests for `RenderQuality::Studio` (512x512 shadow maps,
//! Cook-Torrance GGX PBR + analytic studio softbox IBL, pure-Rust PNG texture decoding
//! and sampling, SSR-Lite screen-space refraction, and anti-bomb PNG safety).

use sculta_core::math::Vec3;
use sculta_core::mesh::{Material, PolyMesh, Texture};
use sculta_core::primitives::{make_box, make_sphere};
use sculta_core::render::{
    decode_png, render_camera_png_bytes_with_quality, render_quad_png_bytes,
    render_quad_png_bytes_with_quality, render_view_png_bytes, render_view_png_bytes_with_quality,
    Camera, PreviewOptions, RenderQuality,
};
use std::sync::Arc;

fn crc32(tag: &[u8; 4], data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in tag.iter().chain(data.iter()) {
        let mut c = (crc ^ u32::from(b)) & 0xFF;
        for _ in 0..8 {
            c = if c & 1 != 0 {
                0xEDB8_8320 ^ (c >> 1)
            } else {
                c >> 1
            };
        }
        crc = c ^ (crc >> 8);
    }
    !crc
}

fn adler32(data: &[u8]) -> u32 {
    const MOD: u32 = 65521;
    let (mut s1, mut s2) = (1u32, 0u32);
    for &b in data {
        s1 = (s1 + u32::from(b)) % MOD;
        s2 = (s2 + s1) % MOD;
    }
    (s2 << 16) | s1
}

fn push_chunk(out: &mut Vec<u8>, tag: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(tag);
    out.extend_from_slice(data);
    out.extend_from_slice(&crc32(tag, data).to_be_bytes());
}

/// Wrap raw bytes in a valid stored-block (BTYPE=00) zlib stream.
fn zlib_stored(raw: &[u8]) -> Vec<u8> {
    let mut z = vec![0x78, 0x01];
    let chunks: Vec<&[u8]> = if raw.is_empty() {
        vec![&[]]
    } else {
        raw.chunks(65535).collect()
    };
    for (idx, ch) in chunks.iter().enumerate() {
        let is_last = idx + 1 == chunks.len();
        z.push(u8::from(is_last));
        let len = ch.len() as u16;
        let nlen = !len;
        z.extend_from_slice(&len.to_le_bytes());
        z.extend_from_slice(&nlen.to_le_bytes());
        z.extend_from_slice(ch);
    }
    z.extend_from_slice(&adler32(raw).to_be_bytes());
    z
}

fn paeth(a: u8, b: u8, c: u8) -> u8 {
    let (ai, bi, ci) = (i32::from(a), i32::from(b), i32::from(c));
    let p = ai + bi - ci;
    let (pa, pb, pc) = ((p - ai).abs(), (p - bi).abs(), (p - ci).abs());
    if pa <= pb && pa <= pc {
        a
    } else if pb <= pc {
        b
    } else {
        c
    }
}

/// Encode raw pixel rows into a valid PNG with explicit color type, filter byte, optional PLTE/tRNS.
fn make_test_png(
    w: u32,
    h: u32,
    color_type: u8,
    filter: u8,
    pixels: &[u8],
    plte: Option<&[[u8; 3]]>,
    trns: Option<&[u8]>,
) -> Vec<u8> {
    let bpp = match color_type {
        0 | 3 => 1usize,
        4 => 2,
        2 => 3,
        6 => 4,
        _ => 4,
    };
    let row_bytes = w as usize * bpp;
    let mut raw = Vec::with_capacity(h as usize * (1 + row_bytes));
    let mut prev = vec![0u8; row_bytes];
    for y in 0..h as usize {
        let row = &pixels[y * row_bytes..(y + 1) * row_bytes];
        raw.push(filter);
        for i in 0..row_bytes {
            let a = if i >= bpp { row[i - bpp] } else { 0 };
            let b = prev[i];
            let c = if i >= bpp { prev[i - bpp] } else { 0 };
            let fbyte = match filter {
                0 => row[i],
                1 => row[i].wrapping_sub(a),
                2 => row[i].wrapping_sub(b),
                3 => row[i].wrapping_sub(((u16::from(a) + u16::from(b)) >> 1) as u8),
                4 => row[i].wrapping_sub(paeth(a, b, c)),
                _ => row[i],
            };
            raw.push(fbyte);
        }
        prev.copy_from_slice(row);
    }

    let mut png = vec![137, 80, 78, 71, 13, 10, 26, 10];
    let mut ihdr = [0u8; 13];
    ihdr[0..4].copy_from_slice(&w.to_be_bytes());
    ihdr[4..8].copy_from_slice(&h.to_be_bytes());
    ihdr[8] = 8;
    ihdr[9] = color_type;
    push_chunk(&mut png, b"IHDR", &ihdr);
    if let Some(pal) = plte {
        let mut pdata = Vec::with_capacity(pal.len() * 3);
        for rgb in pal {
            pdata.extend_from_slice(rgb);
        }
        push_chunk(&mut png, b"PLTE", &pdata);
    }
    if let Some(t) = trns {
        push_chunk(&mut png, b"tRNS", t);
    }
    let z = zlib_stored(&raw);
    push_chunk(&mut png, b"IDAT", &z);
    push_chunk(&mut png, b"IEND", &[]);
    png
}

fn avg_luma(rgba: &[u8], w: usize, x0: usize, x1: usize, y0: usize, y1: usize) -> f64 {
    let mut sum = 0.0;
    let mut cnt = 0usize;
    for y in y0..y1 {
        for x in x0..x1 {
            let i = (y * w + x) * 4;
            sum += 0.2126 * f64::from(rgba[i])
                + 0.7152 * f64::from(rgba[i + 1])
                + 0.0722 * f64::from(rgba[i + 2]);
            cnt += 1;
        }
    }
    sum / (cnt.max(1) as f64)
}

#[test]
fn fast_mode_is_default_and_bit_identical() {
    assert_eq!(RenderQuality::default(), RenderQuality::Fast);
    assert_eq!(RenderQuality::parse("fast"), Ok(RenderQuality::Fast));
    assert_eq!(RenderQuality::parse("STUDIO"), Ok(RenderQuality::Studio));
    assert!(RenderQuality::parse("ultra").is_err());

    let mesh = make_box(2.0, 1.5, 1.0, 0);
    let a = render_quad_png_bytes(&mesh, 256).expect("fast quad");
    let b = render_quad_png_bytes_with_quality(&mesh, 256, RenderQuality::Fast).expect("fast explicit");
    assert_eq!(a, b);
}

#[test]
fn shadow_map_darkens_occluded_floor_pixels() {
    let camera = Camera {
        eye: [0.0, -4.5, 3.6],
        target: [0.0, 0.0, 0.0],
        up: [0.0, 0.0, 1.0],
        width: 256,
        height: 256,
        ortho_height: Some(5.5),
        fov_y_degrees: None,
    };

    let make_floor = || {
        let mut floor = make_box(6.0, 6.0, 0.2, 0);
        floor.translate(Vec3::new(0.0, 0.0, -0.1));
        let mat = floor.add_material(Material {
            color: [0.85, 0.85, 0.85, 1.0],
            metallic: 0.0,
            roughness: 0.85,
            ..Default::default()
        });
        for f in &mut floor.faces {
            f.mat_id = mat;
        }
        floor
    };

    let floor_only = make_floor();
    let mut with_caster = make_floor();
    // Place an opaque caster along key_dir from (0, 0, 0) so its shadow lands squarely on center of floor,
    // while sitting high enough in Z that it does not occlude the camera's view of (0, 0, 0).
    let fwd = (Vec3::ZERO - Vec3::new(0.0, -4.5, 3.6)).normalized();
    let right = fwd.cross(Vec3::Z).normalized();
    let up = right.cross(fwd).normalized();
    let key_dir = (right * 0.45 + up * 0.65 - fwd * 0.62).normalized();

    let mut caster = make_box(1.1, 1.1, 0.4, 1);
    caster.translate(key_dir * 2.2);
    let cmat = caster.add_material(Material {
        color: [0.6, 0.3, 0.3, 1.0],
        ..Default::default()
    });
    for f in &mut caster.faces {
        f.mat_id = cmat;
    }
    with_caster.append_mesh(&caster);

    let unoccluded_png =
        render_camera_png_bytes_with_quality(&floor_only, &camera, RenderQuality::Studio)
            .expect("render unoccluded studio");
    let shadowed_png =
        render_camera_png_bytes_with_quality(&with_caster, &camera, RenderQuality::Studio)
            .expect("render shadowed studio");

    let unocc = decode_png(&unoccluded_png).expect("decode unoccluded");
    let shad = decode_png(&shadowed_png).expect("decode shadowed");

    // Center pixel patch corresponds to world (0, 0, 0) on the floor.
    let luma_lit = avg_luma(&unocc.rgba, unocc.width, 120, 136, 120, 136);
    let luma_shadow = avg_luma(&shad.rgba, shad.width, 120, 136, 120, 136);
    assert!(
        luma_lit - luma_shadow > 25.0,
        "expected visible shadow darkening at floor center: lit={luma_lit:.1}, shadowed={luma_shadow:.1}"
    );

    // Far-left lit floor region should remain unshadowed and free of shadow acne.
    let side_lit_base = avg_luma(&unocc.rgba, unocc.width, 40, 60, 140, 160);
    let side_lit_with = avg_luma(&shad.rgba, shad.width, 40, 60, 140, 160);
    assert!(
        (side_lit_base - side_lit_with).abs() < 4.0,
        "unoccluded floor should match closely: base={side_lit_base:.1}, with={side_lit_with:.1}"
    );
}

#[test]
fn metallic_and_roughness_distinguish_specular_and_ibl() {
    let make_mat_sphere = |color: [f32; 4], metallic: f32, roughness: f32| {
        let mut s = make_sphere(1.0, 32, 20, 0);
        s.smooth_angle_deg = Some(60.0);
        let mat = s.add_material(Material {
            color,
            metallic,
            roughness,
            ..Default::default()
        });
        for f in &mut s.faces {
            f.mat_id = mat;
        }
        s
    };

    let shiny_metal = make_mat_sphere([0.92, 0.78, 0.45, 1.0], 1.0, 0.08);
    let matte_dielectric = make_mat_sphere([0.92, 0.78, 0.45, 1.0], 0.0, 0.92);
    let glossy_blue = make_mat_sphere([0.12, 0.18, 0.72, 1.0], 0.0, 0.08);
    let matte_blue = make_mat_sphere([0.12, 0.18, 0.72, 1.0], 0.0, 0.92);

    // Fast mode ignores metallic/roughness so metal & dielectric render identically.
    let fast_m = render_view_png_bytes(&shiny_metal, 192, "iso").expect("fast metal");
    let fast_d = render_view_png_bytes(&matte_dielectric, 192, "iso").expect("fast dielectric");
    assert_eq!(fast_m, fast_d);

    let opts = PreviewOptions {
        transparent: true,
        hide_labels: true,
    };
    let studio_metal = decode_png(
        &render_view_png_bytes_with_quality(&shiny_metal, 192, "iso", opts, RenderQuality::Studio)
            .expect("studio metal"),
    )
    .expect("decode metal");
    let studio_matte = decode_png(
        &render_view_png_bytes_with_quality(
            &matte_dielectric,
            192,
            "iso",
            opts,
            RenderQuality::Studio,
        )
        .expect("studio matte"),
    )
    .expect("decode matte");
    let studio_glossy_blue = decode_png(
        &render_view_png_bytes_with_quality(&glossy_blue, 192, "iso", opts, RenderQuality::Studio)
            .expect("studio glossy blue"),
    )
    .expect("decode glossy blue");
    let studio_matte_blue = decode_png(
        &render_view_png_bytes_with_quality(&matte_blue, 192, "iso", opts, RenderQuality::Studio)
            .expect("studio matte blue"),
    )
    .expect("decode matte blue");

    let opaque_luma_stats = |img: &sculta_core::render::DecodedImage| -> (f64, f64, f64) {
        let mut lumas = Vec::new();
        for px in img.rgba.chunks_exact(4) {
            if px[3] == 255 {
                let l = 0.2126 * f64::from(px[0])
                    + 0.7152 * f64::from(px[1])
                    + 0.0722 * f64::from(px[2]);
                lumas.push(l);
            }
        }
        lumas.sort_by(f64::total_cmp);
        let lo = lumas[lumas.len() / 20];
        let hi = lumas[lumas.len() * 98 / 100];
        let mean = lumas.iter().sum::<f64>() / lumas.len() as f64;
        (lo, hi, mean)
    };

    let (m_lo, m_hi, _) = opaque_luma_stats(&studio_metal);
    let (d_lo, d_hi, _) = opaque_luma_stats(&studio_matte);
    assert!(
        (m_hi - m_lo) > (d_hi - d_lo) + 25.0,
        "polished metal should have wider specular/IBL contrast than matte dielectric: metal=[{m_lo:.1}..{m_hi:.1}], matte=[{d_lo:.1}..{d_hi:.1}]"
    );

    // Glossy blue dielectric should exhibit a bright neutral-white specular hotspot (high red channel)
    // that matte blue lacks.
    let max_red = |img: &sculta_core::render::DecodedImage| -> u8 {
        img.rgba
            .chunks_exact(4)
            .filter(|px| px[3] == 255)
            .map(|px| px[0])
            .max()
            .unwrap_or(0)
    };
    let glossy_r = max_red(&studio_glossy_blue);
    let matte_r = max_red(&studio_matte_blue);
    assert!(
        glossy_r > matte_r + 50,
        "glossy blue plastic should show bright white GGX specular highlight: glossy_r={glossy_r}, matte_r={matte_r}"
    );
}

#[test]
fn png_decoder_handles_all_filters_and_color_types_and_textures_render() {
    // 1. Verify all 5 scanline filters (None, Sub, Up, Average, Paeth) across 8-bit RGB & RGBA.
    let pixels_rgba: Vec<u8> = (0..16u8)
        .flat_map(|i| [i.wrapping_mul(17), i.wrapping_mul(37), 255 - i * 11, 200 + (i % 55)])
        .collect();
    for filter in 0..=4u8 {
        let png = make_test_png(4, 4, 6, filter, &pixels_rgba, None, None);
        let decoded = decode_png(&png).expect("decode rgba filter");
        assert_eq!((decoded.width, decoded.height), (4, 4));
        assert_eq!(decoded.rgba, pixels_rgba, "filter {filter} RGBA mismatch");
    }

    // 2. Verify Grayscale (0), RGB (2), Indexed (3 with PLTE+tRNS), and Gray+Alpha (4).
    let gray_png = make_test_png(2, 2, 0, 4, &[10, 80, 160, 240], None, None);
    let gray = decode_png(&gray_png).expect("decode gray");
    assert_eq!(gray.rgba[0..4], [10, 10, 10, 255]);
    assert_eq!(gray.rgba[12..16], [240, 240, 240, 255]);

    let rgb_png = make_test_png(2, 1, 2, 3, &[255, 0, 10, 0, 200, 50], None, None);
    let rgb = decode_png(&rgb_png).expect("decode rgb");
    assert_eq!(rgb.rgba, [255, 0, 10, 255, 0, 200, 50, 255]);

    let pal = [[255, 0, 0], [0, 255, 0], [0, 0, 255]];
    let idx_png = make_test_png(3, 1, 3, 1, &[0, 1, 2], Some(&pal), Some(&[255, 128]));
    let idx = decode_png(&idx_png).expect("decode indexed");
    assert_eq!(idx.rgba, [255, 0, 0, 255, 0, 255, 0, 128, 0, 0, 255, 255]);

    let ga_png = make_test_png(2, 1, 4, 2, &[90, 255, 180, 64], None, None);
    let ga = decode_png(&ga_png).expect("decode gray+alpha");
    assert_eq!(ga.rgba, [90, 90, 90, 255, 180, 180, 180, 64]);

    // 3. Apply a crisp 2-color (left red, right blue) base_color_tex + green emissive_tex onto a quad,
    //    render in Studio mode (both ortho and perspective + near-plane clipping), and verify pixels.
    let mut base_px = Vec::with_capacity(4 * 4 * 4);
    let mut em_px = Vec::with_capacity(4 * 4 * 4);
    for _y in 0..4 {
        for x in 0..4 {
            if x < 2 {
                base_px.extend_from_slice(&[245, 20, 20, 255]);
                em_px.extend_from_slice(&[0, 0, 0, 255]);
            } else {
                base_px.extend_from_slice(&[20, 20, 245, 255]);
                em_px.extend_from_slice(&[0, 240, 0, 255]);
            }
        }
    }
    let base_png = make_test_png(4, 4, 6, 4, &base_px, None, None);
    let em_png = make_test_png(4, 4, 6, 1, &em_px, None, None);

    let mut mesh = PolyMesh::new();
    mesh.verts = vec![
        Vec3::new(-1.0, 0.0, -1.0),
        Vec3::new(1.0, 0.0, -1.0),
        Vec3::new(1.0, 0.0, 1.0),
        Vec3::new(-1.0, 0.0, 1.0),
    ];
    let fi = mesh.add_face(vec![0, 1, 2, 3], 0, None);
    mesh.faces[fi].uvs = vec![[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]];
    let mat_id = mesh.add_material(Material {
        color: [1.0, 1.0, 1.0, 1.0],
        metallic: 0.0,
        roughness: 0.85,
        double_sided: true,
        base_color_tex: Some(Texture {
            name: "split".into(),
            mime: "image/png",
            data: Arc::from(base_png),
            sampler: [9728, 9728, 33071, 33071], // NEAREST + CLAMP_TO_EDGE
        }),
        ..Default::default()
    });
    mesh.faces[fi].mat_id = mat_id;

    let cam = Camera {
        eye: [0.0, -3.0, 0.0],
        target: [0.0, 0.0, 0.0],
        up: [0.0, 0.0, 1.0],
        width: 160,
        height: 160,
        ortho_height: None,
        fov_y_degrees: Some(50.0),
    };
    let rendered = decode_png(
        &render_camera_png_bytes_with_quality(&mesh, &cam, RenderQuality::Studio)
            .expect("render textured quad"),
    )
    .expect("decode textured quad");

    // Left quadrant inside the quad should be strongly red; right quadrant strongly blue.
    let left_i = (80 * rendered.width + 55) * 4;
    let right_i = (80 * rendered.width + 105) * 4;
    assert!(
        rendered.rgba[left_i] > rendered.rgba[left_i + 2] + 80,
        "expected red on left of textured face, got {:?}",
        &rendered.rgba[left_i..left_i + 4]
    );
    assert!(
        rendered.rgba[right_i + 2] > rendered.rgba[right_i] + 80,
        "expected blue on right of textured face, got {:?}",
        &rendered.rgba[right_i..right_i + 4]
    );

    // Now test emissive_tex on a black base material: right side must glow green!
    mesh.materials[mat_id as usize].color = [0.02, 0.02, 0.02, 1.0];
    mesh.materials[mat_id as usize].base_color_tex = None;
    mesh.materials[mat_id as usize].emissive = [1.0, 1.0, 1.0];
    mesh.materials[mat_id as usize].emissive_strength = 1.5;
    mesh.materials[mat_id as usize].emissive_tex = Some(Texture {
        name: "em".into(),
        mime: "image/png",
        data: Arc::from(em_png),
        sampler: [9728, 9728, 33071, 33071],
    });
    let em_rendered = decode_png(
        &render_camera_png_bytes_with_quality(&mesh, &cam, RenderQuality::Studio)
            .expect("render emissive quad"),
    )
    .expect("decode emissive quad");
    assert!(
        em_rendered.rgba[right_i + 1] > em_rendered.rgba[left_i + 1] + 100,
        "expected green emissive glow on right half: left={:?}, right={:?}",
        &em_rendered.rgba[left_i..left_i + 4],
        &em_rendered.rgba[right_i..right_i + 4]
    );
}

#[test]
fn transmissive_lens_refracts_background_and_adds_fresnel() {
    // Background wall split at x = 0: bright red on left (x < 0), bright blue on right (x > 0).
    let build_scene = |ior: f32| {
        let mut scene = PolyMesh::new();
        let mut left_wall = make_box(2.5, 0.2, 4.0, 0);
        left_wall.translate(Vec3::new(-1.25, 1.6, 0.0));
        let lmat = left_wall.add_material(Material {
            color: [0.95, 0.08, 0.08, 1.0],
            roughness: 0.9,
            ..Default::default()
        });
        for f in &mut left_wall.faces {
            f.mat_id = lmat;
        }
        scene.append_mesh(&left_wall);

        let mut right_wall = make_box(2.5, 0.2, 4.0, 1);
        right_wall.translate(Vec3::new(1.25, 1.6, 0.0));
        let rmat = right_wall.add_material(Material {
            color: [0.08, 0.08, 0.95, 1.0],
            roughness: 0.9,
            ..Default::default()
        });
        for f in &mut right_wall.faces {
            f.mat_id = rmat;
        }
        scene.append_mesh(&right_wall);

        // Smooth curved glass sphere centered slightly to the right of the red/blue seam
        // so its curved normal shifts background rays across the red/blue boundary.
        let mut lens = make_sphere(0.95, 32, 20, 2);
        lens.smooth_angle_deg = Some(60.0);
        lens.translate(Vec3::new(0.25, 0.0, 0.0));
        let gmat = lens.add_material(Material {
            color: [0.98, 0.99, 1.0, 1.0],
            metallic: 0.0,
            roughness: 0.06,
            transmission: 0.95,
            ior,
            ..Default::default()
        });
        for f in &mut lens.faces {
            f.mat_id = gmat;
        }
        scene.append_mesh(&lens);
        scene
    };

    let cam = Camera {
        eye: [0.0, -4.5, 0.0],
        target: [0.0, 0.0, 0.0],
        up: [0.0, 0.0, 1.0],
        width: 240,
        height: 240,
        ortho_height: Some(3.2),
        fov_y_degrees: None,
    };

    let no_refract = decode_png(
        &render_camera_png_bytes_with_quality(&build_scene(1.0), &cam, RenderQuality::Studio)
            .expect("render ior=1.0"),
    )
    .expect("decode ior=1.0");
    let refract = decode_png(
        &render_camera_png_bytes_with_quality(&build_scene(1.8), &cam, RenderQuality::Studio)
            .expect("render ior=1.8"),
    )
    .expect("decode ior=1.8");

    // Near the red/blue seam (x ~ 120) inside the curved glass sphere, IOR=1.8 must bend pixels
    // differently from IOR=1.0 (pulling red/blue across the vertical seam).
    let mut shifted_pixels = 0usize;
    for y in 85..155 {
        for x in 105..135 {
            let i = (y * refract.width + x) * 4;
            let dr = (i32::from(refract.rgba[i]) - i32::from(no_refract.rgba[i])).abs();
            let db = (i32::from(refract.rgba[i + 2]) - i32::from(no_refract.rgba[i + 2])).abs();
            if dr + db > 60 {
                shifted_pixels += 1;
            }
        }
    }
    assert!(
        shifted_pixels > 120,
        "expected strong screen-space refraction shift between IOR=1.0 and IOR=1.8, got only {shifted_pixels} shifted pixels"
    );

    // Fresnel rim check: glass sphere over a dark wall must be brighter near grazing rim than center.
    let mut dark_scene = make_box(5.0, 0.2, 5.0, 0);
    dark_scene.translate(Vec3::new(0.0, 1.6, 0.0));
    let dmat = dark_scene.add_material(Material {
        color: [0.02, 0.02, 0.03, 1.0],
        roughness: 0.95,
        ..Default::default()
    });
    for f in &mut dark_scene.faces {
        f.mat_id = dmat;
    }
    let mut glass = make_sphere(0.95, 32, 20, 1);
    glass.smooth_angle_deg = Some(60.0);
    let gmat = glass.add_material(Material {
        color: [0.95, 0.97, 1.0, 1.0],
        roughness: 0.06,
        transmission: 0.95,
        ior: 1.5,
        ..Default::default()
    });
    for f in &mut glass.faces {
        f.mat_id = gmat;
    }
    dark_scene.append_mesh(&glass);

    let rim_img = decode_png(
        &render_camera_png_bytes_with_quality(&dark_scene, &cam, RenderQuality::Studio)
            .expect("render glass over dark wall"),
    )
    .expect("decode dark glass");
    // Center of sphere (x=120, y=120) has ndotv~1 (low Fresnel); grazing rim at x=188..191
    // (radius=0.95 -> ~71.2px from center) has high Fresnel reflectivity.
    let center_luma = avg_luma(&rim_img.rgba, rim_img.width, 114, 126, 114, 126);
    let rim_luma = avg_luma(&rim_img.rgba, rim_img.width, 188, 191, 115, 125);
    assert!(
        rim_luma > center_luma + 45.0,
        "expected bright Fresnel reflection rim on glass sphere: center={center_luma:.1}, rim={rim_luma:.1}"
    );
}

#[test]
fn dynamic_huffman_png_and_sampler_wrap_and_near_plane_uv_clipping() {
    // 1. Decode a genuine Dynamic-Huffman (BTYPE=10) zlib stream inside a 2x1 RGBA PNG.
    //    Payload: 9 bytes = [filter=0, 255, 0, 128, 255, 16, 200, 64, 255]
    //    Construct minimal dynamic Huffman block with HLIT=257 (codes 0..=256), HDIST=1, HCLEN=15:
    //    Use code length 8 for all 0..=256? Even simpler: assign 4-bit codes to only the 8 unique symbols
    //    {0, 16, 64, 128, 200, 255, 256} (7 symbols -> 3-bit codes for 6 symbols, 2-bit for 1 symbol:
    //    sum 2^-l = 1*1/4 + 6*1/8 = 1.0 exact!).
    let raw_scan = [0u8, 255, 0, 128, 255, 16, 200, 64, 255];
    let mut bits: u64 = 0;
    let mut nbits: u32 = 0;
    let mut zbytes = vec![0x78u8, 0x9C];
    let mut push_bits = |val: u32, cnt: u32| {
        bits |= u64::from(val) << nbits;
        nbits += cnt;
        while nbits >= 8 {
            zbytes.push((bits & 0xFF) as u8);
            bits >>= 8;
            nbits -= 8;
        }
    };
    let rev = |v: u32, n: u32| v.reverse_bits() >> (32 - n);

    // BFINAL=1, BTYPE=10 (dynamic)
    push_bits(1, 1);
    push_bits(2, 2);
    // HLIT = 257 - 257 = 0, HDIST = 1 - 1 = 0, HCLEN = 19 - 4 = 15
    push_bits(0, 5);
    push_bits(0, 5);
    push_bits(15, 4);
    // Code-length alphabet (CL_ORDER = [16,17,18,0,8,7,9,6,10,5,11,4,12,3,13,2,14,1,15]):
    // We use symbols {0, 2, 3, 18}: 4 symbols -> each length 2!
    // Canonical codes for {0, 2, 3, 18} all length 2:
    //   0  -> 00 (rev 00)
    //   2  -> 01 (rev 10)
    //   3  -> 10 (rev 01)
    //   18 -> 11 (rev 11)
    let cl_order = [16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15];
    for &sym in &cl_order {
        let len = if matches!(sym, 0 | 2 | 3 | 18) { 2 } else { 0 };
        push_bits(len, 3);
    }
    // Emit 257 literal lengths + 1 dist length = 258 lengths:
    //   sym 0   -> len 2
    //   sym 1..=15 (15 zeros) -> 18 + (15-11)=4 (7 bits)
    //   sym 16  -> len 3
    //   sym 17..=63 (47 zeros) -> 18 + (47-11)=36
    //   sym 64  -> len 3
    //   sym 65..=127 (63 zeros) -> 18 + (63-11)=52
    //   sym 128 -> len 3
    //   sym 129..=199 (71 zeros) -> 18 + (71-11)=60
    //   sym 200 -> len 3
    //   sym 201..=254 (54 zeros) -> 18 + (54-11)=43
    //   sym 255 -> len 3
    //   sym 256 -> len 3
    //   dist 0  -> len 0
    let emit_cl = |push: &mut dyn FnMut(u32, u32), sym: u32| {
        let code = match sym {
            0 => 0b00,
            2 => 0b01,
            3 => 0b10,
            18 => 0b11,
            _ => 0,
        };
        push(rev(code, 2), 2);
    };
    emit_cl(&mut push_bits, 2); // sym 0: len 2
    emit_cl(&mut push_bits, 18);
    push_bits(15 - 11, 7);
    emit_cl(&mut push_bits, 3); // sym 16: len 3
    emit_cl(&mut push_bits, 18);
    push_bits(47 - 11, 7);
    emit_cl(&mut push_bits, 3); // sym 64: len 3
    emit_cl(&mut push_bits, 18);
    push_bits(63 - 11, 7);
    emit_cl(&mut push_bits, 3); // sym 128: len 3
    emit_cl(&mut push_bits, 18);
    push_bits(71 - 11, 7);
    emit_cl(&mut push_bits, 3); // sym 200: len 3
    emit_cl(&mut push_bits, 18);
    push_bits(54 - 11, 7);
    emit_cl(&mut push_bits, 3); // sym 255: len 3
    emit_cl(&mut push_bits, 3); // sym 256: len 3
    emit_cl(&mut push_bits, 0); // dist 0: len 0

    // Canonical literal codes:
    //   len 2: sym 0   -> 00
    //   len 3: sym 16  -> 010 (2)
    //          sym 64  -> 011 (3)
    //          sym 128 -> 100 (4)
    //          sym 200 -> 101 (5)
    //          sym 255 -> 110 (6)
    //          sym 256 -> 111 (7)
    for &b in &raw_scan {
        let (code, len) = match b {
            0 => (0b00, 2),
            16 => (0b010, 3),
            64 => (0b011, 3),
            128 => (0b100, 3),
            200 => (0b101, 3),
            255 => (0b110, 3),
            _ => (0, 2),
        };
        push_bits(rev(code, len), len);
    }
    push_bits(rev(0b111, 3), 3); // EOB 256
    if nbits > 0 {
        zbytes.push((bits & 0xFF) as u8);
    }
    zbytes.extend_from_slice(&adler32(&raw_scan).to_be_bytes());

    let mut dyn_png = vec![137, 80, 78, 71, 13, 10, 26, 10];
    let mut ihdr = [0u8; 13];
    ihdr[0..4].copy_from_slice(&2u32.to_be_bytes());
    ihdr[4..8].copy_from_slice(&1u32.to_be_bytes());
    ihdr[8] = 8;
    ihdr[9] = 6;
    push_chunk(&mut dyn_png, b"IHDR", &ihdr);
    push_chunk(&mut dyn_png, b"IDAT", &zbytes);
    push_chunk(&mut dyn_png, b"IEND", &[]);

    let decoded = decode_png(&dyn_png).expect("decode dynamic Huffman PNG");
    assert_eq!((decoded.width, decoded.height), (2, 1));
    assert_eq!(decoded.rgba, [255, 0, 128, 255, 16, 200, 64, 255]);

    // 2. Sampler wrapS: REPEAT vs CLAMP_TO_EDGE on UVs spanning [0.0, 2.0].
    let split_png = make_test_png(
        2,
        1,
        6,
        0,
        &[240, 20, 20, 255, 20, 20, 240, 255],
        None,
        None,
    );
    let render_with_wrap = |wrap_s: u16| {
        let mut mesh = PolyMesh::new();
        mesh.verts = vec![
            Vec3::new(-1.0, 0.0, -1.0),
            Vec3::new(1.0, 0.0, -1.0),
            Vec3::new(1.0, 0.0, 1.0),
            Vec3::new(-1.0, 0.0, 1.0),
        ];
        let fi = mesh.add_face(vec![0, 1, 2, 3], 0, None);
        mesh.faces[fi].uvs = vec![[0.0, 0.0], [2.0, 0.0], [2.0, 1.0], [0.0, 1.0]];
        let mid = mesh.add_material(Material {
            color: [1.0, 1.0, 1.0, 1.0],
            roughness: 0.9,
            double_sided: true,
            base_color_tex: Some(Texture {
                name: "wrap".into(),
                mime: "image/png",
                data: Arc::from(split_png.clone()),
                sampler: [9728, 9728, wrap_s, 33071],
            }),
            ..Default::default()
        });
        mesh.faces[fi].mat_id = mid;
        let cam = Camera {
            eye: [0.0, -3.0, 0.0],
            target: [0.0, 0.0, 0.0],
            up: [0.0, 0.0, 1.0],
            width: 160,
            height: 160,
            ortho_height: Some(2.4),
            fov_y_degrees: None,
        };
        decode_png(
            &render_camera_png_bytes_with_quality(&mesh, &cam, RenderQuality::Studio)
                .expect("render wrap"),
        )
        .expect("decode wrap")
    };
    let rep = render_with_wrap(10497); // REPEAT
    let clamp = render_with_wrap(33071); // CLAMP_TO_EDGE
    // At x = 95 (just right of center, u ~ 1.2): REPEAT wraps to u=0.2 (red), CLAMP stays at u=1.0 (blue).
    let idx = (80 * rep.width + 95) * 4;
    assert!(
        rep.rgba[idx] > rep.rgba[idx + 2] + 60,
        "REPEAT at u~1.2 should wrap back to red, got {:?}",
        &rep.rgba[idx..idx + 4]
    );
    assert!(
        clamp.rgba[idx + 2] > clamp.rgba[idx] + 60,
        "CLAMP_TO_EDGE at u~1.2 should clamp to blue, got {:?}",
        &clamp.rgba[idx..idx + 4]
    );

    // 3. Perspective near-plane clipping preserves face UVs during Studio rendering:
    //    Quad extends behind camera eye (y = -1..3), left half red (u < 0.5), right half blue (u > 0.5).
    let mut clipped_mesh = PolyMesh::new();
    clipped_mesh.verts = vec![
        Vec3::new(-2.0, -1.0, -1.0),
        Vec3::new(2.0, -1.0, -1.0),
        Vec3::new(2.0, 3.0, -1.0),
        Vec3::new(-2.0, 3.0, -1.0),
    ];
    let fi = clipped_mesh.add_face(vec![0, 1, 2, 3], 0, None);
    clipped_mesh.faces[fi].uvs = vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
    let mid = clipped_mesh.add_material(Material {
        color: [1.0, 1.0, 1.0, 1.0],
        roughness: 0.9,
        double_sided: true,
        base_color_tex: Some(Texture {
            name: "clip_tex".into(),
            mime: "image/png",
            data: Arc::from(split_png),
            sampler: [9728, 9728, 33071, 33071],
        }),
        ..Default::default()
    });
    clipped_mesh.faces[fi].mat_id = mid;
    let clip_cam = Camera {
        eye: [0.0, 0.0, 0.0],
        target: [0.0, 2.0, -0.4],
        up: [0.0, 0.0, 1.0],
        width: 160,
        height: 160,
        ortho_height: None,
        fov_y_degrees: Some(75.0),
    };
    let clipped_img = decode_png(
        &render_camera_png_bytes_with_quality(&clipped_mesh, &clip_cam, RenderQuality::Studio)
            .expect("render near-plane clipped textured floor"),
    )
    .expect("decode clipped floor");
    let left_px = (120 * clipped_img.width + 45) * 4;
    let right_px = (120 * clipped_img.width + 115) * 4;
    assert!(
        clipped_img.rgba[left_px] > clipped_img.rgba[left_px + 2] + 60,
        "clipped quad left side should stay red, got {:?}",
        &clipped_img.rgba[left_px..left_px + 4]
    );
    assert!(
        clipped_img.rgba[right_px + 2] > clipped_img.rgba[right_px] + 60,
        "clipped quad right side should stay blue, got {:?}",
        &clipped_img.rgba[right_px..right_px + 4]
    );
}

#[test]
fn studio_512px_renders_cleanly_and_reports_timing() {
    let base = make_box(2.4, 1.6, 1.0, 1);
    let sub3 = sculta_core::ops::subsurf_catmull_clark(&base, 3, 2);
    let bench_med_ms = |view: &str, quality: RenderQuality| -> f64 {
        let _ = render_view_png_bytes_with_quality(&sub3, 512, view, PreviewOptions::default(), quality)
            .expect("warmup");
        let mut times = Vec::with_capacity(5);
        for _ in 0..5 {
            let t0 = std::time::Instant::now();
            let png = render_view_png_bytes_with_quality(
                &sub3,
                512,
                view,
                PreviewOptions::default(),
                quality,
            )
            .expect("render");
            assert_eq!(&png[..8], &[137, 80, 78, 71, 13, 10, 26, 10]);
            times.push(t0.elapsed().as_secs_f64() * 1000.0);
        }
        times.sort_by(f64::total_cmp);
        times[times.len() / 2]
    };

    let fast_iso = bench_med_ms("iso", RenderQuality::Fast);
    let studio_iso = bench_med_ms("iso", RenderQuality::Studio);
    let fast_quad = bench_med_ms("quad", RenderQuality::Fast);
    let studio_quad = bench_med_ms("quad", RenderQuality::Studio);
    println!(
        "512x512 sub3 median: Fast iso={fast_iso:.2}ms quad={fast_quad:.2}ms | Studio iso={studio_iso:.2}ms quad={studio_quad:.2}ms"
    );
}

#[test]
fn invalid_and_oversized_pngs_are_safely_rejected() {
    // 1. Bad signature & truncated data
    assert!(decode_png(b"").is_err());
    assert!(decode_png(b"not a png file at all").is_err());
    assert!(decode_png(&[137, 80, 78, 71, 13, 10, 26, 10, 0, 0]).is_err());

    // 2. Oversized dimensions (> 4096) rejected before allocating
    let mut wide_png = vec![137, 80, 78, 71, 13, 10, 26, 10];
    let mut ihdr = [0u8; 13];
    ihdr[0..4].copy_from_slice(&5000u32.to_be_bytes());
    ihdr[4..8].copy_from_slice(&64u32.to_be_bytes());
    ihdr[8] = 8;
    ihdr[9] = 6;
    push_chunk(&mut wide_png, b"IHDR", &ihdr);
    push_chunk(&mut wide_png, b"IDAT", &zlib_stored(&[0]));
    push_chunk(&mut wide_png, b"IEND", &[]);
    assert!(decode_png(&wide_png).is_err());

    // 3. Exceeding 32 MiB RGBA decoded budget (4096 x 2049 x 4 > 32 MiB) rejected immediately
    let mut huge_bytes_png = vec![137, 80, 78, 71, 13, 10, 26, 10];
    ihdr[0..4].copy_from_slice(&4096u32.to_be_bytes());
    ihdr[4..8].copy_from_slice(&2049u32.to_be_bytes());
    push_chunk(&mut huge_bytes_png, b"IHDR", &ihdr);
    push_chunk(&mut huge_bytes_png, b"IDAT", &zlib_stored(&[0]));
    push_chunk(&mut huge_bytes_png, b"IEND", &[]);
    assert!(decode_png(&huge_bytes_png).is_err());

    // 4. Decompression bomb: tiny IHDR (4x4 RGBA = 68 raw bytes) but IDAT inflates to >10,000 bytes
    let mut bomb_png = vec![137, 80, 78, 71, 13, 10, 26, 10];
    ihdr[0..4].copy_from_slice(&4u32.to_be_bytes());
    ihdr[4..8].copy_from_slice(&4u32.to_be_bytes());
    push_chunk(&mut bomb_png, b"IHDR", &ihdr);
    push_chunk(&mut bomb_png, b"IDAT", &zlib_stored(&vec![0u8; 10_000]));
    push_chunk(&mut bomb_png, b"IEND", &[]);
    assert!(decode_png(&bomb_png).is_err());

    // 5. Corrupted CRC & invalid filter byte & missing PLTE
    let mut good = make_test_png(2, 2, 6, 0, &[128; 16], None, None);
    let last = good.len() - 1;
    good[last] ^= 0xFF;
    assert!(decode_png(&good).is_err());

    let bad_filter = make_test_png(2, 2, 6, 9, &[0; 16], None, None);
    assert!(decode_png(&bad_filter).is_err());

    let missing_plte = make_test_png(2, 2, 3, 0, &[0, 0, 0, 0], None, None);
    assert!(decode_png(&missing_plte).is_err());

    // 6. Rendering a mesh with a corrupt/oversized PNG texture must safely fall back to mat.color
    let mut mesh = make_box(1.0, 1.0, 1.0, 0);
    for f in &mut mesh.faces {
        f.uvs = vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
    }
    let mat = mesh.add_material(Material {
        color: [0.8, 0.2, 0.2, 1.0],
        base_color_tex: Some(Texture {
            name: "corrupt".into(),
            mime: "image/png",
            data: Arc::from(bomb_png),
            sampler: [0; 4],
        }),
        ..Default::default()
    });
    for f in &mut mesh.faces {
        f.mat_id = mat;
    }
    let fallback_png = render_view_png_bytes_with_quality(
        &mesh,
        128,
        "front",
        PreviewOptions::default(),
        RenderQuality::Studio,
    )
    .expect("studio render should gracefully fall back on corrupt texture");
    let decoded = decode_png(&fallback_png).expect("rendered fallback PNG is valid");
    let center = (64 * decoded.width + 64) * 4;
    assert!(
        decoded.rgba[center] > decoded.rgba[center + 2] + 50,
        "fallback should retain red material color, got {:?}",
        &decoded.rgba[center..center + 4]
    );
}
