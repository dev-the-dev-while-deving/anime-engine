//! The side panels: the Scene list and the project's Assets on the left; the Render and Pipeline tabs on
//! the right.

use std::path::{Path, PathBuf};

use egui::{RichText, Ui};
use serde_json::{json, Value};

use crate::app::{LeftTab, Studio};
use crate::doc::Doc;
use crate::export::{Job, JobState, Settings};
use crate::inspector::CAMERA;
use crate::pipeline::{Status, STAGES};
use crate::theme;

// ---------------------------------------------------------------------------------------------- assets

#[derive(Default)]
pub struct Assets {
    pub clips: Vec<PathBuf>,
    pub models: Vec<PathBuf>,
    pub audio: Vec<PathBuf>,
    pub renders: Vec<PathBuf>,
    pub images: Vec<PathBuf>,
    /// A clip waiting to open once the user decides about unsaved changes.
    pending_open: Option<PathBuf>,
}

const SKIP: [&str; 4] = ["target", ".git", "node_modules", ".venv"];

impl Assets {
    /// Find the project's files: clips (Kalaa JSON), models (VRM, glTF), sound, renders and images.
    pub fn rescan(&mut self, folder: &Path) {
        let pending = self.pending_open.take();
        *self = Self::default();
        self.pending_open = pending;
        self.walk(folder, 0);
        for list in [&mut self.clips, &mut self.models, &mut self.audio, &mut self.renders, &mut self.images] {
            list.sort();
        }
    }

