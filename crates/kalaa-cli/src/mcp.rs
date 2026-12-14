//! `kalaa mcp`: a Model Context Protocol server on stdin/stdout, so AI agents (Claude Code, Codex,
//! Antigravity, anything that speaks MCP) can work on a Kalaa project: read and edit clips, key animation,
//! change a character's look, render frames to look at, render videos, and put work up at a pipeline gate.
//!
//! Everything goes through the project's files (clips are JSON, the pipeline is `kalaa-studio.json`), so
//! Kalaa Studio shows each change as the agent makes it.

use std::collections::BTreeMap;
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};

use kalaa_anim::project::{Project, STAGES};
use kalaa_anim::{Clip, Ease, Key};
use kalaa_render::headless::Headless;
use kalaa_render::stage::Stage;
use kalaa_render::SceneFile;
use serde_json::{json, Value};

const USAGE: &str = "\
USAGE:
    kalaa mcp [--project <folder>]

Serves Kalaa's tools over MCP (JSON-RPC on stdin/stdout) for the project in <folder> (default: the
current folder). Register it with an agent, for example:
    claude mcp add kalaa -- kalaa mcp --project /path/to/film
    codex mcp add kalaa -- kalaa mcp --project /path/to/film";

pub fn run(args: &[String]) -> Result<(), String> {
    let mut folder = std::env::current_dir().map_err(|e| e.to_string())?;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--project" => folder = it.next().ok_or("--project needs a folder")?.into(),
            "-h" | "--help" => return Err(USAGE.into()),
            other => return Err(format!("unknown option {other}\n\n{USAGE}")),
        }
    }
    let mut server = Server { folder, gpu: None, stage: None };
    let stdin = std::io::stdin();
    let mut out = std::io::stdout().lock();
    for line in stdin.lock().lines() {
        let line = line.map_err(|e| e.to_string())?;
        if line.trim().is_empty() {
            continue;
        }
        let reply = match serde_json::from_str::<Value>(&line) {
            Ok(msg) => server.handle(&msg),
            Err(e) => {
                Some(json!({ "jsonrpc": "2.0", "id": null, "error": { "code": -32700, "message": e.to_string() } }))
            }
        };
        if let Some(r) = reply {
            writeln!(out, "{r}").map_err(|e| e.to_string())?;
            out.flush().map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

struct Server {
    folder: PathBuf,
    gpu: Option<Headless>,
    /// Loaded models stay loaded between renders of clips in the same folder.
    stage: Option<(PathBuf, Stage)>,
}

impl Server {
    fn handle(&mut self, msg: &Value) -> Option<Value> {
        let id = msg.get("id").cloned();
        let method = msg.get("method").and_then(Value::as_str).unwrap_or("");
        let params = msg.get("params").cloned().unwrap_or(json!({}));
        let result: Result<Value, (i64, String)> = match method {
            "initialize" => Ok(json!({
                "protocolVersion": params.get("protocolVersion").cloned().unwrap_or(json!("2025-06-18")),
                "capabilities": { "tools": {} },
                "serverInfo": { "name": "kalaa", "version": env!("CARGO_PKG_VERSION") },
                "instructions": INSTRUCTIONS,
            })),
            "ping" => Ok(json!({})),
            "tools/list" => Ok(json!({ "tools": tools() })),
            "tools/call" => {
                let name = params.get("name").and_then(Value::as_str).unwrap_or("");
                let args = params.get("arguments").cloned().unwrap_or(json!({}));
                Ok(match self.call(name, &args) {
                    Ok(content) => json!({ "content": content }),
                    Err(e) => {
                        json!({ "content": [{ "type": "text", "text": e }], "isError": true })
                    }
                })
            }
            m if m.starts_with("notifications/") => return None,
            m => Err((-32601, format!("unknown method {m}"))),
        };
        let id = id?;
        Some(match result {
            Ok(r) => json!({ "jsonrpc": "2.0", "id": id, "result": r }),
            Err((code, message)) => {
                json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
            }
        })
    }

    /// A path the agent gave, inside the project folder.
    fn path(&self, p: &str) -> Result<PathBuf, String> {
        let rel = Path::new(p);
        if rel.is_absolute() || rel.components().any(|c| matches!(c, std::path::Component::ParentDir)) {
            return Err(format!("{p}: give a path inside the project folder, relative to it"));
        }
        Ok(self.folder.join(rel))
    }

    fn clip(&self, args: &Value) -> Result<(PathBuf, Clip), String> {
        let p = self.path(str_arg(args, "clip")?)?;
        let clip = Clip::load(&p)?;
        Ok((p, clip))
    }

    fn call(&mut self, name: &str, a: &Value) -> Result<Vec<Value>, String> {
        let text = |s: String| Ok(vec![json!({ "type": "text", "text": s })]);
        match name {
            "project_status" => {
                let p = Project::open(&self.folder);
                let stages: Vec<Value> = p
                    .stages
                    .iter()
                    .enumerate()
                    .map(|(i, s)| {
                        json!({ "stage": i + 1, "name": STAGES[i].0, "gate": STAGES[i].1, "delivers": STAGES[i].2,
                                "status": s.status.label(), "lead": s.lead, "at_gate": s.submission,
                                "history": s.log.iter().rev().take(4).collect::<Vec<_>>() })
                    })
                    .collect();
                text(pretty(
                    &json!({ "title": p.title, "current_stage": p.current() + 1, "open_clip": p.last_clip, "stages": stages }),
                ))
            }
            "list_assets" => text(pretty(&list_assets(&self.folder))),
            "read_clip" => {
                let (_, clip) = self.clip(a)?;
                if a.get("full").and_then(Value::as_bool).unwrap_or(false) {
                    return text(clip.to_json());
                }
                text(pretty(&summary(&clip)))
            }
            "get_value" => {
                let (_, clip) = self.clip(a)?;
                let path = str_arg(a, "path")?;
                let t = a.get("t").and_then(Value::as_f64).unwrap_or(0.0) as f32;
                let shot = clip.shot_at(t)?;
                let v = kalaa_anim::get_path(&shot, path).cloned().unwrap_or(Value::Null);
                let keyed = clip.track(path).map(|tr| tr.keys.len()).unwrap_or(0);
                text(pretty(&json!({ "path": path, "t": t, "value": v, "keys": keyed })))
            }
            "set_value" => {
                let (p, mut clip) = self.clip(a)?;
                let path = str_arg(a, "path")?;
                let v = a.get("value").cloned().ok_or("value is required")?;
                kalaa_anim::set_path(&mut clip.shot, path, v)?;
                self.save(&p, &clip)?;
                text(format!("set {path} in {}", rel(&p, &self.folder)))
            }
            "set_look" => {
                let (p, mut clip) = self.clip(a)?;
                let object = str_arg(a, "object")?;
                let material = a.get("material").and_then(Value::as_str).unwrap_or("*");
                let fields = a
                    .get("fields")
                    .and_then(Value::as_object)
                    .ok_or("fields is an object, e.g. {\"color\": \"#3a4a8c\"}")?;
                let obj = clip
                    .shot
                    .get_mut("objects")
                    .and_then(Value::as_array_mut)
                    .and_then(|os| os.iter_mut().find(|o| o.get("name").and_then(Value::as_str) == Some(object)))
                    .ok_or_else(|| format!("no object named {object}"))?;
                if !obj["look"].is_object() {
                    obj["look"] = json!({});
                }
                if !obj["look"][material].is_object() {
                    obj["look"][material] = json!({});
                }
                for (k, v) in fields {
                    if v.is_null() {
                        obj["look"][material].as_object_mut().unwrap().remove(k);
                    } else {
                        obj["look"][material][k] = v.clone();
                    }
                }
                self.save(&p, &clip)?;
                text(format!("{object}: look of {material} now {}", obj_look(&clip, object, material)))
            }
            "set_keys" => {
                let (p, mut clip) = self.clip(a)?;
                let target = str_arg(a, "target")?;
                let keys: Vec<Key> = serde_json::from_value(a.get("keys").cloned().ok_or("keys is required")?)
                    .map_err(|e| format!("keys: {e}"))?;
                let snap = 0.5 / clip.fps.max(1.0);
                let tr = clip.track_mut(target);
                if a.get("replace").and_then(Value::as_bool).unwrap_or(false) {
                    tr.keys.clear();
                }
                for k in &keys {
                    let i = tr.set_key(k.t, k.v.clone(), snap);
                    tr.keys[i].ease = k.ease;
                }
                let n = tr.keys.len();
                // Check the result still builds before writing it.
                clip.shot_at(keys.first().map(|k| k.t).unwrap_or(0.0))?;
                self.save(&p, &clip)?;
                text(format!("{target}: {} keys set, {n} on the track", keys.len()))
            }
            "delete_track" => {
                let (p, mut clip) = self.clip(a)?;
                let target = str_arg(a, "target")?;
                let before = clip.tracks.len();
                clip.tracks.retain(|t| t.target != target);
                if clip.tracks.len() == before {
                    return Err(format!("no track {target}"));
                }
                self.save(&p, &clip)?;
                text(format!("deleted the {target} track"))
            }
            "write_clip" => {
                let p = self.path(str_arg(a, "clip")?)?;
                let body = a.get("json").ok_or("json is required: the whole clip")?;
                let body = if let Some(s) = body.as_str() { s.to_string() } else { body.to_string() };
                let clip = Clip::from_json(&body)?;
                clip.shot_at(0.0)?;
                SceneFile::from_json(&clip.shot_at(0.0)?.to_string()).map_err(|e| e.to_string())?;
                if let Some(d) = p.parent() {
                    std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
                }
                self.save(&p, &clip)?;
                text(format!(
                    "wrote {} ({} tracks, {:.1} s)",
                    rel(&p, &self.folder),
                    clip.tracks.len(),
                    clip.duration_s
                ))
            }
            "render_frame" => {
                let (p, clip) = self.clip(a)?;
                let t = a.get("t").and_then(Value::as_f64).unwrap_or(0.0) as f32;
                let w = a.get("width").and_then(Value::as_u64).unwrap_or(960) as u32;
                let h = a
                    .get("height")
                    .and_then(Value::as_u64)
                    .unwrap_or((w as f32 * clip.height as f32 / clip.width.max(1) as f32) as u64)
                    as u32;
                let png = self.render(&p, &clip, t, w.clamp(16, 3840), h.clamp(16, 2160))?;
                let mut content = vec![];
                if let Some(out) = a.get("out").and_then(Value::as_str) {
                    let o = self.path(out)?;
                    if let Some(d) = o.parent() {
                        std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
                    }
                    std::fs::write(&o, &png).map_err(|e| e.to_string())?;
                    content.push(json!({ "type": "text", "text": format!("saved {}", rel(&o, &self.folder)) }));
                }
                content.push(json!({ "type": "image", "data": base64(&png), "mimeType": "image/png" }));
                Ok(content)
            }
            "render_video" => {
                let (p, clip) = self.clip(a)?;
                let out = self.path(a.get("out").and_then(Value::as_str).unwrap_or("renders/out.mp4"))?;
                if let Some(d) = out.parent() {
                    std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
                }
                let exe = std::env::current_exe().map_err(|e| e.to_string())?;
                let mut cmd = std::process::Command::new(exe);
                cmd.arg("animate").arg(&p).arg("-o").arg(&out);
                for k in ["from", "to"] {
                    if let Some(v) = a.get(k).and_then(Value::as_f64) {
                        cmd.arg(format!("--{k}")).arg(v.to_string());
                    }
                }
                cmd.stdin(std::process::Stdio::null())
                    .stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null());
                cmd.spawn().map_err(|e| e.to_string())?;
                text(format!(
                    "rendering {} frames to {} in the background; it appears in list_assets when done",
                    clip.frames(),
                    rel(&out, &self.folder)
                ))
            }
            "submit_for_review" => {
                let stage = a.get("stage").and_then(Value::as_u64).ok_or("stage is 1 to 12")? as usize;
                if !(1..=STAGES.len()).contains(&stage) {
                    return Err("stage is 1 to 12".into());
                }
                let summary = str_arg(a, "summary")?;
                let lead = a.get("agent").and_then(Value::as_str).unwrap_or("");
                let mut p = Project::open(&self.folder);
                p.submit(stage - 1, summary, lead);
                p.save()?;
                text(format!(
                    "Stage {stage} ({}) is at its gate ({}). Stop here: the director approves, sends notes or asks for a retake in Kalaa Studio.",
                    STAGES[stage - 1].0,
                    STAGES[stage - 1].1
                ))
            }
            other => Err(format!("unknown tool {other}")),
        }
    }

    fn save(&self, p: &Path, clip: &Clip) -> Result<(), String> {
        clip.save(p)?;
        // Point the Studio at the clip being worked on.
        let mut project = Project::open(&self.folder);
        let rel = p.strip_prefix(&self.folder).ok().map(Path::to_path_buf);
        if project.last_clip != rel && self.folder.join(kalaa_anim::project::FILE).exists() {
            project.last_clip = rel;
            project.save()?;
        }
        Ok(())
    }

    fn render(&mut self, path: &Path, clip: &Clip, t: f32, w: u32, h: u32) -> Result<Vec<u8>, String> {
        if self.gpu.is_none() {
            self.gpu = Some(Headless::new().ok_or("no GPU adapter found")?);
        }
        let gpu = self.gpu.as_mut().unwrap();
        let dir = path.parent().map(Path::to_path_buf).unwrap_or_else(|| self.folder.clone());
        if self.stage.as_ref().is_none_or(|(d, _)| *d != dir) {
            self.stage = Some((dir.clone(), Stage::new(&dir)));
        }
        let stage = &mut self.stage.as_mut().unwrap().1;
        // Hair and cloth settle over the second before the frame.
        let fps = clip.fps.clamp(1.0, 120.0);
        let first = ((t - 1.0).max(0.0) * fps).round() as u32;
        let last = (t * fps).round() as u32;
        let mut result = None;
        for f in first..=last {
            let ft = if f == last { t } else { f as f32 / fps };
            let file = SceneFile::from_json(&clip.shot_at(ft)?.to_string()).map_err(|e| e.to_string())?;
            result =
                Some(stage.frame(&gpu.device, &gpu.queue, &mut gpu.renderer, &file, ft).map_err(|e| e.to_string())?);
        }
        let (scene, style) = result.ok_or("nothing to render")?;
        let (rgba, _) = gpu.render(w, h, &scene, &style);
        let mut png = Vec::new();
        image::ImageEncoder::write_image(
            image::codecs::png::PngEncoder::new(&mut png),
            &rgba,
            w,
            h,
            image::ExtendedColorType::Rgba8,
        )
        .map_err(|e| e.to_string())?;
        Ok(png)
    }
}

const INSTRUCTIONS: &str =
    "Kalaa makes anime-style animation from JSON. A clip (.json) is {fps, duration_s, width, height, \
cuts?, audio?, shot, tracks}: `shot` is the scene (objects, camera, materials, style dials) and each track keys one \
dotted path over time: objects.NAME.position, objects.NAME.rotation_deg, objects.NAME.pose.JOINT (VRM bone names \
such as rightUpperArm, Euler degrees [x, y, z]), objects.NAME.expression.happy (0-1), camera.eye, camera.target, \
camera.fov_deg, camera.shake, style.DIAL (impact, flash, speed_lines, bloom, letterbox, fog_density, ...). A key is \
[time_s, value] or [time_s, value, \"linear\"|\"step\"]. A character's look is objects.NAME.look.MATERIAL.{color, \
shade, shade2, line_color, line_width, rim, ...} (`*` for every material). Look at your work with render_frame \
before you submit it. Work one pipeline stage at a time: when a stage's deliverable is done, call \
submit_for_review and stop; the director decides at the gate in Kalaa Studio.";

fn tools() -> Value {
    let clip = json!({ "type": "string", "description": "the clip's path, relative to the project folder" });
    json!([
        { "name": "project_status", "description": "The production: its twelve pipeline stages, each one's status, lead and what is waiting at its gate.",
          "inputSchema": { "type": "object", "properties": {} } },
        { "name": "list_assets", "description": "The project's files: clips, character models (VRM/glTF), sound, renders and images.",
          "inputSchema": { "type": "object", "properties": {} } },
        { "name": "read_clip", "description": "A clip's summary (objects, cuts, tracks with key counts and times), or the whole JSON with full=true.",
          "inputSchema": { "type": "object", "properties": { "clip": clip, "full": { "type": "boolean" } }, "required": ["clip"] } },
        { "name": "get_value", "description": "The value of a dotted path (objects.ren.pose.rightUpperArm, camera.eye, style.bloom) at time t, with animation applied.",
          "inputSchema": { "type": "object", "properties": { "clip": clip, "path": { "type": "string" }, "t": { "type": "number" } }, "required": ["clip", "path"] } },
        { "name": "set_value", "description": "Set an unanimated value in the shot at a dotted path (any JSON value: a number, an array, an object).",
          "inputSchema": { "type": "object", "properties": { "clip": clip, "path": { "type": "string" }, "value": {} }, "required": ["clip", "path", "value"] } },
        { "name": "set_look", "description": "Change a character's appearance: material overrides (color, shade, shade2, line_color, line_width, rim, rim_color, specular, emissive) for one material by name, or \"*\" for all. A null field removes that override.",
          "inputSchema": { "type": "object", "properties": { "clip": clip, "object": { "type": "string" }, "material": { "type": "string" }, "fields": { "type": "object" } }, "required": ["clip", "object", "fields"] } },
        { "name": "set_keys", "description": "Key a track: keys are [time_s, value] or [time_s, value, \"linear\"|\"step\"]; a key within half a frame of another replaces it. replace=true clears the track first.",
          "inputSchema": { "type": "object", "properties": { "clip": clip, "target": { "type": "string" }, "keys": { "type": "array" }, "replace": { "type": "boolean" } }, "required": ["clip", "target", "keys"] } },
        { "name": "delete_track", "description": "Remove a track (its animation); the shot's own value stays.",
          "inputSchema": { "type": "object", "properties": { "clip": clip, "target": { "type": "string" } }, "required": ["clip", "target"] } },
        { "name": "write_clip", "description": "Create or replace a whole clip from JSON (checked before it is written).",
          "inputSchema": { "type": "object", "properties": { "clip": clip, "json": {} }, "required": ["clip", "json"] } },
        { "name": "render_frame", "description": "Render one frame at time t and return it as an image to look at (optionally also saved to out, a PNG path).",
          "inputSchema": { "type": "object", "properties": { "clip": clip, "t": { "type": "number" }, "width": { "type": "integer" }, "height": { "type": "integer" }, "out": { "type": "string" } }, "required": ["clip"] } },
        { "name": "render_video", "description": "Render a clip (or from-to seconds of it) to MP4 in the background.",
          "inputSchema": { "type": "object", "properties": { "clip": clip, "out": { "type": "string" }, "from": { "type": "number" }, "to": { "type": "number" } }, "required": ["clip"] } },
        { "name": "submit_for_review", "description": "Put a stage's finished work up at its gate (stage 1-12) with a one-line summary, then stop and wait for the director.",
          "inputSchema": { "type": "object", "properties": { "stage": { "type": "integer" }, "summary": { "type": "string" }, "agent": { "type": "string", "description": "your name: Claude Code, Codex, Antigravity" } }, "required": ["stage", "summary"] } }
    ])
}

fn str_arg<'a>(a: &'a Value, k: &str) -> Result<&'a str, String> {
    a.get(k).and_then(Value::as_str).ok_or_else(|| format!("{k} is required"))
}

