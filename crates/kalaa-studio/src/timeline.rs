//! The dope sheet: every track as a row of keys under its object, a ruler with the cuts, and the playhead.
//!
//! Click a key to select it (Shift adds), drag to retime (snaps to frames), double-click an empty spot on a
//! row to key the current value there, right-click a key for its easing. A group's top row shows all its
//! keys; dragging one there moves every key of the group at that time. Ctrl + scroll zooms, Shift + scroll
//! pans.

use std::collections::{BTreeMap, HashSet};

use egui::{pos2, vec2, Color32, Rect, RichText, Sense, Stroke};
use kalaa_anim::Ease;

use crate::app::Studio;
use crate::doc::{Doc, KeyRef};
use crate::theme;

const NAME_W: f32 = 200.0;
const ROW_H: f32 = 20.0;
const RULER_H: f32 = 24.0;

pub struct TimelineView {
    pub px_per_s: f32,
    pub start_s: f32,
    /// Fit the whole clip in view on the next frame.
    pub fit: bool,
    pub collapsed: HashSet<String>,
    pub filter: String,
    drag: Option<Drag>,
}

impl Default for TimelineView {
    fn default() -> Self {
        Self { px_per_s: 80.0, start_s: 0.0, fit: true, collapsed: HashSet::new(), filter: String::new(), drag: None }
    }
}

struct Drag {
    /// Each dragged key and its time when the drag began.
    keys: Vec<(KeyRef, f32)>,
    origin_s: f32,
}

/// Tracks grouped the way an animator reads them: the camera, the look and effects, then each object.
fn groups(doc: &Doc) -> Vec<(String, Color32, Vec<usize>)> {
    let mut by: BTreeMap<(u8, usize, String), Vec<usize>> = BTreeMap::new();
    let objects = doc.object_names();
    for (i, t) in doc.clip.tracks.iter().enumerate() {
        let target = &t.target;
        let key = if target.starts_with("camera.") {
            (0, 0, "Camera".to_string())
        } else if target.starts_with("style.") {
            (1, 0, "Look & FX".to_string())
        } else if let Some(rest) = target.strip_prefix("objects.") {
            let name = rest.split('.').next().unwrap_or(rest).to_string();
            let order = objects.iter().position(|o| *o == name).unwrap_or(usize::MAX);
            (2, order, name)
        } else {
            (3, 0, "Other".to_string())
        };
        by.entry(key).or_default().push(i);
    }
    by.into_iter()
        .map(|((kind, _, name), tracks)| {
            let col = match kind {
                0 => theme::CAMERA,
                1 => theme::FX,
                _ => theme::POSE,
            };
            (name, col, tracks)
        })
        .collect()
}

fn track_color(target: &str) -> Color32 {
    if target.starts_with("camera.") {
        theme::CAMERA
    } else if target.starts_with("style.") {
        theme::FX
    } else if target.contains(".expression.") {
        theme::FACE
    } else if target.contains(".pose.") {
        theme::POSE
    } else {
        theme::MOVE
    }
}

fn short_name(target: &str) -> String {
    if let Some(rest) = target.strip_prefix("objects.") {
        let mut parts = rest.splitn(2, '.');
        let _ = parts.next();
        return parts.next().unwrap_or(rest).to_string();
    }
    target.split_once('.').map(|(_, r)| r.to_string()).unwrap_or(target.to_string())
}

pub fn delete_selected(doc: &mut Doc) {
    let mut sel = doc.selected_keys.clone();
    sel.sort_by_key(|k| std::cmp::Reverse((k.track, k.key)));
    doc.edit("delete keys", None, |clip| {
        for k in &sel {
            if let Some(t) = clip.tracks.get_mut(k.track) {
                if k.key < t.keys.len() {
                    t.keys.remove(k.key);
                }
            }
        }
        clip.tracks.retain(|t| !t.keys.is_empty());
    });
    doc.selected_keys.clear();
}

