//! `kalaa animate <clip.json>`: render a shot over time to a video.
//!
//! A clip is a shot (the same JSON as `kalaa render`) plus tracks of keys. Each track drives one value of
//! the shot by its path, such as `camera.eye`, `objects.aoi.pose.rightUpperArm` or
//! `objects.aoi.expression.happy`. Keys are `[time_s, value]` or `[time_s, value, "linear"]`; between two
//! keys the value eases in and out (pose to pose, as in hand-drawn animation) unless the later key says
//! `"linear"` or `"step"`. Before the first key and after the last the value holds.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;

use kalaa_render::headless::Headless;
use kalaa_render::stage::Stage;
use kalaa_render::SceneFile;
use serde::Deserialize;
use serde_json::Value;

const USAGE: &str = "\
USAGE:
    kalaa animate <clip.json> [-o out.mp4] [--frames dir] [--from s] [--to s] [--width w] [--height h]

Renders every frame of a clip to PNG (in --frames, default a folder next to the output) and joins them
into an MP4 with ffmpeg if it is installed.";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Clip {
    #[serde(default = "default_fps")]
    fps: f32,
    duration_s: f32,
    #[serde(default = "default_width")]
    width: u32,
    #[serde(default = "default_height")]
    height: u32,
    shot: Value,
    #[serde(default)]
    tracks: Vec<Track>,
}

