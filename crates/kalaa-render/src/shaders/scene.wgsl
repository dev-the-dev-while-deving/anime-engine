// Pass 1: the 3D world at internal resolution, shaded like an anime colour model sheet.
//
// Each object has a lit colour and a shade colour with a band between them (hard for cel, soft if asked), an
// optional second deeper shade, a cel highlight, a rim light, and cast shadows that land in the shade colour.
// Normals can be bent towards a sphere (the usual trick for clean face shadows). A second pipeline draws the
// inverted-hull outline from the smoothed line normals, a constant width in output pixels.
//
// Targets: colour (linear, HDR), normal + object id, linear view depth.

struct Globals {
    view_proj: mat4x4f,
    light_vp: mat4x4f,
    camera_pos: vec4f, // xyz, w = far distance
    key_dir: vec4f,    // xyz towards the key light, w = intensity
    key_color: vec4f,  // rgb (linear), w = 1 when cast shadows are on
    ambient: vec4f,    // rgb multiplies shade colours, w = added band softness
    viewport: vec4f,   // xy = internal size in px, z = line scale (internal px per output px x hull_lines), w = line falloff m
    shadow: vec4f,     // x = cast shadow softness, y = shadow texel size (uv), z = rim multiplier, w = shadow texel size (m)
};

struct Instance {
    model: mat4x4f,
    n0: vec4f,
    n1: vec4f,
    n2: vec4f,
    color: vec4f,  // rgb lit colour, w = emissive (0 = lit normally)
    shade: vec4f,  // rgb, w = threshold
    shade2: vec4f, // rgb, w = threshold (below -1 = off)
    light: vec4f,  // x = softness, y = specular, z = specular size, w = receives shadows
    rim: vec4f,    // rgb, w = strength
    rim2: vec4f,   // x = width, y = object id, z = texture alpha cutoff (0 = off), w unused
    line: vec4f,   // rgb, w = hull width in output px
    sphere: vec4f, // xyz = sphere centre (world), w = blend
};

@group(0) @binding(0) var<uniform> g: Globals;
@group(0) @binding(1) var<storage, read> inst: array<Instance>;
@group(0) @binding(2) var shadow_tex: texture_depth_2d;
@group(0) @binding(3) var shadow_smp: sampler_comparison;
// The mesh's colour texture (white when it has none).
@group(1) @binding(0) var mesh_tex: texture_2d<f32>;
@group(1) @binding(1) var mesh_smp: sampler;

struct VIn {
    @location(0) pos: vec3f,
    @location(1) normal: vec3f,
    @location(2) color: vec3f,
    @location(3) line_normal: vec3f,
    @location(4) uv: vec2f,
    @builtin(instance_index) index: u32,
};

struct VOut {
    @builtin(position) clip: vec4f,
    @location(0) world: vec3f,
    @location(1) normal: vec3f,
    @location(2) vcol: vec3f,
    @location(3) view_z: f32,
    @location(4) @interpolate(flat) index: u32,
    @location(5) uv: vec2f,
};

@vertex
fn vs(v: VIn) -> VOut {
    let it = inst[v.index];
    let world = it.model * vec4f(v.pos, 1.0);
    let nm = mat3x3f(it.n0.xyz, it.n1.xyz, it.n2.xyz);
    var o: VOut;
    o.clip = g.view_proj * world;
    o.world = world.xyz;
    o.normal = nm * v.normal;
    o.vcol = v.color;
    o.uv = v.uv;
    // Right-handed perspective: clip.w is the linear view-space depth.
    o.view_z = o.clip.w;
    o.index = v.index;
    return o;
}

struct FOut {
    @location(0) color: vec4f,
    @location(1) gbuf: vec4f,
    @location(2) depth: vec4f,
};

// 3x3 PCF lookup into the key light's shadow map, widened by the softness dial. 1 = lit, 0 = in shadow.
fn sample_shadow(world: vec3f, n: vec3f, ndl: f32) -> f32 {
    let texel = g.shadow.y;
    let offset_world = world + n * g.shadow.w * (1.5 + 3.0 * (1.0 - abs(ndl)));
    let lp = g.light_vp * vec4f(offset_world, 1.0);
    let ndc = lp.xyz / lp.w;
    let uv = vec2f(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5);
    if (uv.x <= 0.0 || uv.x >= 1.0 || uv.y <= 0.0 || uv.y >= 1.0 || ndc.z <= 0.0 || ndc.z >= 1.0) {
        return 1.0;
    }
    let ref_z = ndc.z - 0.0002;
    let spread = texel * (0.75 + g.shadow.x * 6.0);
    var sum = 0.0;
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            sum += textureSampleCompareLevel(shadow_tex, shadow_smp, uv + vec2f(f32(x), f32(y)) * spread, ref_z);
        }
    }
    return sum / 9.0;
}