    fn walk(&mut self, dir: &Path, depth: usize) {
        if depth > 5 {
            return;
        }
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for e in entries.flatten() {
            let path = e.path();
            let name = e.file_name().to_string_lossy().into_owned();
            if path.is_dir() {
                if !SKIP.contains(&name.as_str()) && !name.starts_with('.') {
                    self.walk(&path, depth + 1);
                }
                continue;
            }
            let ext = path.extension().map(|x| x.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
            match ext.as_str() {
                "json" if name != crate::pipeline::FILE && is_clip(&path) => self.clips.push(path),
                "vrm" | "glb" | "gltf" => self.models.push(path),
                "wav" | "mp3" | "ogg" | "flac" | "m4a" => self.audio.push(path),
                "mp4" | "mov" | "webm" | "gif" => self.renders.push(path),
                "png" | "jpg" | "jpeg" => self.images.push(path),
                _ => {}
            }
        }
    }
}

/// A Kalaa clip has a `shot` and a `duration_s`; checked without parsing big files whole.
fn is_clip(path: &Path) -> bool {
    let Ok(meta) = std::fs::metadata(path) else {
        return false;
    };
    if meta.len() > 64 << 20 {
        return false;
    }
    let Ok(text) = std::fs::read_to_string(path) else {
        return false;
    };
    text.contains("\"shot\"") && text.contains("\"duration_s\"")
}

/// `path` relative to `base` when it is inside it, else as it is.
pub fn relative(path: &Path, base: &Path) -> PathBuf {
    let canon = |p: &Path| p.canonicalize().unwrap_or_else(|_| p.to_path_buf());
    let (p, b) = (canon(path), canon(base));
    p.strip_prefix(&b).map(Path::to_path_buf).unwrap_or(p)
}

fn file_name(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

// ---------------------------------------------------------------------------------------------- left

pub fn left(app: &mut Studio, ui: &mut Ui) {
    ui.horizontal(|ui| {
        ui.selectable_value(&mut app.left_tab, LeftTab::Scene, "Scene");
        ui.selectable_value(&mut app.left_tab, LeftTab::Assets, "Assets");
        let busy = if app.agents.running() { "Agents (working)" } else { "Agents" };
        ui.selectable_value(&mut app.left_tab, LeftTab::Agents, busy);
    });
    ui.separator();
    if app.left_tab == LeftTab::Agents {
        crate::agents::show(app, ui);
        return;
    }
    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| match app.left_tab {
        LeftTab::Scene => scene(app, ui),
        LeftTab::Assets => assets(app, ui),
        LeftTab::Agents => {}
    });
}

fn scene(app: &mut Studio, ui: &mut Ui) {
    let sel = app.doc.selected_object.clone();
    if ui.selectable_label(sel.as_deref() == Some(CAMERA), RichText::new("🎥  Camera").color(theme::CAMERA)).clicked()
    {
        app.doc.selected_object = Some(CAMERA.into());
        app.right_tab = crate::app::RightTab::Object;
    }
    let objects: Vec<Value> = app.doc.clip.shot.get("objects").and_then(Value::as_array).cloned().unwrap_or_default();
    for o in &objects {
        let name = o.get("name").and_then(Value::as_str).unwrap_or("?").to_string();
        let visible = o.get("visible").and_then(Value::as_bool).unwrap_or(true);
        let (icon, color) = match o.get("mesh") {
            Some(m) if m.get("gltf").is_some() => ("👤", theme::POSE),
            Some(m) if m.get("sword").is_some() => ("🗡", theme::TEXT),
            _ if o.get("attach").is_some() => ("🔗", theme::TEXT),
            _ => ("◼", theme::MUTED),
        };
        let animated =
            app.doc.clip.tracks.iter().any(|t| t.target.starts_with(&format!("objects.{name}.")) && !t.keys.is_empty());
        ui.horizontal(|ui| {
            let eye = if visible { "👁" } else { "–" };
            if ui
                .add(egui::Button::new(RichText::new(eye).color(theme::MUTED)).frame(false))
                .on_hover_text("Show or hide")
                .clicked()
            {
                app.doc.set_shot_value(&format!("objects.{name}.visible"), json!(!visible), None);
            }
            let text = RichText::new(format!("{icon}  {name}{}", if animated { "  ·" } else { "" }))
                .color(if visible { color } else { theme::MUTED });
            let r = ui.selectable_label(sel.as_deref() == Some(name.as_str()), text);
            if r.clicked() {
                app.doc.selected_object = Some(name.clone());
                app.right_tab = crate::app::RightTab::Object;
            }
            r.context_menu(|ui| {
                if ui.button("Duplicate").clicked() {
                    duplicate(app, &name);
                    ui.close();
                }
                if ui.button("Delete (and its animation)").clicked() {
                    delete(app, &name);
                    ui.close();
                }
            });
        });
    }
    ui.add_space(8.0);
    ui.menu_button("+ Add", |ui| {
        for (label, mesh) in
            [("Cube", "cube"), ("Sphere", "sphere"), ("Cylinder", "cylinder"), ("Plane", "plane"), ("Torus", "torus")]
        {
            if ui.button(label).clicked() {
                add_object(
                    app,
                    mesh,
                    json!({ "mesh": mesh, "position": [0.0, 0.5, 0.0], "material": { "color": "#c9d3ea" } }),
                );
                ui.close();
            }
        }
        if ui.button("Sword").clicked() {
            add_object(app, "sword", json!({ "mesh": { "sword": {} }, "position": [0.0, 1.0, 0.0] }));
            ui.close();
        }
        ui.separator();
        ui.label(RichText::new("Characters: Assets tab, then Add to shot").small().color(theme::MUTED));
    });
    ui.add_space(12.0);
    if !app.doc.clip.cuts.is_empty() {
        ui.label(RichText::new("Cuts").strong());
        let cuts = app.doc.clip.cuts.clone();
        let now = app.doc.clip.cut_at(app.t);
        for (i, c) in cuts.iter().enumerate() {
            if ui.selectable_label(now == Some(i), format!("{:>2}  {}  ({:.1} s)", i + 1, c.name, c.start_s)).clicked()
            {
                app.set_time(c.start_s);
            }
        }
    }
}

fn unique_name(doc: &Doc, base: &str) -> String {
    let names = doc.object_names();
    if !names.iter().any(|n| n == base) {
        return base.to_string();
    }
    (2..).map(|i| format!("{base}{i}")).find(|n| !names.contains(n)).unwrap()
}

fn add_object(app: &mut Studio, base: &str, mut obj: Value) {
    let name = unique_name(&app.doc, base);
    obj["name"] = json!(name);
    app.doc.edit(&format!("add {name}"), None, |clip| {
        if !clip.shot["objects"].is_array() {
            clip.shot["objects"] = json!([]);
        }
        clip.shot["objects"].as_array_mut().unwrap().push(obj);
    });
    app.doc.selected_object = Some(name);
    app.right_tab = crate::app::RightTab::Object;
}

fn duplicate(app: &mut Studio, name: &str) {
    let Some(mut o) =
        app.doc.clip.shot["objects"].as_array().and_then(|a| a.iter().find(|o| o["name"] == name)).cloned()
    else {
        return;
    };
    if let Some(p) = o.get("position").and_then(Value::as_array).cloned() {
        let x = p.first().and_then(Value::as_f64).unwrap_or(0.0) + 1.0;
        o["position"][0] = json!(x);
    }
    add_object(app, name, o);
}

fn delete(app: &mut Studio, name: &str) {
    let prefix = format!("objects.{name}.");
    app.doc.edit(&format!("delete {name}"), None, |clip| {
        if let Some(a) = clip.shot["objects"].as_array_mut() {
            a.retain(|o| o["name"] != name);
        }
        clip.tracks.retain(|t| !t.target.starts_with(&prefix));
    });
    app.doc.selected_keys.clear();
    app.doc.selected_object = None;
}

fn assets(app: &mut Studio, ui: &mut Ui) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(app.project.folder.display().to_string()).small().color(theme::MUTED));
        if ui.small_button("⟳").on_hover_text("Look for new files").clicked() {
            let folder = app.project.folder.clone();
            app.assets.rescan(&folder);
        }
    });
    if let Some(p) = app.assets.pending_open.clone() {
        egui::Frame::new().fill(theme::RAISED).inner_margin(8).corner_radius(6).show(ui, |ui| {
            ui.label(format!("{} has unsaved changes.", app.doc.title().trim_end_matches(" *")));
            ui.horizontal(|ui| {
                if ui.button("Save, then open").clicked() {
                    app.save();
                    if !app.doc.dirty() {
                        app.open_clip(&p);
                    }
                    app.assets.pending_open = None;
                }
                if ui.button("Discard").clicked() {
                    app.open_clip(&p);
                    app.assets.pending_open = None;
                }
                if ui.button("Cancel").clicked() {
                    app.assets.pending_open = None;
                }
            });
        });
    }
    let base = app.project.folder.clone();
    let clip_dir = app.doc.base_dir();

    ui.label(RichText::new(format!("Clips ({})", app.assets.clips.len())).strong());
    for p in app.assets.clips.clone() {
        let open = app.doc.path.as_deref().is_some_and(|d| d.canonicalize().ok() == p.canonicalize().ok());
        let r =
            ui.selectable_label(open, format!("🎞  {}", relative(&p, &base).display())).on_hover_text("Click to open");
        if r.clicked() && !open {
            if app.doc.dirty() {
                app.assets.pending_open = Some(p.clone());
            } else {
                app.open_clip(&p);
            }
        }
    }
    ui.add_space(6.0);
    ui.label(RichText::new(format!("Characters and models ({})", app.assets.models.len())).strong());
    for p in app.assets.models.clone() {
        ui.horizontal(|ui| {
            ui.label(format!("👤  {}", relative(&p, &base).display()));
            if ui.small_button("Add to shot").clicked() {
                let stem = p.file_stem().map(|s| s.to_string_lossy().to_lowercase().replace([' ', '.'], "_")).unwrap_or("character".into());
                let rel = relative(&p, &clip_dir);
                add_object(
                    app,
                    &stem,
                    json!({ "mesh": { "gltf": rel }, "position": [0.0, 0.0, 0.0], "rotation_deg": [0.0, 0.0, 0.0], "plant": 0.0, "springs": true }),
                );
            }
        });
    }
    ui.add_space(6.0);
    ui.label(RichText::new(format!("Sound ({})", app.assets.audio.len())).strong());
    let current = app.doc.clip.audio.as_ref().map(|a| clip_dir.join(a));
    for p in app.assets.audio.clone() {
        ui.horizontal(|ui| {
            let using = current.as_ref().is_some_and(|c| c.canonicalize().ok() == p.canonicalize().ok());
            ui.label(RichText::new(format!("♪  {}", relative(&p, &base).display())).color(if using {
                theme::ACCENT
            } else {
                theme::TEXT
            }));
            if !using && ui.small_button("Use as soundtrack").clicked() {
                let rel = relative(&p, &clip_dir);
                app.doc.edit("set soundtrack", None, |clip| clip.audio = Some(rel));
            }
        });
    }
    ui.add_space(6.0);
    ui.label(RichText::new(format!("Renders ({})", app.assets.renders.len())).strong());
    for p in &app.assets.renders {
        ui.label(RichText::new(format!("▶  {}", relative(p, &base).display())).color(theme::MUTED));
    }
    if !app.assets.images.is_empty() {
        ui.add_space(6.0);
        egui::CollapsingHeader::new(RichText::new(format!("Images ({})", app.assets.images.len())).strong()).show(
            ui,
            |ui| {
                for p in &app.assets.images {
                    ui.label(RichText::new(relative(p, &base).display().to_string()).small().color(theme::MUTED));
                }
            },
        );
    }
}

