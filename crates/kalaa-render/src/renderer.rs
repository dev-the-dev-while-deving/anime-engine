//! The GPU renderer. Passes, all at internal resolution (output size times `render_scale`) except the last:
//!
//! 0. Shadow map: the key light's depth, 2048x2048, orthographic and fitted around the whole scene.
//! 1. Scene: cel-shaded objects into colour (linear HDR), normal + object id and linear depth, then the
//!    inverted-hull outlines into the same targets.
//! 2. Bloom: bright pixels at half resolution, blurred.
//! 3. Finish: background, screen-space line art, bloom, grade and optional palette.
//! 4. Resolve: filtered down to the output size (4 samples per pixel at `render_scale` 2).
//!
//! Unlike the Apex Garage renderer it grew from, this targets native GPUs for offline frames (storage buffers,
//! float targets), not WebGL2.

use bytemuck::{Pod, Zeroable};
use glam::{Mat4, Vec3, Vec4};
use wgpu::util::DeviceExt;

use crate::mesh::{MeshData, Vertex};
use crate::scene::{MeshId, Scene};
use crate::style::{hex_linear, parse_hex, StyleDials, MAX_PALETTE};

const HDR_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
const DEPTH_LINEAR_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::R32Float;
const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
const LUT_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
const SHADOW_SIZE: u32 = 2048;
const LUT_DIM: u32 = 32;
const LUT_WIDTH: u32 = LUT_DIM * LUT_DIM;
const LUT_HEIGHT: u32 = LUT_DIM;
/// Largest internal texture side the renderer asks for (render_scale is lowered to fit).
const MAX_INTERNAL: u32 = 8192;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct ShadowUniform {
    light_vp: [[f32; 4]; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Globals {
    view_proj: [[f32; 4]; 4],
    light_vp: [[f32; 4]; 4],
    camera_pos: [f32; 4],
    key_dir: [f32; 4],
    key_color: [f32; 4],
    ambient: [f32; 4],
    viewport: [f32; 4],
    shadow: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct ExtractUniform {
    info: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct BlurUniform {
    dir: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct PostUniform {
    inv_view_proj: [[f32; 4]; 4],
    camera_pos: [f32; 4],
    sky_top: [f32; 4],
    sky_horizon: [f32; 4],
    edge: [f32; 4],
    edge_color: [f32; 4],
    grade: [f32; 4],
    lift: [f32; 4],
    gain: [f32; 4],
    info: [f32; 4],
    fog: [f32; 4],
    sun: [f32; 4],
    sun_color: [f32; 4],
    cloud: [f32; 4],
    fx: [f32; 4],
    fx2: [f32; 4],
    impact: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct ResolveUniform {
    info: [f32; 4],
}

/// One object as the shaders read it from the instance storage buffer (see `Instance` in scene.wgsl).
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Instance {
    model: [[f32; 4]; 4],
    normal: [[f32; 4]; 3],
    color: [f32; 4],
    shade: [f32; 4],
    shade2: [f32; 4],
    light: [f32; 4],
    rim: [f32; 4],
    rim2: [f32; 4],
    line: [f32; 4],
    sphere: [f32; 4],
}

struct GpuMesh {
    /// The mesh's texture (or a white pixel) and sampler, as bind group 1 of the scene shaders.
    texture: wgpu::BindGroup,
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
    count: u32,
    /// A sphere around every vertex (centre, radius), in the mesh's own space.
    bounds: (Vec3, f32),
}

fn bounding_sphere(vertices: &[Vertex]) -> (Vec3, f32) {
    if vertices.is_empty() {
        return (Vec3::ZERO, 0.0);
    }
    let (mut lo, mut hi) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
    for v in vertices {
        let p = Vec3::from(v.pos);
        lo = lo.min(p);
        hi = hi.max(p);
    }
    let c = (lo + hi) * 0.5;
    let r = vertices
        .iter()
        .map(|v| Vec3::from(v.pos).distance_squared(c))
        .fold(0.0f32, f32::max)
        .sqrt();
    (c, r)
}

/// Normalized view-frustum planes (left, right, bottom, top, reversed-depth far).
fn extract_frustum(view_proj: &Mat4) -> [Vec4; 5] {
    let r = view_proj.row(3);
    let raw = [
        r + view_proj.row(0),
        r - view_proj.row(0),
        r + view_proj.row(1),
        r - view_proj.row(1),
        view_proj.row(2),
    ];
    raw.map(|pl| {
        let len = pl.truncate().length();
        if len > 0.0 {
            pl / len
        } else {
            Vec4::ZERO
        }
    })
}

fn sphere_in_planes(planes: &[Vec4], centre: Vec3, radius: f32) -> bool {
    let p = centre.extend(1.0);
    planes.iter().all(|pl| pl.dot(p) >= -radius)
}

/// Whether a world-space sphere is at least partly in view (the near plane is left out).
pub fn sphere_in_view(view_proj: &Mat4, centre: Vec3, radius: f32) -> bool {
    sphere_in_planes(&extract_frustum(view_proj), centre, radius)
}

/// An orthographic light matrix seen from direction `to_light`: `focus` (centre, radius) is the area the
/// shadow map's texels cover, and every caster within `depth_radius` of it still writes depth.
fn shadow_view_proj(to_light: Vec3, focus: Vec3, radius: f32, depth_radius: f32) -> Mat4 {
    let dir = to_light.normalize_or(Vec3::Y);
    let up = if dir.y.abs() > 0.99 { Vec3::Z } else { Vec3::Y };
    let r = radius.max(0.01);
    let d = depth_radius.max(r);
    let view = Mat4::look_at_rh(focus + dir * d * 2.0, focus, up);
    // Snap to whole texels so shadows don't crawl when the camera moves between frames.
    let texel = 2.0 * r / SHADOW_SIZE as f32;
    let snap = |v: f32| (v / texel).round() * texel;
    let o = view.transform_point3(focus);
    let (x, y) = (snap(o.x), snap(o.y));
    Mat4::orthographic_rh(x - r, x + r, y - r, y + r, 0.0, d * 4.0) * view
}

/// The area the shadow map covers: around what the camera looks at, wide enough for the shot, never wider
/// than the scene (a huge ground plane would otherwise spread the texels thin).
fn shadow_focus(cam: &crate::scene::Camera, lo: Vec3, hi: Vec3) -> (Vec3, f32) {
    let scene_r = (hi - lo).length() * 0.5;
    let dist = cam.eye.distance(cam.target);
    let half_fov = (cam.fov_deg.clamp(1.0, 150.0).to_radians() * 0.5).tan();
    let r = (dist * (half_fov * 2.2 + 0.6))
        .max(2.0)
        .min(scene_r.max(0.5));
    let target = cam.target.clamp(lo, hi);
    (target, r)
}

fn srgb_to_linear(c: f32) -> f32 {
    crate::style::srgb_to_linear(c)
}

fn linear_rgb_to_oklab(r: f32, g: f32, b: f32) -> [f32; 3] {
    let l = (0.412_221_46 * r + 0.536_332_55 * g + 0.051_445_995 * b).cbrt();
    let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).cbrt();
    let s = (0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b).cbrt();
    [
        0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s,
        1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s,
        0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s,
    ]
}

/// A 32x32x32 LUT (laid out 1024x32) from sRGB colour to the perceptually nearest palette entry.
fn build_oklab_lut(palette: &[[f32; 3]], out: &mut Vec<u8>) {
    let pal: Vec<([f32; 3], [u8; 4])> = palette
        .iter()
        .map(|&c| {
            let lab = linear_rgb_to_oklab(
                srgb_to_linear(c[0]),
                srgb_to_linear(c[1]),
                srgb_to_linear(c[2]),
            );
            let rgba = [
                (c[0].clamp(0.0, 1.0) * 255.0).round() as u8,
                (c[1].clamp(0.0, 1.0) * 255.0).round() as u8,
                (c[2].clamp(0.0, 1.0) * 255.0).round() as u8,
                255,
            ];
            (lab, rgba)
        })
        .collect();
    if pal.is_empty() {
        return;
    }
    let mut lin = [0.0f32; LUT_DIM as usize];
    for (i, slot) in lin.iter_mut().enumerate() {
        *slot = srgb_to_linear(i as f32 / (LUT_DIM - 1) as f32);
    }
    out.resize((LUT_WIDTH * LUT_HEIGHT * 4) as usize, 255);
    for g in 0..LUT_DIM as usize {
        for b in 0..LUT_DIM as usize {
            let slice_offset = g * LUT_WIDTH as usize + b * LUT_DIM as usize;
            for (r, &rl) in lin.iter().enumerate() {
                let lab = linear_rgb_to_oklab(rl, lin[g], lin[b]);
                let mut best_d = f32::MAX;
                let mut best_rgba = pal[0].1;
                for &(plab, rgba) in &pal {
                    let d = (lab[0] - plab[0]).powi(2)
                        + (lab[1] - plab[1]).powi(2)
                        + (lab[2] - plab[2]).powi(2);
                    if d < best_d {
                        best_d = d;
                        best_rgba = rgba;
                    }
                }
                let idx = (slice_offset + r) * 4;
                out[idx..idx + 4].copy_from_slice(&best_rgba);
            }
        }
    }
}

struct Targets {
    width: u32,
    height: u32,
    internal: (u32, u32),
    bloom_size: (u32, u32),
    color: wgpu::TextureView,
    gbuf: wgpu::TextureView,
    depth_linear: wgpu::TextureView,
    depth: wgpu::TextureView,
    bloom_a: wgpu::TextureView,
    bloom_b: wgpu::TextureView,
    finished: wgpu::TextureView,
    bloom_extract_bind: wgpu::BindGroup,
    bloom_h_bind: wgpu::BindGroup,
    bloom_v_bind: wgpu::BindGroup,
    post_bind: wgpu::BindGroup,
    resolve_bind: wgpu::BindGroup,
}

/// Frame statistics, for tests and tools.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FrameInfo {
    /// Resolution the frame was drawn at before the resolve.
    pub internal_res: (u32, u32),
    pub draw_calls: u32,
    pub instances: u32,
}

pub struct Renderer {
    output_format: wgpu::TextureFormat,
    shadow_pipeline: wgpu::RenderPipeline,
    scene_pipeline: wgpu::RenderPipeline,
    hull_pipeline: wgpu::RenderPipeline,
    bloom_extract_pipeline: wgpu::RenderPipeline,
    bloom_blur_pipeline: wgpu::RenderPipeline,
    post_pipeline: wgpu::RenderPipeline,
    resolve_pipeline: wgpu::RenderPipeline,
    shadow_layout: wgpu::BindGroupLayout,
    globals_layout: wgpu::BindGroupLayout,
    mesh_texture_layout: wgpu::BindGroupLayout,
    mesh_sampler: wgpu::Sampler,
    bloom_extract_layout: wgpu::BindGroupLayout,
    bloom_blur_layout: wgpu::BindGroupLayout,
    post_layout: wgpu::BindGroupLayout,
    resolve_layout: wgpu::BindGroupLayout,
    shadow_texture: wgpu::Texture,
    shadow_view: wgpu::TextureView,
    last_light_vp: Mat4,
    shadow_sampler: wgpu::Sampler,
    shadow_uniform: wgpu::Buffer,
    globals: wgpu::Buffer,
    extract_uniform: wgpu::Buffer,
    bloom_h_uniform: wgpu::Buffer,
    bloom_v_uniform: wgpu::Buffer,
    linear_sampler: wgpu::Sampler,
    post_uniform: wgpu::Buffer,
    resolve_uniform: wgpu::Buffer,
    lut_texture: wgpu::Texture,
    lut_view: wgpu::TextureView,
    cached_palette: Vec<String>,
    lut_buf: Vec<u8>,
    meshes: Vec<Option<GpuMesh>>,
    free_meshes: Vec<u32>,
    instances: wgpu::Buffer,
    instance_capacity: u64,
    targets: Option<Targets>,
}

fn uniform_entry(binding: u32, vis: wgpu::ShaderStages) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: vis,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}

fn storage_entry(binding: u32, vis: wgpu::ShaderStages) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: vis,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Storage { read_only: true },
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}

fn texture_entry(binding: u32, filterable: bool) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable },
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        },
        count: None,
    }
}

