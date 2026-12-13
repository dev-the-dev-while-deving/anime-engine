//! Kalaa's character creator: start from a rigged base body, apply a JSON [`CharacterSpec`] (proportions,
//! face, hair, outfit, colours, weapon) and get a finished character as a rigged glTF, ready for animation
//! by code or by an AI model, and for the Kalaa renderer.
//!
//! - [`makehuman::import`] turns MakeHuman's CC0 base body into a Kalaa base (a skinned glTF with shape
//!   sliders as morph targets). [`base::kalaa_base`] makes a simpler base entirely in code, with no
//!   download, which the tests use. Any skinned glTF with VRM-style joint names works as a base too (a body
//!   sculpted in Blender, for instance).
//! - [`build::build`] applies a spec to a base.
//! - [`model::Model`] is the rigged character in memory and its glTF reader and writer.

pub mod base;
pub mod build;
pub mod face;
pub mod geom;
pub mod hair;
pub mod makehuman;
pub mod model;
pub mod outfit;
pub mod sdf;
pub mod spec;
pub mod weapon;

pub use build::{build, Built};
pub use model::{Model, ModelError};
pub use spec::CharacterSpec;
