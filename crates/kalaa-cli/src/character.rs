//! `kalaa character ...`: make a base, build a character from a spec, preview it as a turnaround sheet.

use std::path::{Path, PathBuf};
use std::time::Instant;

use kalaa_character::makehuman::{self, ImportOptions};
use kalaa_character::{build, CharacterSpec};
use kalaa_render::headless::Headless;
use kalaa_render::SceneFile;
use serde_json::json;

pub const USAGE: &str = "\
kalaa character: build rigged anime characters from a JSON spec

USAGE:
    kalaa character build <spec.json> [-o out.glb]
        build the character as a rigged glTF (VRM joint names, expression morphs)
    kalaa character preview <spec.json|model.vrm> [-o sheet.png] [--expression happy] [--pose relaxed|t]
        build it and render a turnaround sheet (front, three-quarter, side, back, face)
    kalaa character import-makehuman <makehuman/data> [-o base.glb] [--gender 0..1] [--no-anime-face]
        turn MakeHuman's CC0 base body into a Kalaa base
    kalaa character base [-o kalaa-base.glb]
        write the simple code-made base body
";

struct Opts {
    input: Option<PathBuf>,
    out: Option<PathBuf>,
    gender: f32,
    anime_face: bool,
    expression: Option<String>,
    pose: String,
    cell: f32,
}

fn parse(args: &[String]) -> Result<Opts, String> {
    let mut o = Opts { input: None, out: None, gender: 0.5, anime_face: true, expression: None, pose: "relaxed".into(), cell: 0.006 };
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let mut val = |n: &str| it.next().cloned().ok_or_else(|| format!("{n} needs a value"));
        match a.as_str() {
            "-o" | "--out" => o.out = Some(val("--out")?.into()),
            "--gender" => o.gender = val("--gender")?.parse().map_err(|e| format!("--gender: {e}"))?,
            "--no-anime-face" => o.anime_face = false,
            "--expression" => o.expression = Some(val("--expression")?),
            "--pose" => o.pose = val("--pose")?,
            "--cell" => o.cell = val("--cell")?.parse().map_err(|e| format!("--cell: {e}"))?,
            s if s.starts_with('-') => return Err(format!("unknown option {s}\n\n{USAGE}")),
            s => o.input = Some(s.into()),
        }
    }
    Ok(o)
}

fn load_spec(path: &Path) -> Result<CharacterSpec, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))
}

fn write(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(d) = path.parent() {
        if !d.as_os_str().is_empty() {
            std::fs::create_dir_all(d).map_err(|e| format!("{}: {e}", d.display()))?;
        }
    }
    std::fs::write(path, bytes).map_err(|e| format!("{}: {e}", path.display()))
}

fn build_spec(o: &Opts) -> Result<(CharacterSpec, kalaa_character::Model), String> {
    let path = o.input.as_ref().ok_or("which spec? kalaa character build <spec.json>")?;
    let spec = load_spec(path)?;
    let dir = path.parent().map(Path::to_path_buf).unwrap_or_else(|| ".".into());
    let t = Instant::now();
    let built = build(&spec, &dir, o.cell).map_err(|e| e.to_string())?;
    for w in &built.warnings {
        eprintln!("warning: {w}");
    }
    let m = &built.model;
    let tris: usize = m.meshes.iter().map(|x| x.triangle_count()).sum();
    let targets: Vec<String> = m.meshes.iter().flat_map(|x| x.targets.iter().map(|t| t.name.clone())).collect();
    eprintln!(
        "{}: {} joints, {} meshes, {} triangles, {} materials, expressions: {} ({:.1}s)",
        spec.name,
        m.joints.len(),
        m.meshes.len(),
        tris,
        m.materials.len(),
        targets.join(" "),
        t.elapsed().as_secs_f32()
    );
    Ok((spec, built.model))
}

fn stem(o: &Opts, ext: &str) -> PathBuf {
    let s = o.input.as_ref().and_then(|p| p.file_stem()).map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "character".into());
    PathBuf::from(format!("{s}.{ext}"))
}

