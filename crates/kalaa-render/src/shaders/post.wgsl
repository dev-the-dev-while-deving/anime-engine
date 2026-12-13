// Pass 3: the finishing pass at internal resolution.
// Background gradient, screen-space line art (silhouettes, object boundaries, self-occlusion and creases from
// depth, normals and object ids), bloom, then the grade in display (sRGB) space: lift/gain, saturation,
// contrast, vignette, grain and an optional OKLab palette LUT with ordered dithering.

struct Post {
    inv_view_proj: mat4x4f,
    camera_pos: vec4f,  // xyz, w = time_s
    sky_top: vec4f,     // rgb (linear), w = far distance
    sky_horizon: vec4f, // rgb (linear), w = bloom strength
    edge: vec4f,        // x = radius (internal px), y = strength, z = crease strength, w = crease cosine
    edge_color: vec4f,  // rgb (linear), w = line falloff m
    grade: vec4f,       // x = saturation, y = contrast, z = vignette, w = grain
    lift: vec4f,        // rgb (sRGB), w = dither
    gain: vec4f,        // rgb (sRGB), w = palette count
    info: vec4f,        // xy = internal size, z = internal px per output px, w unused
    fog: vec4f,         // rgb (linear), w = density per metre
    sun: vec4f,         // xyz = direction to the sun, w = size (0 off)
    sun_color: vec4f,   // rgb (linear), w = fog start (m)
    cloud: vec4f,       // rgb (linear), w = amount
    fx: vec4f,          // x = snow, y = snow wind, z = speed lines, w = impact
    fx2: vec4f,         // xy = speed line focus (0-1), z = letterbox, w = flash
    impact: vec4f,      // rgb ink (sRGB)
};

@group(0) @binding(0) var<uniform> p: Post;
@group(0) @binding(1) var color_tex: texture_2d<f32>;
@group(0) @binding(2) var gbuf_tex: texture_2d<f32>;
@group(0) @binding(3) var depth_tex: texture_2d<f32>;
@group(0) @binding(4) var bloom_tex: texture_2d<f32>;
@group(0) @binding(5) var bloom_smp: sampler;
@group(0) @binding(6) var lut_tex: texture_2d<f32>;

@vertex
fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {
    let uv = vec2f(f32((i << 1u) & 2u), f32(i & 2u));
    return vec4f(uv * 2.0 - 1.0, 0.0, 1.0);
}

fn clamp_px(c: vec2i) -> vec2i {
    return clamp(c, vec2i(0), vec2i(i32(p.info.x) - 1, i32(p.info.y) - 1));
}

fn id_at(c: vec2i) -> f32 {
    return round(textureLoad(gbuf_tex, clamp_px(c), 0).w);
}

// Linear view depth in metres; the background reads as the far distance.
fn depth_at(c: vec2i) -> f32 {
    let q = clamp_px(c);
    if (id_at(q) < 0.5) {
        return p.sky_top.w;
    }
    return max(textureLoad(depth_tex, q, 0).r, 1e-4);
}

fn normal_at(c: vec2i) -> vec3f {
    return textureLoad(gbuf_tex, clamp_px(c), 0).xyz;
}

fn hash2(c: vec2i) -> f32 {
    var h = (u32(c.x) * 0x8da6b343u) ^ (u32(c.y) * 0xd8163841u);
    h = (h ^ (h >> 13u)) * 0x5bd1e995u;
    h = h ^ (h >> 15u);
    return f32(h & 0xffffu) / 65535.0;
}

fn bayer8(c: vec2i) -> f32 {
    let x = u32(c.x);
    let y = u32(c.y);
    let a = (x ^ y) & 7u;
    let b = y & 7u;
    let v = ((a & 1u) << 5u) | ((b & 1u) << 4u) | ((a & 2u) << 2u) | ((b & 2u) << 1u) | ((a & 4u) >> 1u) | ((b & 4u) >> 2u);
    return (f32(v) + 0.5) / 64.0;
}

fn to_srgb(c: vec3f) -> vec3f {
    let x = clamp(c, vec3f(0.0), vec3f(1.0));
    let lo = x * 12.92;
    let hi = 1.055 * pow(x, vec3f(1.0 / 2.4)) - 0.055;
    return select(hi, lo, x <= vec3f(0.0031308));
}

fn to_linear(c: vec3f) -> vec3f {
    let lo = c / 12.92;
    let hi = pow((c + 0.055) / 1.055, vec3f(2.4));
    return select(hi, lo, c <= vec3f(0.04045));
}

