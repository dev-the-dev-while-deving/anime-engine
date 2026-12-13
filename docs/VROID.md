# Characters from VRoid Studio

Kalaa's main way to make a character: design it in VRoid Studio, export VRM, render it in Kalaa.

## Why VRoid

VRoid Studio is free (Windows and macOS) and made for anime characters. You shape the face, eyes, hair and body
with sliders, draw hair as strands, and paint every texture (eyes, brows, blush, clothes) by hand on the model.
It exports a rigged VRM: a glTF with a humanoid skeleton, face expressions and toon materials. pixiv's
guidelines allow commercial use of models you make in it, including its preset parts. Do not ship VRoid's own
presets as a library inside another character maker.

For parts VRoid can't make (armour, a weapon, a coat with a split hem), model them in Blender and attach them
to a bone; that path comes later.

## Workflow

1. In VRoid Studio: File > Export > Export as VRM. Choose VRM 1.0 if offered (0.x works too).
   Keep the polygon reduction off for close-ups.
2. Preview it: `kalaa character preview my-character.vrm -o sheet.png [--expression happy] [--pose t]`.
3. Put it in a shot:

```json
{ "name": "aoi", "mesh": { "gltf": "characters/aoi.vrm" },
  "pose": { "leftUpperArm": [0, 0, -68], "rightUpperArm": [0, 0, 68], "head": [10, -15, 0] },
  "expression": { "happy": 0.8, "blinkLeft": 1 } }
```

## What Kalaa reads

| VRM part | Kalaa |
|---|---|
| Humanoid bones (`hips`, `leftUpperArm`, ...) | `pose` keys. Rotations are Euler degrees (y, x, z order) about the model's axes at that joint, in the VRM "normalized" convention, so `leftUpperArm: [0,0,-68]` lowers the left arm whatever the bone's own axes are. Other nodes can be posed by node name. |
| Expressions (`happy`, `angry`, `sad`, `relaxed`, `surprised`, `aa`, `ih`, `ou`, `ee`, `oh`, `blink`, `blinkLeft`, `blinkRight`, `look*`, custom) | `expression` keys, 0 to 1. VRM 0.x names (`joy`, `a`, `blink_l`...) are mapped to the 1.0 names. |
| MToon materials | A Kalaa toon material per glTF material: base colour and texture, shade colour (the texture multiplies it too), the shade band from `shadingShiftFactor` and `shadingToonyFactor`, outline width and colour, alpha cutout. |
| Node constraints (`VRMC_node_constraint`: roll, aim, rotation) | Applied after posing, so twist and helper bones (sleeves, shoulders) follow the arms. |

Lines: each material is its own line group, so clothes get a line where they meet skin, while a face mesh is one
group so its painted eyes and brows don't get outlines. Faces don't receive cast shadows.

## Not yet

- Spring bones (hair and skirt sway) are not simulated; hair stays in its modelled shape.
- MToon's rim, matcap and UV animation are ignored; outlines are Kalaa's own screen-space width.
- Semi-transparent layers are drawn as cutouts.
- The JSON edit layer for VRoid characters (recolour, swap an outfit) is next.

## Sample

`scripts/fetch-sample-vrm.sh` downloads a VRoid-made sample from the VRM consortium (c) pixiv Inc., VRM Public
License 1.0, redistribution and modification allowed. It is kept out of the repository.

![front, three-quarter, side, back and face close-up](img/vroid-sample.png)
![the happy expression](img/vroid-sample-happy.png)
