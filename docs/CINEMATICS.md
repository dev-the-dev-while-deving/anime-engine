# Cinematics: sets, physics and effects

What `kalaa animate` gained for the first fight film (`films/summit-duel/`).

## Characters across frames

`kalaa animate` renders through a `Stage` (`crates/kalaa-render/src/stage.rs`): each VRM is parsed once and
only its posed vertices are re-sent per frame, sets and props are uploaded once.

Object fields for characters:

| Field | Meaning |
| --- | --- |
| `springs` (default `true`) | Simulate the VRM's spring bones (hair, skirts, sleeves, coat tails) across frames, VRMC_springBone or VRM 0.x secondaryAnimation, with their sphere and capsule colliders. They lag behind the body when it moves, settle under gravity on the first frame and run at about 60 steps a second. |
| `wind` `[x, y, z]` | Wind on the springs, m/s² (1 a breeze, 4 a gale), with gusts. |
| `plant` (ground height) | Keep the lowest foot on the ground whatever the knees and hips do; `position.y` then lifts the character off it (jumps). |

Props ride on joints: `"attach": { "to": "ren", "joint": "rightHand" }` puts the object's `position`,
`rotation_deg` and `scale` in that joint's frame (the model's axes at the joint in the rest pose, turned by
the pose), so a sword placed once stays in the hand for any character.

Pose and expression tracks may name joints with dots (`objects.seed.pose.robo_forearm.L`).

## Sets made in code

`"mesh"` can also be:

- `{ "terrain": { "size", "resolution", "height", "feature", "ridged", "seed", "plateau", "drop", "edge", "bumps", "peak", "snow_slope", "snow", "snow_shade", "rock" } }`: snowy mountains from noise, snow on flat faces and rock on steep ones. `plateau` makes a flat place to stand at the origin and `drop` makes the land fall away around it (a summit); `peak` raises one central mountain.
- `{ "rock": seed }` (or `"rock"`): a faceted boulder.
- `{ "sword": { "length", "curve", "blade", "guard", "grip" } }` (or `"sword"`): grip down -y from the guard at the origin, blade up +y, edge +z.

## Look dials for atmosphere and effects

All keyable as `style.<dial>` tracks.

| Dial | Meaning |
| --- | --- |
| `sun_size`, `sun_color` | Sun disc and glow towards the key light |
| `clouds`, `cloud_color` | Cel-shaded cloud wisps |
| `fog_color`, `fog_density`, `fog_start_m` | Aerial perspective: distance fades into the fog colour |
| `snow`, `snow_wind` | Falling snow in four depth layers (near flakes pass in front, far ones hide behind the set) |
| `speed_lines`, `speed_x`, `speed_y` | Anime focus lines converging on a point, redrawn every other frame |
| `impact`, `impact_color` | Impact frame: the picture becomes two-tone ink |
| `flash` | White flash |
| `letterbox` | Cinema bars (0.12 is about 2.39:1 on 16:9; 0.5 closes the frame) |

`camera.shake` is a clip track (metres of jitter; roll jitters by 20 times that in degrees).