fn background(frag: vec2f) -> vec3f {
    let ndc = vec2f(frag.x / p.info.x * 2.0 - 1.0, 1.0 - frag.y / p.info.y * 2.0);
    let w = p.inv_view_proj * vec4f(ndc, 0.5, 1.0);
    let dir = normalize(w.xyz / w.w - p.camera_pos.xyz);
    let t = smoothstep(-0.05, 0.6, dir.y);
    var c = mix(p.sky_horizon.rgb, p.sky_top.rgb, t);
    if (p.cloud.w > 0.0 && dir.y > -0.02) {
        // Stretched wisps on a dome: thin near the horizon, drifting slowly.
        let q = dir.xz / (dir.y + 0.12) * 1.3 + vec2f(p.camera_pos.w * 0.01, 0.0);
        let n = vnoise(q * vec2f(0.6, 2.2)) * 0.6 + vnoise(q * vec2f(1.7, 5.1)) * 0.3 + vnoise(q * 4.3) * 0.1;
        let a = smoothstep(1.0 - p.cloud.w * 0.75, 1.15 - p.cloud.w * 0.6, n) * smoothstep(-0.02, 0.12, dir.y);
        // Cel clouds: a lit top and a shaded belly.
        let lit = mix(p.cloud.rgb * 0.78, p.cloud.rgb, step(0.62, vnoise(q * 2.0 + vec2f(0.0, 0.4))));
        c = mix(c, lit, a * 0.9);
    }
    if (p.sun.w > 0.0) {
        let d = max(dot(dir, normalize(p.sun.xyz)), 0.0);
        let size = p.sun.w;
        let disc = smoothstep(1.0 - 0.00012 * size, 1.0 - 0.00008 * size, d);
        let glow = pow(d, 220.0 / size) * 0.8 + pow(d, 18.0 / size) * 0.25;
        c += p.sun_color.rgb * (disc * 3.0 + glow);
    }
    return c;
}

fn hashf(q: vec2f) -> f32 {
    return fract(sin(dot(q, vec2f(127.1, 311.7))) * 43758.5453);
}

fn vnoise(q: vec2f) -> f32 {
    let i = floor(q);
    let f = fract(q);
    let u = f * f * (3.0 - 2.0 * f);
    let a = hashf(i);
    let b = hashf(i + vec2f(1.0, 0.0));
    let c = hashf(i + vec2f(0.0, 1.0));
    let d = hashf(i + vec2f(1.0, 1.0));
    return mix(mix(a, b, u.x), mix(c, d, u.x), u.y);
}

// Falling snow in layers at different depths: a layer's flakes hide behind anything nearer than it.
fn snow_amount(frag: vec2f, pc: vec2i) -> f32 {
    let amount = p.fx.x;
    let t = p.camera_pos.w;
    let scene_depth = depth_at(pc);
    var a = 0.0;
    for (var l = 0; l < 4; l++) {
        let fl = f32(l);
        let depth = 1.5 * pow(2.6, fl);
        if (scene_depth < depth) {
            continue;
        }
        let cells = 7.0 + fl * 9.0;
        let fall = 0.32 / (1.0 + fl * 0.6);
        var uv = frag / p.info.y * cells;
        uv += vec2f(-p.fx.y * t * cells * 1.6 / (1.0 + fl * 0.5), -fall * t * cells);
        uv.x += sin(uv.y * 0.35 + fl * 2.0 + t * 0.7) * 0.35;
        let cell = floor(uv);
        let r = hashf(cell + vec2f(fl * 31.0, 7.0));
        if (r > amount * (0.55 + fl * 0.15)) {
            continue;
        }
        let pos = vec2f(hashf(cell + vec2f(3.1, fl)), hashf(cell + vec2f(fl, 9.7))) * 0.8 + 0.1;
        let d = length(fract(uv) - pos) * p.info.y / cells;
        let radius = (3.2 - fl * 0.65) * p.info.z * (0.7 + r);
        a = max(a, (1.0 - smoothstep(radius * 0.55, radius, d)) * (0.95 - fl * 0.15));
    }
    return a;
}

// Anime speed lines: thin white wedges converging on a focus, redrawn every other frame.
fn speed_amount(frag: vec2f) -> f32 {
    let amount = p.fx.z;
    let aspect = p.info.x / p.info.y;
    let uv = frag / p.info.xy;
    let d = (uv - p.fx2.xy) * vec2f(aspect, 1.0);
    let r = length(d);
    let ang = atan2(d.y, d.x) / 6.2831853 + 0.5;
    let bins = 260.0;
    let x = ang * bins;
    let bin = floor(x);
    let frame = floor(p.camera_pos.w * 12.0);
    let h1 = hashf(vec2f(bin, frame));
    if (h1 > amount * 0.75) {
        return 0.0;
    }
    let h2 = hashf(vec2f(bin + 0.5, frame + 3.0));
    let inner = 0.18 + h2 * 0.32;
    let width = (0.12 + 0.3 * hashf(vec2f(bin, frame + 7.0))) * smoothstep(inner, inner + 0.35, r);
    let off = abs(fract(x) - 0.5);
    return 1.0 - smoothstep(width * 0.6, width, off);
}

