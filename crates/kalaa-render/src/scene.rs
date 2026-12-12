//! What to draw in a frame: a camera and a list of mesh instances, each with an anime [`Material`].
//! Kalaa is y-up and right-handed, like glTF (Blender's glTF exporter converts from its z-up for you).

use glam::{Mat4, Vec3};
use serde::{Deserialize, Serialize};

use crate::style::hex_linear;

/// A mesh uploaded to the renderer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct MeshId(pub u32);

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Camera {
    pub eye: Vec3,
    pub target: Vec3,
    /// Vertical field of view, degrees. Anime layouts often sit between 25 (telephoto close-ups) and 60.
    pub fov_deg: f32,
    /// Tilt around the view direction (a dutch angle), degrees.
    pub roll_deg: f32,
    pub near: f32,
    pub far: f32,
}

impl Default for Camera {
    fn default() -> Self {
        Self {
            eye: Vec3::new(0.0, 1.5, 5.0),
            target: Vec3::new(0.0, 1.0, 0.0),
            fov_deg: 35.0,
            roll_deg: 0.0,
            near: 0.05,
            far: 500.0,
        }
    }
}

impl Camera {
    pub fn view(&self) -> Mat4 {
        let fwd = (self.target - self.eye).normalize_or(Vec3::NEG_Z);
        let up = if fwd.y.abs() > 0.999 {
            Vec3::Z
        } else {
            Vec3::Y
        };
        let up = Mat4::from_axis_angle(fwd, -self.roll_deg.to_radians()).transform_vector3(up);
        Mat4::look_at_rh(self.eye, self.target, up)
    }

    pub fn proj(&self, aspect: f32) -> Mat4 {
        // Reversed depth: near and far swapped, so the near plane is depth 1 and the far plane depth 0 (the
        // renderer clears to 0 and keeps the greater depth): float depth keeps its precision far away.
        Mat4::perspective_rh(
            self.fov_deg.clamp(1.0, 150.0).to_radians(),
            aspect.max(1e-3),
            self.far.max(self.near + 1e-3),
            self.near.max(1e-4),
        )
    }

    pub fn view_proj(&self, aspect: f32) -> Mat4 {
        self.proj(aspect) * self.view()
    }
}

/// How one object is shaded and lined, in the language of an anime colour model sheet: a lit colour and a
/// shade colour with a band between them, rather than physical material values. Colours are `#rrggbb` sRGB.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Material {
    /// Lit colour (multiplied by the mesh's vertex colours, which glTF base colours turn into).
    pub color: String,
    /// Shade colour. None derives one: the lit colour darkened towards a cool purple, a common anime choice.
    pub shade: Option<String>,
    /// Where the light/shade band sits, as the cosine of the light angle: 0 puts it at the terminator, higher
    /// values push shade further onto the lit side.
    pub shade_threshold: f32,
    /// A second, deeper shade (core shadow), and where it starts. None turns it off.
    pub shade2: Option<String>,
    pub shade2_threshold: f32,
    /// Softness of the band edges, 0 (hard cel line) to 1.
    pub softness: f32,
    /// Cel highlight: strength (0 off) and size (0 pinpoint to 1 broad).
    pub specular: f32,
    pub specular_size: f32,
    /// Rim light along the silhouette: strength (0 off), width (0 to 1) and colour.
    pub rim: f32,
    pub rim_width: f32,
    pub rim_color: String,
    /// Ignore light: draw `color` as is, times this brightness (above 1 glows through the bloom).
    pub emissive: f32,
    /// Shadows from other objects fall on this one.
    pub receive_shadows: bool,
    /// Hull outline width in output pixels at the style's `line_falloff_m` distance; 0 for none.
    pub line_width: f32,
    pub line_color: String,
    /// Bend shading normals towards a sphere around `sphere_center` (in the object's own space) by this
    /// much, 0 (mesh normals) to 1 (a perfect sphere). Gives faces the clean, simple shadow shapes of
    /// hand-drawn anime instead of every bump in the mesh casting its own.
    pub sphere_normals: f32,
    pub sphere_center: Vec3,
    /// With a texture: drop pixels whose texture alpha is below this (0 keeps every pixel). For cut-out
    /// layers such as eyelashes, eye highlights and hair tips.
    pub alpha_cutoff: f32,
}