/// Sort keys after a drag and keep the same keys selected.
fn settle(doc: &mut Doc) {
    let mut moved: Vec<KeyRef> = Vec::new();
    let sel = doc.selected_keys.clone();
    let tracks: HashSet<usize> = sel.iter().map(|k| k.track).collect();
    for ti in tracks {
        let Some(track) = doc.clip.tracks.get_mut(ti) else {
            continue;
        };
        let mut order: Vec<usize> = (0..track.keys.len()).collect();
        order.sort_by(|&a, &b| track.keys[a].t.total_cmp(&track.keys[b].t));
        let keys: Vec<_> = order.iter().map(|&i| track.keys[i].clone()).collect();
        track.keys = keys;
        for k in sel.iter().filter(|k| k.track == ti) {
            if let Some(new) = order.iter().position(|&i| i == k.key) {
                moved.push(KeyRef { track: ti, key: new });
            }
        }
        // Two keys on one frame: keep the one that was dragged there.
        let fps = doc.clip.fps.max(1.0);
        let mut i = 1;
        while i < track.keys.len() {
            if ((track.keys[i].t - track.keys[i - 1].t) * fps).abs() < 0.5 {
                let drop_i = if moved.iter().any(|m| m.track == ti && m.key == i) { i - 1 } else { i };
                track.keys.remove(drop_i);
                moved.retain(|m| !(m.track == ti && m.key == drop_i));
                for m in moved.iter_mut().filter(|m| m.track == ti && m.key > drop_i) {
                    m.key -= 1;
                }
            } else {
                i += 1;
            }
        }
    }
    doc.selected_keys = moved;
    doc.revision += 1;
}

