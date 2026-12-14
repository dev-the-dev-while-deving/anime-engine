//! The open clip: its file, the edit history (undo and redo) and what is selected.

use std::path::{Path, PathBuf};

use kalaa_anim::{Clip, KeyValue};

/// One selected key: track index and key index.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeyRef {
    pub track: usize,
    pub key: usize,
}

pub struct Doc {
    pub clip: Clip,
    pub path: Option<PathBuf>,
    undo: Vec<(Clip, String)>,
    redo: Vec<(Clip, String)>,
    /// Bumped on every change, so the preview knows to rebuild.
    pub revision: u64,
    pub saved_revision: u64,
    pub selected_object: Option<String>,
    pub selected_keys: Vec<KeyRef>,
    /// The last edit's label and when it can merge with the next one (a slider drag is one undo step).
    merge: Option<String>,
}

const UNDO_LIMIT: usize = 200;

impl Doc {
    pub fn new(clip: Clip, path: Option<PathBuf>) -> Self {
        let selected_object = clip
            .shot
            .get("objects")
            .and_then(|o| o.as_array())
            .and_then(|objs| objs.iter().find(|o| o.get("mesh").and_then(|m| m.get("gltf")).is_some()).or(objs.first()))
            .and_then(|o| o.get("name"))
            .and_then(|n| n.as_str())
            .map(String::from);
        Self {
            clip,
            path,
            undo: Vec::new(),
            redo: Vec::new(),
            revision: 1,
            saved_revision: 1,
            selected_object,
            selected_keys: Vec::new(),
            merge: None,
        }
    }

    pub fn load(path: &Path) -> Result<Self, String> {
        Ok(Self::new(Clip::load(path)?, Some(path.to_path_buf())))
    }

    /// An empty clip: a ground, a sky and a camera, ready for a character.
    pub fn blank() -> Self {
        let clip = Clip::from_json(
            r##"{ "fps": 24, "duration_s": 4, "width": 1280, "height": 720,
              "shot": {
                "style": { "preset": "tv-anime" },
                "camera": { "eye": [0, 1.2, 4], "target": [0, 1, 0], "fov_deg": 30 },
                "materials": { "ground": { "color": "#dfe3ea", "shade": "#b9bfd0", "line_width": 0 } },
                "objects": [ { "name": "ground", "mesh": "plane", "scale": [60, 1, 60], "material": "ground" } ]
              },
              "tracks": [] }"##,
        )
        .expect("the blank clip parses");
        Self::new(clip, None)
    }

    pub fn dirty(&self) -> bool {
        self.revision != self.saved_revision
    }

    /// The folder relative model paths start from.
    pub fn base_dir(&self) -> PathBuf {
        self.path
            .as_ref()
            .and_then(|p| p.parent())
            .filter(|p| !p.as_os_str().is_empty())
            .map(Path::to_path_buf)
            .unwrap_or_else(|| std::env::current_dir().unwrap_or_default())
    }

    pub fn title(&self) -> String {
        let name = self
            .path
            .as_ref()
            .and_then(|p| p.file_name())
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "untitled clip".into());
        if self.dirty() {
            format!("{name} *")
        } else {
            name
        }
    }

    /// Change the clip. `label` names the edit for the undo menu; edits with the same `merge` key in a row
    /// (a slider being dragged) make one undo step.
    pub fn edit(&mut self, label: &str, merge: Option<&str>, f: impl FnOnce(&mut Clip)) {
        let same = merge.is_some() && self.merge.as_deref() == merge;
        if !same {
            self.undo.push((self.clip.clone(), label.to_string()));
            if self.undo.len() > UNDO_LIMIT {
                self.undo.remove(0);
            }
        }
        self.redo.clear();
        f(&mut self.clip);
        self.merge = merge.map(String::from);
        self.revision += 1;
    }

    /// End a run of merged edits (call when a drag ends).
    pub fn end_merge(&mut self) {
        self.merge = None;
    }

    pub fn undo_label(&self) -> Option<&str> {
        self.undo.last().map(|(_, l)| l.as_str())
    }

    pub fn redo_label(&self) -> Option<&str> {
        self.redo.last().map(|(_, l)| l.as_str())
    }

    pub fn undo(&mut self) {
        if let Some((clip, label)) = self.undo.pop() {
            let now = std::mem::replace(&mut self.clip, clip);
            self.redo.push((now, label));
            self.after_history();
        }
    }

    pub fn redo(&mut self) {
        if let Some((clip, label)) = self.redo.pop() {
            let now = std::mem::replace(&mut self.clip, clip);
            self.undo.push((now, label));
            self.after_history();
        }
    }

    fn after_history(&mut self) {
        self.merge = None;
        self.revision += 1;
        self.selected_keys.retain(|k| self.clip.tracks.get(k.track).is_some_and(|t| k.key < t.keys.len()));
    }

    pub fn save(&mut self) -> Result<(), String> {
        let path = self.path.clone().ok_or("choose where to save the clip first")?;
        self.save_as(&path)
    }

    pub fn save_as(&mut self, path: &Path) -> Result<(), String> {
        self.clip.save(path)?;
        self.path = Some(path.to_path_buf());
        self.saved_revision = self.revision;
        Ok(())
    }

    /// The names of the shot's objects, in order.
    pub fn object_names(&self) -> Vec<String> {
        self.clip
            .shot
            .get("objects")
            .and_then(|o| o.as_array())
            .map(|objs| {
                objs.iter()
                    .enumerate()
                    .map(|(i, o)| o.get("name").and_then(|n| n.as_str()).map(String::from).unwrap_or(format!("#{i}")))
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Key `value` at `target` at time `t` (one undo step per call unless merged).
    pub fn key_value(&mut self, target: &str, t: f32, value: KeyValue, merge: Option<&str>) {
        let snap = 0.5 / self.clip.fps.max(1.0);
        self.edit(&format!("key {target}"), merge, |clip| {
            clip.track_mut(target).set_key(t, value, snap);
        });
    }

    /// Set a base value in the shot (unkeyed).
    pub fn set_shot_value(&mut self, target: &str, value: serde_json::Value, merge: Option<&str>) {
        self.edit(&format!("set {target}"), merge, |clip| {
            let _ = kalaa_anim::set_path(&mut clip.shot, target, value);
        });
    }

    /// The value at `target` at time `t`: the track's if it has one, otherwise the shot's base value.
    pub fn value_at(&self, target: &str, t: f32) -> Option<serde_json::Value> {
        if let Some(track) = self.clip.track(target) {
            if let Some(v) = track.sample(t) {
                return Some(v.to_json());
            }
        }
        kalaa_anim::get_path(&self.clip.shot, target).cloned()
    }

    /// Change `target` the way an animator expects: on a keyed track, key it at `t`; otherwise change the
    /// base value of the shot.
    pub fn change(&mut self, target: &str, t: f32, value: serde_json::Value, merge: Option<&str>) {
        if self.clip.track(target).is_some_and(|tr| !tr.keys.is_empty()) {
            if let Some(v) = KeyValue::from_json(&value) {
                self.key_value(target, t, v, merge);
            }
        } else {
            self.set_shot_value(target, value, merge);
        }
    }
}