pub fn run(args: &[String]) -> Result<(), String> {
    let Some(cmd) = args.first() else { return Err(USAGE.into()) };
    let o = parse(&args[1..])?;
    match cmd.as_str() {
        "base" => {
            let out = o.out.clone().unwrap_or_else(|| "kalaa-base.glb".into());
            write(&out, &kalaa_character::base::kalaa_base(o.cell).to_glb())?;
            eprintln!("{}", out.display());
            Ok(())
        }
        "import-makehuman" => {
            let data = o.input.as_ref().ok_or("where is MakeHuman's data folder? (makehuman/data in a MakeHuman checkout)")?;
            let opt = ImportOptions { gender: o.gender, anime_face: o.anime_face, ..Default::default() };
            let m = makehuman::import(data, &opt).map_err(|e| e.to_string())?;
            let out = o.out.clone().unwrap_or_else(|| "makehuman-base.glb".into());
            write(&out, &m.to_glb())?;
            eprintln!("{}: {} joints, {} vertices, sliders: {}", out.display(), m.joints.len(), m.meshes[0].positions.len(),
                m.meshes[0].targets.iter().map(|t| t.name.as_str()).collect::<Vec<_>>().join(" "));
            Ok(())
        }
        "build" => {
            let (_, m) = build_spec(&o)?;
            let out = o.out.clone().unwrap_or_else(|| stem(&o, "glb"));
            write(&out, &m.to_glb())?;
            eprintln!("{}", out.display());
            Ok(())
        }
        "preview" => {
            let input = o.input.clone().ok_or(USAGE)?;
            let ext = input.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
            if ext == "vrm" || ext == "glb" || ext == "gltf" {
                // A finished model (for example a VRoid Studio export): preview it as it is.
                let out = o.out.clone().unwrap_or_else(|| input.with_extension("png"));
                let parts = kalaa_render::gltf_load::load_character(&input, &Default::default(), &Default::default())
                    .map_err(|e| format!("{}: {e}", input.display()))?;
                let height = parts
                    .iter()
                    .flat_map(|p| p.mesh.vertices.iter().map(|v| v.pos[1]))
                    .fold(0.0f32, f32::max)
                    .max(0.5);
                let head_y = kalaa_render::gltf_load::rest_joint(&input, "head").map(|p| p.y).unwrap_or(height * 0.88);
                let name = input.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
                return sheet(&input, &out, &o, height, head_y, &name);
            }
            let (spec, m) = build_spec(&o)?;
            let out = o.out.clone().unwrap_or_else(|| stem(&o, "png"));
            let glb = out.with_extension("glb");
            write(&glb, &m.to_glb())?;
            let height = m
                .meshes
                .iter()
                .flat_map(|x| x.positions.iter().map(|p| p.y))
                .fold(0.0f32, f32::max)
                .max(0.5);
            let head_y = m.joint_pos("head").map(|p| p.y).unwrap_or(height * 0.88);
            sheet(&glb, &out, &o, height, head_y, &spec.name)
        }
        _ => Err(USAGE.into()),
    }
}

fn pose(o: &Opts) -> serde_json::Value {
    match o.pose.as_str() {
        "t" | "T" => json!({}),
        _ => json!({
            "leftUpperArm": [0, 0, -68], "rightUpperArm": [0, 0, 68],
            "leftLowerArm": [0, -12, -8], "rightLowerArm": [0, 12, 8],
            "leftHand": [0, 0, -6], "rightHand": [0, 0, 6]
        }),
    }
}

/// Render five panels side by side and save them as one PNG.
fn sheet(glb: &Path, out: &Path, o: &Opts, height: f32, head_y: f32, name: &str) -> Result<(), String> {
    let mut gpu = Headless::new().ok_or("no GPU adapter found (install a software Vulkan driver such as mesa's lavapipe)")?;
    let (pw, ph) = (640u32, 1080u32);
    let fov: f32 = 22.0;
    let dist = height * 0.62 / (fov * 0.5).to_radians().tan();
    let mut expression = json!({});
    if let Some(e) = &o.expression {
        expression[e] = json!(1.0);
    }
    let glb_name = glb.file_name().unwrap().to_string_lossy().into_owned();
    let dir = glb.parent().map(Path::to_path_buf).filter(|p| !p.as_os_str().is_empty()).unwrap_or_else(|| ".".into());
    let panels: Vec<(f32, [f32; 3], [f32; 3], f32)> = vec![
        (0.0, [0.0, height * 0.52, dist], [0.0, height * 0.5, 0.0], fov),
        (-35.0, [0.0, height * 0.52, dist], [0.0, height * 0.5, 0.0], fov),
        (-90.0, [0.0, height * 0.52, dist], [0.0, height * 0.5, 0.0], fov),
        (180.0, [0.0, height * 0.52, dist], [0.0, height * 0.5, 0.0], fov),
        (-15.0, [0.0, head_y + 0.12, 1.5], [0.0, head_y + 0.1, 0.0], 16.0),
    ];
    let mut sheet = vec![0u8; (pw * panels.len() as u32 * ph * 4) as usize];
    let t = Instant::now();
    for (i, (turn, eye, target, f)) in panels.iter().enumerate() {
        let scene = json!({
            "style": { "preset": "tv-anime", "key_azimuth_deg": 25, "key_elevation_deg": 40 },
            "camera": { "eye": eye, "target": target, "fov_deg": f },
            "materials": { "ground": { "color": "#dfe3ea", "shade": "#b9bfd0", "line_width": 0 } },
            "objects": [
                { "name": "ground", "mesh": "plane", "scale": [60, 1, 60], "material": "ground" },
                { "name": name, "mesh": { "gltf": glb_name }, "rotation_deg": [0, turn, 0], "pose": pose(o), "expression": expression }
            ]
        });
        let file = SceneFile::from_json(&scene.to_string()).map_err(|e| e.to_string())?;
        let (scene, style) = gpu.load_scene(&file, &dir).map_err(|e| e.to_string())?;
        let (rgba, _) = gpu.render(pw, ph, &scene, &style);
        for y in 0..ph as usize {
            let src = &rgba[y * pw as usize * 4..(y + 1) * pw as usize * 4];
            let dst = (y * pw as usize * panels.len() + i * pw as usize) * 4;
            sheet[dst..dst + src.len()].copy_from_slice(src);
        }
    }
    image::save_buffer(out, &sheet, pw * panels.len() as u32, ph, image::ColorType::Rgba8).map_err(|e| format!("{}: {e}", out.display()))?;
    eprintln!("{} and {} ({:.1}s on {})", out.display(), glb.display(), t.elapsed().as_secs_f32(), gpu.adapter_info.name);
    Ok(())
}
