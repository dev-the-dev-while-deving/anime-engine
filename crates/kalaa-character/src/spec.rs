//! The character spec: everything that makes a character, as JSON a person or an AI model can write. Every
//! field is optional; sliders are 0 (or 1 for scales) at the base body's look.
//!
//! ```json
//! {
//!   "name": "Aoi",
//!   "height": 1.62,
//!   "body": { "head_size": 1.04, "legs": 1.06, "shoulders": 0.95, "muscle": 0.1, "waist": -0.3 },
//!   "face": { "jaw": -0.3, "chin": 0.3, "eyes": { "size": 1.1, "iris": "#3b8fe0", "shape": "sharp" } },
//!   "skin": "#ffe6d8",
//!   "hair": { "style": "spiky", "color": "#2c2f55" },
//!   "outfit": [ { "piece": "kosode", "color": "#1d1d24" }, { "piece": "hakama", "color": "#1d1d24" },
//!               { "piece": "sash", "color": "#f2f2f2" } ],
//!   "weapon": { "kind": "katana", "at": "hip_left" }
//! }
//! ```

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::BTreeMap;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct CharacterSpec {
    pub name: String,
    /// `"kalaa-base"` (the built-in base) or a path to a rigged glTF base, relative to the spec file.
    pub base: String,
    /// Standing height in metres, top of head (hair not counted) to floor.
    pub height: f32,
    pub body: Body,
    pub face: Face,
    /// Skin colour; `materials.skin` refines it.
    pub skin: String,
    pub hair: Hair,
    pub outfit: Vec<OutfitPiece>,
    pub weapon: Option<Weapon>,
    /// Any morph target on the base, by name, for bases with their own sliders (Blender shape keys).
    pub shapes: BTreeMap<String, f32>,
    /// Overrides for the toon materials the builder makes (`skin`, `hair`, `iris`, each outfit piece's
    /// material name, ...), in the renderer's material form.
    pub materials: BTreeMap<String, Map<String, Value>>,
}

impl Default for CharacterSpec {
    fn default() -> Self {
        Self {
            name: "character".into(),
            base: "kalaa-base".into(),
            height: 1.62,
            body: Body::default(),
            face: Face::default(),
            skin: "#ffe6d8".into(),
            hair: Hair::default(),
            outfit: Vec::new(),
            weapon: None,
            shapes: BTreeMap::new(),
            materials: BTreeMap::new(),
        }
    }
}

/// Proportions. Scales are 1 at the base; sliders are -1 to 1 at 0.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Body {
    pub head_size: f32,
    pub neck: f32,
    pub shoulders: f32,
    pub torso: f32,
    pub arms: f32,
    pub legs: f32,
    pub arm_thickness: f32,
    pub leg_thickness: f32,
    pub hands: f32,
    pub feet: f32,
    pub muscle: f32,
    /// Body fat, -1 lean to 1 heavy (bases that have it, such as MakeHuman).
    pub weight: f32,
    pub bust: f32,
    pub waist: f32,
    pub hips: f32,
    pub belly: f32,
}

