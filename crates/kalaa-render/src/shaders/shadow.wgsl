// Pass 0: the key light's shadow map (depth only, orthographic, fitted around the scene).

struct ShadowUniform {
    light_vp: mat4x4f,
};

// Same layout as in scene.wgsl; only the model matrix is used here.
struct Instance {
    model: mat4x4f,
    n0: vec4f,
    n1: vec4f,
    n2: vec4f,
    color: vec4f,
    shade: vec4f,
    shade2: vec4f,
    light: vec4f,
    rim: vec4f,
    rim2: vec4f,
    line: vec4f,
    sphere: vec4f,
};

@group(0) @binding(0) var<uniform> s: ShadowUniform;
@group(0) @binding(1) var<storage, read> inst: array<Instance>;

@vertex
fn vs(@location(0) pos: vec3f, @builtin(instance_index) index: u32) -> @builtin(position) vec4f {
    return s.light_vp * (inst[index].model * vec4f(pos, 1.0));
}
