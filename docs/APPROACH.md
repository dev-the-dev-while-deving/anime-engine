# How we get Kalaa to Bleach / Fate quality

This is the plan behind the first pass, and the order I'd build the rest in. It assumes the direction we agreed:
Blender for models and rigs, glTF as the hand-off, and Kalaa's own Rust/wgpu renderer for everything after that,
licensed MIT/Apache and kept apart from Blender's GPL.

## The one rule: judge by frames, not features

The ufotable / Studio Pierrot look is not one technique. It is a stack of small decisions (where a shadow
edge sits, how thick a line is at a given distance, how much glow bleeds over a silhouette), and features
built without a target frame drift away from it. So:

1. **Pick 5 to 10 target stills** (a close-up face, a mid shot in daylight, a night shot with rim light, a
   sword clash with effects, a wide shot with a 3D background). Keep them out of the repo; they are only for
   comparing.
2. **Rebuild each one as a Kalaa shot** with an original character, side by side with the reference.
3. **Every renderer feature has to close a visible gap** in one of those frames. If it doesn't, it waits.
4. **Lock wins with golden-image tests**, so later work can't quietly undo them (the tests in
   `crates/kalaa-render/tests/render.rs` are the start of this).

## What the look is made of

| Layer | What it is in anime | Where it lives in Kalaa |
|---|---|---|
| Line art | Variable width, thinner with distance, coloured lines on skin and hair, inner lines at folds | Hull outlines per material + screen-space silhouette/crease pass (this PR); per-vertex width next |
| Cel shading | Lit colour + shade colour (+ a core shadow), placed by the artist, not by physics | Materials with shade colours and thresholds (this PR); shade-position textures next |
| Face shadows | Clean, simple shapes that follow art rules, not the mesh | Sphere normals (this PR); Blender custom normals and face-shadow maps next |
| Highlights | Hair "angel rings", eye glints, metal glints as shapes | Cel specular (this PR); highlight textures and eye rigs next |
| Compositing | The bulk of the ufotable look: glow, light wrap, gradients over the frame, depth haze, colour grade, camera blur | Bloom, lift/gain grade, vignette, grain (this PR); a real layered comp stage next |
| Effects | Slash trails, sparks, speed lines, impact frames, smoke | Not started |
| Timing | Characters on 2s/3s, smooth cameras, holds and smears | Not started (frames only so far) |

## Pipeline

```
Blender (model, rig, shape keys, custom normals, vertex colours, textures)
   │  glTF 2.0 export
   ▼
Kalaa shot JSON (style preset + overrides, camera, materials, objects; timeline next)
   │  kalaa render
   ▼
Renderer: shadow map → cel pass + hull lines → bloom → line pass + grade → supersample resolve
   │  (next) per-layer passes: character / background / FX / mattes
   ▼
Compositing stage → PNG frames → ffmpeg → video
```

Two things keep this pipeline honest:

- **The JSON shot is the source of truth.** People and AI models edit the same files; the renderer is
  deterministic, so a shot renders the same every time. Generative AI (in-betweening, painted background
  passes) can be a plugin later, but never the master copy.
- **Preview and final are the same code.** `--preview` (or the `preview` preset) just drops the internal
  resolution and the expensive passes, so what you block out is what you get.

## What this first pass does

- Copies the Apex Garage renderer in unchanged (first commit), then strips the game: cars, tracks, weather,
  liveries, street lights, the pixel-art upscale and the WebGL2-only limits are gone.
- Keeps its best ideas: JSON style presets with `sanitized()`, the headless renderer, depth/normal outlines,
  stepped light, bloom, the OKLab palette LUT, frustum culling, reversed depth.
- New for anime: supersampled full-resolution frames (`render_scale`, 2 = 4 samples per pixel), anime
  materials (lit/shade/core shade, cel specular, rim light, emissive), inverted-hull outlines from smoothed
  line normals with widths in output pixels, a screen line pass driven by object ids, sphere-bent face normals,
  cast shadows that land in the shade colour, a y-up glTF loader, a JSON shot format with named materials and
  inheritance, and the `kalaa` CLI.

## Roadmap

Each step ends in a rendered frame or clip we compare against the targets.

1. **First real character** (next). Textures (base colour, shade colour, and a control map for shadow
   bias, specular mask and line width, the way modern anime 3D does it), Blender custom split normals
   (glTF already carries them, so face normals edited in Blender just work), per-vertex line width from a
   vertex colour channel, and a small Blender export script with the right glTF settings. Target: one
   still of an original character that holds up next to a reference close-up.
2. **Skinning and blendshapes.** Load glTF skins and morph targets; pose bones and set shape keys from the
   shot JSON. Target: the same character in three poses with three expressions.
3. **Timeline.** Keyframes in the shot JSON, anime timing (characters on 2s or 3s, cameras on 1s), holds,
   easing, and `kalaa render --frames` to PNG sequences and ffmpeg. Target: a 5 second shot.
4. **Compositing stage.** Render characters, background and effects as separate layers with mattes; per-layer
   grade, glow, light wrap, gradient overlays, depth haze and lens effects. This is where most of the Fate
   look comes from. Target: the night rim-light frame.
5. **Effects.** Slash trails, sparks, speed lines, impact frames, cel smoke and particles as shot objects.
   Target: a sword clash.
6. **AI driving.** An MCP server with tools to create shots, place and pose characters, render a preview
   frame and render a clip, with schema errors an AI model can fix; then "characters as code" specs. Target:
   an AI model builds a shot from a script line and corrects itself from previews.
7. **Later.** AI in-betweening for hand-drawn-feeling motion, painted background passes, a browser preview
   built from the same renderer, render farms.

## Open questions for Dev

- Which 5 to 10 frames should be the targets? They decide the order of everything above.
- Is there a Blender character (even a rough one) to use for step 1, or should I block one out to start?
- Apex Garage is marked UNLICENSED. The copy here is offered under MIT/Apache because you own both repos;
  say if you want any of that code kept out of the open-source engine.
