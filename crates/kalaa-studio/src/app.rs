//! The Studio window: menus and the pipeline strip on top, scene and assets on the left, the live viewport
//! in the middle, the inspector on the right and the timeline along the bottom.

use std::path::{Path, PathBuf};
use std::time::Instant;

use egui::{Color32, Key, RichText};
use glam::Vec3;

use crate::doc::Doc;
use crate::export::Job;
use crate::pipeline::Project;
use crate::preview::{Orbit, Preview};
use crate::theme;
use crate::timeline::TimelineView;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum RightTab {
    Object,
    Effects,
    Render,
    Pipeline,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum LeftTab {
    Scene,
    Assets,
    Agents,
}

pub struct Studio {
    pub doc: Doc,
    pub project: Project,
    pub preview: Option<Preview>,
    render_state: Option<eframe::egui_wgpu::RenderState>,
    /// The playhead, seconds.
    pub t: f32,
    pub playing: bool,
    last_tick: Option<Instant>,
    pub looping: bool,
    /// Play from this time to this one (the current cut, or the whole clip).
    pub play_range: Option<(f32, f32)>,
    pub free_cam: bool,
    pub orbit: Orbit,
    /// Preview supersampling as a share of the shot's own (1 = as the final looks).
    pub quality: f32,
    pub jobs: Vec<Job>,
    pub right_tab: RightTab,
    pub left_tab: LeftTab,
    pub timeline: TimelineView,
    pub status: String,
    pub gate_stage: usize,
    pub gate_note: String,
    pub export: crate::side::ExportForm,
    pub assets: crate::side::Assets,
    pub inspect: crate::inspector::State,
    pub agents: crate::agents::Agents,
    /// What the files on disk looked like when last read or written, to notice an agent's edits.
    disk: Disk,
    /// The open clip changed on disk while it had unsaved edits here.
    pub disk_changed: bool,
}

#[derive(Default)]
struct Disk {
    checked: Option<Instant>,
    clip: Option<std::time::SystemTime>,
    project: Option<std::time::SystemTime>,
}

fn mtime(p: &Path) -> Option<std::time::SystemTime> {
    std::fs::metadata(p).and_then(|m| m.modified()).ok()
}

impl Studio {
    pub fn new(cc: &eframe::CreationContext<'_>, arg: Option<PathBuf>) -> Self {
        theme::apply(&cc.egui_ctx);
        let render_state = cc.wgpu_render_state.clone();
        let preview = render_state.as_ref().map(Preview::new);
        let (folder, clip) = match &arg {
            Some(p) if p.is_dir() => (p.clone(), None),
            Some(p) => (
                p.parent().filter(|d| !d.as_os_str().is_empty()).map(Path::to_path_buf).unwrap_or_else(|| ".".into()),
                Some(p.clone()),
            ),
            None => (std::env::current_dir().unwrap_or_default(), None),
        };
        let project = Project::open(&folder);
        let clip = clip.or_else(|| project.last_clip.as_ref().map(|c| folder.join(c)));
        let mut status = String::new();
        let doc = match clip.as_deref().map(Doc::load) {
            Some(Ok(d)) => d,
            Some(Err(e)) => {
                status = e;
                Doc::blank()
            }
            None => Doc::blank(),
        };
        let mut s = Self {
            orbit: Orbit::from_camera(Vec3::new(0.0, 1.2, 4.0), Vec3::new(0.0, 1.0, 0.0), 30.0),
            doc,
            gate_stage: project.current(),
            project,
            preview,
            render_state,
            t: 0.0,
            playing: false,
            last_tick: None,
            looping: true,
            play_range: None,
            free_cam: false,
            quality: 0.5,
            jobs: Vec::new(),
            right_tab: RightTab::Object,
            left_tab: LeftTab::Scene,
            timeline: TimelineView::default(),
            status,
            gate_note: String::new(),
            export: Default::default(),
            assets: Default::default(),
            inspect: Default::default(),
            agents: Default::default(),
            disk: Disk::default(),
            disk_changed: false,
        };
        s.after_open();
        if s.preview.is_none() {
            s.status = "No GPU renderer: the viewport is off (start the Studio with the wgpu renderer)".into();
        }
        s
    }

    /// Remember the files as they are now (after opening or saving them here).
    fn remember_disk(&mut self) {
        self.disk.clip = self.doc.path.as_deref().and_then(mtime);
        self.disk.project = mtime(&self.project.folder.join(crate::pipeline::FILE));
        self.disk_changed = false;
    }

    /// Pick up changes an agent (or another program) made to the open clip and the pipeline.
    fn watch(&mut self) {
        if self.disk.checked.is_some_and(|c| c.elapsed().as_millis() < 400) {
            return;
        }
        self.disk.checked = Some(Instant::now());
        let project = mtime(&self.project.folder.join(crate::pipeline::FILE));
        if project != self.disk.project {
            self.disk.project = project;
            let last = self.project.last_clip.clone();
            self.project = crate::pipeline::Project::open(&self.project.folder.clone());
            self.project.last_clip = last;
        }
        let Some(path) = self.doc.path.clone() else {
            return;
        };
        let now = mtime(&path);
        if now == self.disk.clip || now.is_none() {
            return;
        }
        if self.doc.dirty() {
            self.disk_changed = true;
            self.disk.clip = now;
            return;
        }
        self.reload_from_disk();
    }

    /// Read the open clip again, keeping the playhead, the selection and the camera.
    pub fn reload_from_disk(&mut self) {
        let Some(path) = self.doc.path.clone() else {
            return;
        };
        match Doc::load(&path) {
            Ok(mut d) => {
                d.selected_object = self.doc.selected_object.clone();
                d.revision = self.doc.revision + 1;
                d.saved_revision = d.revision;
                self.doc = d;
                self.status = format!(
                    "Reloaded {}: changed on disk",
                    path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
                );
                self.remember_disk();
            }
            Err(e) => {
                // A half-written file: try again on the next check.
                self.status = e;
                self.disk.clip = None;
            }
        }
    }

    fn after_open(&mut self) {
        self.t = 0.0;
        self.playing = false;
        if let Some(p) = &mut self.preview {
            p.reset();
        }
        self.reset_free_cam();
        self.export = crate::side::ExportForm::for_doc(&self.doc);
        self.assets.rescan(&self.project.folder);
        self.timeline.fit = true;
        self.remember_disk();
    }

    pub fn reset_free_cam(&mut self) {
        let cam = self.doc.clip.shot_at(self.t).ok().map(|s| s["camera"].clone()).unwrap_or_default();
        let v = |k: &str, d: Vec3| {
            cam.get(k)
                .and_then(|a| a.as_array())
                .map(|a| {
                    Vec3::new(
                        a[0].as_f64().unwrap_or(0.0) as f32,
                        a[1].as_f64().unwrap_or(0.0) as f32,
                        a[2].as_f64().unwrap_or(0.0) as f32,
                    )
                })
                .unwrap_or(d)
        };
        let fov = cam.get("fov_deg").and_then(|f| f.as_f64()).unwrap_or(30.0) as f32;
        self.orbit = Orbit::from_camera(v("eye", Vec3::new(0.0, 1.2, 4.0)), v("target", Vec3::new(0.0, 1.0, 0.0)), fov);
    }

    pub fn open_clip(&mut self, path: &Path) {
        match Doc::load(path) {
            Ok(d) => {
                self.doc = d;
                self.project.last_clip = path.strip_prefix(&self.project.folder).ok().map(Path::to_path_buf);
                self.status = format!("Opened {}", path.display());
                self.after_open();
            }
            Err(e) => self.status = e,
        }
    }

    pub fn open_folder(&mut self, folder: &Path) {
        self.project = Project::open(folder);
        self.gate_stage = self.project.current();
        self.assets.rescan(folder);
        if let Some(c) = self.project.last_clip.clone() {
            self.open_clip(&folder.join(c));
        }
    }

    pub fn save(&mut self) {
        if self.doc.path.is_none() {
            self.save_as();
            return;
        }
        self.status = match self.doc.save() {
            Ok(()) => format!("Saved {}", self.doc.title()),
            Err(e) => e,
        };
        self.remember_disk();
    }

    pub fn save_as(&mut self) {
        let dialog = rfd::FileDialog::new().add_filter("Kalaa clip", &["json"]).set_directory(&self.project.folder);
        if let Some(path) = dialog.save_file() {
            self.status = match self.doc.save_as(&path) {
                Ok(()) => {
                    self.project.last_clip = path.strip_prefix(&self.project.folder).ok().map(Path::to_path_buf);
                    format!("Saved {}", path.display())
                }
                Err(e) => e,
            };
            self.remember_disk();
        }
    }

    pub fn duration(&self) -> f32 {
        self.doc.clip.duration_s.max(1.0 / self.fps())
    }

    pub fn fps(&self) -> f32 {
        self.doc.clip.fps.clamp(1.0, 120.0)
    }

    /// The playhead snapped to the frame it shows.
    pub fn frame(&self) -> u32 {
        (self.t * self.fps()).round() as u32
    }

    pub fn set_time(&mut self, t: f32) {
        self.t = t.clamp(0.0, self.duration());
    }

    pub fn step(&mut self, frames: i32) {
        self.playing = false;
        let f = (self.frame() as i32 + frames).max(0) as f32;
        self.set_time(f / self.fps());
    }

    fn tick(&mut self, ctx: &egui::Context) {
        if !self.playing {
            self.last_tick = None;
            return;
        }
        let now = Instant::now();
        let dt = self.last_tick.map(|l| (now - l).as_secs_f32()).unwrap_or(0.0).min(0.25);
        self.last_tick = Some(now);
        let (a, b) = self.play_range.unwrap_or((0.0, self.duration()));
        let mut t = self.t + dt;
        if t >= b {
            if self.looping {
                t = a + (t - b).rem_euclid((b - a).max(1e-3));
            } else {
                t = b;
                self.playing = false;
            }
        }
        self.t = t;
        ctx.request_repaint();
    }

    fn shortcuts(&mut self, ctx: &egui::Context) {
        if ctx.egui_wants_keyboard_input() {
            return;
        }
        let (mut undo, mut redo, mut save) = (false, false, false);
        ctx.input_mut(|i| {
            if i.consume_key(egui::Modifiers::COMMAND | egui::Modifiers::SHIFT, Key::Z)
                || i.consume_key(egui::Modifiers::COMMAND, Key::Y)
            {
                redo = true;
            }
            if i.consume_key(egui::Modifiers::COMMAND, Key::Z) {
                undo = true;
            }
            if i.consume_key(egui::Modifiers::COMMAND, Key::S) {
                save = true;
            }
        });
        if undo {
            self.doc.undo();
        }
        if redo {
            self.doc.redo();
        }
        if save {
            self.save();
        }
        let (space, left, right, home, end, del) = ctx.input(|i| {
            (
                i.key_pressed(Key::Space),
                i.key_pressed(Key::ArrowLeft),
                i.key_pressed(Key::ArrowRight),
                i.key_pressed(Key::Home),
                i.key_pressed(Key::End),
                i.key_pressed(Key::Delete) || i.key_pressed(Key::Backspace),
            )
        });
        if space {
            self.playing = !self.playing;
        }
        if left {
            self.step(-1);
        }
        if right {
            self.step(1);
        }
        if home {
            self.set_time(0.0);
        }
        if end {
            self.set_time(self.duration());
        }
        if del && !self.doc.selected_keys.is_empty() {
            crate::timeline::delete_selected(&mut self.doc);
        }
    }

    fn menu(&mut self, ui: &mut egui::Ui) {
        egui::MenuBar::new().ui(ui, |ui| {
            ui.label(RichText::new("Kalaa Studio").strong().color(theme::ACCENT));
            ui.menu_button("File", |ui| {
                if ui.button("New clip").clicked() {
                    self.doc = Doc::blank();
                    self.after_open();
                    ui.close();
                }
                if ui.button("Open clip…").clicked() {
                    if let Some(p) = rfd::FileDialog::new()
                        .add_filter("Kalaa clip", &["json"])
                        .set_directory(&self.project.folder)
                        .pick_file()
                    {
                        self.open_clip(&p);
                    }
                    ui.close();
                }
                if ui.button("Open project folder…").clicked() {
                    if let Some(p) = rfd::FileDialog::new().set_directory(&self.project.folder).pick_folder() {
                        self.open_folder(&p);
                    }
                    ui.close();
                }
                ui.separator();
                if ui.button("Save   Ctrl+S").clicked() {
                    self.save();
                    ui.close();
                }
                if ui.button("Save as…").clicked() {
                    self.save_as();
                    ui.close();
                }
            });
            ui.menu_button("Edit", |ui| {
                let u = self.doc.undo_label().map(|l| format!("Undo {l}"));
                if ui.add_enabled(u.is_some(), egui::Button::new(u.unwrap_or("Undo".into()))).clicked() {
                    self.doc.undo();
                    ui.close();
                }
                let r = self.doc.redo_label().map(|l| format!("Redo {l}"));
                if ui.add_enabled(r.is_some(), egui::Button::new(r.unwrap_or("Redo".into()))).clicked() {
                    self.doc.redo();
                    ui.close();
                }
                ui.separator();
                if ui
                    .add_enabled(!self.doc.selected_keys.is_empty(), egui::Button::new("Delete selected keys"))
                    .clicked()
                {
                    crate::timeline::delete_selected(&mut self.doc);
                    ui.close();
                }
            });
            ui.menu_button("View", |ui| {
                ui.checkbox(&mut self.free_cam, "Free camera (orbit)");
                if ui.button("Free camera to shot camera").clicked() {
                    self.reset_free_cam();
                    ui.close();
                }
                ui.add(egui::Slider::new(&mut self.quality, 0.25..=1.0).text("Preview quality"));
                ui.checkbox(&mut self.looping, "Loop playback");
            });
            ui.separator();
            ui.label(RichText::new(self.doc.title()).color(theme::MUTED));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let running = self.jobs.iter().filter(|j| j.state() == crate::export::JobState::Running).count();
                if running > 0 {
                    ui.label(RichText::new(format!("Rendering {running}")).color(theme::ACCENT));
                }
                if let Some(p) = &self.preview {
                    ui.label(RichText::new(format!("{:.0} ms", p.last_ms)).color(theme::MUTED).small());
                }
            });
        });
    }

    fn pipeline_strip(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(&self.project.title).strong());
            ui.add_space(8.0);
            for (i, (name, _, _)) in crate::pipeline::STAGES.iter().enumerate() {
                let st = self.project.stages[i].status;
                let (mark, col) = match st {
                    crate::pipeline::Status::Approved => ("✔".to_string(), theme::GOOD),
                    crate::pipeline::Status::Review => ("👁".to_string(), theme::ACCENT),
                    crate::pipeline::Status::Notes | crate::pipeline::Status::Retake => ("!".to_string(), theme::WARN),
                    _ => (format!("{}", i + 1), theme::MUTED),
                };
                let text = RichText::new(format!("{mark} {name}"))
                    .color(if st == crate::pipeline::Status::NotStarted { theme::MUTED } else { theme::TEXT })
                    .small();
                let selected = self.right_tab == RightTab::Pipeline && self.gate_stage == i;
                let b = egui::Button::new(text).selected(selected).stroke(egui::Stroke::new(
                    1.0,
                    if st == crate::pipeline::Status::Review { col } else { theme::LINE },
                ));
                if ui.add(b).on_hover_text(format!("Gate: {}", crate::pipeline::STAGES[i].1)).clicked() {
                    self.gate_stage = i;
                    self.right_tab = RightTab::Pipeline;
                }
            }
        });
    }

    fn viewport(&mut self, ui: &mut egui::Ui) {
        let rect = ui.available_rect_before_wrap();
        let aspect = self.doc.clip.width as f32 / self.doc.clip.height.max(1) as f32;
        let mut size = rect.size();
        if size.x / size.y > aspect {
            size.x = size.y * aspect;
        } else {
            size.y = size.x / aspect;
        }
        let image_rect = egui::Rect::from_center_size(rect.center(), size);
        let response = ui.allocate_rect(rect, egui::Sense::click_and_drag());
        ui.painter().rect_filled(rect, 0.0, Color32::from_rgb(0x0e, 0x0f, 0x13));

        // Orbit the free camera: drag turns, right/middle drag pans, scroll zooms. Dragging in the shot
        // camera switches to the free one first.
        let ppp = ui.ctx().pixels_per_point();
        if response.dragged_by(egui::PointerButton::Primary) {
            if !self.free_cam {
                self.reset_free_cam();
                self.free_cam = true;
            }
            let d = response.drag_delta();
            self.orbit.yaw_deg -= d.x * 0.35;
            self.orbit.pitch_deg = (self.orbit.pitch_deg + d.y * 0.35).clamp(-85.0, 85.0);
        }
        if response.dragged_by(egui::PointerButton::Secondary) || response.dragged_by(egui::PointerButton::Middle) {
            if !self.free_cam {
                self.reset_free_cam();
                self.free_cam = true;
            }
            let d = response.drag_delta();
            self.orbit.pan(d.x, d.y, size.y);
        }
        if response.hovered() {
            let scroll = ui.input(|i| i.smooth_scroll_delta.y);
            if scroll != 0.0 {
                if !self.free_cam {
                    self.reset_free_cam();
                    self.free_cam = true;
                }
                self.orbit.distance = (self.orbit.distance * (-scroll * 0.002).exp()).clamp(0.1, 500.0);
            }
        }

        let mut shot = match self.doc.clip.shot_at(self.t) {
            Ok(s) => s,
            Err(e) => {
                self.status = e;
                return;
            }
        };
        if self.free_cam {
            let eye = self.orbit.eye();
            shot["camera"]["eye"] = serde_json::json!([eye.x, eye.y, eye.z]);
            let t = self.orbit.target;
            shot["camera"]["target"] = serde_json::json!([t.x, t.y, t.z]);
            shot["camera"]["roll_deg"] = serde_json::json!(0.0);
            // The free camera shows the set, not the cinema bars.
            shot["style"]["letterbox"] = serde_json::json!(0.0);
        }
        let px = [(size.x * ppp) as u32, (size.y * ppp) as u32];
        let key = format!(
            "{}|{:.5}|{}|{:?}|{:?}|{}",
            self.doc.revision,
            self.t,
            self.free_cam,
            (self.orbit.eye(), self.orbit.target),
            px,
            self.quality
        );
        let base = self.doc.base_dir();
        if let (Some(p), Some(rs)) = (&mut self.preview, &self.render_state) {
            if let Some(id) = p.draw(rs, &base, &shot, self.t, px, self.quality, key) {
                ui.painter().image(
                    id,
                    image_rect,
                    egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                    Color32::WHITE,
                );
            }
            if let Some(e) = &p.error {
                ui.painter().text(
                    rect.left_top() + egui::vec2(12.0, 12.0),
                    egui::Align2::LEFT_TOP,
                    e,
                    egui::FontId::proportional(13.0),
                    theme::WARN,
                );
            }
        }
        // Labels over the picture: which camera, which cut, which frame.
        let cam = if self.free_cam { "FREE CAMERA  (double-click: back to shot camera)" } else { "SHOT CAMERA" };
        let cut =
            self.doc.clip.cut_at(self.t).map(|i| format!("  ·  {}", self.doc.clip.cuts[i].name)).unwrap_or_default();
        let label = format!("{cam}{cut}  ·  frame {} / {}", self.frame(), self.doc.clip.frames());
        let pos = image_rect.left_top() + egui::vec2(10.0, 10.0);
        let galley = ui.painter().layout_no_wrap(label, egui::FontId::proportional(12.0), Color32::WHITE);
        ui.painter().rect_filled(
            egui::Rect::from_min_size(pos - egui::vec2(6.0, 4.0), galley.size() + egui::vec2(12.0, 8.0)),
            4.0,
            Color32::from_black_alpha(170),
        );
        ui.painter().galley(pos, galley, Color32::WHITE);
        if response.double_clicked() {
            self.free_cam = false;
        }
    }

    fn transport(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            if ui.button("⏮").on_hover_text("Start (Home)").clicked() {
                self.set_time(0.0);
            }
            if ui.button("◀").on_hover_text("Previous frame (Left)").clicked() {
                self.step(-1);
            }
            let play = if self.playing { "⏸ Pause" } else { "▶ Play" };
            if ui
                .add(egui::Button::new(RichText::new(play).strong()).min_size(egui::vec2(84.0, 0.0)))
                .on_hover_text("Space")
                .clicked()
            {
                self.playing = !self.playing;
            }
            if ui.button("▶").on_hover_text("Next frame (Right)").clicked() {
                self.step(1);
            }
            if ui.button("⏭").on_hover_text("End (End)").clicked() {
                let d = self.duration();
                self.set_time(d);
            }
            ui.separator();
            let secs = self.t;
            ui.label(RichText::new(format!("{:02}:{:05.2}", (secs / 60.0) as u32, secs % 60.0)).monospace());
            ui.label(RichText::new(format!("frame {}", self.frame())).monospace().color(theme::MUTED));
            ui.separator();
            let cut_range = self.doc.clip.cut_at(self.t).map(|i| {
                let a = self.doc.clip.cuts[i].start_s;
                let b = self.doc.clip.cuts.get(i + 1).map(|c| c.start_s).unwrap_or(self.doc.clip.duration_s);
                (a, b)
            });
            let mut loop_cut = self.play_range.is_some();
            if ui.add_enabled(cut_range.is_some(), egui::Checkbox::new(&mut loop_cut, "Loop this cut")).changed() {
                self.play_range = if loop_cut { cut_range } else { None };
            }
            ui.checkbox(&mut self.free_cam, "Free camera");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(
                    RichText::new(format!(
                        "{} fps · {:.1} s · {}×{}",
                        self.doc.clip.fps, self.doc.clip.duration_s, self.doc.clip.width, self.doc.clip.height
                    ))
                    .color(theme::MUTED),
                );
            });
        });
    }
}

