// Last pass: the internal image filtered down (or up, for previews) to the output size. With render_scale 2
// every output pixel averages 4 internal ones, which is what keeps line art and cel edges smooth.

struct Resolve {
    info: vec4f, // x = internal px per output px, y = samples per axis, zw = internal size
};

@group(0) @binding(0) var<uniform> r: Resolve;
@group(0) @binding(1) var img: texture_2d<f32>;
@group(0) @binding(2) var smp: sampler;

@vertex
fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {
    let uv = vec2f(f32((i << 1u) & 2u), f32(i & 2u));
    return vec4f(uv * 2.0 - 1.0, 0.0, 1.0);
}

@fragment
fn fs(@builtin(position) frag: vec4f) -> @location(0) vec4f {
    let k = i32(r.info.y);
    let origin = floor(frag.xy);
    var acc = vec3f(0.0);
    for (var y = 0; y < k; y++) {
        for (var x = 0; x < k; x++) {
            let sub = origin + (vec2f(f32(x), f32(y)) + 0.5) / f32(k);
            acc += textureSampleLevel(img, smp, sub * r.info.x / r.info.zw, 0.0).rgb;
        }
    }
    // The target is an sRGB format (or linear float): the GPU encodes on write.
    return vec4f(acc / f32(k * k), 1.0);
}
