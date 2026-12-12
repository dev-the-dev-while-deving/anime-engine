// Bloom: bright pixels extracted at half resolution, then a separable Gaussian blur.

struct ExtractUniform {
    info: vec4f, // x = threshold, yz = source size, w = unused
};

@group(0) @binding(0) var<uniform> ex: ExtractUniform;
@group(0) @binding(1) var color_tex: texture_2d<f32>;

@vertex
fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {
    let uv = vec2f(f32((i << 1u) & 2u), f32(i & 2u));
    return vec4f(uv * 2.0 - 1.0, 0.0, 1.0);
}

fn bright(q: vec2i) -> vec3f {
    let dims = vec2i(i32(ex.info.y), i32(ex.info.z));
    let c = textureLoad(color_tex, clamp(q, vec2i(0), dims - vec2i(1)), 0).rgb;
    let peak = max(c.r, max(c.g, c.b));
    // Soft knee: everything above the threshold glows, fading in over a short range.
    let k = smoothstep(ex.info.x * 0.85, ex.info.x * 1.15, peak);
    return c * k;
}

@fragment
fn fs_extract(@builtin(position) frag: vec4f) -> @location(0) vec4f {
    let base = vec2i(frag.xy) * 2;
    let sum = bright(base) + bright(base + vec2i(1, 0)) + bright(base + vec2i(0, 1)) + bright(base + vec2i(1, 1));
    return vec4f(min(sum * 0.25, vec3f(16.0)), 1.0);
}

struct BlurUniform {
    dir: vec4f, // xy = step in UV space, zw = size in px
};

@group(0) @binding(3) var<uniform> bl: BlurUniform;
@group(0) @binding(4) var src_tex: texture_2d<f32>;
@group(0) @binding(5) var src_smp: sampler;

@fragment
fn fs_blur(@builtin(position) frag: vec4f) -> @location(0) vec4f {
    let uv = frag.xy / bl.dir.zw;
    let step = bl.dir.xy;
    // A 9-tap Gaussian folded into 5 linear taps, applied at a wider radius for a soft anime glow.
    var acc = textureSample(src_tex, src_smp, uv).rgb * 0.227027;
    acc += textureSample(src_tex, src_smp, uv + step * 1.384615 * 2.0).rgb * 0.316216;
    acc += textureSample(src_tex, src_smp, uv - step * 1.384615 * 2.0).rgb * 0.316216;
    acc += textureSample(src_tex, src_smp, uv + step * 3.230769 * 2.0).rgb * 0.070270;
    acc += textureSample(src_tex, src_smp, uv - step * 3.230769 * 2.0).rgb * 0.070270;
    return vec4f(acc, 1.0);
}