// ---------------------------------------------------------------------------------------------- render

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Range {
    Whole,
    Cut,
    Custom,
}

pub struct ExportForm {
    pub out: String,
    pub width: u32,
    pub height: u32,
    pub range: Range,
    pub from_s: f32,
    pub to_s: f32,
    /// Draft: no supersampling (fast); otherwise the shot's own quality.
    pub draft: bool,
    pub audio: bool,
}

impl Default for ExportForm {
    fn default() -> Self {
        Self {
            out: "renders/clip.mp4".into(),
            width: 1280,
            height: 720,
            range: Range::Whole,
            from_s: 0.0,
            to_s: 1.0,
            draft: false,
            audio: true,
        }
    }
}

impl ExportForm {
    pub fn for_doc(doc: &Doc) -> Self {
        let stem = doc
            .path
            .as_ref()
            .and_then(|p| p.file_stem())
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or("clip".into());
        Self {
            out: format!("renders/{stem}.mp4"),
            width: doc.clip.width,
            height: doc.clip.height,
            to_s: doc.clip.duration_s,
            ..Default::default()
        }
    }
}

pub fn render_tab(app: &mut Studio, ui: &mut Ui) {
    ui.heading("Render");
    ui.label(
        RichText::new("Renders run in the background with their own GPU renderer; keep working while they go.")
            .color(theme::MUTED)
            .small(),
    );
    ui.add_space(4.0);
    let f = &mut app.export;
    egui::Grid::new("export").num_columns(2).spacing([10.0, 6.0]).show(ui, |ui| {
        ui.label("Save to");
        ui.horizontal(|ui| {
            ui.add(egui::TextEdit::singleline(&mut f.out).desired_width(180.0));
            if ui.small_button("…").clicked() {
                if let Some(p) = rfd::FileDialog::new()
                    .add_filter("MP4 video", &["mp4"])
                    .set_directory(&app.project.folder)
                    .save_file()
                {
                    f.out = relative(&p, &app.project.folder).display().to_string();
                }
            }
        });
        ui.end_row();
        ui.label("Size");
        ui.horizontal(|ui| {
            ui.add(egui::DragValue::new(&mut f.width).range(16..=7680));
            ui.label("×");
            ui.add(egui::DragValue::new(&mut f.height).range(16..=4320));
            ui.menu_button("⏷", |ui| {
                for (label, w, h) in [
                    ("Clip size", app.doc.clip.width, app.doc.clip.height),
                    ("1080p", 1920, 1080),
                    ("720p", 1280, 720),
                    ("Vertical 1080×1920", 1080, 1920),
                    ("Square 1080", 1080, 1080),
                ] {
                    if ui.button(format!("{label}  {w}×{h}")).clicked() {
                        f.width = w;
                        f.height = h;
                        ui.close();
                    }
                }
            });
        });
        ui.end_row();
        ui.label("Frames");
        ui.vertical(|ui| {
            ui.horizontal(|ui| {
                ui.radio_value(&mut f.range, Range::Whole, "Whole clip");
                ui.add_enabled_ui(!app.doc.clip.cuts.is_empty(), |ui| {
                    ui.radio_value(&mut f.range, Range::Cut, "This cut")
                });
                ui.radio_value(&mut f.range, Range::Custom, "From–to");
            });
            if f.range == Range::Custom {
                ui.horizontal(|ui| {
                    ui.add(
                        egui::DragValue::new(&mut f.from_s)
                            .speed(0.05)
                            .range(0.0..=app.doc.clip.duration_s)
                            .suffix(" s"),
                    );
                    ui.label("to");
                    ui.add(
                        egui::DragValue::new(&mut f.to_s).speed(0.05).range(0.0..=app.doc.clip.duration_s).suffix(" s"),
                    );
                });
            }
        });
        ui.end_row();
        ui.label("Quality");
        ui.horizontal(|ui| {
            ui.radio_value(&mut f.draft, false, "Final");
            ui.radio_value(&mut f.draft, true, "Draft (fast)");
        });
        ui.end_row();
        ui.label("Sound");
        ui.add_enabled_ui(app.doc.clip.audio.is_some(), |ui| {
            let text = app
                .doc
                .clip
                .audio
                .as_ref()
                .map(|a| format!("Add {}", file_name(a)))
                .unwrap_or("No soundtrack (set one in Assets)".into());
            ui.checkbox(&mut f.audio, text);
        });
        ui.end_row();
    });
    ui.add_space(6.0);
    if ui.add(egui::Button::new(RichText::new("▶  Render MP4").strong()).min_size(egui::vec2(140.0, 28.0))).clicked()
    {
        start_render(app);
    }
    ui.add_space(10.0);
    ui.label(RichText::new("Queue").strong());
    if app.jobs.is_empty() {
        ui.label(RichText::new("Nothing rendered yet.").color(theme::MUTED));
    }
    for job in app.jobs.iter().rev() {
        egui::Frame::new().fill(theme::RAISED).inner_margin(8).corner_radius(6).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new(&job.name).strong());
            let done = job.done.load(std::sync::atomic::Ordering::Relaxed);
            match job.state() {
                JobState::Running => {
                    ui.add(
                        egui::ProgressBar::new(done as f32 / job.total.max(1) as f32)
                            .text(format!("frame {done} / {}", job.total)),
                    );
                    if ui.small_button("Cancel").clicked() {
                        job.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
                    }
                }
                JobState::Done(secs) => {
                    ui.label(RichText::new(format!("Done: {} frames in {secs:.0} s", job.total)).color(theme::GOOD));
                    ui.label(RichText::new(job.out.display().to_string()).small().color(theme::MUTED));
                }
                JobState::Failed(e) => {
                    ui.label(RichText::new(format!("Failed: {e}")).color(theme::WARN));
                }
                JobState::Cancelled => {
                    ui.label(RichText::new("Cancelled").color(theme::MUTED));
                }
            }
        });
        ui.add_space(4.0);
    }
}

