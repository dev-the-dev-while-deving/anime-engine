//! Renderer tests. The GPU tests need an adapter; without one (no GPU and no software Vulkan such as mesa's
//! lavapipe) they print a note and pass.

use std::path::Path;

use glam::Vec3;
use kalaa_render::headless::Headless;
use kalaa_render::scene_file::SceneFile;
use kalaa_render::style::{parse_hex, srgb_to_linear};
use kalaa_render::*;

const W: u32 = 160;
const H: u32 = 120;

fn gpu() -> Option<Headless> {
    let g = Headless::new();
    if g.is_none() {
        eprintln!("no GPU adapter: skipping");
    }
    g
}

fn render(gpu: &mut Headless, json: &str) -> Vec<u8> {
    let file = SceneFile::from_json(json).expect("scene parses");
    let (scene, style) = gpu.load_scene(&file, Path::new(".")).expect("scene builds");
    gpu.render(W, H, &scene, &style).0
}

fn px(img: &[u8], x: u32, y: u32) -> [i32; 3] {
    let i = ((y * W + x) * 4) as usize;
    [img[i] as i32, img[i + 1] as i32, img[i + 2] as i32]
}

fn hex8(h: &str) -> [i32; 3] {
    parse_hex(h).unwrap().map(|c| (c * 255.0).round() as i32)
}

fn close(a: [i32; 3], b: [i32; 3], tol: i32) -> bool {
    a.iter().zip(b).all(|(x, y)| (x - y).abs() <= tol)
}

/// A neutral look so colours come out as picked: no grade, bloom, rim or screen lines.
const PLAIN: &str = r##""preset": "tv-anime", "saturation": 1, "contrast": 1, "bloom": 0, "rim": 0, "edge_width": 0, "key_color": "#ffffff", "key_intensity": 1"##;

#[test]
fn empty_scene_shows_the_background() {
    let Some(mut g) = gpu() else { return };
    let img = render(
        &mut g,
        &format!(
            r##"{{ "style": {{ {PLAIN}, "sky_top": "#204080", "sky_horizon": "#204080" }} }}"##
        ),
    );
    assert_eq!(img.len(), (W * H * 4) as usize);
    assert!(
        close(px(&img, 5, 5), hex8("#204080"), 3),
        "{:?}",
        px(&img, 5, 5)
    );
}

#[test]
fn a_sphere_has_a_lit_side_a_shade_side_and_an_outline() {
    let Some(mut g) = gpu() else { return };
    // Light straight from +x, camera on +z: the right half is lit, the left half in shade.
    let img = render(
        &mut g,
        &format!(
            r##"{{
            "style": {{ {PLAIN}, "key_azimuth_deg": 0, "key_elevation_deg": 0, "cast_shadows": false,
                       "sky_top": "#ffffff", "sky_horizon": "#ffffff" }},
            "camera": {{ "eye": [0, 0, 6], "target": [0, 0, 0], "fov_deg": 30 }},
            "objects": [ {{ "mesh": "sphere", "material": {{ "color": "#e04040", "shade": "#402080",
                            "line_width": 3, "line_color": "#000000" }} }} ]
        }}"##
        ),
    );
    let (cx, cy) = (W / 2, H / 2);
    assert!(
        close(px(&img, cx + 15, cy), hex8("#e04040"), 4),
        "lit {:?}",
        px(&img, cx + 15, cy)
    );
    assert!(
        close(px(&img, cx - 15, cy), hex8("#402080"), 4),
        "shade {:?}",
        px(&img, cx - 15, cy)
    );
    // The sphere spans asin(1/6) = 9.6 degrees of a 15 degree half-view: tan(9.6) / tan(15) x 60 px = 38 px.
    // Right at that edge the 3 px hull line is black.
    let edge = (0..W / 2)
        .rev()
        .find(|&x| px(&img, x, cy).iter().sum::<i32>() < 60)
        .expect("a dark outline on the left");
    let r = cx - edge;
    assert!((35..=42).contains(&r), "outline at {r} px from centre");
    // Cel shading: between the band and the outline there are only a couple of colours, not a gradient.
    let mut colours: Vec<[i32; 3]> = Vec::new();
    for x in (cx + 3)..(cx + r - 5) {
        let c = px(&img, x, cy);
        if !colours.iter().any(|&k| close(k, c, 6)) {
            colours.push(c);
        }
    }
    assert!(
        colours.len() <= 2,
        "lit side has {} colours: {colours:?}",
        colours.len()
    );
}