fn default_fps() -> f32 {
    24.0
}
fn default_width() -> u32 {
    1280
}
fn default_height() -> u32 {
    720
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Track {
    target: String,
    keys: Vec<Value>,
}

struct Key {
    t: f32,
    v: Vec<f64>,
    scalar: bool,
    ease: Ease,
}

#[derive(Clone, Copy, PartialEq)]
enum Ease {
    Smooth,
    Linear,
    Step,
}

fn parse_keys(track: &Track) -> Result<Vec<Key>, String> {
    let mut keys = Vec::new();
    for k in &track.keys {
        let bad = || format!("{}: a key is [time_s, value] or [time_s, value, \"linear\"|\"step\"], got {k}", track.target);
        let a = k.as_array().ok_or_else(bad)?;
        let t = a.first().and_then(Value::as_f64).ok_or_else(bad)? as f32;
        let (v, scalar) = match a.get(1) {
            Some(Value::Number(n)) => (vec![n.as_f64().unwrap_or(0.0)], true),
            Some(Value::Array(xs)) => (xs.iter().map(|x| x.as_f64().unwrap_or(0.0)).collect(), false),
            _ => return Err(bad()),
        };
        let ease = match a.get(2).and_then(Value::as_str) {
            None | Some("smooth") => Ease::Smooth,
            Some("linear") => Ease::Linear,
            Some("step") => Ease::Step,
            Some(_) => return Err(bad()),
        };
        keys.push(Key { t, v, scalar, ease });
    }
    if keys.is_empty() {
        return Err(format!("{}: no keys", track.target));
    }
    keys.sort_by(|a, b| a.t.total_cmp(&b.t));
    Ok(keys)
}

fn sample(keys: &[Key], t: f32) -> Value {
    let i = keys.iter().position(|k| k.t > t).unwrap_or(keys.len());
    let (v, scalar) = if i == 0 {
        (keys[0].v.clone(), keys[0].scalar)
    } else if i == keys.len() {
        (keys[i - 1].v.clone(), keys[i - 1].scalar)
    } else {
        let (a, b) = (&keys[i - 1], &keys[i]);
        let u = ((t - a.t) / (b.t - a.t).max(1e-6)).clamp(0.0, 1.0) as f64;
        let u = match b.ease {
            Ease::Smooth => u * u * (3.0 - 2.0 * u),
            Ease::Linear => u,
            Ease::Step => 0.0,
        };
        let v = a.v.iter().zip(&b.v).map(|(x, y)| x + (y - x) * u).collect();
        (v, a.scalar)
    };
    if scalar {
        serde_json::json!(v[0])
    } else {
        serde_json::json!(v)
    }
}

/// Set `value` at a dotted path in the shot; `objects.<name>` finds the object by its name.
fn set_path(shot: &mut Value, path: &str, value: Value) -> Result<(), String> {
    let parts: Vec<&str> = path.split('.').collect();
    let mut cur = shot;
    let mut k = 0;
    while k < parts.len() {
        let p = parts[k];
        if p == "objects" && k + 1 < parts.len() {
            let name = parts[k + 1];
            let objs = cur.get_mut("objects").and_then(Value::as_array_mut).ok_or("the shot has no objects")?;
            cur = objs
                .iter_mut()
                .find(|o| o.get("name").and_then(Value::as_str) == Some(name))
                .ok_or_else(|| format!("{path}: no object named {name}"))?;
            k += 2;
            continue;
        }
        if !cur.is_object() {
            return Err(format!("{path}: {p} is not inside an object"));
        }
        // Joint and expression names may contain dots (Blender's `forearm.L`): the rest of the path is one name.
        if (p == "pose" || p == "expression") && k + 2 < parts.len() {
            if cur.get(p).is_none() {
                cur[p] = serde_json::json!({});
            }
            cur[p][parts[k + 1..].join(".")] = value;
            return Ok(());
        }
        if k + 1 == parts.len() {
            cur[p] = value;
            return Ok(());
        }
        if cur.get(p).is_none() {
            cur[p] = serde_json::json!({});
        }
        cur = cur.get_mut(p).unwrap();
        k += 1;
    }
    Err(format!("{path}: empty path"))
}

/// Hand-held shake: the camera's aim and position jitter by up to `amount` metres (and its roll by
/// `amount * 20` degrees), changing every frame like a camera operator bracing against an impact.
fn shake_camera(shot: &mut Value, amount: f32, t: f32) {
    let n = |k: f32| {
        let x = (t * 61.0 + k * 13.7).sin() * 43758.547;
        (x - x.floor()) * 2.0 - 1.0
    };
    let cam = &mut shot["camera"];
    for (key, seed) in [("eye", 0.0), ("target", 5.0)] {
        if let Some(v) = cam.get_mut(key).and_then(Value::as_array_mut) {
            for (i, c) in v.iter_mut().enumerate() {
                let x = c.as_f64().unwrap_or(0.0) as f32 + n(seed + i as f32) * amount;
                *c = serde_json::json!(x);
            }
        }
    }
    let roll = cam.get("roll_deg").and_then(Value::as_f64).unwrap_or(0.0) as f32 + n(9.0) * amount * 20.0;
    cam["roll_deg"] = serde_json::json!(roll);
}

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
    let clip: Clip = serde_json::from_str(&text).map_err(|e| format!("{}: {e}", input.display()))?;
    let tracks: Vec<(String, Vec<Key>)> =
        clip.tracks.iter().map(|t| parse_keys(t).map(|k| (t.target.clone(), k))).collect::<Result<_, _>>()?;
    let dir = input.parent().map(Path::to_path_buf).filter(|p| !p.as_os_str().is_empty()).unwrap_or_else(|| ".".into());
    let out = out.unwrap_or_else(|| PathBuf::from(input.file_stem().unwrap_or_default()).with_extension("mp4"));
    let frames_dir = frames_dir.unwrap_or_else(|| out.with_extension("frames"));
    std::fs::create_dir_all(&frames_dir).map_err(|e| format!("{}: {e}", frames_dir.display()))?;
    let (w, h) = (width.unwrap_or(clip.width), height.unwrap_or(clip.height));
    let fps = clip.fps.clamp(1.0, 120.0);
    let total = (clip.duration_s * fps).round().max(1.0) as u32;

    let mut gpu = Headless::new().ok_or("no GPU adapter found (install a software Vulkan driver such as mesa's lavapipe)")?;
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
        let mut shot = clip.shot.clone();
        let mut shake = 0.0;
        for (target, keys) in &tracks {
            if target == "camera.shake" {
                shake = sample(keys, t).as_f64().unwrap_or(0.0) as f32;
                continue;
            }
            set_path(&mut shot, target, sample(keys, t))?;
        }
        if shake > 0.0 {
            shake_camera(&mut shot, shake, t);
        }
        let file = SceneFile::from_json(&shot.to_string()).map_err(|e| format!("frame {f}: {e}"))?;
        let (scene, style) = stage
            .frame(&gpu.device, &gpu.queue, &mut gpu.renderer, &file, t)
            .map_err(|e| format!("frame {f}: {e}"))?;
        if t < from {
            continue;
        }
        let (rgba, _) = gpu.render(w, h, &scene, &style);
        let path = frames_dir.join(format!("{f:05}.png"));
        image::save_buffer(&path, &rgba, w, h, image::ColorType::Rgba8).map_err(|e| format!("{}: {e}", path.display()))?;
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_ease_and_hold() {
        let track = Track { target: "x".into(), keys: serde_json::from_str("[[1, 0], [2, 10], [3, 20, \"linear\"]]").unwrap() };
        let keys = parse_keys(&track).unwrap();
        assert_eq!(sample(&keys, 0.0), serde_json::json!(0.0));
        assert_eq!(sample(&keys, 1.5), serde_json::json!(5.0));
        assert!((sample(&keys, 1.25).as_f64().unwrap() - 1.5625).abs() < 1e-9);
        assert_eq!(sample(&keys, 2.5), serde_json::json!(15.0));
        assert_eq!(sample(&keys, 9.0), serde_json::json!(20.0));
    }

    #[test]
    fn paths_find_objects_by_name() {
        let mut shot = serde_json::json!({ "camera": {}, "objects": [{ "name": "aoi" }] });
        set_path(&mut shot, "objects.aoi.pose.head", serde_json::json!([1, 2, 3])).unwrap();
        set_path(&mut shot, "camera.eye", serde_json::json!([0, 1, 2])).unwrap();
        assert_eq!(shot["objects"][0]["pose"]["head"], serde_json::json!([1, 2, 3]));
        assert!(set_path(&mut shot, "objects.kenji.pose", Value::Null).is_err());
        set_path(&mut shot, "objects.aoi.pose.forearm.L", serde_json::json!([4, 5, 6])).unwrap();
        assert_eq!(shot["objects"][0]["pose"]["forearm.L"], serde_json::json!([4, 5, 6]));
    }
}