fn depth_texture_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Depth,
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        },
        count: None,
    }
}

fn sampler_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
        count: None,
    }
}

fn comparison_sampler_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Comparison),
        count: None,
    }
}

fn tex(binding: u32, view: &wgpu::TextureView) -> wgpu::BindGroupEntry<'_> {
    wgpu::BindGroupEntry {
        binding,
        resource: wgpu::BindingResource::TextureView(view),
    }
}

fn buf(binding: u32, buffer: &wgpu::Buffer) -> wgpu::BindGroupEntry<'_> {
    wgpu::BindGroupEntry {
        binding,
        resource: buffer.as_entire_binding(),
    }
}

fn smp(binding: u32, sampler: &wgpu::Sampler) -> wgpu::BindGroupEntry<'_> {
    wgpu::BindGroupEntry {
        binding,
        resource: wgpu::BindingResource::Sampler(sampler),
    }
}

/// Halve an RGBA8 image (2x2 box filter), for mipmaps.
fn half_image(w: u32, h: u32, src: &[u8]) -> (u32, u32, Vec<u8>) {
    let (nw, nh) = ((w / 2).max(1), (h / 2).max(1));
    let mut out = vec![0u8; (nw * nh * 4) as usize];
    for y in 0..nh {
        for x in 0..nw {
            for c in 0..4 {
                let mut sum = 0u32;
                for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                    let sx = (x * 2 + dx).min(w - 1);
                    let sy = (y * 2 + dy).min(h - 1);
                    sum += src[((sy * w + sx) * 4 + c) as usize] as u32;
                }
                out[((y * nw + x) * 4 + c) as usize] = ((sum + 2) / 4) as u8;
            }
        }
    }
    (nw, nh, out)
}