impl Default for Body {
    fn default() -> Self {
        Self {
            head_size: 1.0,
            neck: 1.0,
            shoulders: 1.0,
            torso: 1.0,
            arms: 1.0,
            legs: 1.0,
            arm_thickness: 1.0,
            leg_thickness: 1.0,
            hands: 1.0,
            feet: 1.0,
            muscle: 0.0,
            weight: 0.0,
            bust: 0.0,
            waist: 0.0,
            hips: 0.0,
            belly: 0.0,
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Face {
    pub width: f32,
    pub jaw: f32,
    pub chin: f32,
    pub cheeks: f32,
    pub length: f32,
    pub eyes: Eyes,
    pub brows: Brows,
    pub mouth: Mouth,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Eyes {
    pub size: f32,
    /// Width over height: above 1 for narrow, sharp eyes; below for round ones.
    pub aspect: f32,
    pub spacing: f32,
    /// Up (+) or down (-) from the usual place, in centimetres.
    pub height_cm: f32,
    /// Outer corners up (+) or down (-).
    pub tilt_deg: f32,
    /// `round`, `sharp` or `narrow`.
    pub shape: String,
    pub iris: String,
    /// Iris size relative to the eye.
    pub iris_size: f32,
    pub lashes: String,
}

impl Default for Eyes {
    fn default() -> Self {
        Self {
            size: 1.0,
            aspect: 1.25,
            spacing: 1.0,
            height_cm: 0.0,
            tilt_deg: 4.0,
            shape: "sharp".into(),
            iris: "#4a7fd0".into(),
            iris_size: 1.0,
            lashes: "#1a1220".into(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Brows {
    pub thickness: f32,
    /// Inner ends down (+, stern) or up (-, soft).
    pub angle_deg: f32,
    pub height_cm: f32,
    /// None uses a darker hair colour.
    pub color: Option<String>,
}

impl Default for Brows {
    fn default() -> Self {
        Self { thickness: 1.0, angle_deg: 4.0, height_cm: 0.0, color: None }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Mouth {
    pub width: f32,
    pub height_cm: f32,
    pub color: String,
}

impl Default for Mouth {
    fn default() -> Self {
        Self { width: 1.0, height_cm: 0.0, color: "#8a3a44".into() }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Hair {
    /// `short`, `spiky`, `bob`, `long`, `ponytail` or `none`.
    pub style: String,
    pub color: String,
    /// Scales every lock's length.
    pub length: f32,
    /// Scales lock width and how far hair stands off the head.
    pub volume: f32,
    /// How much locks hang down (0 stiff and spiky, 1 straight down); None keeps the style's own.
    pub fall: Option<f32>,
    /// Fringe (bangs): 0 none, 1 the style's own, up to 1.5 longer.
    pub fringe: f32,
    /// Extra locks on top of the style.
    pub locks: Vec<Lock>,
}

impl Default for Hair {
    fn default() -> Self {
        Self {
            style: "short".into(),
            color: "#3a3f66".into(),
            length: 1.0,
            volume: 1.0,
            fall: None,
            fringe: 1.0,
            locks: Vec::new(),
        }
    }
}

/// One lock of hair, rooted on the scalp at an angle around the head (0 = front, 90 = the character's left,
/// 180 = back) and an elevation (0 = level with the head's centre, 90 = top of the head).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Lock {
    pub azimuth_deg: f32,
    pub elevation_deg: f32,
    pub length: f32,
    pub width: f32,
    /// 0 sticks straight out from the scalp, 1 hangs straight down.
    pub fall: f32,
    /// Sideways sweep, -1 to 1.
    pub sweep: f32,
    /// Tip curl, forward (+) or back (-).
    pub curl: f32,
}

impl Default for Lock {
    fn default() -> Self {
        Self { azimuth_deg: 0.0, elevation_deg: 45.0, length: 0.12, width: 0.04, fall: 0.5, sweep: 0.0, curl: 0.0 }
    }
}

/// A piece of clothing from the outfit library: `shirt`, `kosode`, `jacket`, `pants`, `hakama`, `skirt`,
/// `coat_tails`, `sash`, `belt`, `boots`, `shoes`, `gloves`, `scarf`.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct OutfitPiece {
    pub piece: String,
    pub color: String,
    /// Material name (default: the piece's name). Pieces sharing a material share colour and settings.
    pub material: Option<String>,
    /// Sleeve or leg length for pieces that have one: 0 none to 1 full.
    pub length: Option<f32>,
    /// How loose it is: 1 the piece's own, higher stands further off the body.
    pub looseness: f32,
}

impl Default for OutfitPiece {
    fn default() -> Self {
        Self { piece: "shirt".into(), color: "#e8e8ee".into(), material: None, length: None, looseness: 1.0 }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Weapon {
    /// `katana` (more later).
    pub kind: String,
    /// `hand_right`, `hand_left` or `hip_left` (sheathed).
    pub at: String,
    /// Blade length in metres.
    pub length: f32,
    pub blade: String,
    pub guard: String,
    pub handle: String,
    pub sheath: String,
}

impl Default for Weapon {
    fn default() -> Self {
        Self {
            kind: "katana".into(),
            at: "hip_left".into(),
            length: 0.7,
            blade: "#dfe6f0".into(),
            guard: "#c9a64a".into(),
            handle: "#2a2230".into(),
            sheath: "#1a1418".into(),
        }
    }
}