impl Default for Material {
    fn default() -> Self {
        Self {
            color: "#e8e8e8".into(),
            shade: None,
            shade_threshold: 0.0,
            shade2: None,
            shade2_threshold: -0.45,
            softness: 0.0,
            specular: 0.0,
            specular_size: 0.2,
            rim: 0.0,
            rim_width: 0.25,
            rim_color: "#ffffff".into(),
            emissive: 0.0,
            receive_shadows: true,
            line_width: 2.0,
            line_color: "#2a1d24".into(),
            sphere_normals: 0.0,
            sphere_center: Vec3::ZERO,
            alpha_cutoff: 0.0,
        }
    }
}

/// A material with its colours in linear light and values clamped, as the GPU takes it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GpuMaterial {
    pub color: [f32; 3],
    pub shade: [f32; 3],
    pub shade_threshold: f32,
    pub shade2: [f32; 3],
    /// Below -1 when there is no second shade.
    pub shade2_threshold: f32,
    pub softness: f32,
    pub specular: f32,
    pub specular_size: f32,
    pub rim: f32,
    pub rim_width: f32,
    pub rim_color: [f32; 3],
    pub emissive: f32,
    pub receive_shadows: bool,
    pub line_width: f32,
    pub line_color: [f32; 3],
    pub sphere_normals: f32,
    pub sphere_center: Vec3,
    pub alpha_cutoff: f32,
}

impl Material {
    /// The default shade colour for a lit colour: darker, a little more saturated, shifted towards purple.
    pub fn derived_shade(color: [f32; 3]) -> [f32; 3] {
        let tint = [0.55, 0.50, 0.72];
        [color[0] * tint[0], color[1] * tint[1], color[2] * tint[2]]
    }

    pub fn to_gpu(&self) -> GpuMaterial {
        let color = hex_linear(&self.color, [0.8; 3]);
        let shade = self
            .shade
            .as_deref()
            .map(|h| hex_linear(h, Self::derived_shade(color)))
            .unwrap_or_else(|| Self::derived_shade(color));
        let (shade2, shade2_threshold) = match &self.shade2 {
            Some(h) => (
                hex_linear(h, shade.map(|c| c * 0.6)),
                self.shade2_threshold.clamp(-1.0, 1.0),
            ),
            None => (shade, -2.0),
        };
        let f = |x: f32, lo: f32, hi: f32| if x.is_finite() { x.clamp(lo, hi) } else { lo };
        GpuMaterial {
            color,
            shade,
            shade_threshold: f(self.shade_threshold, -1.0, 1.0),
            shade2,
            shade2_threshold,
            softness: f(self.softness, 0.0, 1.0),
            specular: f(self.specular, 0.0, 4.0),
            specular_size: f(self.specular_size, 0.0, 1.0),
            rim: f(self.rim, 0.0, 4.0),
            rim_width: f(self.rim_width, 0.0, 1.0),
            rim_color: hex_linear(&self.rim_color, [1.0; 3]),
            emissive: f(self.emissive, 0.0, 64.0),
            receive_shadows: self.receive_shadows,
            line_width: f(self.line_width, 0.0, 32.0),
            line_color: hex_linear(&self.line_color, [0.02; 3]),
            sphere_normals: f(self.sphere_normals, 0.0, 1.0),
            sphere_center: if self.sphere_center.is_finite() {
                self.sphere_center
            } else {
                Vec3::ZERO
            },
            alpha_cutoff: f(self.alpha_cutoff, 0.0, 1.0),
        }
    }
}

/// One instance of a mesh.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DrawItem {
    pub mesh: MeshId,
    pub model: Mat4,
    pub material: GpuMaterial,
    /// Object id for the line pass: a line is drawn where two different ids meet. 0 is the background, so
    /// ids start at 1. Give parts that should not get a line between them (a face and its neck) the same id.
    pub id: u32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Scene {
    pub camera: Camera,
    pub items: Vec<DrawItem>,
    /// Elapsed time in seconds (grain changes with it).
    pub time_s: f32,
}