fn upload_texture(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    tex: Option<&crate::mesh::TextureData>,
) -> wgpu::TextureView {
    let white = crate::mesh::TextureData { width: 1, height: 1, rgba: vec![255; 4] };
    let tex = match tex {
        Some(t) if t.width > 0 && t.height > 0 && t.rgba.len() >= (t.width * t.height * 4) as usize => t,
        _ => &white,
    };
    let mips = 32 - tex.width.max(tex.height).leading_zeros();
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("mesh texture"),
        size: wgpu::Extent3d { width: tex.width, height: tex.height, depth_or_array_layers: 1 },
        mip_level_count: mips,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8UnormSrgb,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    let (mut w, mut h, mut data) = (tex.width, tex.height, tex.rgba.clone());
    for level in 0..mips {
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &texture,
                mip_level: level,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &data,
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(w * 4), rows_per_image: Some(h) },
            wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        );
        if level + 1 < mips {
            (w, h, data) = half_image(w, h, &data);
        }
    }
    texture.create_view(&Default::default())
}

fn upload_mesh(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    layout: &wgpu::BindGroupLayout,
    sampler: &wgpu::Sampler,
    data: &MeshData,
) -> GpuMesh {
    let view = upload_texture(device, queue, data.texture.as_deref());
    let texture = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("mesh texture"),
        layout,
        entries: &[
            wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&view) },
            smp(1, sampler),
        ],
    });
    let vertices = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("mesh vertices"),
        contents: bytemuck::cast_slice(&data.vertices),
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
    });
    let indices = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("mesh indices"),
        contents: bytemuck::cast_slice(&data.indices),
        usage: wgpu::BufferUsages::INDEX,
    });
    GpuMesh {
        texture,
        vertices,
        indices,
        count: data.indices.len() as u32,
        bounds: bounding_sphere(&data.vertices),
    }
}

fn max_axis_scale(m: &Mat4) -> f32 {
    m.x_axis
        .truncate()
        .length()
        .max(m.y_axis.truncate().length())
        .max(m.z_axis.truncate().length())
}

/// Internal resolution for an output size and render scale, kept within the GPU's limits.
pub fn internal_size(width: u32, height: u32, render_scale: f32) -> (u32, u32) {
    let s = render_scale
        .clamp(0.25, 4.0)
        .min(MAX_INTERNAL as f32 / width.max(height).max(1) as f32);
    (
        ((width as f32 * s).round() as u32).clamp(1, MAX_INTERNAL),
        ((height as f32 * s).round() as u32).clamp(1, MAX_INTERNAL),
    )
}