fn pretty(v: &Value) -> String {
    serde_json::to_string_pretty(v).unwrap_or_default()
}

fn rel(p: &Path, base: &Path) -> String {
    p.strip_prefix(base).unwrap_or(p).display().to_string()
}

fn obj_look(clip: &Clip, object: &str, material: &str) -> String {
    clip.shot["objects"]
        .as_array()
        .and_then(|os| os.iter().find(|o| o["name"] == object))
        .map(|o| o["look"][material].to_string())
        .unwrap_or_default()
}

fn summary(clip: &Clip) -> Value {
    let objects: Vec<Value> = clip.shot["objects"]
        .as_array()
        .map(|os| {
            os.iter()
                .map(|o| {
                    let mesh = match &o["mesh"] {
                        Value::String(s) => s.clone(),
                        Value::Object(m) if m.contains_key("gltf") => {
                            format!("character {}", m["gltf"].as_str().unwrap_or(""))
                        }
                        Value::Object(m) => m.keys().next().cloned().unwrap_or_default(),
                        _ => String::new(),
                    };
                    json!({ "name": o["name"], "mesh": mesh, "position": o.get("position"), "look": o.get("look") })
                })
                .collect()
        })
        .unwrap_or_default();
    let mut tracks: BTreeMap<String, Value> = BTreeMap::new();
    for t in &clip.tracks {
        let times: Vec<f32> = t.keys.iter().map(|k| k.t).collect();
        tracks.insert(
            t.target.clone(),
            json!({ "keys": times.len(), "from": times.first(), "to": times.last(),
                    "eases": t.keys.iter().filter(|k| k.ease != Ease::Smooth).count() }),
        );
    }
    let style = clip.shot.get("style").cloned().unwrap_or(json!({}));
    json!({ "fps": clip.fps, "duration_s": clip.duration_s, "size": [clip.width, clip.height], "cuts": clip.cuts,
            "audio": clip.audio, "camera": clip.shot.get("camera"), "style": style, "objects": objects, "tracks": tracks })
}

