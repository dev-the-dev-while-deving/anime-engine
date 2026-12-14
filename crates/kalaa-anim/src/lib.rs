//! Clips: a shot (the same JSON as `kalaa render`) plus tracks of keys, sampled over time.
//!
//! Each track drives one value of the shot by its path, such as `camera.eye`, `objects.aoi.pose.rightUpperArm`
//! or `style.speed_lines`. Keys are `[time_s, value]` or `[time_s, value, "linear"|"step"]`; between two keys
//! the value eases in and out (pose to pose, as in hand-drawn animation) unless the later key says `"linear"`
//! or `"step"`. Before the first key and after the last the value holds. `camera.shake` is special: it is
//! metres of hand-held jitter, applied after every other track.
//!
//! The types here are editable and save back to the same JSON, so the Studio and agents can change a clip
//! and `kalaa animate` renders the result.

use std::path::{Path, PathBuf};

use serde::de::Error as _;
use serde::ser::SerializeSeq;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::Value;

pub mod project;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Clip {
    #[serde(default = "default_fps")]
    pub fps: f32,
    pub duration_s: f32,
    #[serde(default = "default_width")]
    pub width: u32,
    #[serde(default = "default_height")]
    pub height: u32,
    /// Named cuts (shots of the film) by start time, for the Studio's cut board. Optional.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cuts: Vec<Cut>,
    /// A sound track to play with the clip (relative to the clip file). Optional.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio: Option<PathBuf>,
    pub shot: Value,
    #[serde(default)]
    pub tracks: Vec<Track>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Cut {
    pub name: String,
    pub start_s: f32,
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

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Track {
    pub target: String,
    pub keys: Vec<Key>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Ease {
    #[default]
    Smooth,
    Linear,
    Step,
}

impl Ease {
    pub const ALL: [Ease; 3] = [Ease::Smooth, Ease::Linear, Ease::Step];
    pub fn name(self) -> &'static str {
        match self {
            Ease::Smooth => "smooth",
            Ease::Linear => "linear",
            Ease::Step => "step",
        }
    }
}

/// A key's value: one number, or a vector (positions, colours as numbers, Euler angles).
#[derive(Clone, Debug, PartialEq)]
pub enum KeyValue {
    Scalar(f64),
    Vector(Vec<f64>),
}

impl KeyValue {
    pub fn to_json(&self) -> Value {
        match self {
            KeyValue::Scalar(x) => serde_json::json!(x),
            KeyValue::Vector(v) => serde_json::json!(v),
        }
    }

    /// Read a value from the shot (a number or an array of numbers).
    pub fn from_json(v: &Value) -> Option<Self> {
        match v {
            Value::Number(n) => Some(KeyValue::Scalar(n.as_f64()?)),
            Value::Array(xs) => Some(KeyValue::Vector(xs.iter().map(|x| x.as_f64().unwrap_or(0.0)).collect())),
            Value::Bool(b) => Some(KeyValue::Scalar(if *b { 1.0 } else { 0.0 })),
            _ => None,
        }
    }

    pub fn components(&self) -> &[f64] {
        match self {
            KeyValue::Scalar(x) => std::slice::from_ref(x),
            KeyValue::Vector(v) => v,
        }
    }

    pub fn components_mut(&mut self) -> &mut [f64] {
        match self {
            KeyValue::Scalar(x) => std::slice::from_mut(x),
            KeyValue::Vector(v) => v,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Key {
    pub t: f32,
    pub v: KeyValue,
    /// How the value reaches this key from the one before.
    pub ease: Ease,
}

impl Serialize for Key {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let n = if self.ease == Ease::Smooth { 2 } else { 3 };
        let mut seq = s.serialize_seq(Some(n))?;
        // Times to 1/10000 s, like the film scripts write them.
        seq.serialize_element(&((self.t as f64 * 10_000.0).round() / 10_000.0))?;
        seq.serialize_element(&self.v.to_json())?;
        if self.ease != Ease::Smooth {
            seq.serialize_element(self.ease.name())?;
        }
        seq.end()
    }
}

impl<'de> Deserialize<'de> for Key {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let raw = Value::deserialize(d)?;
        let bad =
            || D::Error::custom(format!("a key is [time_s, value] or [time_s, value, \"linear\"|\"step\"], got {raw}"));
        let a = raw.as_array().ok_or_else(bad)?;
        let t = a.first().and_then(Value::as_f64).ok_or_else(bad)? as f32;
        let v = match a.get(1) {
            Some(Value::Number(n)) => KeyValue::Scalar(n.as_f64().unwrap_or(0.0)),
            Some(Value::Array(xs)) => KeyValue::Vector(xs.iter().map(|x| x.as_f64().unwrap_or(0.0)).collect()),
            _ => return Err(bad()),
        };
        let ease = match a.get(2).and_then(Value::as_str) {
            None | Some("smooth") => Ease::Smooth,
            Some("linear") => Ease::Linear,
            Some("step") => Ease::Step,
            Some(_) => return Err(bad()),
        };
        Ok(Key { t, v, ease })
    }
}

impl Track {
    /// Keys in time order (the editor keeps them sorted; files may not be).
    pub fn sort(&mut self) {
        self.keys.sort_by(|a, b| a.t.total_cmp(&b.t));
    }

    /// The value at time `t`, or None for a track with no keys.
    pub fn sample(&self, t: f32) -> Option<KeyValue> {
        let keys = &self.keys;
        if keys.is_empty() {
            return None;
        }
        let i = keys.iter().position(|k| k.t > t).unwrap_or(keys.len());
        Some(if i == 0 {
            keys[0].v.clone()
        } else if i == keys.len() {
            keys[i - 1].v.clone()
        } else {
            let (a, b) = (&keys[i - 1], &keys[i]);
            let u = ((t - a.t) / (b.t - a.t).max(1e-6)).clamp(0.0, 1.0) as f64;
            let u = match b.ease {
                Ease::Smooth => u * u * (3.0 - 2.0 * u),
                Ease::Linear => u,
                Ease::Step => 0.0,
            };
            match (&a.v, &b.v) {
                (KeyValue::Scalar(x), KeyValue::Scalar(y)) => KeyValue::Scalar(x + (y - x) * u),
                (x, y) => {
                    KeyValue::Vector(x.components().iter().zip(y.components()).map(|(x, y)| x + (y - x) * u).collect())
                }
            }
        })
    }

    /// Set a key at `t`: replace one within `snap` seconds, or insert one in order. Returns its index.
    pub fn set_key(&mut self, t: f32, v: KeyValue, snap: f32) -> usize {
        if let Some(i) = self.keys.iter().position(|k| (k.t - t).abs() <= snap) {
            self.keys[i].v = v;
            return i;
        }
        let i = self.keys.iter().position(|k| k.t > t).unwrap_or(self.keys.len());
        self.keys.insert(i, Key { t, v, ease: Ease::Smooth });
        i
    }
}

impl Clip {
    pub fn from_json(text: &str) -> Result<Self, String> {
        let mut clip: Clip = serde_json::from_str(text).map_err(|e| e.to_string())?;
        for t in &mut clip.tracks {
            t.sort();
        }
        Ok(clip)
    }

    pub fn load(path: &Path) -> Result<Self, String> {
        let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        Self::from_json(&text).map_err(|e| format!("{}: {e}", path.display()))
    }

    /// The clip as JSON, one track per line so diffs stay readable.
    pub fn to_json(&self) -> String {
        let mut head = serde_json::Map::new();
        head.insert("fps".into(), serde_json::json!(self.fps));
        head.insert("duration_s".into(), serde_json::json!(self.duration_s));
        head.insert("width".into(), serde_json::json!(self.width));
        head.insert("height".into(), serde_json::json!(self.height));
        if !self.cuts.is_empty() {
            head.insert("cuts".into(), serde_json::to_value(&self.cuts).unwrap_or_default());
        }
        if let Some(a) = &self.audio {
            head.insert("audio".into(), serde_json::json!(a));
        }
        let mut out = String::from("{\n");
        for (k, v) in &head {
            out += &format!("  {}: {},\n", Value::String(k.clone()), v);
        }
        let shot = serde_json::to_string_pretty(&self.shot).unwrap_or_default().replace('\n', "\n  ");
        out += &format!("  \"shot\": {shot},\n  \"tracks\": [");
        for (i, t) in self.tracks.iter().enumerate() {
            out += if i == 0 { "\n    " } else { ",\n    " };
            out += &serde_json::to_string(t).unwrap_or_default();
        }
        out += if self.tracks.is_empty() { "]\n}\n" } else { "\n  ]\n}\n" };
        out
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        std::fs::write(path, self.to_json()).map_err(|e| format!("{}: {e}", path.display()))
    }

    pub fn frames(&self) -> u32 {
        (self.duration_s * self.fps.clamp(1.0, 120.0)).round().max(1.0) as u32
    }

    pub fn track(&self, target: &str) -> Option<&Track> {
        self.tracks.iter().find(|t| t.target == target)
    }

    /// The track for `target`, made (empty) if it does not exist yet.
    pub fn track_mut(&mut self, target: &str) -> &mut Track {
        if let Some(i) = self.tracks.iter().position(|t| t.target == target) {
            return &mut self.tracks[i];
        }
        self.tracks.push(Track { target: target.into(), keys: Vec::new() });
        self.tracks.last_mut().unwrap()
    }

    /// The shot at time `t`: every track applied, then the camera shake.
    pub fn shot_at(&self, t: f32) -> Result<Value, String> {
        let mut shot = self.shot.clone();
        let mut shake = 0.0;
        for track in &self.tracks {
            let Some(v) = track.sample(t) else { continue };
            if track.target == "camera.shake" {
                shake = v.components().first().copied().unwrap_or(0.0) as f32;
                continue;
            }
            set_path(&mut shot, &track.target, v.to_json())?;
        }
        if shake > 0.0 {
            shake_camera(&mut shot, shake, t);
        }
        Ok(shot)
    }

    /// The cut playing at time `t` (index into `cuts`).
    pub fn cut_at(&self, t: f32) -> Option<usize> {
        self.cuts.iter().rposition(|c| c.start_s <= t + 1e-4)
    }
}

/// Read the value at a dotted path in a shot (the same paths tracks use).
pub fn get_path<'a>(shot: &'a Value, path: &str) -> Option<&'a Value> {
    let parts: Vec<&str> = path.split('.').collect();
    let mut cur = shot;
    let mut k = 0;
    while k < parts.len() {
        let p = parts[k];
        if p == "objects" && k + 1 < parts.len() {
            let name = parts[k + 1];
            cur =
                cur.get("objects")?.as_array()?.iter().find(|o| o.get("name").and_then(Value::as_str) == Some(name))?;
            k += 2;
            continue;
        }
        if (p == "pose" || p == "expression") && k + 2 < parts.len() {
            return cur.get(p)?.get(parts[k + 1..].join("."));
        }
        cur = cur.get(p)?;
        k += 1;
    }
    Some(cur)
}

/// Set `value` at a dotted path in the shot; `objects.<name>` finds the object by its name.
pub fn set_path(shot: &mut Value, path: &str, value: Value) -> Result<(), String> {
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
pub fn shake_camera(shot: &mut Value, amount: f32, t: f32) {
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

#[cfg(test)]
mod tests {
    use super::*;

    fn track(json: &str) -> Track {
        let mut t = Track { target: "x".into(), keys: serde_json::from_str(json).unwrap() };
        t.sort();
        t
    }

    #[test]
    fn keys_ease_and_hold() {
        let t = track("[[1, 0], [2, 10], [3, 20, \"linear\"]]");
        let s = |x: f32| t.sample(x).unwrap().components()[0];
        assert_eq!(s(0.0), 0.0);
        assert_eq!(s(1.5), 5.0);
        assert!((s(1.25) - 1.5625).abs() < 1e-9);
        assert_eq!(s(2.5), 15.0);
        assert_eq!(s(9.0), 20.0);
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
        assert_eq!(get_path(&shot, "objects.aoi.pose.forearm.L"), Some(&serde_json::json!([4, 5, 6])));
        assert_eq!(get_path(&shot, "camera.eye"), Some(&serde_json::json!([0, 1, 2])));
    }

    #[test]
    fn clips_round_trip_through_json() {
        let text = r#"{ "fps": 24, "duration_s": 2, "shot": { "camera": {} },
            "tracks": [ { "target": "camera.fov_deg", "keys": [[1, 40, "step"], [0, 30]] } ] }"#;
        let clip = Clip::from_json(text).unwrap();
        assert_eq!(clip.tracks[0].keys[0].t, 0.0, "keys are sorted on load");
        let again = Clip::from_json(&clip.to_json()).unwrap();
        assert_eq!(again, clip);
        assert_eq!(clip.shot_at(0.5).unwrap()["camera"]["fov_deg"], serde_json::json!(30.0));
        assert_eq!(clip.shot_at(1.5).unwrap()["camera"]["fov_deg"], serde_json::json!(40.0));
    }

    #[test]
    fn set_key_replaces_near_keys_and_keeps_order() {
        let mut t = track("[[0, 0], [1, 1]]");
        assert_eq!(t.set_key(0.5, KeyValue::Scalar(9.0), 0.01), 1);
        assert_eq!(t.set_key(1.001, KeyValue::Scalar(2.0), 0.01), 2);
        let ts: Vec<f32> = t.keys.iter().map(|k| k.t).collect();
        assert_eq!(ts, vec![0.0, 0.5, 1.0]);
        assert_eq!(t.keys[2].v, KeyValue::Scalar(2.0));
    }
}
