//! The JSON shot format: a look (a preset plus overrides), a camera, named materials and objects. Small enough
//! for a person or an AI model to write by hand; every field it leaves out takes a sensible default.
//!
//! ```json
//! {
//!   "style": { "preset": "tv-anime", "bloom": 0.3 },
//!   "camera": { "eye": [0, 1.4, 4], "target": [0, 1.1, 0], "fov_deg": 30 },
//!   "materials": { "skin": { "color": "#ffe3d3", "shade": "#e9a6a0", "sphere_normals": 0.8 } },
//!   "objects": [
//!     { "name": "head", "mesh": "sphere", "position": [0, 1.2, 0], "scale": 0.5, "material": "skin" },
//!     { "name": "hero", "mesh": { "gltf": "models/hero.glb" }, "material": { "base": "skin", "rim": 0.5 } }
//!   ]
//! }
//! ```

use glam::{EulerRot, Mat4, Quat, Vec3};
use serde::Deserialize;
use serde_json::{Map, Value};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

use crate::mesh::MeshData;
use crate::scene::{Camera, DrawItem, Material, MeshId, Scene};
use crate::style::StyleDials;

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SceneFile {
    /// Dials of the look: `"preset"` names a built-in preset to start from (default `tv-anime`), every other key
    /// overrides that dial.
    pub style: Map<String, Value>,
    pub camera: Camera,
    /// Named materials objects can point to. A material may start from another with `"base": "name"`.
    pub materials: BTreeMap<String, Value>,
    pub objects: Vec<Object>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Object {
    pub name: String,
    pub mesh: MeshSpec,
    pub position: Vec3,
    /// Euler angles in degrees, applied in y, x, z order (turn, then tilt, then roll).
    pub rotation_deg: Vec3,
    pub scale: Scale,
    /// A material name, or an inline material (which may start from a named one with `"base"`).
    pub material: Value,
    /// Line-pass group: objects sharing an id get no line between them. Defaults to a unique id per object.
    pub id: Option<u32>,
    pub visible: bool,
    /// For a rigged glTF (a character): extra joint rotations by joint name, Euler degrees (y, x, z order).
    pub pose: BTreeMap<String, Vec3>,
    /// For a glTF with morph targets: weights by target name (expressions such as `blink`, `happy`, `aa`).
    pub expression: BTreeMap<String, f32>,
    /// Ride on another object's joint (a sword in a hand): `position`, `rotation_deg` and `scale` are then
    /// in that joint's space.
    pub attach: Option<Attach>,
    /// For a character with spring bones (hair, skirts, coats): simulate them across frames.
    pub springs: bool,
    /// Wind on the spring bones, metres per second squared (1 a breeze, 4 a mountain gale).
    pub wind: Vec3,
    /// For a character: lift or lower it so its lowest foot stands at this height (the ground under it),
    /// whatever its knees and hips are doing; `position.y` then lifts it off that ground (a jump).
    pub plant: Option<f32>,
    /// For a character: its appearance, as material overrides by the model's material name (`"*"` for
    /// every material), laid over the toon material the model brings: `{ "Hair": { "color": "#3a4a8c" } }`.
    pub look: BTreeMap<String, Value>,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Attach {
    /// The object to ride on.
    pub to: String,
    /// The joint: a VRM humanoid bone name such as `rightHand`, or a node name.
    pub joint: String,
}

/// A sword: `"mesh": { "sword": { "length": 0.9, "curve": 0.03 } }`. The grip runs down -y from the guard
/// at the origin, the blade up +y, the edge faces +z.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SwordSpec {
    pub length: f32,
    pub curve: f32,
    pub blade: String,
    pub guard: String,
    pub grip: String,
}

impl Default for SwordSpec {
    fn default() -> Self {
        Self { length: 0.85, curve: 0.03, blade: "#e8eef8".into(), guard: "#c9a24a".into(), grip: "#2a2230".into() }
    }
}

impl Default for Object {
    fn default() -> Self {
        Self {
            name: String::new(),
            mesh: MeshSpec::Named("cube".into()),
            position: Vec3::ZERO,
            rotation_deg: Vec3::ZERO,
            scale: Scale::Uniform(1.0),
            material: Value::Null,
            id: None,
            visible: true,
            pose: BTreeMap::new(),
            expression: BTreeMap::new(),
            attach: None,
            springs: true,
            wind: Vec3::ZERO,
            plant: None,
            look: BTreeMap::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(untagged)]
pub enum MeshSpec {
    /// A built-in primitive: `sphere`, `cube`, `cylinder`, `plane` or `torus`.
    Named(String),
    /// A glTF file, relative to the scene file.
    Gltf { gltf: PathBuf },
    /// Mountains made from noise (see [`crate::environment::Terrain`]).
    Terrain { terrain: crate::environment::Terrain },
    Sword { sword: SwordSpec },
    /// A boulder of radius about 1, different for every seed.
    Rock { rock: u32 },
}

#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(untagged)]
pub enum Scale {
    Uniform(f32),
    Axes(Vec3),
}

impl Scale {
    fn vec(self) -> Vec3 {
        match self {
            Scale::Uniform(s) => Vec3::splat(s),
            Scale::Axes(v) => v,
        }
    }
}

#[derive(Debug)]
pub enum SceneError {
    Json(serde_json::Error),
    Io(PathBuf, std::io::Error),
    Mesh(String, String),
    Material(String),
}

impl std::fmt::Display for SceneError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SceneError::Json(e) => write!(f, "scene JSON: {e}"),
            SceneError::Io(p, e) => write!(f, "{}: {e}", p.display()),
            SceneError::Mesh(obj, e) => write!(f, "object {obj:?}: {e}"),
            SceneError::Material(e) => write!(f, "material: {e}"),
        }
    }
}