#[test]
fn objects_cast_shadows_in_the_shade_colour() {
    let Some(mut g) = gpu() else { return };
    let scene = |shadows: bool| {
        format!(
            r##"{{
            "style": {{ {PLAIN}, "key_azimuth_deg": 0, "key_elevation_deg": 60, "cast_shadows": {shadows} }},
            "camera": {{ "eye": [0, 6, 0.01], "target": [0, 0, 0], "fov_deg": 40 }},
            "objects": [
                {{ "mesh": "plane", "scale": 20, "material": {{ "color": "#c0c0c0", "shade": "#404060", "line_width": 0 }} }},
                {{ "mesh": "cube", "position": [0, 1.5, 0], "scale": [0.4, 0.1, 0.4],
                   "material": {{ "color": "#ff0000", "line_width": 0 }} }}
            ]
        }}"##
        )
    };
    let on = render(&mut g, &scene(true));
    let off = render(&mut g, &scene(false));
    // Looking straight down with the light from +x: the cube's shadow falls about 0.9 m to its left.
    let far = px(&on, 10, 10);
    assert!(close(far, hex8("#c0c0c0"), 4), "lit ground {far:?}");
    let differs = (0..W)
        .flat_map(|x| (0..H).map(move |y| (x, y)))
        .filter(|&(x, y)| !close(px(&on, x, y), px(&off, x, y), 8))
        .count();
    assert!(differs > 20, "shadows changed only {differs} pixels");
    let shaded = (0..W)
        .flat_map(|x| (0..H).map(move |y| (x, y)))
        .filter(|&(x, y)| close(px(&on, x, y), hex8("#404060"), 6))
        .count();
    assert!(
        shaded > 20,
        "only {shaded} ground pixels in the shade colour"
    );
}

#[test]
fn sphere_normals_give_flat_faces_a_rounded_shadow() {
    let Some(mut g) = gpu() else { return };
    let scene = |blend: f32| {
        format!(
            r##"{{
            "style": {{ {PLAIN}, "key_azimuth_deg": 0, "key_elevation_deg": 0, "cast_shadows": false }},
            "camera": {{ "eye": [0, 0, 5], "target": [0, 0, 0], "fov_deg": 30 }},
            "objects": [ {{ "mesh": "cube", "material": {{ "color": "#ffffff", "shade": "#000080",
                            "shade_threshold": 0.0, "line_width": 0, "sphere_normals": {blend} }} }} ]
        }}"##
        )
    };
    let flat = render(&mut g, &scene(0.0));
    let round = render(&mut g, &scene(1.0));
    let (l, r, y) = (W / 2 - 12, W / 2 + 12, H / 2);
    // The front face points at the camera, at right angles to the light: one colour across it.
    assert!(close(px(&flat, l, y), px(&flat, r, y), 4));
    // Bent towards a sphere, its right half turns to the light and its left half away.
    assert!(
        close(px(&round, r, y), hex8("#ffffff"), 4),
        "{:?}",
        px(&round, r, y)
    );
    assert!(
        close(px(&round, l, y), hex8("#000080"), 4),
        "{:?}",
        px(&round, l, y)
    );
}