@fragment
fn fs(i: VOut, @builtin(front_facing) front: bool) -> FOut {
    let it = inst[i.index];
    let tex = textureSample(mesh_tex, mesh_smp, i.uv);
    if (it.rim2.z > 0.0 && tex.a < it.rim2.z) {
        discard;
    }
    let vcol = i.vcol * tex.rgb;
    var n = normalize(i.normal);
    if (!front) {
        n = -n;
    }
    let geo_n = n;
    // Face normals: bend towards a sphere so shading follows a simple volume, not every bump of the mesh.
    if (it.sphere.w > 0.0) {
        let sn = normalize(i.world - it.sphere.xyz);
        n = normalize(mix(n, sn, it.sphere.w));
    }

    let to_eye = g.camera_pos.xyz - i.world;
    let view_dir = to_eye / max(length(to_eye), 1e-4);
    let l = g.key_dir.xyz;
    let ndl = dot(n, l);
    let soft = max(it.light.x * 0.5 + g.ambient.w * 0.5, 0.004);

    var c: vec3f;
    if (it.color.w > 0.0) {
        // Emissive: flat colour, no light.
        c = it.color.rgb * vcol * it.color.w;
    } else {
        // Cast shadows: a hard-ish band of their own, landing in the shade colour like a painted shadow.
        var shadow = 1.0;
        if (g.key_color.w > 0.5 && it.light.w > 0.5 && ndl > it.shade.w - soft) {
            let s = sample_shadow(i.world, geo_n, dot(geo_n, l));
            let ss = 0.02 + g.shadow.x * 0.45;
            shadow = smoothstep(0.5 - ss, 0.5 + ss, s);
        }
        let band = smoothstep(it.shade.w - soft, it.shade.w + soft, ndl) * shadow;

        let lit = it.color.rgb * g.key_color.rgb * g.key_dir.w;
        var dark = it.shade.rgb * g.ambient.rgb;
        if (it.shade2.w > -1.5) {
            let b2 = smoothstep(it.shade2.w - soft, it.shade2.w + soft, ndl);
            dark = mix(it.shade2.rgb * g.ambient.rgb, dark, b2);
        }
        c = mix(dark, lit, band) * vcol;

        // Cel highlight: a shape, not a gradient, and only where the light reaches.
        if (it.light.y > 0.0) {
            let h = normalize(l + view_dir);
            let e = mix(400.0, 6.0, it.light.z);
            let s = pow(max(dot(n, h), 0.0), e);
            let k = smoothstep(0.5 - soft - 0.03, 0.5 + soft + 0.03, s);
            c += g.key_color.rgb * g.key_dir.w * it.light.y * k * band;
        }
        // Rim light along the silhouette, stronger on the lit side.
        if (it.rim.w > 0.0 && g.shadow.z > 0.0) {
            let f = 1.0 - max(dot(geo_n, view_dir), 0.0);
            let edge = 1.0 - it.rim2.x;
            let r = smoothstep(edge - soft - 0.03, edge + soft + 0.03, f);
            c += it.rim.rgb * it.rim.w * g.shadow.z * r * (0.35 + 0.65 * band);
        }
    }

    var o: FOut;
    o.color = vec4f(max(c, vec3f(0.0)), 1.0);
    o.gbuf = vec4f(n, it.rim2.y);
    o.depth = vec4f(i.view_z, 0.0, 0.0, 1.0);
    return o;
}

// Inverted hull outline: back faces pushed out along the line normals by a constant number of pixels.

struct HOut {
    @builtin(position) clip: vec4f,
    @location(0) view_z: f32,
    @location(1) @interpolate(flat) index: u32,
};

@vertex
fn vs_hull(v: VIn) -> HOut {
    let it = inst[v.index];
    var o: HOut;
    o.index = v.index;
    let width = it.line.w * g.viewport.z;
    if (width <= 0.0) {
        // No outline: put the vertex outside the clip volume.
        o.clip = vec4f(2.0, 2.0, 2.0, 1.0);
        o.view_z = 0.0;
        return o;
    }
    let world = it.model * vec4f(v.pos, 1.0);
    let nm = mat3x3f(it.n0.xyz, it.n1.xyz, it.n2.xyz);
    let ln = normalize(nm * v.line_normal);
    var clip = g.view_proj * world;
    var falloff = 1.0;
    if (g.viewport.w > 0.0) {
        falloff = clamp(g.viewport.w / max(clip.w, 1e-3), 0.3, 1.0);
    }
    let dir_clip = (g.view_proj * vec4f(ln, 0.0)).xy;
    let px = dir_clip * g.viewport.xy;
    let len = length(px);
    if (len > 1e-6) {
        clip = vec4f(clip.xy + (px / len) * width * falloff * 2.0 / g.viewport.xy * clip.w, clip.zw);
    }
    o.clip = clip;
    o.view_z = clip.w;
    return o;
}

@fragment
fn fs_hull(i: HOut) -> FOut {
    let it = inst[i.index];
    var o: FOut;
    o.color = vec4f(it.line.rgb, 1.0);
    // A zero normal tells the line pass not to look for creases here; the id matches the object's, so no
    // extra line is drawn between an object and its own outline.
    o.gbuf = vec4f(0.0, 0.0, 0.0, it.rim2.y);
    o.depth = vec4f(i.view_z, 0.0, 0.0, 1.0);
    return o;
}