fn start_render(app: &mut Studio) {
    let f = &app.export;
    let (from_s, to_s) = match f.range {
        Range::Whole => (0.0, app.doc.clip.duration_s),
        Range::Cut => app
            .doc
            .clip
            .cut_at(app.t)
            .map(|i| {
                let a = app.doc.clip.cuts[i].start_s;
                (a, app.doc.clip.cuts.get(i + 1).map(|c| c.start_s).unwrap_or(app.doc.clip.duration_s))
            })
            .unwrap_or((0.0, app.doc.clip.duration_s)),
        Range::Custom => (f.from_s.min(f.to_s), f.from_s.max(f.to_s)),
    };
    let out = {
        let p = PathBuf::from(&f.out);
        if p.is_absolute() {
            p
        } else {
            app.project.folder.join(p)
        }
    };
    if let Some(dir) = out.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let base = app.doc.base_dir();
    let audio = if f.audio { app.doc.clip.audio.as_ref().map(|a| base.join(a)) } else { None };
    let settings =
        Settings { width: f.width, height: f.height, from_s, to_s, render_scale: f.draft.then_some(1.0), audio };
    app.status = format!("Rendering {}", out.display());
    app.jobs.push(Job::start(app.doc.clip.clone(), base, out, settings));
}

// ---------------------------------------------------------------------------------------------- pipeline

