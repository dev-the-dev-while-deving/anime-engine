//! Kalaa's renderer: anime cel shading on wgpu, rendered offline at full resolution.
//!
//! Seeded from the Apex Garage renderer (its scene + style-dial design, the headless path, depth and normal
//! outlines, stepped light, bloom and the OKLab palette LUT), with the game parts removed and the pixel-art
//! pipeline replaced by one aimed at anime frames:
//!
//! - Frames render at output size times [`StyleDials::render_scale`] (2 = 4x supersampling for finals,
//!   below 1 for fast previews) and are box-filtered down, so line art stays smooth.
//! - Every object has a [`Material`]: lit and shade colours with a hard or soft band between them, an
//!   optional second shade, a cel specular, a rim light, and line art settings.
//! - Line art comes from two places: an inverted-hull outline per object (width in output pixels, from
//!   smoothed "line normals" so hard-edged meshes don't split) and a screen pass that finds silhouettes,
//!   object boundaries and creases from depth, normals and object ids.
//! - Face normals can be bent towards a sphere (see [`Material::sphere_normals`]), the usual trick for
//!   clean anime face shadows.
//! - Scenes and looks are JSON: [`SceneFile`] for what is in the shot, [`StyleDials`] for the look.

pub mod character;
pub mod environment;
pub mod stage;
pub mod gltf_load;
pub mod mesh;
pub mod renderer;
pub mod scene;
pub mod scene_file;
pub mod style;

pub mod headless;

pub use mesh::{MeshData, Vertex};
pub use renderer::{FrameInfo, Renderer};
pub use scene::{Camera, DrawItem, Material, MeshId, Scene};
pub use scene_file::SceneFile;
pub use style::{StyleDials, MAX_PALETTE, PRESETS};

/// Re-exported so callers use the same wgpu version as the renderer.
pub use wgpu;
