//! A stage keeps a shot's assets on the GPU across frames: characters are parsed once and only their posed
//! vertices are re-sent each frame, static meshes (sets, props) are uploaded once, and spring bones carry
//! their motion from one frame to the next. `kalaa animate` renders through a stage; a still frame is a
//! stage used once.

use glam::{EulerRot, Mat4, Quat};
use serde_json::Value;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::character::{Character, Posed, SpringState, SpringStep};
use crate::scene::{DrawItem, MeshId, Scene};
use crate::scene_file::{MeshSpec, Object, SceneError, SceneFile};
use crate::style::StyleDials;
use crate::Renderer;

pub struct Stage {
    base_dir: PathBuf,
    /// Parsed glTF files by path: `Some` for characters, `None` for plain models.
    characters: HashMap<PathBuf, Option<Arc<Character>>>,
    springs: HashMap<String, SpringState>,
    statics: HashMap<String, MeshId>,
    /// Each character object's part meshes, by object name.
    parts: HashMap<String, Vec<MeshId>>,
    /// Each character object's part materials as the model brings them (name, toon JSON), by object name.
    materials: HashMap<String, Vec<(String, Option<Value>)>>,
    last_time: Option<f32>,
}

fn object_model(obj: &Object) -> Mat4 {
    let r = obj.rotation_deg;
    let rot = Quat::from_euler(EulerRot::YXZ, r.y.to_radians(), r.x.to_radians(), r.z.to_radians());
    let scale = match obj.scale {
        crate::scene_file::Scale::Uniform(s) => glam::Vec3::splat(s),
        crate::scene_file::Scale::Axes(v) => v,
    };
    Mat4::from_scale_rotation_translation(scale, rot, obj.position)
}

impl Stage {
    /// Relative model paths start at `base_dir` (normally the shot file's folder).
    pub fn new(base_dir: &Path) -> Self {
        Self {
            base_dir: base_dir.to_path_buf(),
            characters: HashMap::new(),
            springs: HashMap::new(),
            statics: HashMap::new(),
            parts: HashMap::new(),
            materials: HashMap::new(),
            last_time: None,
        }
    }

    fn character(&mut self, path: &Path) -> Result<Option<Arc<Character>>, String> {
        if let Some(c) = self.characters.get(path) {
            return Ok(c.clone());
        }
        let c = Character::load(&self.base_dir.join(path)).map_err(|e| e.to_string())?;
        let c = c.has_toon().then(|| Arc::new(c));
        self.characters.insert(path.to_path_buf(), c.clone());
        Ok(c)
    }