impl std::error::Error for SceneError {}

/// A character part's toon material with the object's `look` overrides laid on top: `"*"` first, then the
/// part's own material name.
pub fn looked_material(
    toon: Option<&Value>,
    look: &BTreeMap<String, Value>,
    material: &str,
) -> Result<Material, String> {
    let mut map = match toon {
        Some(Value::Object(m)) => m.clone(),
        _ => Map::new(),
    };
    for key in ["*", material] {
        if let Some(Value::Object(over)) = look.get(key) {
            overlay(&mut map, over);
        }
    }
    serde_json::from_value(Value::Object(map)).map_err(|e| format!("{material}: {e}"))
}

/// Lay `over`'s keys on top of `base` (one level deep, which is all materials and styles have).
fn overlay(base: &mut Map<String, Value>, over: &Map<String, Value>) {
    for (k, v) in over {
        base.insert(k.clone(), v.clone());
    }
}

impl SceneFile {
    pub fn from_json(json: &str) -> Result<Self, SceneError> {
        serde_json::from_str(json).map_err(SceneError::Json)
    }

    pub fn load(path: &Path) -> Result<Self, SceneError> {
        let text =
            std::fs::read_to_string(path).map_err(|e| SceneError::Io(path.to_path_buf(), e))?;
        Self::from_json(&text)
    }

    /// The look: the named preset (default `tv-anime`) with this scene's overrides, clamped to range.
    pub fn style(&self) -> Result<StyleDials, SceneError> {
        let preset = self
            .style
            .get("preset")
            .and_then(Value::as_str)
            .unwrap_or("tv-anime");
        let mut dials = match StyleDials::preset_json(preset) {
            Some(Value::Object(m)) => m,
            _ => {
                return Err(SceneError::Material(format!(
                    "no style preset called {preset:?}"
                )))
            }
        };
        let mut over = self.style.clone();
        over.remove("preset");
        overlay(&mut dials, &over);
        let s: StyleDials =
            serde_json::from_value(Value::Object(dials)).map_err(SceneError::Json)?;
        Ok(s.sanitized())
    }

    /// Resolve a material reference: a name, an inline object, or null (the default material).
    pub fn material(&self, reference: &Value) -> Result<Material, SceneError> {
        let mut seen = Vec::new();
        let map = self.material_map(reference, &mut seen)?;
        serde_json::from_value(Value::Object(map)).map_err(SceneError::Json)
    }