// How much line art covers this pixel, 0 to 1. Lines are drawn on the nearer side of every boundary, so a
// character's outline sits on the character, not on what is behind it.
fn line_amount(pc: vec2i) -> f32 {
    let radius = p.edge.x;
    let cid = id_at(pc);
    if (radius <= 0.0 || cid < 0.5) {
        return 0.0;
    }
    let dc = depth_at(pc);
    // Lines thin out with distance, like a key animator's pen on a far figure.
    var r = radius;
    if (p.edge_color.w > 0.0) {
        r = radius * clamp(p.edge_color.w / dc, 0.3, 1.0);
    }
    let nc = normal_at(pc);
    let has_n = dot(nc, nc) > 0.25;
    var edge = 0.0;
    for (var k = 0; k < 8; k++) {
        let a = f32(k) * 0.78539816;
        let dir = vec2f(cos(a), sin(a));
        let o = vec2i(round(dir * r));
        if (o.x == 0 && o.y == 0) {
            continue;
        }
        let q = pc + o;
        let nid = id_at(q);
        let dn = depth_at(q);
        if (nid != cid) {
            // Object boundary: the line goes on whichever side is nearer (ties go to the lower id).
            if (dc < dn - 1e-3 || (abs(dc - dn) <= 1e-3 && cid < nid)) {
                edge = 1.0;
            }
        } else {
            if (k < 4) {
                // Self-occlusion inside one object (an arm in front of its own body): a kink in inverse depth
                // across the pixel. Mathematically zero on any flat surface, however grazing.
                let db = depth_at(pc - o);
                let kink = abs(1.0 / dn + 1.0 / db - 2.0 / dc) * dc;
                if (kink > 0.3 && dc < max(dn, db) - 0.02) {
                    edge = 1.0;
                }
            }
            // Creases: a sharp fold at about the same depth.
            let nn = normal_at(q);
            if (has_n && dot(nn, nn) > 0.25 && dot(nc, nn) < p.edge.w && abs(dn - dc) < dc * 0.05) {
                edge = max(edge, p.edge.z);
            }
        }
    }
    return edge;
}

@fragment
fn fs(@builtin(position) frag: vec4f) -> @location(0) vec4f {
    let pc = vec2i(frag.xy);
    var c = textureLoad(color_tex, pc, 0).rgb;
    if (id_at(pc) < 0.5) {
        c = background(frag.xy);
    }

    c = mix(c, p.edge_color.rgb, line_amount(pc) * p.edge.y);

    // Aerial perspective: distance fades into the fog colour (lines included, as in painted backgrounds).
    if (p.fog.w > 0.0 && id_at(pc) > 0.5) {
        let d = max(depth_at(pc) - p.sun_color.w, 0.0);
        c = mix(c, p.fog.rgb, 1.0 - exp(-d * p.fog.w));
    }

    if (p.sky_horizon.w > 0.0) {
        let uv = frag.xy / p.info.xy;
        c += textureSampleLevel(bloom_tex, bloom_smp, uv, 0.0).rgb * p.sky_horizon.w;
    }

    // The grade works on display values, the way a compositor's grading nodes do.
    var s = to_srgb(c);
    s = p.lift.rgb + s * (p.gain.rgb - p.lift.rgb);
    let l = dot(s, vec3f(0.2126, 0.7152, 0.0722));
    s = mix(vec3f(l), s, p.grade.x);
    s = clamp((s - 0.5) * p.grade.y + 0.5, vec3f(0.0), vec3f(1.0));
    if (p.grade.z > 0.0) {
        let q = frag.xy / p.info.xy - 0.5;
        s *= 1.0 - p.grade.z * smoothstep(0.3, 0.85, length(q * vec2f(1.0, p.info.y / p.info.x) * 1.2));
    }
    if (p.grade.w > 0.0) {
        let frame = i32(p.camera_pos.w * 24.0);
        let n = hash2(pc + vec2i(frame * 37, frame * 101)) - 0.5;
        s = clamp(s + n * p.grade.w * 0.15, vec3f(0.0), vec3f(1.0));
    }

    if (p.fx.x > 0.0) {
        s = mix(s, vec3f(1.0), snow_amount(frag.xy, pc));
    }
    if (p.fx.z > 0.0) {
        s = mix(s, vec3f(1.0), speed_amount(frag.xy) * 0.9);
    }
    if (p.fx.w > 0.0) {
        // Impact frame: ink and paper.
        let lum = dot(s, vec3f(0.2126, 0.7152, 0.0722));
        let two = select(p.impact.rgb, vec3f(0.97, 0.95, 0.93), lum > 0.42);
        s = mix(s, two, p.fx.w);
    }
    s = mix(s, vec3f(1.0), p.fx2.w);
    if (p.fx2.z > 0.0) {
        let v = frag.y / p.info.y;
        if (v < p.fx2.z || v > 1.0 - p.fx2.z) {
            s = vec3f(0.0);
        }
    }

    // Optional limited palette: 32^3 perceptual OKLab LUT with ordered dithering.
    let count = p.gain.w;
    if (count > 0.5) {
        let spread = p.lift.w * 0.58 / pow(count, 1.0 / 3.0);
        let q = clamp(s + (bayer8(pc) - 0.5) * spread, vec3f(0.0), vec3f(1.0));
        let ri = i32(round(q.r * 31.0));
        let gi = i32(round(q.g * 31.0));
        let bi = i32(round(q.b * 31.0));
        s = textureLoad(lut_tex, vec2i(bi * 32 + ri, gi), 0).rgb;
    }
    return vec4f(to_linear(s), 1.0);
}