pub fn pipeline_tab(app: &mut Studio, ui: &mut Ui) {
    let i = app.gate_stage.min(STAGES.len() - 1);
    let (name, gate, deliverable) = STAGES[i];
    ui.horizontal(|ui| {
        if ui.add_enabled(i > 0, egui::Button::new("◀")).clicked() {
            app.gate_stage = i - 1;
        }
        ui.heading(format!("{}. {name}", i + 1));
        if ui.add_enabled(i + 1 < STAGES.len(), egui::Button::new("▶")).clicked() {
            app.gate_stage = i + 1;
        }
    });
    let st = app.project.stages[i].status;
    let color = match st {
        Status::Approved => theme::GOOD,
        Status::Review => theme::ACCENT,
        Status::Notes | Status::Retake => theme::WARN,
        _ => theme::MUTED,
    };
    ui.label(RichText::new(st.label()).color(color).strong());
    ui.label(RichText::new(format!("Delivers: {deliverable}")).color(theme::MUTED));
    ui.label(RichText::new(format!("Gate: {gate}")).color(theme::MUTED));
    ui.add_space(6.0);
    let mut changed = false;
    egui::Grid::new("stage").num_columns(2).spacing([10.0, 6.0]).show(ui, |ui| {
        ui.label("Lead");
        changed |= ui
            .add(
                egui::TextEdit::singleline(&mut app.project.stages[i].lead)
                    .hint_text("Claude Code, Codex, Antigravity or a person")
                    .desired_width(200.0),
            )
            .lost_focus();
        ui.end_row();
        ui.label("At the gate");
        changed |= ui
            .add(
                egui::TextEdit::singleline(&mut app.project.stages[i].submission)
                    .hint_text("what is up for review")
                    .desired_width(200.0),
            )
            .lost_focus();
        ui.end_row();
    });
    ui.add_space(6.0);
    let mut decision = None;
    if st != Status::Review && st != Status::Approved && ui.button("Submit for review").clicked() {
        decision = Some(Status::Review);
    }
    if st == Status::Review || st == Status::Notes || st == Status::Retake || st == Status::InProgress {
        egui::Frame::new().fill(theme::RAISED).inner_margin(10).corner_radius(8).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new(format!("Gate: {gate}")).strong());
            ui.add(
                egui::TextEdit::multiline(&mut app.gate_note)
                    .hint_text("Notes for the team (needed for Notes and Retake)")
                    .desired_rows(3)
                    .desired_width(f32::INFINITY),
            );
            ui.horizontal(|ui| {
                if ui.add(egui::Button::new(RichText::new("✔ Approve").color(theme::GOOD))).clicked() {
                    decision = Some(Status::Approved);
                }
                let has_note = !app.gate_note.trim().is_empty();
                if ui.add_enabled(has_note, egui::Button::new("✏ Notes")).clicked() {
                    decision = Some(Status::Notes);
                }
                if ui.add_enabled(has_note, egui::Button::new(RichText::new("↺ Retake").color(theme::WARN))).clicked()
                {
                    decision = Some(Status::Retake);
                }
            });
        });
    }
    if st == Status::Approved && ui.button("Reopen this stage").clicked() {
        decision = Some(Status::InProgress);
    }
    if let Some(d) = decision {
        let note = app.gate_note.trim().to_string();
        app.project.decide(i, d, &note);
        app.gate_note.clear();
        changed = true;
        app.status = format!("{name}: {}", d.label());
    }
    if changed {
        if let Err(e) = app.project.save() {
            app.status = e;
        }
    }
    let log = &app.project.stages[i].log;
    if !log.is_empty() {
        ui.add_space(8.0);
        ui.label(RichText::new("History").strong());
        for line in log.iter().rev() {
            ui.label(RichText::new(format!("• {line}")).small());
        }
    }
}