    fn material_map(
        &self,
        reference: &Value,
        seen: &mut Vec<String>,
    ) -> Result<Map<String, Value>, SceneError> {
        match reference {
            Value::Null => Ok(Map::new()),
            Value::String(name) => {
                if seen.contains(name) {
                    return Err(SceneError::Material(format!("{name:?} is its own base")));
                }
                seen.push(name.clone());
                let def = self
                    .materials
                    .get(name)
                    .ok_or_else(|| SceneError::Material(format!("no material called {name:?}")))?;
                self.material_map(def, seen)
            }
            Value::Object(m) => {
                let mut out = match m.get("base") {
                    Some(b) => self.material_map(b, seen)?,
                    None => Map::new(),
                };
                let mut own = m.clone();
                own.remove("base");
                overlay(&mut out, &own);
                Ok(out)
            }
            other => Err(SceneError::Material(format!(
                "a material is a name or an object, not {other}"
            ))),
        }
    }

    /// Build the mesh for one spec (without uploading it).
    pub fn mesh_data(spec: &MeshSpec, base_dir: &Path) -> Result<MeshData, String> {
        match spec {
            MeshSpec::Named(n) => match n.as_str() {
                "sphere" => Ok(MeshData::sphere(64)),
                "cube" | "box" => Ok(MeshData::cube()),
                "cylinder" => Ok(MeshData::cylinder(48)),
                "plane" => Ok(MeshData::plane()),
                "torus" => Ok(MeshData::torus(0.3, 64)),
                "rock" => Ok(crate::environment::rock(1)),
                "sword" => Self::mesh_data(&MeshSpec::Sword { sword: SwordSpec::default() }, base_dir),
                other => Err(format!(
                    "unknown mesh {other:?} (use sphere, cube, cylinder, plane, torus or {{\"gltf\": \"file\"}})"
                )),
            },
            MeshSpec::Gltf { gltf } => {
                crate::gltf_load::load(&base_dir.join(gltf)).map_err(|e| e.to_string())
            }
            MeshSpec::Terrain { terrain } => Ok(terrain.mesh()),
            MeshSpec::Rock { rock } => Ok(crate::environment::rock(*rock)),
            MeshSpec::Sword { sword: s } => {
                let c = |h: &str| crate::style::hex_linear(h, [0.8; 3]);
                Ok(crate::environment::sword(s.length, s.curve, c(&s.blade), c(&s.guard), c(&s.grip)))
            }
        }
    }

