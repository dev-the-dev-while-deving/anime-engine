//! Kalaa Studio: animate, dress characters, add effects and render, with a live view of Kalaa's renderer.
//!
//! ```sh
//! kalaa-studio                      # a blank clip in the current folder
//! kalaa-studio path/to/clip.json    # open a clip (its folder becomes the project)
//! kalaa-studio path/to/folder       # open a project folder
//! ```

mod agents;
mod app;
mod doc;
mod export;
mod fx;
mod inspector;
mod pipeline;
mod preview;
mod side;
mod theme;
mod timeline;
mod widgets;

use std::path::PathBuf;
use std::sync::Arc;

use eframe::egui_wgpu::{self, wgpu};

fn main() -> eframe::Result<()> {
    let arg = std::env::args().nth(1).map(PathBuf::from);
    let mut setup = egui_wgpu::WgpuSetupCreateNew::without_display_handle();
    // Kalaa renders big offscreen targets (output size times supersampling): ask for what the GPU allows.
    setup.device_descriptor = Arc::new(|adapter: &wgpu::Adapter| wgpu::DeviceDescriptor {
        label: Some("kalaa studio"),
        required_limits: wgpu::Limits::default().using_resolution(adapter.limits()),
        ..Default::default()
    });
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Kalaa Studio")
            .with_inner_size([1600.0, 960.0])
            .with_min_inner_size([960.0, 600.0]),
        renderer: eframe::Renderer::Wgpu,
        wgpu_options: egui_wgpu::WgpuConfiguration {
            wgpu_setup: egui_wgpu::WgpuSetup::CreateNew(setup),
            ..Default::default()
        },
        ..Default::default()
    };
    eframe::run_native("Kalaa Studio", options, Box::new(move |cc| Ok(Box::new(app::Studio::new(cc, arg)))))
}
