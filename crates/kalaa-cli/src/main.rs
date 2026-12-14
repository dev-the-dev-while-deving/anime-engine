//! `kalaa`: render a JSON shot to a PNG, check a shot without rendering, or list the built-in looks.

mod animate;
mod character;
mod mcp;

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Instant;

use kalaa_render::headless::Headless;
use kalaa_render::{SceneFile, StyleDials, PRESETS};

const USAGE: &str = "\
kalaa: anime frames from code

USAGE:
    kalaa render <scene.json> [-o out.png] [--width 1920] [--height 1080] [--scale 2] [--preview]
    kalaa check <scene.json>      parse a shot and its materials and models, without rendering
    kalaa presets                 list the built-in looks
    kalaa style <preset>          print a preset's dials as JSON (a starting point for your own)
    kalaa animate <clip.json>     render a shot with keyframed poses, expressions and camera to MP4
    kalaa character ...           build rigged characters from a JSON spec (kalaa character --help)
    kalaa mcp [--project dir]     serve Kalaa's tools to AI agents over MCP (stdin/stdout)

OPTIONS:
    -o, --out <file>      PNG to write (default: the scene's name with .png, in the current folder)
    --width, --height     output size in pixels (default 1920 x 1080)
    --scale <n>           internal resolution over output (overrides the look's render_scale; 2 = 4x AA)
    --preview             quick look: render_scale 0.5, no cast shadows, no bloom
";

struct Args {
    command: String,
    input: Option<PathBuf>,
    out: Option<PathBuf>,
    width: u32,
    height: u32,
    scale: Option<f32>,
    preview: bool,
}

fn parse_args() -> Result<Args, String> {
    let mut it = std::env::args().skip(1);
    let command = it.next().ok_or_else(|| USAGE.to_string())?;
    let mut a = Args {
        command,
        input: None,
        out: None,
        width: 1920,
        height: 1080,
        scale: None,
        preview: false,
    };
    while let Some(arg) = it.next() {
        let mut value = |name: &str| it.next().ok_or_else(|| format!("{name} needs a value"));
        match arg.as_str() {
            "-o" | "--out" => a.out = Some(value("--out")?.into()),
            "--width" => {
                a.width = value("--width")?
                    .parse()
                    .map_err(|e| format!("--width: {e}"))?
            }
            "--height" => {
                a.height = value("--height")?
                    .parse()
                    .map_err(|e| format!("--height: {e}"))?
            }
            "--scale" => {
                a.scale = Some(
                    value("--scale")?
                        .parse()
                        .map_err(|e| format!("--scale: {e}"))?,
                )
            }
            "--preview" => a.preview = true,
            "-h" | "--help" => return Err(USAGE.to_string()),
            s if s.starts_with('-') => return Err(format!("unknown option {s}\n\n{USAGE}")),
            s => {
                if a.input.is_some() {
                    return Err(format!("unexpected argument {s}"));
                }
                a.input = Some(s.into());
            }
        }
    }
    if a.width == 0 || a.height == 0 || a.width > 16384 || a.height > 16384 {
        return Err("--width and --height must be between 1 and 16384".into());
    }
    Ok(a)
}

fn load(input: &Option<PathBuf>) -> Result<(SceneFile, PathBuf), String> {
    let path = input
        .as_ref()
        .ok_or("which scene? kalaa render <scene.json>")?;
    let file = SceneFile::load(path).map_err(|e| e.to_string())?;
    let dir = path
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."));
    Ok((file, dir))
}

fn run(a: Args) -> Result<(), String> {
    match a.command.as_str() {
        "presets" => {
            for (name, _) in PRESETS {
                let s = StyleDials::preset(name).expect("built-in presets parse");
                println!("{name:12} {}", s.name);
            }
            Ok(())
        }
        "style" => {
            let name = a
                .input
                .as_ref()
                .and_then(|p| p.to_str())
                .unwrap_or("tv-anime");
            let s = StyleDials::preset(name).ok_or_else(|| format!("no preset called {name:?}"))?;
            println!("{}", s.to_json());
            Ok(())
        }
        "check" => {
            let (file, dir) = load(&a.input)?;
            file.style().map_err(|e| e.to_string())?;
            let mut meshes = 0;
            let scene = file
                .build(&dir, |_mesh| {
                    meshes += 1;
                    kalaa_render::MeshId(meshes)
                })
                .map_err(|e| e.to_string())?;
            println!(
                "ok: {} objects, {} distinct meshes",
                scene.items.len(),
                meshes
            );
            Ok(())
        }
        "render" => {
            let (file, dir) = load(&a.input)?;
            let mut gpu = Headless::new().ok_or(
                "no GPU adapter found (on a machine without a GPU, install a software Vulkan driver such as mesa's lavapipe)",
            )?;
            let (scene, mut style) = gpu.load_scene(&file, &dir).map_err(|e| e.to_string())?;
            if a.preview {
                style.render_scale = 0.5;
                style.cast_shadows = false;
                style.bloom = 0.0;
            }
            if let Some(s) = a.scale {
                style.render_scale = s;
            }
            let t = Instant::now();
            let (rgba, info) = gpu.render(a.width, a.height, &scene, &style);
            let out = a.out.clone().unwrap_or_else(|| {
                let stem = a
                    .input
                    .as_ref()
                    .and_then(|p| p.file_stem())
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_else(|| "frame".into());
                PathBuf::from(format!("{stem}.png"))
            });
            image::save_buffer(&out, &rgba, a.width, a.height, image::ColorType::Rgba8)
                .map_err(|e| format!("{}: {e}", out.display()))?;
            eprintln!(
                "{}: {}x{} (internal {}x{}), {} objects, {} draws, {:.2}s on {}",
                out.display(),
                a.width,
                a.height,
                info.internal_res.0,
                info.internal_res.1,
                info.instances,
                info.draw_calls,
                t.elapsed().as_secs_f32(),
                gpu.adapter_info.name
            );
            Ok(())
        }
        other => Err(format!("unknown command {other}\n\n{USAGE}")),
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = if args.first().map(String::as_str) == Some("character") {
        character::run(&args[1..])
    } else if args.first().map(String::as_str) == Some("animate") {
        animate::run(&args[1..])
    } else if args.first().map(String::as_str) == Some("mcp") {
        mcp::run(&args[1..])
    } else {
        parse_args().and_then(run)
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}