#[test]
fn line_width_and_render_scale_behave() {
    let Some(mut g) = gpu() else { return };
    let scene = |width: f32, scale: f32| {
        format!(
            r##"{{
            "style": {{ {PLAIN}, "render_scale": {scale}, "sky_top": "#ffffff", "sky_horizon": "#ffffff" }},
            "camera": {{ "eye": [0, 0, 6], "target": [0, 0, 0] }},
            "objects": [ {{ "mesh": "torus", "rotation_deg": [90, 0, 0],
                            "material": {{ "color": "#ffffff", "shade": "#ffffff", "line_width": {width}, "line_color": "#000000" }} }} ]
        }}"##
        )
    };
    let dark = |img: &[u8]| img.chunks_exact(4).filter(|p| p[0] < 128).count();
    let thin = dark(&render(&mut g, &scene(1.0, 2.0)));
    let thick = dark(&render(&mut g, &scene(4.0, 2.0)));
    let none = dark(&render(&mut g, &scene(0.0, 2.0)));
    assert_eq!(none, 0);
    assert!(thick > thin * 2 && thin > 50, "thin {thin}, thick {thick}");
    // Width is in output pixels: the same at any internal resolution (within the rounding of edges).
    let preview = dark(&render(&mut g, &scene(4.0, 1.0)));
    let ratio = preview as f32 / thick as f32;
    assert!(
        (0.7..1.3).contains(&ratio),
        "preview {preview} vs final {thick}"
    );
}

#[test]
fn shadow_map_holds_every_object_where_it_is() {
    // Regression: with two objects, the second one's model matrix was read from the wrong place.
    let Some(mut g) = gpu() else { return };
    let file = SceneFile::from_json(
        r##"{
        "style": { "key_azimuth_deg": 30, "key_elevation_deg": 45 },
        "camera": { "eye": [0, 4, 8], "target": [0, 0, 0] },
        "objects": [ { "mesh": "sphere", "position": [0, 1, 0] }, { "mesh": "plane", "scale": 10 } ]
    }"##,
    )
    .unwrap();
    let (scene, style) = g.load_scene(&file, Path::new(".")).unwrap();
    g.render(W, H, &scene, &style);
    let (map, vp) = g.renderer.read_shadow_map(&g.device, &g.queue);
    for p in [
        Vec3::new(3.0, 0.0, -3.0),
        Vec3::new(-3.0, 0.0, 3.0),
        Vec3::new(4.0, 0.0, 4.0),
    ] {
        let c = vp * p.extend(1.0);
        let n = c.truncate() / c.w;
        let (x, y) = (
            ((n.x * 0.5 + 0.5) * 2048.0) as usize,
            ((0.5 - n.y * 0.5) * 2048.0) as usize,
        );
        let stored = map[y.min(2047) * 2048 + x.min(2047)];
        assert!(
            (stored - n.z).abs() < 0.003,
            "{p}: stored {stored}, expected {}",
            n.z
        );
    }
}

#[test]
fn gltf_models_load_with_transforms_and_colours() {
    let m = gltf_load::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/pyramid.gltf"))
        .expect("fixture loads");
    assert_eq!(m.indices.len(), 18);
    // Parent scale 2, child moved up 0.5: the 1 m pyramid spans y 1..3 and x -1..1.
    let (lo, hi) = m.bounds();
    assert!((lo - Vec3::new(-1.0, 1.0, -1.0)).length() < 1e-4, "{lo}");
    assert!((hi - Vec3::new(1.0, 3.0, 1.0)).length() < 1e-4, "{hi}");
    assert!(m.vertices.iter().all(|v| v.color == [1.0, 0.0, 0.0]));
    assert!(m
        .vertices
        .iter()
        .all(|v| (Vec3::from(v.normal).length() - 1.0).abs() < 1e-3));
}

#[test]
fn colours_are_picked_in_srgb_and_lit_in_linear() {
    assert!((srgb_to_linear(0.5) - 0.214).abs() < 1e-3);
    let m = Material {
        color: "#808080".into(),
        ..Default::default()
    }
    .to_gpu();
    assert!((m.color[0] - 0.2158).abs() < 1e-3);
}