fn list_assets(folder: &Path) -> Value {
    let mut found: BTreeMap<&str, Vec<String>> = BTreeMap::new();
    fn walk(dir: &Path, base: &Path, depth: usize, found: &mut BTreeMap<&str, Vec<String>>) {
        if depth > 5 {
            return;
        }
        let Ok(rd) = std::fs::read_dir(dir) else {
            return;
        };
        for e in rd.flatten() {
            let p = e.path();
            let name = e.file_name().to_string_lossy().into_owned();
            if p.is_dir() {
                if !name.starts_with('.') && !["target", "node_modules"].contains(&name.as_str()) {
                    walk(&p, base, depth + 1, found);
                }
                continue;
            }
            let ext = p.extension().map(|x| x.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
            let kind = match ext.as_str() {
                "json" if name != kalaa_anim::project::FILE => {
                    let ok = std::fs::read_to_string(&p)
                        .is_ok_and(|t| t.contains("\"shot\"") && t.contains("\"duration_s\""));
                    if ok {
                        "clips"
                    } else {
                        continue;
                    }
                }
                "vrm" | "glb" | "gltf" => "models",
                "wav" | "mp3" | "ogg" | "flac" => "sound",
                "mp4" | "mov" | "webm" | "gif" => "renders",
                "png" | "jpg" | "jpeg" => "images",
                _ => continue,
            };
            found.entry(kind).or_default().push(rel(&p, base));
        }
    }
    walk(folder, folder, 0, &mut found);
    for v in found.values_mut() {
        v.sort();
        v.truncate(200);
    }
    json!(found)
}

fn base64(bytes: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut s = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for c in bytes.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        s.push(T[(n >> 18) as usize & 63] as char);
        s.push(T[(n >> 12) as usize & 63] as char);
        s.push(if c.len() > 1 { T[(n >> 6) as usize & 63] as char } else { '=' });
        s.push(if c.len() > 2 { T[n as usize & 63] as char } else { '=' });
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use kalaa_anim::project::Status;

    #[test]
    fn base64_matches_rfc4648() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
    }

    #[test]
    fn paths_stay_inside_the_project() {
        let s = Server { folder: "/films/a".into(), gpu: None, stage: None };
        assert!(s.path("../b/clip.json").is_err());
        assert!(s.path("/etc/passwd").is_err());
        assert_eq!(s.path("shots/c1.json").unwrap(), PathBuf::from("/films/a/shots/c1.json"));
    }

    #[test]
    fn speaks_mcp() {
        let mut s = Server { folder: std::env::temp_dir(), gpu: None, stage: None };
        let init = s.handle(&json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": { "protocolVersion": "2025-06-18" } })).unwrap();
        assert_eq!(init["result"]["serverInfo"]["name"], "kalaa");
        assert!(s.handle(&json!({ "jsonrpc": "2.0", "method": "notifications/initialized" })).is_none());
        let list = s.handle(&json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" })).unwrap();
        assert!(list["result"]["tools"].as_array().unwrap().len() >= 10);
        let bad = s.handle(&json!({ "jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": { "name": "read_clip", "arguments": {} } })).unwrap();
        assert_eq!(bad["result"]["isError"], true);
    }

    #[test]
    fn edits_a_clip_on_disk() {
        let dir = std::env::temp_dir().join(format!("kalaa-mcp-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut s = Server { folder: dir.clone(), gpu: None, stage: None };
        let clip = json!({ "fps": 24, "duration_s": 2, "shot": { "camera": { "eye": [0, 1, 4], "target": [0, 1, 0] },
            "objects": [{ "name": "box", "mesh": "cube" }] }, "tracks": [] });
        s.call("write_clip", &json!({ "clip": "a.json", "json": clip })).unwrap();
        s.call("set_keys", &json!({ "clip": "a.json", "target": "objects.box.position", "keys": [[0, [0, 0, 0]], [1, [1, 0, 0], "linear"]] })).unwrap();
        s.call("set_look", &json!({ "clip": "a.json", "object": "box", "fields": { "color": "#ff0000" } })).unwrap();
        let v = s.call("get_value", &json!({ "clip": "a.json", "path": "objects.box.position", "t": 0.5 })).unwrap();
        assert!(v[0]["text"].as_str().unwrap().contains("0.5"));
        let back = Clip::load(&dir.join("a.json")).unwrap();
        assert_eq!(back.shot["objects"][0]["look"]["*"]["color"], "#ff0000");
        s.call("submit_for_review", &json!({ "stage": 8, "summary": "box slides", "agent": "Codex" })).unwrap();
        assert_eq!(Project::open(&dir).stages[7].status, Status::Review);
        std::fs::remove_dir_all(&dir).ok();
    }
}
