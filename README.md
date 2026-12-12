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

```sh
./target/release/kalaa character preview characters/aoi.json -o aoi.png   # turnaround sheet + rigged aoi.glb
```

A JSON spec (proportions, face, eyes, hair, outfit, colours, weapon) applied to a rigged base body (MakeHuman's CC0
body, imported) gives a rigged glTF with VRM joint names and expression morphs, ready to animate. See
[docs/CHARACTERS.md](docs/CHARACTERS.md).

![Aoi, built from characters/aoi.json](docs/img/character-aoi.png)

It needs a GPU with Vulkan, Metal or DirectX 12. On a machine without one, a software driver works (on
Ubuntu: `apt install mesa-vulkan-drivers`).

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
- `crates/kalaa-cli`: the `kalaa` command.
- `scenes/`: example shots.

## License

Licensed under either of [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at your option.
