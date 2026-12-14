//! `kalaa animate <clip.json>`: render a shot over time to a video. The clip format is in `kalaa-anim`.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;

use kalaa_anim::Clip;
use kalaa_render::headless::Headless;
use kalaa_render::stage::Stage;
use kalaa_render::SceneFile;

const USAGE: &str = "\
USAGE:
    kalaa animate <clip.json> [-o out.mp4] [--frames dir] [--from s] [--to s] [--width w] [--height h]

Renders every frame of a clip to PNG (in --frames, default a folder next to the output) and joins them
into an MP4 with ffmpeg if it is installed.";

pub fn run(args: &[String]) -> Result<(), String> {
    let mut input: Option<PathBuf> = None;
    let mut out: Option<PathBuf> = None;
    let mut frames_dir: Option<PathBuf> = None;
    let (mut from, mut to) = (0.0f32, f32::MAX);
    let (mut width, mut height) = (None, None);
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let mut val = |n: &str| it.next().cloned().ok_or(format!("{n} needs a value"));
        let num = |s: String| s.parse::<f32>().map_err(|e| format!("{s}: {e}"));
        match a.as_str() {
            "-o" | "--out" => out = Some(val("--out")?.into()),
            "--frames" => frames_dir = Some(val("--frames")?.into()),
            "--from" => from = num(val("--from")?)?,
            "--to" => to = num(val("--to")?)?,
            "--width" => width = Some(num(val("--width")?)? as u32),
            "--height" => height = Some(num(val("--height")?)? as u32),
            "-h" | "--help" => return Err(USAGE.into()),
            s if s.starts_with('-') => return Err(format!("unknown option {s}\n\n{USAGE}")),
            s => input = Some(s.into()),
        }
    }
    let input = input.ok_or(USAGE)?;
    let text = std::fs::read_to_string(&input).map_err(|e| format!("{}: {e}", input.display()))?;
    let clip = Clip::from_json(&text).map_err(|e| format!("{}: {e}", input.display()))?;
    let dir = input.parent().map(Path::to_path_buf).filter(|p| !p.as_os_str().is_empty()).unwrap_or_else(|| ".".into());
    let out = out.unwrap_or_else(|| PathBuf::from(input.file_stem().unwrap_or_default()).with_extension("mp4"));
    let frames_dir = frames_dir.unwrap_or_else(|| out.with_extension("frames"));
    std::fs::create_dir_all(&frames_dir).map_err(|e| format!("{}: {e}", frames_dir.display()))?;
    let (w, h) = (width.unwrap_or(clip.width), height.unwrap_or(clip.height));
    let fps = clip.fps.clamp(1.0, 120.0);
    let total = clip.frames();

    let mut gpu =
        Headless::new().ok_or("no GPU adapter found (install a software Vulkan driver such as mesa's lavapipe)")?;
    let mut stage = Stage::new(&dir);
    // Spring bones need the frames before the first one rendered: run from a second earlier.
    let warm = (from - 1.0).max(0.0);
    let started = Instant::now();
    let mut rendered = 0;
    for f in 0..total {
        let t = f as f32 / fps;
        if t < warm || t > to {
            continue;
        }
        let shot = clip.shot_at(t)?;
        let file = SceneFile::from_json(&shot.to_string()).map_err(|e| format!("frame {f}: {e}"))?;
        let (scene, style) =
            stage.frame(&gpu.device, &gpu.queue, &mut gpu.renderer, &file, t).map_err(|e| format!("frame {f}: {e}"))?;
        if t < from {
            continue;
        }
        let (rgba, _) = gpu.render(w, h, &scene, &style);
        let path = frames_dir.join(format!("{f:05}.png"));
        image::save_buffer(&path, &rgba, w, h, image::ColorType::Rgba8)
            .map_err(|e| format!("{}: {e}", path.display()))?;
        rendered += 1;
        eprint!("\rframe {}/{}", f + 1, total);
    }
    eprintln!("\n{rendered} frames in {:.1}s on {}", started.elapsed().as_secs_f32(), gpu.adapter_info.name);
    let ok = Command::new("ffmpeg")
        .args(["-y", "-loglevel", "error", "-framerate", &fps.to_string()])
        .args(["-start_number", &((from * fps).ceil() as u32).to_string(), "-i"])
        .arg(frames_dir.join("%05d.png"))
        .args(["-c:v", "libx264", "-pix_fmt", "yuv420p", "-crf", "16", "-movflags", "+faststart"])
        .arg(&out)
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    if ok {
        eprintln!("{}", out.display());
    } else {
        eprintln!("ffmpeg not found or failed: frames are in {}", frames_dir.display());
    }
    Ok(())
}