    /// Upload every mesh (each distinct one once) and build the frame's scene. `base_dir` is where relative
    /// model paths start, normally the scene file's folder.
    pub fn build(
        &self,
        base_dir: &Path,
        mut upload: impl FnMut(&MeshData) -> MeshId,
    ) -> Result<Scene, SceneError> {
        let mut meshes: HashMap<String, MeshId> = HashMap::new();
        let mut items = Vec::new();
        let mut next_id = 1u32;
        for (k, obj) in self.objects.iter().enumerate() {
            let label = if obj.name.is_empty() {
                format!("#{k}")
            } else {
                obj.name.clone()
            };
            if !obj.visible {
                continue;
            }
            let r = obj.rotation_deg;
            let rot = Quat::from_euler(
                EulerRot::YXZ,
                r.y.to_radians(),
                r.x.to_radians(),
                r.z.to_radians(),
            );
            let model = Mat4::from_scale_rotation_translation(obj.scale.vec(), rot, obj.position);
            // A character made by the character creator: one draw per material, with its own toon material.
            if let (MeshSpec::Gltf { gltf }, Value::Null) = (&obj.mesh, &obj.material) {
                let parts = crate::gltf_load::load_character(&base_dir.join(gltf), &obj.pose, &obj.expression)
                    .map_err(|e| SceneError::Mesh(label.clone(), e.to_string()))?;
                if parts.iter().any(|p| p.toon.is_some()) {
                    next_id += 1;
                    let base_id = obj.id.unwrap_or(20_000 + next_id * 64);
                    for p in parts {
                        let material = looked_material(p.toon.as_ref(), &obj.look, &p.material)
                            .map_err(|e| SceneError::Material(format!("{label} / {e}")))?;
                        items.push(DrawItem {
                            mesh: upload(&p.mesh),
                            model,
                            material: material.to_gpu(),
                            id: (base_id + p.line_group.unwrap_or(40)).clamp(1, 60_000),
                        });
                    }
                    continue;
                }
            }
            let key = format!("{:?}", obj.mesh);
            let mesh = match meshes.get(&key) {
                Some(&m) => m,
                None => {
                    let data = Self::mesh_data(&obj.mesh, base_dir)
                        .map_err(|e| SceneError::Mesh(label.clone(), e))?;
                    let m = upload(&data);
                    meshes.insert(key, m);
                    m
                }
            };
            let material = self.material(&obj.material)?;
            let id = obj.id.unwrap_or_else(|| {
                // Ids given explicitly may collide with automatic ones; keep automatic ones high.
                next_id += 1;
                10_000 + next_id
            });
            items.push(DrawItem {
                mesh,
                model,
                material: material.to_gpu(),
                id: id.clamp(1, 60_000),
            });
        }
        Ok(Scene {
            camera: self.camera,
            items,
            time_s: 0.0,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHOT: &str = r##"{
        "style": { "preset": "cinematic", "bloom": 1.5, "render_scale": 9 },
        "camera": { "eye": [0, 1, 3], "fov_deg": 28 },
        "materials": {
            "skin": { "color": "#ffe3d3", "shade": "#e9a6a0", "sphere_normals": 0.8 },
            "skin_rim": { "base": "skin", "rim": 0.7 }
        },
        "objects": [
            { "name": "head", "mesh": "sphere", "scale": 0.5, "material": "skin_rim" },
            { "name": "body", "mesh": "cube", "scale": [0.6, 1, 0.4], "material": { "base": "skin", "color": "#ff0000" } },
            { "name": "again", "mesh": "sphere", "material": null, "id": 7 }
        ]
    }"##;

    #[test]
    fn styles_layer_overrides_on_presets_and_clamp() {
        let f = SceneFile::from_json(SHOT).unwrap();
        let s = f.style().unwrap();
        let cinematic = StyleDials::preset("cinematic").unwrap();
        assert_eq!(s.bloom, 1.5);
        assert_eq!(s.render_scale, 4.0);
        assert_eq!(s.vignette, cinematic.vignette);
        let bad = SceneFile::from_json(r#"{ "style": { "preset": "nope" } }"#).unwrap();
        assert!(bad.style().is_err());
    }

    #[test]
    fn materials_inherit_from_their_base() {
        let f = SceneFile::from_json(SHOT).unwrap();
        let m = f.material(&Value::String("skin_rim".into())).unwrap();
        assert_eq!((m.rim, m.sphere_normals), (0.7, 0.8));
        assert_eq!(m.shade.as_deref(), Some("#e9a6a0"));
        let body = f.material(&f.objects[1].material).unwrap();
        assert_eq!(body.color, "#ff0000");
        assert_eq!(f.material(&Value::Null).unwrap(), Material::default());
        assert!(f.material(&Value::String("missing".into())).is_err());
    }

    #[test]
    fn material_loops_are_errors_not_hangs() {
        let f = SceneFile::from_json(
            r#"{ "materials": { "a": { "base": "b" }, "b": { "base": "a" } } }"#,
        )
        .unwrap();
        assert!(f.material(&Value::String("a".into())).is_err());
    }

    #[test]
    fn build_shares_meshes_and_assigns_ids() {
        let f = SceneFile::from_json(SHOT).unwrap();
        let mut uploads = 0;
        let scene = f
            .build(Path::new("."), |_| {
                uploads += 1;
                MeshId(uploads)
            })
            .unwrap();
        assert_eq!(uploads, 2, "the two spheres share one mesh");
        assert_eq!(scene.items.len(), 3);
        assert_eq!(scene.items[2].id, 7);
        assert_ne!(scene.items[0].id, scene.items[1].id);
        assert_eq!(scene.camera.fov_deg, 28.0);
    }

    #[test]
    fn unknown_fields_and_meshes_are_reported() {
        assert!(SceneFile::from_json(r#"{ "objekts": [] }"#).is_err());
        let f = SceneFile::from_json(r#"{ "objects": [ { "mesh": "teapot" } ] }"#).unwrap();
        assert!(f.build(Path::new("."), |_| MeshId(0)).is_err());
    }
}