pub fn show(app: &mut Studio, ui: &mut egui::Ui) {
    let duration = app.duration();
    let fps = app.fps();
    ui.horizontal(|ui| {
        ui.label(RichText::new("Dope sheet").strong());
        ui.add(egui::TextEdit::singleline(&mut app.timeline.filter).hint_text("filter tracks").desired_width(140.0));
        if ui.button("Fit").on_hover_text("Show the whole clip").clicked() {
            app.timeline.fit = true;
        }
        if ui.button("Collapse all").clicked() {
            app.timeline.collapsed = groups(&app.doc).into_iter().map(|g| g.0).collect();
        }
        if ui.button("Expand all").clicked() {
            app.timeline.collapsed.clear();
        }
        let n = app.doc.selected_keys.len();
        if n > 0 {
            ui.separator();
            ui.label(format!("{n} key{} selected", if n == 1 { "" } else { "s" }));
            for e in Ease::ALL {
                if ui.small_button(e.name()).on_hover_text("How the value reaches these keys").clicked() {
                    let sel = app.doc.selected_keys.clone();
                    app.doc.edit("ease keys", None, |clip| {
                        for k in &sel {
                            if let Some(key) = clip.tracks.get_mut(k.track).and_then(|t| t.keys.get_mut(k.key)) {
                                key.ease = e;
                            }
                        }
                    });
                }
            }
            if ui.small_button("Delete").clicked() {
                delete_selected(&mut app.doc);
            }
        }
    });

    let full = ui.available_rect_before_wrap();
    let time_w = (full.width() - NAME_W).max(50.0);
    let view = &mut app.timeline;
    if view.fit {
        view.px_per_s = time_w / duration.max(0.1);
        view.start_s = 0.0;
        view.fit = false;
    }
    // Zoom around the pointer with Ctrl + scroll, pan with Shift + scroll.
    if ui.rect_contains_pointer(full) {
        let (zoom, scroll, shift, pointer) =
            ui.input(|i| (i.zoom_delta(), i.smooth_scroll_delta, i.modifiers.shift, i.pointer.hover_pos()));
        if zoom != 1.0 {
            let px = pointer.map(|p| p.x - full.left() - NAME_W).unwrap_or(time_w / 2.0);
            let at = view.start_s + px / view.px_per_s;
            view.px_per_s = (view.px_per_s * zoom).clamp(4.0, 2000.0);
            view.start_s = at - px / view.px_per_s;
        }
        if shift && scroll.y != 0.0 {
            view.start_s -= scroll.y / view.px_per_s;
        }
        if scroll.x != 0.0 {
            view.start_s -= scroll.x / view.px_per_s;
        }
    }
    view.start_s = view.start_s.clamp(-0.5, duration.max(0.5));
    let (px_per_s, start_s) = (view.px_per_s, view.start_s);
    let x_of = |left: f32, t: f32| left + NAME_W + (t - start_s) * px_per_s;
    let t_of = |left: f32, x: f32| start_s + (x - left - NAME_W) / px_per_s;
    let snap = |t: f32| ((t * fps).round() / fps).clamp(0.0, duration);

    // Ruler: seconds, frames when zoomed in, the cuts, and the playhead you drag.
    let (ruler, resp) = ui.allocate_exact_size(vec2(full.width(), RULER_H), Sense::click_and_drag());
    let p = ui.painter_at(ruler);
    p.rect_filled(ruler, 0.0, theme::BG);
    let left = ruler.left();
    let step = [1.0 / fps, 2.0 / fps, 0.25, 0.5, 1.0, 2.0, 5.0, 10.0, 30.0, 60.0]
        .into_iter()
        .find(|s| s * px_per_s >= 60.0)
        .unwrap_or(60.0);
    let mut tick = (start_s / step).floor() * step;
    while x_of(left, tick) < ruler.right() {
        let x = x_of(left, tick);
        if x >= left + NAME_W {
            p.line_segment([pos2(x, ruler.bottom() - 6.0), pos2(x, ruler.bottom())], Stroke::new(1.0, theme::MUTED));
            let label = if step < 1.0 { format!("{}", (tick * fps).round() as i32) } else { format!("{tick:.0}s") };
            p.text(
                pos2(x + 3.0, ruler.top() + 3.0),
                egui::Align2::LEFT_TOP,
                label,
                egui::FontId::monospace(10.0),
                theme::MUTED,
            );
        }
        tick += step;
    }
    for (i, cut) in app.doc.clip.cuts.iter().enumerate() {
        let x = x_of(left, cut.start_s);
        if x >= left + NAME_W && x <= ruler.right() {
            p.line_segment([pos2(x, ruler.top()), pos2(x, ruler.bottom())], Stroke::new(1.5, theme::WARN));
            p.text(
                pos2(x + 3.0, ruler.bottom() - 2.0),
                egui::Align2::LEFT_BOTTOM,
                &cut.name,
                egui::FontId::proportional(10.0),
                theme::WARN,
            );
        }
        let _ = i;
    }
    p.text(
        pos2(left + 8.0, ruler.center().y),
        egui::Align2::LEFT_CENTER,
        format!("{} tracks", app.doc.clip.tracks.len()),
        egui::FontId::proportional(11.0),
        theme::MUTED,
    );
    if (resp.clicked() || resp.dragged()) && resp.interact_pointer_pos().is_some_and(|p| p.x > left + NAME_W) {
        let x = resp.interact_pointer_pos().unwrap().x;
        app.playing = false;
        app.set_time(snap(t_of(left, x)));
    }

    // Rows.
    let groups = groups(&app.doc);
    let filter = app.timeline.filter.to_lowercase();
    let mut clicked_key: Option<(Vec<KeyRef>, bool)> = None;
    let mut drag_start: Option<Vec<KeyRef>> = None;
    let mut add_key: Option<(usize, f32)> = None;
    let mut context: Option<Vec<KeyRef>> = None;
    let playhead_x = x_of(left, app.t);
    let rows_rect = egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            for (name, col, tracks) in &groups {
                let visible: Vec<usize> = tracks
                    .iter()
                    .copied()
                    .filter(|&i| {
                        filter.is_empty()
                            || app.doc.clip.tracks[i].target.to_lowercase().contains(&filter)
                            || name.to_lowercase().contains(&filter)
                    })
                    .collect();
                if visible.is_empty() {
                    continue;
                }
                let collapsed = app.timeline.collapsed.contains(name);
                // Group row: its name, and every key time of its tracks.
                let (row, resp) = ui.allocate_exact_size(vec2(full.width(), ROW_H + 2.0), Sense::click_and_drag());
                let p = ui.painter_at(row);
                p.rect_filled(row, 0.0, theme::RAISED);
                let arrow = if collapsed { "⏵" } else { "⏷" };
                p.text(
                    pos2(row.left() + 6.0, row.center().y),
                    egui::Align2::LEFT_CENTER,
                    format!("{arrow} {name}"),
                    egui::FontId::proportional(12.5),
                    *col,
                );
                let mut times: BTreeMap<i64, Vec<KeyRef>> = BTreeMap::new();
                for &ti in &visible {
                    for (ki, k) in app.doc.clip.tracks[ti].keys.iter().enumerate() {
                        times.entry((k.t * fps).round() as i64).or_default().push(KeyRef { track: ti, key: ki });
                    }
                }
                let mut hit_group: Option<Vec<KeyRef>> = None;
                for (f, refs) in &times {
                    let x = x_of(row.left(), *f as f32 / fps);
                    if x < row.left() + NAME_W - 4.0 || x > row.right() + 4.0 {
                        continue;
                    }
                    let sel = refs.iter().all(|r| app.doc.selected_keys.contains(r));
                    diamond(
                        &p,
                        pos2(x, row.center().y),
                        4.5,
                        if sel { theme::ACCENT } else { col.gamma_multiply(0.75) },
                    );
                    if let Some(pp) = resp.interact_pointer_pos() {
                        if (pp.x - x).abs() <= 6.0 && hit_group.is_none() {
                            hit_group = Some(refs.clone());
                        }
                    }
                }
                if resp.clicked() {
                    match (hit_group.clone(), resp.interact_pointer_pos()) {
                        (Some(refs), _) => clicked_key = Some((refs, ui.input(|i| i.modifiers.shift))),
                        (None, Some(pp)) if pp.x < row.left() + NAME_W => {
                            if collapsed {
                                app.timeline.collapsed.remove(name);
                            } else {
                                app.timeline.collapsed.insert(name.clone());
                            }
                        }
                        _ => {}
                    }
                }
                if resp.drag_started() {
                    if let Some(refs) = hit_group {
                        drag_start = Some(refs);
                    }
                }
                if collapsed {
                    continue;
                }
                for &ti in &visible {
                    let track = &app.doc.clip.tracks[ti];
                    let target_name = track.target.clone();
                    let (row, resp) = ui.allocate_exact_size(vec2(full.width(), ROW_H), Sense::click_and_drag());
                    let p = ui.painter_at(row);
                    if ti % 2 == 0 {
                        p.rect_filled(row, 0.0, Color32::from_white_alpha(3));
                    }
                    let tc = track_color(&track.target);
                    let selected_obj = app.doc.selected_object.as_deref() == Some(name.as_str());
                    p.text(
                        pos2(row.left() + 18.0, row.center().y),
                        egui::Align2::LEFT_CENTER,
                        short_name(&track.target),
                        egui::FontId::proportional(11.5),
                        if selected_obj { theme::TEXT } else { theme::MUTED },
                    );
                    // Held stretches between keys of equal value read as one bar, like a dope sheet's hold.
                    for w in track.keys.windows(2) {
                        if w[0].v == w[1].v {
                            let (a, b) = (x_of(row.left(), w[0].t), x_of(row.left(), w[1].t));
                            let a = a.max(row.left() + NAME_W);
                            if b > a {
                                p.rect_filled(
                                    Rect::from_min_max(pos2(a, row.center().y - 1.5), pos2(b, row.center().y + 1.5)),
                                    1.0,
                                    tc.gamma_multiply(0.35),
                                );
                            }
                        }
                    }
                    let mut hit: Option<usize> = None;
                    for (ki, k) in track.keys.iter().enumerate() {
                        let x = x_of(row.left(), k.t);
                        if x < row.left() + NAME_W - 4.0 || x > row.right() + 4.0 {
                            continue;
                        }
                        let r = KeyRef { track: ti, key: ki };
                        let sel = app.doc.selected_keys.contains(&r);
                        let c = if sel { theme::ACCENT } else { tc };
                        match k.ease {
                            Ease::Smooth => diamond(&p, pos2(x, row.center().y), 4.0, c),
                            Ease::Linear => {
                                p.circle_filled(pos2(x, row.center().y), 3.6, c);
                            }
                            Ease::Step => {
                                p.rect_filled(Rect::from_center_size(pos2(x, row.center().y), vec2(7.0, 7.0)), 0.0, c);
                            }
                        }
                        if let Some(pp) = resp.interact_pointer_pos() {
                            if (pp.x - x).abs() <= 6.0 {
                                hit = Some(ki);
                            }
                        }
                    }
                    if resp.clicked() {
                        match hit {
                            Some(ki) => {
                                clicked_key =
                                    Some((vec![KeyRef { track: ti, key: ki }], ui.input(|i| i.modifiers.shift)))
                            }
                            None => {
                                app.doc.selected_keys.clear();
                                if let Some(obj) =
                                    track.target.strip_prefix("objects.").and_then(|r| r.split('.').next())
                                {
                                    app.doc.selected_object = Some(obj.to_string());
                                }
                            }
                        }
                    }
                    if resp.double_clicked() && hit.is_none() {
                        if let Some(pp) = resp.interact_pointer_pos() {
                            if pp.x > row.left() + NAME_W {
                                add_key = Some((ti, snap(t_of(row.left(), pp.x))));
                            }
                        }
                    }
                    if resp.drag_started() {
                        if let Some(ki) = hit {
                            drag_start = Some(vec![KeyRef { track: ti, key: ki }]);
                        }
                    }
                    if resp.secondary_clicked() {
                        if let Some(ki) = hit {
                            context = Some(vec![KeyRef { track: ti, key: ki }]);
                        }
                    }
                    resp.context_menu(|ui| {
                        ui.label(RichText::new(&target_name).small().color(theme::MUTED));
                        if !app.doc.selected_keys.is_empty() {
                            for e in Ease::ALL {
                                if ui.button(format!("Ease: {}", e.name())).clicked() {
                                    let sel = app.doc.selected_keys.clone();
                                    app.doc.edit("ease keys", None, |clip| {
                                        for k in &sel {
                                            if let Some(key) =
                                                clip.tracks.get_mut(k.track).and_then(|t| t.keys.get_mut(k.key))
                                            {
                                                key.ease = e;
                                            }
                                        }
                                    });
                                    ui.close();
                                }
                            }
                            if ui.button("Delete keys").clicked() {
                                delete_selected(&mut app.doc);
                                ui.close();
                            }
                        }
                        if ui.button("Key the current value here").clicked() {
                            add_key = Some((ti, app.t));
                            ui.close();
                        }
                    });
                }
            }
        })
        .inner_rect;

    // Playhead over the rows and ruler.
    if playhead_x >= left + NAME_W && playhead_x <= full.right() {
        let painter = ui.painter_at(full.union(rows_rect));
        painter.line_segment(
            [pos2(playhead_x, ruler.top()), pos2(playhead_x, rows_rect.bottom())],
            Stroke::new(1.5, theme::ACCENT),
        );
        painter.rect_filled(
            Rect::from_center_size(pos2(playhead_x, ruler.top() + 5.0), vec2(10.0, 10.0)),
            2.0,
            theme::ACCENT,
        );
    }

    // Apply what the pointer did.
    if let Some(refs) = context {
        if !refs.iter().all(|r| app.doc.selected_keys.contains(r)) {
            app.doc.selected_keys = refs;
        }
    }
    if let Some((refs, add)) = clicked_key {
        if add {
            for r in refs {
                if let Some(i) = app.doc.selected_keys.iter().position(|k| *k == r) {
                    app.doc.selected_keys.remove(i);
                } else {
                    app.doc.selected_keys.push(r);
                }
            }
        } else {
            app.doc.selected_keys = refs;
        }
        // Jump to the key, as animators expect when they pick one.
        if let Some(k) = app.doc.selected_keys.first() {
            if let Some(key) = app.doc.clip.tracks.get(k.track).and_then(|t| t.keys.get(k.key)) {
                app.playing = false;
                app.t = key.t;
            }
        }
    }
    if let Some(refs) = drag_start {
        if !refs.iter().all(|r| app.doc.selected_keys.contains(r)) {
            app.doc.selected_keys = refs;
        }
        let origin = ui.input(|i| i.pointer.press_origin()).map(|p| t_of(left, p.x)).unwrap_or(app.t);
        let keys = app
            .doc
            .selected_keys
            .iter()
            .filter_map(|r| app.doc.clip.tracks.get(r.track).and_then(|t| t.keys.get(r.key)).map(|k| (*r, k.t)))
            .collect();
        app.timeline.drag = Some(Drag { keys, origin_s: origin });
    }
    if let Some(drag) = &app.timeline.drag {
        if let Some(pp) = ui.input(|i| i.pointer.interact_pos()) {
            let dt = snap(t_of(left, pp.x)) - snap(drag.origin_s);
            let keys = drag.keys.clone();
            app.doc.edit("move keys", Some("move keys"), |clip| {
                for (r, t0) in &keys {
                    if let Some(k) = clip.tracks.get_mut(r.track).and_then(|t| t.keys.get_mut(r.key)) {
                        k.t = ((t0 + dt) * fps).round().max(0.0) / fps;
                    }
                }
            });
        }
        if ui.input(|i| !i.pointer.any_down()) {
            app.timeline.drag = None;
            settle(&mut app.doc);
            app.doc.end_merge();
        }
    }
    if let Some((ti, t)) = add_key {
        if let Some(v) = app.doc.clip.tracks.get(ti).and_then(|tr| tr.sample(t)) {
            let target = app.doc.clip.tracks[ti].target.clone();
            app.doc.key_value(&target, t, v, None);
        }
    }
}

fn diamond(p: &egui::Painter, c: egui::Pos2, r: f32, fill: Color32) {
    p.add(egui::Shape::convex_polygon(
        vec![pos2(c.x, c.y - r), pos2(c.x + r, c.y), pos2(c.x, c.y + r), pos2(c.x - r, c.y)],
        fill,
        Stroke::new(1.0, Color32::from_black_alpha(120)),
    ));
}