impl eframe::App for Studio {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.tick(&ctx);
        self.watch();
        if self.agents.running() {
            self.agents.poll();
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        } else {
            // Agents working outside the Studio (Antigravity) still change files: keep looking.
            ctx.request_repaint_after(std::time::Duration::from_millis(500));
        }
        self.shortcuts(&ctx);
        let title = format!("Kalaa Studio — {}", self.doc.title());
        ctx.send_viewport_cmd(egui::ViewportCommand::Title(title));

        egui::Panel::top("menu")
            .frame(egui::Frame::new().fill(theme::PANEL).inner_margin(egui::Margin::symmetric(10, 4)))
            .show(ui, |ui| {
                self.menu(ui);
            });
        egui::Panel::top("pipeline")
            .frame(egui::Frame::new().fill(theme::BG).inner_margin(egui::Margin::symmetric(10, 6)))
            .show(ui, |ui| {
                self.pipeline_strip(ui);
            });
        egui::Panel::bottom("status").exact_size(24.0).show(ui, |ui| {
            ui.horizontal_centered(|ui| {
                if self.disk_changed {
                    ui.label(
                        RichText::new("The clip changed on disk (an agent?) while you have unsaved edits.")
                            .color(theme::WARN)
                            .small(),
                    );
                    if ui.small_button("Load theirs").clicked() {
                        self.reload_from_disk();
                    }
                    if ui.small_button("Keep mine").clicked() {
                        self.disk_changed = false;
                    }
                    ui.separator();
                }
                ui.label(RichText::new(&self.status).color(theme::MUTED).small());
            });
        });
        egui::Panel::bottom("timeline").resizable(true).default_size(260.0).min_size(140.0).show(ui, |ui| {
            self.transport(ui);
            ui.separator();
            crate::timeline::show(self, ui);
        });
        egui::Panel::left("left").resizable(true).default_size(300.0).min_size(220.0).show(ui, |ui| {
            crate::side::left(self, ui);
        });
        egui::Panel::right("right").resizable(true).default_size(360.0).min_size(300.0).show(ui, |ui| {
            ui.horizontal(|ui| {
                for (tab, name) in [
                    (RightTab::Object, "Object"),
                    (RightTab::Effects, "Look & FX"),
                    (RightTab::Render, "Render"),
                    (RightTab::Pipeline, "Pipeline"),
                ] {
                    ui.selectable_value(&mut self.right_tab, tab, name);
                }
            });
            ui.separator();
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| match self.right_tab {
                RightTab::Object => crate::inspector::show(self, ui),
                RightTab::Effects => crate::fx::show(self, ui),
                RightTab::Render => crate::side::render_tab(self, ui),
                RightTab::Pipeline => crate::side::pipeline_tab(self, ui),
            });
        });
        egui::CentralPanel::default().frame(egui::Frame::new().fill(theme::BG)).show(ui, |ui| {
            self.viewport(ui);
        });
        if ctx.input(|i| i.pointer.any_released()) {
            self.doc.end_merge();
        }
        if self.jobs.iter().any(|j| j.state() == crate::export::JobState::Running) {
            ctx.request_repaint_after(std::time::Duration::from_millis(250));
        }
    }
}
