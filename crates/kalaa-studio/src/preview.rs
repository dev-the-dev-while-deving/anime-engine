//! The live viewport: Kalaa's renderer drawing into a texture on the same GPU device as the UI, shown as an
//! egui image without a copy back to the CPU.

use std::path::{Path, PathBuf};
use std::time::Instant;

use eframe::egui_wgpu::{self, wgpu};
use glam::Vec3;
use kalaa_render::stage::Stage;
use kalaa_render::{Renderer, SceneFile, StyleDials};
use serde_json::Value;

/// A free camera the user orbits around a point, independent of the shot's camera.
#[derive(Clone, Copy, Debug)]
pub struct Orbit {
    pub target: Vec3,
    pub yaw_deg: f32,
    pub pitch_deg: f32,
    pub distance: f32,
    pub fov_deg: f32,
}

impl Orbit {
    pub fn from_camera(eye: Vec3, target: Vec3, fov_deg: f32) -> Self {
        let d = eye - target;
        let distance = d.length().max(0.05);
        Self {
            target,
            yaw_deg: d.x.atan2(d.z).to_degrees(),
            pitch_deg: (d.y / distance).clamp(-1.0, 1.0).asin().to_degrees(),
            distance,
            fov_deg,
        }
    }

    pub fn eye(&self) -> Vec3 {
        let (y, p) = (self.yaw_deg.to_radians(), self.pitch_deg.to_radians());
        self.target + self.distance * Vec3::new(p.cos() * y.sin(), p.sin(), p.cos() * y.cos())
    }

    /// Move the aim point in the camera's own plane by a screen drag (pixels of a view `height` tall).
    pub fn pan(&mut self, dx: f32, dy: f32, height: f32) {
        let fwd = (self.target - self.eye()).normalize_or_zero();
        let right = fwd.cross(Vec3::Y).normalize_or_zero();
        let up = right.cross(fwd);
        let scale = 2.0 * self.distance * (self.fov_deg.to_radians() * 0.5).tan() / height.max(1.0);
        self.target += (-right * dx + up * dy) * scale;
    }
}

pub struct Preview {
    renderer: Renderer,
    stage: Option<(PathBuf, Stage)>,
    target: Option<(wgpu::Texture, egui::TextureId, [u32; 2])>,
    /// What the last frame was built from, to skip rebuilding an unchanged frame.
    last_key: Option<String>,
    pub error: Option<String>,
    pub last_ms: f32,
    /// Toon materials of each character from the last frame, by object name.
    pub materials: std::collections::HashMap<String, Vec<(String, Option<Value>)>>,
    pub style: Option<StyleDials>,
}

impl Preview {
    pub fn new(rs: &egui_wgpu::RenderState) -> Self {
        Self {
            renderer: Renderer::new(&rs.device, wgpu::TextureFormat::Rgba8UnormSrgb),
            stage: None,
            target: None,
            last_key: None,
            error: None,
            last_ms: 0.0,
            materials: Default::default(),
            style: None,
        }
    }

    /// Forget everything loaded (after opening another clip).
    pub fn reset(&mut self) {
        if let Some((_, mut stage)) = self.stage.take() {
            stage.clear(&mut self.renderer);
        }
        self.last_key = None;
        self.materials.clear();
    }

    /// Draw `shot` at time `t` at `size` pixels and return the texture to show. Does nothing when nothing
    /// changed since the last call with the same `key`.
    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &mut self,
        rs: &egui_wgpu::RenderState,
        base_dir: &Path,
        shot: &Value,
        t: f32,
        size: [u32; 2],
        quality: f32,
        key: String,
    ) -> Option<egui::TextureId> {
        let size = [size[0].clamp(16, 4096), size[1].clamp(16, 4096)];
        self.ensure_target(rs, size);
        let id = self.target.as_ref().map(|(_, id, _)| *id);
        if self.last_key.as_deref() == Some(&key) {
            return id;
        }
        self.last_key = Some(key);
        if self.stage.as_ref().is_none_or(|(d, _)| d != base_dir) {
            self.reset();
            self.stage = Some((base_dir.to_path_buf(), Stage::new(base_dir)));
        }
        let started = Instant::now();
        let result = (|| -> Result<(), String> {
            let file = SceneFile::from_json(&shot.to_string()).map_err(|e| e.to_string())?;
            let (_, stage) = self.stage.as_mut().unwrap();
            let (scene, mut style) =
                stage.frame(&rs.device, &rs.queue, &mut self.renderer, &file, t).map_err(|e| e.to_string())?;
            for name in file.objects.iter().map(|o| o.name.clone()) {
                let m = stage.materials(&name);
                if !m.is_empty() {
                    self.materials.insert(name, m.to_vec());
                }
            }
            self.style = Some(style.clone());
            // Previews trade supersampling for speed; finals use the shot's own render scale.
            style.render_scale = (style.render_scale * quality).clamp(0.25, 4.0);
            let (texture, _, _) = self.target.as_ref().unwrap();
            let view = texture.create_view(&Default::default());
            self.renderer.render(&rs.device, &rs.queue, &view, size[0], size[1], &scene, &style);
            Ok(())
        })();
        self.last_ms = started.elapsed().as_secs_f32() * 1000.0;
        self.error = result.err();
        id
    }

    fn ensure_target(&mut self, rs: &egui_wgpu::RenderState, size: [u32; 2]) {
        if self.target.as_ref().is_some_and(|(_, _, s)| *s == size) {
            return;
        }
        let texture = rs.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("studio viewport"),
            size: wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let view = texture.create_view(&Default::default());
        let mut egui_renderer = rs.renderer.write();
        let id = match self.target.take() {
            Some((_, id, _)) => {
                egui_renderer.update_egui_texture_from_wgpu_texture(&rs.device, &view, wgpu::FilterMode::Linear, id);
                id
            }
            None => egui_renderer.register_native_texture(&rs.device, &view, wgpu::FilterMode::Linear),
        };
        self.target = Some((texture, id, size));
        self.last_key = None;
    }
}
