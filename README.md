# Kalaa

A free, open-source engine for anime-quality animation, driven by code and AI.

Models come from Blender as glTF; shots are JSON files that a person or an AI model can write; Kalaa's own
renderer (Rust + wgpu) turns them into cel-shaded, line-art frames at full resolution.

![First light: a blocked-out character in the tv-anime look](docs/img/first-light.png)
![The same shot in the cinematic look](docs/img/first-light-dusk.png)

This is an early first pass. See [docs/APPROACH.md](docs/APPROACH.md) for how we get from here to
Bleach / Fate quality.

## Try it

```sh
cargo build --release
./target/release/kalaa render scenes/first-light.json -o first-light.png            # 1920x1080, 4x supersampled
./target/release/kalaa render scenes/first-light.json --preview -o quick.png        # fast look
./target/release/kalaa check scenes/first-light.json                                # validate without rendering
./target/release/kalaa presets                                                       # built-in looks
```

## Make a character

Design the character in [VRoid Studio](https://vroid.com/en/studio) (free; sliders and hand-painted textures for
face, hair, body and outfit), export it as VRM, and Kalaa renders it with its textures, VRoid's toon shading
settings, expressions and pose:

```sh
sh scripts/fetch-sample-vrm.sh                       # or use your own VRoid export
./target/release/kalaa character preview samples/vroid-sample.vrm -o sheet.png --expression happy
```

In a shot, a VRM is an object like any other glTF: `{ "mesh": { "gltf": "my-character.vrm" }, "pose": {...},
"expression": {"happy": 1} }`. See [docs/VROID.md](docs/VROID.md).

![A VRoid Studio sample character rendered by Kalaa](docs/img/vroid-sample.png)

The older JSON character builder (a spec applied to MakeHuman's CC0 body) is still there for quick stand-ins;
see [docs/CHARACTERS.md](docs/CHARACTERS.md).

It needs a GPU with Vulkan, Metal or DirectX 12. On a machine without one, a software driver works (on
Ubuntu: `apt install mesa-vulkan-drivers`).

## Animate it

```sh
./target/release/kalaa animate animations/vroid-hello.json -o hello.mp4
```

A clip is a shot plus tracks of keys: `{ "target": "objects.girl.pose.rightLowerArm", "keys": [[2.9, [0,0,-70]], [3.2, [0,0,-45]]] }`.
Any value in the shot can be keyed (pose joints, expressions, camera, position). Keys ease in and out, pose to
pose, unless a key says `"linear"` or `"step"`. Frames go to PNG and ffmpeg joins them into an MP4.

## Kalaa Studio

A desktop app around all of this: a live viewport, a dope sheet, posing and recolouring characters, the
after-effects dials with one-click impact hits, a background render queue, the production pipeline with its
gates, and a chat with Claude Code and Codex, which work on the film through Kalaa's MCP server
(`kalaa mcp`). See [docs/STUDIO.md](docs/STUDIO.md).

```sh
cargo build --release -p kalaa-studio -p kalaa-cli
./target/release/kalaa-studio films/summit-duel/build/clip.json
```

## A shot

```json
{
  "style": { "preset": "tv-anime", "key_azimuth_deg": 10 },
  "camera": { "eye": [2.2, 1.5, 4.6], "target": [0, 1.1, 0], "fov_deg": 30 },
  "materials": {
    "skin": { "color": "#ffe6d8", "shade": "#eba49e", "sphere_normals": 0.85, "line_color": "#5a2f2f" }
  },
  "objects": [
    { "name": "head", "mesh": "sphere", "position": [0, 1.5, 0], "scale": 0.2, "material": "skin" },
    { "name": "hero", "mesh": { "gltf": "models/hero.glb" }, "material": { "base": "skin", "rim": 0.4 } }
  ]
}
```

- **style**: start from a preset (`tv-anime`, `cinematic`, `preview`) and override any dial; see
  `crates/kalaa-render/src/style.rs` for every dial.
- **materials**: anime colour-model language: lit and shade colours, band threshold and softness, a second
  core shade, cel specular, rim light, emissive glow, hull line width and colour, and `sphere_normals` for
  clean face shadows. A material can extend another with `"base"`.
- **objects**: a primitive (`sphere`, `cube`, `cylinder`, `plane`, `torus`) or a glTF file, with position,
  rotation (degrees) and scale. Objects that share an `id` get no line drawn between them.

Units are metres, y is up (Blender's glTF exporter converts from z-up).

## Layout

- `crates/kalaa-render`: the renderer, materials, shot format and glTF loader. Grew from the Apex Garage
  renderer; the first commit of its history is the unchanged copy.
- `crates/kalaa-anim`: clips (tracks of keys over a shot) and the production pipeline, shared by the
  command line, the Studio and the MCP server.
- `crates/kalaa-cli`: the `kalaa` command, including `kalaa mcp`.
- `crates/kalaa-studio`: Kalaa Studio.
- `scenes/`: example shots.

## License

Licensed under either of [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at your option.
