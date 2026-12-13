# Character creator

Make a character the way a character creator does, but in code: start from a rigged base body, change it with a
JSON spec, and get a finished, rigged glTF that animation code or an AI model can drive, and that `kalaa render`
draws in the anime look.

```sh
kalaa character preview characters/aoi.json -o aoi.png     # turnaround sheet + aoi.glb
kalaa character preview characters/aoi.json --expression happy
kalaa character build characters/kenji.json -o kenji.glb
```

![Aoi](img/character-aoi.png)
![Kenji](img/character-kenji.png)

## What comes out

A `.glb` with:

- **A humanoid skeleton with VRM 1.0 joint names**: hips to head, shoulders, arms, legs, feet, toes, and all
  fingers (from the MakeHuman base). Rest pose is a T-pose. The skin follows the joints with up to four weights per
  vertex, so posing joints poses the character.
- **Expressions as morph targets with VRM names** on the `face` mesh: `blink`, `blinkLeft`, `blinkRight`, `happy`,
  `angry`, `sad`, `relaxed`, `surprised`, and the mouth shapes `aa`, `ih`, `ou`, `ee`, `oh`.
- **Meshes** `body`, `face`, `hair`, `outfit`, `weapon`, split by material.
- **Toon materials**: each glTF material carries Kalaa's material settings in `extras.kalaa_toon` (and a plain base
  colour for other tools). The spec it was built from is in the scene's `extras.kalaa_character`.

In a shot, a character is an object with a glTF mesh and no material; `pose` and `expression` drive it:

```json
{ "name": "aoi", "mesh": { "gltf": "aoi.glb" }, "position": [0, 0, 0],
  "pose": { "leftUpperArm": [0, 0, -68], "rightUpperArm": [0, 0, 68] },
  "expression": { "happy": 1 } }
```

`pose` rotations are Euler degrees (y, x, z order) added to each joint's rest rotation.

## The spec

Every field is optional. Scales are 1 at the base's look, sliders 0 (range -1 to 1).

| Field | What it does |
|---|---|
| `base` | path to a base glTF (relative to the spec), or `"kalaa-base"` for the simple code-made body |
| `height` | standing height in metres (hair not counted) |
| `body` | proportions: `head_size`, `neck`, `shoulders`, `torso`, `arms`, `legs`, `arm_thickness`, `leg_thickness`, `hands`, `feet` (joint scales, the rig moves with them); shape sliders `muscle`, `weight`, `bust`, `waist`, `hips`, `belly` |
| `face` | shape sliders `width`, `jaw`, `chin`, `cheeks`, `length`; `eyes` (`size`, `aspect`, `spacing`, `height_cm`, `tilt_deg`, `shape`: round / sharp / narrow, `iris`, `iris_size`, `lashes`), `brows` (`thickness`, `angle_deg`, `height_cm`, `color`), `mouth` (`width`, `height_cm`, `color`) |
| `skin` | skin colour |
| `hair` | `style` (short, spiky, bob, long, ponytail, none), `color`, `length`, `volume`, `fall`, `fringe`, and extra `locks` (each: `azimuth_deg`, `elevation_deg`, `length`, `width`, `fall`, `sweep`, `curl`) |
| `outfit` | list of pieces: shirt, kosode, jacket, pants, hakama, skirt, coat_tails, sash, belt, boots, shoes, gloves, scarf; each with `color`, optional `material`, `length`, `looseness` |
| `weapon` | `kind` (katana), `at` (hip_left, hand_right, hand_left), `length`, colours |
| `shapes` | any morph target on the base, by name |
| `materials` | overrides for any generated toon material (`skin`, `hair`, `iris`, a piece's material, ...) |

## How it works

1. **Shape sliders** mix the base's morph targets into the body (MakeHuman's own targets for muscle, weight, bust,
   waist, hips, belly and face shape).
2. **Proportions** stretch each joint along its bone, thicken it across or scale it whole. The skeleton moves to
   match and the skin follows its weights, so the rig stays correct for the new body. Then everything scales to the
   asked height.
3. **Face**: anime eyes, brows, nose mark and mouth are drawn as thin layers that follow the face's surface (found
   by casting rays at the head). Each expression is the same layers recomputed (lids closing, mouth opening) and
   stored as a morph target. The MakeHuman import already shrank the nose and lips and smoothed the face front.
4. **Hair**: a cap pushed out from the scalp above a hairline, plus tapered locks swept from points on the scalp,
   bending with gravity and kept outside the head.
5. **Outfit**: most pieces are shells of the body, cut by planes set from the skeleton (so hems follow the
   proportions) and pushed out along the normals, keeping the body's skin weights. Skirts and coat tails are lathed
   around the hips and weighted to hips and legs.
6. **Weapon**: built from parts and bound rigidly to a hand or the hips.

## Known limits (first pass)

- Hems are cut on whole triangles, so edges are slightly jagged; the kosode collar is rough.
- Hair locks are simple swept shapes; no hair physics bones yet (the ponytail is bound to the head).
- Clothing can show the body through it in extreme poses (no collision or body masking yet).
- The face is a single style; eye and mouth shapes are parametric, not drawn by hand.
- No VRM extension block is written yet (joint and expression names already follow VRM, so adding one is small).

## Next

- An interactive editor with sliders and a live preview (the spec is the file it edits).
- MCP tools so an AI model can create and edit specs and preview them.
- Hand-made parts: Blender-made hair, clothes and accessories as glTF parts the spec can pick, alongside the
  generated ones.