    /// Build one frame of a shot at `time` seconds. Spring bones step forward from the last frame built
    /// (a jump backwards in time, or the first frame, starts them settled at rest).
    pub fn frame(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        renderer: &mut Renderer,
        file: &SceneFile,
        time: f32,
    ) -> Result<(Scene, StyleDials), SceneError> {
        let style = file.style()?;
        let dt = match self.last_time {
            Some(t) if time > t && time - t < 0.5 => Some(time - t),
            _ => None,
        };
        if dt.is_none() {
            self.springs.clear();
        }
        self.last_time = Some(time);
        let mut items = Vec::new();
        let mut next_id = 1u32;
        let mut ids: Vec<Option<u32>> = Vec::new();
        // Characters first, so props can ride on their joints.
        let mut posed: HashMap<String, (Arc<Character>, Posed, Mat4)> = HashMap::new();
        for (k, obj) in file.objects.iter().enumerate() {
            let label = if obj.name.is_empty() { format!("#{k}") } else { obj.name.clone() };
            next_id += 1;
            ids.push(None);
            let (MeshSpec::Gltf { gltf }, Value::Null) = (&obj.mesh, &obj.material) else {
                continue;
            };
            let Some(c) = self.character(gltf).map_err(|e| SceneError::Mesh(label.clone(), e))? else {
                continue;
            };
            let mut model = object_model(obj);
            let state = self.springs.entry(label.clone()).or_default();
            let step = SpringStep { model, dt: dt.unwrap_or(1.0 / 24.0), wind: obj.wind, time };
            let p = c.pose(&obj.pose, obj.springs.then_some((state, step)));
            if let Some(ground) = obj.plant {
                // Stand the lowest foot on the ground (plus the object's own height, for jumps): the hips go
                // where the legs put them.
                let lift = c.foot_lift(&p) * model.y_axis.truncate().length();
                model.w_axis.y += ground - lift;
            }
            if obj.visible {
                let parts = c.parts(&p, &obj.expression);
                let base_id = obj.id.unwrap_or(20_000 + next_id * 64);
                ids[k] = Some(base_id);
                let known = self.parts.get(&label).is_some_and(|m| m.len() == parts.len());
                if !known {
                    for id in self.parts.remove(&label).unwrap_or_default() {
                        renderer.remove_mesh(id);
                    }
                    let meshes = parts.iter().map(|p| renderer.add_mesh(device, queue, &p.mesh)).collect();
                    self.parts.insert(label.clone(), meshes);
                } else {
                    for (id, part) in self.parts[&label].iter().zip(&parts) {
                        renderer.update_vertices(device, queue, *id, &part.mesh);
                    }
                }
                self.materials
                    .insert(label.clone(), parts.iter().map(|p| (p.material.clone(), p.toon.clone())).collect());
                for (part, &mesh) in parts.iter().zip(&self.parts[&label]) {
                    let material = crate::scene_file::looked_material(part.toon.as_ref(), &obj.look, &part.material)
                        .map_err(|e| SceneError::Material(format!("{label} / {e}")))?;
                    items.push(DrawItem {
                        mesh,
                        model,
                        material: material.to_gpu(),
                        id: (base_id + part.line_group.unwrap_or(40)).clamp(1, 60_000),
                    });
                }
            }
            posed.insert(label, (c, p, model));
        }
        let mut next_auto = 1u32;
        for (k, obj) in file.objects.iter().enumerate() {
            if ids[k].is_some() || !obj.visible {
                continue;
            }
            if posed.contains_key(&obj.name) {
                continue;
            }
            let label = if obj.name.is_empty() { format!("#{k}") } else { obj.name.clone() };
            let mut model = object_model(obj);
            if let Some(a) = &obj.attach {
                let (c, p, parent) = posed
                    .get(&a.to)
                    .ok_or_else(|| SceneError::Mesh(label.clone(), format!("attach: no character called {:?}", a.to)))?;
                let joint = c
                    .joint_world(p, &a.joint)
                    .ok_or_else(|| SceneError::Mesh(label.clone(), format!("attach: {:?} has no joint {:?}", a.to, a.joint)))?;
                // The joint's position and turn, without its scale.
                let (_, r, t) = joint.to_scale_rotation_translation();
                model = *parent * Mat4::from_rotation_translation(r, t) * model;
            }
            let key = format!("{:?}", obj.mesh);
            let mesh = match self.statics.get(&key) {
                Some(&m) => m,
                None => {
                    let data = SceneFile::mesh_data(&obj.mesh, &self.base_dir).map_err(|e| SceneError::Mesh(label.clone(), e))?;
                    let m = renderer.add_mesh(device, queue, &data);
                    self.statics.insert(key, m);
                    m
                }
            };
            let material = file.material(&obj.material)?;
            let id = obj.id.unwrap_or_else(|| {
                next_auto += 1;
                10_000 + next_auto
            });
            items.push(DrawItem { mesh, model, material: material.to_gpu(), id });
        }
        Ok((Scene { camera: file.camera, items, time_s: time }, style))
    }

    /// A character object's materials from the last frame built: each part's material name and its toon
    /// material before any `look` override (an editor shows these as the starting values).
    pub fn materials(&self, object: &str) -> &[(String, Option<Value>)] {
        self.materials.get(object).map(Vec::as_slice).unwrap_or(&[])
    }

    /// Free every mesh the stage uploaded.
    pub fn clear(&mut self, renderer: &mut Renderer) {
        for id in self.statics.drain().map(|(_, m)| m).chain(self.parts.drain().flat_map(|(_, m)| m)) {
            renderer.remove_mesh(id);
        }
    }
}