impl Renderer {
    /// Create a renderer that draws into textures of `output_format` (an sRGB format such as
    /// `Rgba8UnormSrgb` for 8-bit frames, or `Rgba16Float` for linear float frames).
    pub fn new(device: &wgpu::Device, output_format: wgpu::TextureFormat) -> Self {
        let module = |label: &str, src: &str| {
            device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some(label),
                source: wgpu::ShaderSource::Wgsl(src.into()),
            })
        };
        let shadow_shader = module("shadow", include_str!("shaders/shadow.wgsl"));
        let scene_shader = module("scene", include_str!("shaders/scene.wgsl"));
        let bloom_shader = module("bloom", include_str!("shaders/bloom.wgsl"));
        let post_shader = module("post", include_str!("shaders/post.wgsl"));
        let resolve_shader = module("resolve", include_str!("shaders/resolve.wgsl"));

        let shadow_texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("shadow map"),
            size: wgpu::Extent3d {
                width: SHADOW_SIZE,
                height: SHADOW_SIZE,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: DEPTH_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let shadow_view = shadow_texture.create_view(&Default::default());
        let shadow_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("shadow compare"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            compare: Some(wgpu::CompareFunction::LessEqual),
            ..Default::default()
        });
        let linear_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("linear clamp"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });

        let lut_texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("palette oklab lut"),
            size: wgpu::Extent3d {
                width: LUT_WIDTH,
                height: LUT_HEIGHT,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: LUT_FORMAT,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let lut_view = lut_texture.create_view(&Default::default());

        let vf = wgpu::ShaderStages::VERTEX_FRAGMENT;
        let shadow_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("shadow"),
            entries: &[
                uniform_entry(0, wgpu::ShaderStages::VERTEX),
                storage_entry(1, wgpu::ShaderStages::VERTEX),
            ],
        });
        let globals_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("globals"),
            entries: &[
                uniform_entry(0, vf),
                storage_entry(1, vf),
                depth_texture_entry(2),
                comparison_sampler_entry(3),
            ],
        });
        let mesh_texture_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("mesh texture"),
            entries: &[texture_entry(0, true), sampler_entry(1)],
        });
        let mesh_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("mesh texture"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            anisotropy_clamp: 4,
            ..Default::default()
        });
        let bloom_extract_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("bloom extract"),
                entries: &[
                    uniform_entry(0, wgpu::ShaderStages::FRAGMENT),
                    texture_entry(1, true),
                ],
            });
        let bloom_blur_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("bloom blur"),
            entries: &[
                uniform_entry(3, wgpu::ShaderStages::FRAGMENT),
                texture_entry(4, true),
                sampler_entry(5),
            ],
        });
        let post_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("post"),
            entries: &[
                uniform_entry(0, wgpu::ShaderStages::FRAGMENT),
                texture_entry(1, true),
                texture_entry(2, true),
                texture_entry(3, false),
                texture_entry(4, true),
                sampler_entry(5),
                texture_entry(6, true),
            ],
        });
        let resolve_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("resolve"),
            entries: &[
                uniform_entry(0, wgpu::ShaderStages::FRAGMENT),
                texture_entry(1, true),
                sampler_entry(2),
            ],
        });

        let mk_uniform = |label: &str, size: usize| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: size as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        let shadow_uniform = mk_uniform("shadow", std::mem::size_of::<ShadowUniform>());
        let globals = mk_uniform("globals", std::mem::size_of::<Globals>());
        let extract_uniform = mk_uniform("bloom extract", std::mem::size_of::<ExtractUniform>());
        let bloom_h_uniform = mk_uniform("bloom h", std::mem::size_of::<BlurUniform>());
        let bloom_v_uniform = mk_uniform("bloom v", std::mem::size_of::<BlurUniform>());
        let post_uniform = mk_uniform("post", std::mem::size_of::<PostUniform>());
        let resolve_uniform = mk_uniform("resolve", std::mem::size_of::<ResolveUniform>());

        let vertex_attrs = wgpu::vertex_attr_array![
            0 => Float32x3, 1 => Float32x3, 2 => Float32x3, 3 => Float32x3, 4 => Float32x2
        ];
        let vertex_buffers = [Some(wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<Vertex>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &vertex_attrs,
        })];
        let shadow_attrs = wgpu::vertex_attr_array![0 => Float32x3];
        let shadow_buffers = [Some(wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<Vertex>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &shadow_attrs,
        })];

        let shadow_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("shadow"),
            bind_group_layouts: &[Some(&shadow_layout)],
            immediate_size: 0,
        });
        let shadow_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("shadow"),
            layout: Some(&shadow_pl),
            vertex: wgpu::VertexState {
                module: &shadow_shader,
                entry_point: Some("vs"),
                compilation_options: Default::default(),
                buffers: &shadow_buffers,
            },
            primitive: wgpu::PrimitiveState {
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::Less),
                stencil: Default::default(),
                bias: wgpu::DepthBiasState {
                    constant: 2,
                    slope_scale: 2.0,
                    clamp: 0.0,
                },
            }),
            multisample: Default::default(),
            fragment: None,
            multiview_mask: None,
            cache: None,
        });

        let scene_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("scene"),
            bind_group_layouts: &[Some(&globals_layout), Some(&mesh_texture_layout)],
            immediate_size: 0,
        });
        let target = |format| {
            Some(wgpu::ColorTargetState {
                format,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            })
        };
        let scene_targets = [
            target(HDR_FORMAT),
            target(HDR_FORMAT),
            target(DEPTH_LINEAR_FORMAT),
        ];
        let scene_pipe = |label: &str, vs: &str, fs: &str, cull: Option<wgpu::Face>| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&scene_layout),
                vertex: wgpu::VertexState {
                    module: &scene_shader,
                    entry_point: Some(vs),
                    compilation_options: Default::default(),
                    buffers: &vertex_buffers,
                },
                primitive: wgpu::PrimitiveState {
                    cull_mode: cull,
                    ..Default::default()
                },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: DEPTH_FORMAT,
                    depth_write_enabled: Some(true),
                    depth_compare: Some(wgpu::CompareFunction::Greater),
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: Default::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &scene_shader,
                    entry_point: Some(fs),
                    compilation_options: Default::default(),
                    targets: &scene_targets,
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let scene_pipeline = scene_pipe("scene", "vs", "fs", None);
        // The hull keeps only faces pointing away from the camera, so it shows just outside the silhouette.
        let hull_pipeline = scene_pipe("hull", "vs_hull", "fs_hull", Some(wgpu::Face::Front));

        let fullscreen = |label: &str,
                          shader: &wgpu::ShaderModule,
                          fs_entry: &str,
                          layout: &wgpu::BindGroupLayout,
                          format: wgpu::TextureFormat| {
            let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some(label),
                bind_group_layouts: &[Some(layout)],
                immediate_size: 0,
            });
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&pl),
                vertex: wgpu::VertexState {
                    module: shader,
                    entry_point: Some("vs"),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                fragment: Some(wgpu::FragmentState {
                    module: shader,
                    entry_point: Some(fs_entry),
                    compilation_options: Default::default(),
                    targets: &[target(format)],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let bloom_extract_pipeline = fullscreen(
            "bloom extract",
            &bloom_shader,
            "fs_extract",
            &bloom_extract_layout,
            HDR_FORMAT,
        );
        let bloom_blur_pipeline = fullscreen(
            "bloom blur",
            &bloom_shader,
            "fs_blur",
            &bloom_blur_layout,
            HDR_FORMAT,
        );
        let post_pipeline = fullscreen("post", &post_shader, "fs", &post_layout, HDR_FORMAT);
        let resolve_pipeline = fullscreen(
            "resolve",
            &resolve_shader,
            "fs",
            &resolve_layout,
            output_format,
        );

        let instance_capacity = 256;
        let instances = Self::instance_buffer(device, instance_capacity);

        Self {
            output_format,
            shadow_pipeline,
            scene_pipeline,
            hull_pipeline,
            bloom_extract_pipeline,
            bloom_blur_pipeline,
            post_pipeline,
            resolve_pipeline,
            shadow_layout,
            globals_layout,
            mesh_texture_layout,
            mesh_sampler,
            bloom_extract_layout,
            bloom_blur_layout,
            post_layout,
            resolve_layout,
            shadow_texture,
            shadow_view,
            last_light_vp: Mat4::IDENTITY,
            shadow_sampler,
            shadow_uniform,
            globals,
            extract_uniform,
            bloom_h_uniform,
            bloom_v_uniform,
            linear_sampler,
            post_uniform,
            resolve_uniform,
            lut_texture,
            lut_view,
            cached_palette: Vec::new(),
            lut_buf: Vec::new(),
            meshes: Vec::new(),
            free_meshes: Vec::new(),
            instances,
            instance_capacity,
            targets: None,
        }
    }

    fn instance_buffer(device: &wgpu::Device, capacity: u64) -> wgpu::Buffer {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("instances"),
            size: capacity * std::mem::size_of::<Instance>() as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })
    }

    pub fn add_mesh(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, data: &MeshData) -> MeshId {
        let gpu = upload_mesh(device, queue, &self.mesh_texture_layout, &self.mesh_sampler, data);
        if let Some(idx) = self.free_meshes.pop() {
            self.meshes[idx as usize] = Some(gpu);
            MeshId(idx)
        } else {
            let idx = self.meshes.len() as u32;
            self.meshes.push(Some(gpu));
            MeshId(idx)
        }
    }

    pub fn replace_mesh(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, id: MeshId, data: &MeshData) {
        let gpu = upload_mesh(device, queue, &self.mesh_texture_layout, &self.mesh_sampler, data);
        if let Some(slot) = self.meshes.get_mut(id.0 as usize) {
            if slot.is_none() {
                self.free_meshes.retain(|&f| f != id.0);
            }
            *slot = Some(gpu);
        }
    }

    /// Replace a mesh's vertices, keeping its indices and texture (a character posed for a new frame). Falls
    /// back to a full re-upload when the vertex count changed.
    pub fn update_vertices(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, id: MeshId, data: &MeshData) {
        match self.meshes.get_mut(id.0 as usize) {
            Some(Some(m)) if m.vertices.size() == std::mem::size_of_val(&data.vertices[..]) as u64 => {
                queue.write_buffer(&m.vertices, 0, bytemuck::cast_slice(&data.vertices));
                m.bounds = bounding_sphere(&data.vertices);
            }
            _ => self.replace_mesh(device, queue, id, data),
        }
    }

    pub fn remove_mesh(&mut self, id: MeshId) {
        if let Some(slot) = self.meshes.get_mut(id.0 as usize) {
            if slot.take().is_some() {
                self.free_meshes.push(id.0);
            }
        }
    }

    /// The last frame's shadow map (depth, row by row) and the light matrix it was drawn with, for tests.
    #[doc(hidden)]
    pub fn read_shadow_map(&self, device: &wgpu::Device, queue: &wgpu::Queue) -> (Vec<f32>, Mat4) {
        let row = SHADOW_SIZE * 4;
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("shadow readback"),
            size: (row * SHADOW_SIZE) as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = device.create_command_encoder(&Default::default());
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &self.shadow_texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::DepthOnly,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(row),
                    rows_per_image: Some(SHADOW_SIZE),
                },
            },
            wgpu::Extent3d {
                width: SHADOW_SIZE,
                height: SHADOW_SIZE,
                depth_or_array_layers: 1,
            },
        );
        let index = queue.submit([encoder.finish()]);
        let slice = buffer.slice(..);
        slice.map_async(wgpu::MapMode::Read, |r| r.expect("map shadow readback"));
        device
            .poll(wgpu::PollType::Wait {
                submission_index: Some(index),
                timeout: None,
            })
            .expect("wait for GPU");
        let data = slice.get_mapped_range().expect("read mapped buffer");
        let out = bytemuck::cast_slice::<u8, f32>(&data).to_vec();
        drop(data);
        buffer.unmap();
        (out, self.last_light_vp)
    }

    pub fn output_format(&self) -> wgpu::TextureFormat {
        self.output_format
    }

    fn ensure_palette_lut(&mut self, queue: &wgpu::Queue, palette: &[String]) -> usize {
        let rgb: Vec<[f32; 3]> = palette
            .iter()
            .filter_map(|h| parse_hex(h))
            .take(MAX_PALETTE)
            .collect();
        if !rgb.is_empty() && self.cached_palette.as_slice() != palette {
            self.cached_palette = palette.to_vec();
            build_oklab_lut(&rgb, &mut self.lut_buf);
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &self.lut_texture,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                &self.lut_buf,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(LUT_WIDTH * 4),
                    rows_per_image: Some(LUT_HEIGHT),
                },
                wgpu::Extent3d {
                    width: LUT_WIDTH,
                    height: LUT_HEIGHT,
                    depth_or_array_layers: 1,
                },
            );
        }
        rgb.len()
    }

    fn ensure_targets(
        &mut self,
        device: &wgpu::Device,
        width: u32,
        height: u32,
        internal: (u32, u32),
    ) {
        if let Some(t) = &self.targets {
            if t.width == width && t.height == height && t.internal == internal {
                return;
            }
        }
        let bloom_size = ((internal.0 / 2).max(1), (internal.1 / 2).max(1));
        let make = |label: &str, size: (u32, u32), format: wgpu::TextureFormat| {
            device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some(label),
                    size: wgpu::Extent3d {
                        width: size.0,
                        height: size.1,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                        | wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                })
                .create_view(&Default::default())
        };
        let color = make("colour", internal, HDR_FORMAT);
        let gbuf = make("normal + id", internal, HDR_FORMAT);
        let depth_linear = make("linear depth", internal, DEPTH_LINEAR_FORMAT);
        let depth = make("depth", internal, DEPTH_FORMAT);
        let bloom_a = make("bloom a", bloom_size, HDR_FORMAT);
        let bloom_b = make("bloom b", bloom_size, HDR_FORMAT);
        let finished = make("finished", internal, HDR_FORMAT);

        let bloom_extract_bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("bloom extract"),
            layout: &self.bloom_extract_layout,
            entries: &[buf(0, &self.extract_uniform), tex(1, &color)],
        });
        let bloom_h_bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("bloom h"),
            layout: &self.bloom_blur_layout,
            entries: &[
                buf(3, &self.bloom_h_uniform),
                tex(4, &bloom_a),
                smp(5, &self.linear_sampler),
            ],
        });
        let bloom_v_bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("bloom v"),
            layout: &self.bloom_blur_layout,
            entries: &[
                buf(3, &self.bloom_v_uniform),
                tex(4, &bloom_b),
                smp(5, &self.linear_sampler),
            ],
        });
        let post_bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("post"),
            layout: &self.post_layout,
            entries: &[
                buf(0, &self.post_uniform),
                tex(1, &color),
                tex(2, &gbuf),
                tex(3, &depth_linear),
                tex(4, &bloom_a),
                smp(5, &self.linear_sampler),
                tex(6, &self.lut_view),
            ],
        });
        let resolve_bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("resolve"),
            layout: &self.resolve_layout,
            entries: &[
                buf(0, &self.resolve_uniform),
                tex(1, &finished),
                smp(2, &self.linear_sampler),
            ],
        });
        self.targets = Some(Targets {
            width,
            height,
            internal,
            bloom_size,
            color,
            gbuf,
            depth_linear,
            depth,
            bloom_a,
            bloom_b,
            finished,
            bloom_extract_bind,
            bloom_h_bind,
            bloom_v_bind,
            post_bind,
            resolve_bind,
        });
    }

    /// Render one frame of `width` x `height` output pixels into `target` (a view of a texture in the output
    /// format). Dials are clamped to range here, so any [`StyleDials`] is safe to pass.
    #[allow(clippy::too_many_arguments)]
    pub fn render(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        target: &wgpu::TextureView,
        width: u32,
        height: u32,
        scene: &Scene,
        style: &StyleDials,
    ) -> FrameInfo {
        let style = style.sanitized();
        let (width, height) = (width.max(1), height.max(1));
        let internal = internal_size(width, height, style.render_scale);
        let scale = internal.0 as f32 / width as f32;
        self.ensure_targets(device, width, height, internal);
        let palette_count = self.ensure_palette_lut(queue, &style.palette);

        let cam = &scene.camera;
        let aspect = width as f32 / height as f32;
        let view_proj = cam.view_proj(aspect);
        let inv_view_proj = view_proj.inverse();
        let key = Vec3::from(style.key_dir());
        let key_color = hex_linear(&style.key_color, [1.0; 3]);
        let ambient = hex_linear(&style.ambient_color, [1.0; 3]);

        // Visible objects, batched by mesh. Every object goes in the instance buffer (shadows need the ones
        // out of view too); only the visible ones are drawn in the scene pass.
        let view_planes = extract_frustum(&view_proj);
        let mut order: Vec<usize> = (0..scene.items.len())
            .filter(|&i| {
                self.meshes
                    .get(scene.items[i].mesh.0 as usize)
                    .is_some_and(Option::is_some)
            })
            .collect();
        order.sort_by_key(|&i| scene.items[i].mesh);
        let mut data = Vec::with_capacity(order.len());
        let mut visible = Vec::with_capacity(order.len());
        let (mut lo, mut hi) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
        for (k, &i) in order.iter().enumerate() {
            let it = &scene.items[i];
            let m = self.meshes[it.mesh.0 as usize]
                .as_ref()
                .expect("checked above");
            let (c, r) = m.bounds;
            let centre = it.model.transform_point3(c);
            let radius = r * max_axis_scale(&it.model);
            lo = lo.min(centre - Vec3::splat(radius));
            hi = hi.max(centre + Vec3::splat(radius));
            // Outlines reach outside the mesh: allow some margin.
            if sphere_in_planes(&view_planes, centre, radius * 1.1 + 0.05) {
                visible.push(k as u32);
            }
            let n = Mat4::from_mat3(glam::Mat3::from_mat4(it.model).inverse().transpose());
            let nc = n.to_cols_array_2d();
            let mat = &it.material;
            let sc = it.model.transform_point3(mat.sphere_center);
            let v3 = |c: [f32; 3], w: f32| [c[0], c[1], c[2], w];
            data.push(Instance {
                model: it.model.to_cols_array_2d(),
                normal: [nc[0], nc[1], nc[2]],
                color: v3(mat.color, mat.emissive),
                shade: v3(mat.shade, mat.shade_threshold),
                shade2: v3(mat.shade2, mat.shade2_threshold),
                light: [
                    mat.softness,
                    mat.specular,
                    mat.specular_size,
                    if mat.receive_shadows { 1.0 } else { 0.0 },
                ],
                rim: v3(mat.rim_color, mat.rim),
                rim2: [mat.rim_width, it.id.clamp(1, 60_000) as f32, mat.alpha_cutoff, 0.0],
                line: v3(mat.line_color, mat.line_width),
                sphere: [sc.x, sc.y, sc.z, mat.sphere_normals],
            });
        }
        if data.len() as u64 > self.instance_capacity {
            self.instance_capacity = (data.len() as u64).next_power_of_two();
            self.instances = Self::instance_buffer(device, self.instance_capacity);
        }
        if !data.is_empty() {
            queue.write_buffer(&self.instances, 0, bytemuck::cast_slice(&data));
        }
        // Draw ranges: runs of the same mesh, as (mesh, first instance, end).
        let ranges = |ks: &mut dyn Iterator<Item = u32>| {
            let mut out: Vec<(MeshId, u32, u32)> = Vec::new();
            for k in ks {
                let mesh = scene.items[order[k as usize]].mesh;
                match out.last_mut() {
                    Some((m, _, end)) if *m == mesh && *end == k => *end = k + 1,
                    _ => out.push((mesh, k, k + 1)),
                }
            }
            out
        };
        let scene_ranges = ranges(&mut visible.iter().copied());
        let shadow_ranges = ranges(&mut (0..data.len() as u32));

        let shadows = style.cast_shadows && !data.is_empty() && key.y > -0.05;
        let (light_vp, shadow_texel) = if shadows {
            let (focus, r) = shadow_focus(cam, lo, hi);
            let depth_r = (hi - lo).length() * 0.5 + focus.distance((lo + hi) * 0.5);
            (
                shadow_view_proj(key, focus, r, depth_r),
                2.0 * r / SHADOW_SIZE as f32,
            )
        } else {
            (Mat4::IDENTITY, 0.0)
        };
        self.last_light_vp = light_vp;
        queue.write_buffer(
            &self.shadow_uniform,
            0,
            bytemuck::bytes_of(&ShadowUniform {
                light_vp: light_vp.to_cols_array_2d(),
            }),
        );

        let globals = Globals {
            view_proj: view_proj.to_cols_array_2d(),
            light_vp: light_vp.to_cols_array_2d(),
            camera_pos: [cam.eye.x, cam.eye.y, cam.eye.z, cam.far],
            key_dir: [key.x, key.y, key.z, style.key_intensity],
            key_color: [
                key_color[0],
                key_color[1],
                key_color[2],
                if shadows { 1.0 } else { 0.0 },
            ],
            ambient: [ambient[0], ambient[1], ambient[2], style.band_softness],
            viewport: [
                internal.0 as f32,
                internal.1 as f32,
                scale * style.hull_lines,
                style.line_falloff_m,
            ],
            shadow: [
                style.shadow_softness,
                1.0 / SHADOW_SIZE as f32,
                style.rim,
                shadow_texel,
            ],
        };
        queue.write_buffer(&self.globals, 0, bytemuck::bytes_of(&globals));

        let targets = self.targets.as_ref().expect("targets");
        let bloom_size = targets.bloom_size;
        queue.write_buffer(
            &self.extract_uniform,
            0,
            bytemuck::bytes_of(&ExtractUniform {
                info: [
                    style.bloom_threshold,
                    internal.0 as f32,
                    internal.1 as f32,
                    0.0,
                ],
            }),
        );
        let (bw, bh) = (bloom_size.0 as f32, bloom_size.1 as f32);
        queue.write_buffer(
            &self.bloom_h_uniform,
            0,
            bytemuck::bytes_of(&BlurUniform {
                dir: [1.0 / bw, 0.0, bw, bh],
            }),
        );
        queue.write_buffer(
            &self.bloom_v_uniform,
            0,
            bytemuck::bytes_of(&BlurUniform {
                dir: [0.0, 1.0 / bh, bw, bh],
            }),
        );

        let top = hex_linear(&style.sky_top, [0.1, 0.2, 0.6]);
        let horizon = hex_linear(&style.sky_horizon, [0.7, 0.8, 1.0]);
        let edge_color = hex_linear(&style.edge_color, [0.02; 3]);
        let srgb = |h: &str, f: [f32; 3]| parse_hex(h).unwrap_or(f);
        let lift = srgb(&style.lift, [0.0; 3]);
        let gain = srgb(&style.gain, [1.0; 3]);
        let post = PostUniform {
            inv_view_proj: inv_view_proj.to_cols_array_2d(),
            camera_pos: [cam.eye.x, cam.eye.y, cam.eye.z, scene.time_s],
            sky_top: [top[0], top[1], top[2], cam.far],
            sky_horizon: [horizon[0], horizon[1], horizon[2], style.bloom],
            edge: [
                style.edge_width * scale * 0.5,
                style.edge_strength,
                style.crease_strength,
                style.crease_angle_deg.to_radians().cos(),
            ],
            edge_color: [
                edge_color[0],
                edge_color[1],
                edge_color[2],
                style.line_falloff_m,
            ],
            grade: [
                style.saturation,
                style.contrast,
                style.vignette,
                style.grain,
            ],
            lift: [lift[0], lift[1], lift[2], style.dither],
            gain: [gain[0], gain[1], gain[2], palette_count as f32],
            info: [internal.0 as f32, internal.1 as f32, scale, 0.0],
            fog: {
                let c = crate::style::hex_linear(&style.fog_color, [0.8; 3]);
                [c[0], c[1], c[2], style.fog_density]
            },
            sun: {
                let d = style.key_dir();
                [d[0], d[1], d[2], style.sun_size]
            },
            sun_color: {
                let c = crate::style::hex_linear(&style.sun_color, [1.0; 3]);
                [c[0], c[1], c[2], style.fog_start_m]
            },
            cloud: {
                let c = crate::style::hex_linear(&style.cloud_color, [1.0; 3]);
                [c[0], c[1], c[2], style.clouds]
            },
            fx: [style.snow, style.snow_wind, style.speed_lines, style.impact],
            fx2: [style.speed_x, style.speed_y, style.letterbox, style.flash],
            impact: {
                let c = crate::style::parse_hex(&style.impact_color).unwrap_or([0.07, 0.03, 0.08]);
                [c[0], c[1], c[2], 0.0]
            },
        };
        queue.write_buffer(&self.post_uniform, 0, bytemuck::bytes_of(&post));
        let samples = (scale.ceil() as u32).clamp(1, 4);
        queue.write_buffer(
            &self.resolve_uniform,
            0,
            bytemuck::bytes_of(&ResolveUniform {
                info: [scale, samples as f32, internal.0 as f32, internal.1 as f32],
            }),
        );

        let shadow_bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("shadow"),
            layout: &self.shadow_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.shadow_uniform.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: self.instances.as_entire_binding(),
                },
            ],
        });
        let globals_bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("globals"),
            layout: &self.globals_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.globals.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: self.instances.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(&self.shadow_view),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::Sampler(&self.shadow_sampler),
                },
            ],
        });

        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("frame"),
        });
        let mut draw_calls = 0u32;

        // Pass 0: shadow map (cleared even when off, so it never holds stale shadows).
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("shadow"),
                color_attachments: &[],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.shadow_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            if shadows {
                pass.set_pipeline(&self.shadow_pipeline);
                pass.set_bind_group(0, &shadow_bind, &[]);
                for &(mesh, start, end) in &shadow_ranges {
                    if let Some(m) = self.meshes[mesh.0 as usize].as_ref() {
                        pass.set_vertex_buffer(0, m.vertices.slice(..));
                        pass.set_index_buffer(m.indices.slice(..), wgpu::IndexFormat::Uint32);
                        pass.draw_indexed(0..m.count, 0, start..end);
                        draw_calls += 1;
                    }
                }
            }
        }

        // Pass 1: objects, then their outlines.
        {
            let clear = wgpu::Operations {
                load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                store: wgpu::StoreOp::Store,
            };
            let attach = |view| {
                Some(wgpu::RenderPassColorAttachment {
                    view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: clear,
                })
            };
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("scene"),
                color_attachments: &[
                    attach(&targets.color),
                    attach(&targets.gbuf),
                    attach(&targets.depth_linear),
                ],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &targets.depth,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(0.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_bind_group(0, &globals_bind, &[]);
            for pipeline in [&self.scene_pipeline, &self.hull_pipeline] {
                if std::ptr::eq(pipeline, &self.hull_pipeline) && style.hull_lines <= 0.0 {
                    continue;
                }
                pass.set_pipeline(pipeline);
                for &(mesh, start, end) in &scene_ranges {
                    if let Some(m) = self.meshes[mesh.0 as usize].as_ref() {
                        pass.set_bind_group(1, &m.texture, &[]);
                        pass.set_vertex_buffer(0, m.vertices.slice(..));
                        pass.set_index_buffer(m.indices.slice(..), wgpu::IndexFormat::Uint32);
                        pass.draw_indexed(0..m.count, 0, start..end);
                        draw_calls += 1;
                    }
                }
            }
        }

        let fullscreen_pass = |encoder: &mut wgpu::CommandEncoder,
                               label: &str,
                               view: &wgpu::TextureView,
                               pipeline: &wgpu::RenderPipeline,
                               bind: &wgpu::BindGroup| {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some(label),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, bind, &[]);
            pass.draw(0..3, 0..1);
        };

        // Pass 2: bloom.
        if style.bloom > 0.0 {
            fullscreen_pass(
                &mut encoder,
                "bloom extract",
                &targets.bloom_a,
                &self.bloom_extract_pipeline,
                &targets.bloom_extract_bind,
            );
            fullscreen_pass(
                &mut encoder,
                "bloom h",
                &targets.bloom_b,
                &self.bloom_blur_pipeline,
                &targets.bloom_h_bind,
            );
            fullscreen_pass(
                &mut encoder,
                "bloom v",
                &targets.bloom_a,
                &self.bloom_blur_pipeline,
                &targets.bloom_v_bind,
            );
            draw_calls += 3;
        }

        // Pass 3 and 4: finish and resolve.
        fullscreen_pass(
            &mut encoder,
            "finish",
            &targets.finished,
            &self.post_pipeline,
            &targets.post_bind,
        );
        fullscreen_pass(
            &mut encoder,
            "resolve",
            target,
            &self.resolve_pipeline,
            &targets.resolve_bind,
        );
        draw_calls += 2;
        queue.submit([encoder.finish()]);

        FrameInfo {
            internal_res: internal,
            draw_calls,
            instances: visible.len() as u32,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::Camera;

    #[test]
    fn only_what_the_camera_can_see_is_drawn() {
        let cam = Camera {
            eye: Vec3::new(0.0, 1.0, 5.0),
            target: Vec3::new(0.0, 1.0, 0.0),
            ..Default::default()
        };
        let vp = cam.view_proj(16.0 / 9.0);
        assert!(sphere_in_view(&vp, Vec3::new(0.0, 1.0, 0.0), 0.5));
        assert!(
            !sphere_in_view(&vp, Vec3::new(0.0, 1.0, 20.0), 0.5),
            "behind"
        );
        assert!(
            !sphere_in_view(&vp, Vec3::new(50.0, 1.0, 0.0), 0.5),
            "far left"
        );
    }

    #[test]
    fn depth_is_reversed() {
        let cam = Camera::default();
        let vp = cam.view_proj(1.0);
        let depth = |p: Vec3| {
            let c = vp * p.extend(1.0);
            c.z / c.w
        };
        let near = depth(cam.eye + (cam.target - cam.eye).normalize() * 0.1);
        let far = depth(cam.eye + (cam.target - cam.eye).normalize() * 100.0);
        assert!(near > far && near <= 1.0 && far >= 0.0);
    }

    #[test]
    fn shadow_matrix_holds_the_scene() {
        let vp = shadow_view_proj(Vec3::new(0.3, 0.8, 0.2), Vec3::new(1.0, 1.0, 1.0), 2.0, 2.0);
        for p in [
            Vec3::new(-0.9, 1.0, 1.0),
            Vec3::new(2.9, 1.0, 1.0),
            Vec3::new(1.0, 2.9, 1.0),
        ] {
            let c = vp * p.extend(1.0);
            let ndc = c.truncate() / c.w;
            assert!(
                ndc.x.abs() <= 1.0 && ndc.y.abs() <= 1.0 && (0.0..=1.0).contains(&ndc.z),
                "{p}"
            );
        }
    }

    #[test]
    fn internal_size_follows_render_scale_within_limits() {
        assert_eq!(internal_size(1920, 1080, 2.0), (3840, 2160));
        assert_eq!(internal_size(1920, 1080, 0.5), (960, 540));
        assert_eq!(internal_size(7680, 4320, 2.0).0, MAX_INTERNAL);
    }

    #[test]
    fn oklab_lut_maps_palette_entries_to_themselves() {
        let pal = [
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, 0.0, 1.0],
            [1.0, 1.0, 1.0],
        ];
        let mut lut = Vec::new();
        build_oklab_lut(&pal, &mut lut);
        let at = |r: usize, g: usize, b: usize| {
            let i = (g * LUT_WIDTH as usize + b * LUT_DIM as usize + r) * 4;
            [lut[i], lut[i + 1], lut[i + 2]]
        };
        assert_eq!(at(31, 0, 0), [255, 0, 0]);
        assert_eq!(at(0, 31, 0), [0, 255, 0]);
        assert_eq!(at(0, 0, 31), [0, 0, 255]);
        assert_eq!(at(31, 31, 31), [255, 255, 255]);
    }
}
