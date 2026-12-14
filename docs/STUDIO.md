# Kalaa Studio

A desktop app for making films with Kalaa: a live viewport, a dope sheet, character posing and appearance,
the after-effects dials, a background render queue, the twelve-stage pipeline with its gates, and a chat with
AI agents (Claude Code, Codex, Antigravity) that work on the same files you do.

![Kalaa Studio with Claude Code at work](img/studio-agent.png)

## Run it

```sh
cargo build --release -p kalaa-studio -p kalaa-cli
./target/release/kalaa-studio films/summit-duel/build/clip.json   # a clip
./target/release/kalaa-studio path/to/my-film                       # or a project folder
```

Keep `kalaa` (the command line) next to `kalaa-studio`: the agents reach Kalaa through it. It needs a GPU
with Vulkan, Metal or DirectX 12. On Linux without one, a software driver works (`apt install
mesa-vulkan-drivers`), and winit needs `libxkbcommon-x11`.

The project is the folder you open. The Studio keeps its pipeline in `kalaa-studio.json` there, and the
Assets tab lists every clip, character model, sound and render under it.

## The window

- **Pipeline strip** (top): the twelve stages from the workflow. Click one to open its gate.
- **Scene** (left): the camera and every object. 👁 shows or hides; right-click to duplicate or delete;
  **+ Add** puts in a primitive or a sword. The film's cuts are listed under it: click one to jump there.
- **Assets** (left): open a clip, **Add to shot** a VRM or glTF character, set a sound as the soundtrack.
- **Agents** (left): the chat (below).
- **Viewport** (middle): the shot camera at the playhead. Drag to orbit a free camera, right-drag to pan,
  scroll to zoom; double-click to go back to the shot camera.
- **Dope sheet** (bottom): every track under its group (Camera, Look & FX, each object).

## Animate

Space plays, the arrow keys step a frame, Home and End jump. In the dope sheet:

- click a key to select it, Shift-click to add, drag to retime (it snaps to frames);
- double-click an empty spot on a row to key the current value there;
- right-click for easing (smooth, linear, step) and delete;
- a group's top row moves all of its keys at that time together;
- Ctrl + scroll zooms, Shift + scroll pans.

Every value in the Object and Look & FX tabs has a diamond: hollow grey is not animated (changing the value
changes the shot), hollow pink is animated (changing it keys it on this frame), filled is a key on this
frame. Click the diamond to key the value; right-click it to remove the key or the whole animation.

For a character, **Pose** picks a joint by its VRM bone name and turns it with Bend, Turn and Tilt; **Face**
has every expression (happy, angry, aa, blink, …). For the camera, frame the shot with the free camera and
press **Key camera from the free view**.

Ctrl+Z and Ctrl+Shift+Z undo and redo (a slider drag is one step). Ctrl+S saves.

![Posing Ren](img/studio-pose.png)

## Change how a character looks

Select the character, then **Appearance**: every material of the model, plus **All materials**.
**Recolour** tints a whole part in one pick: the lit colour, and the model's own shadow tones in the same
ratio. Below it are the single colours (shadow, deep shadow, outline, rim light) and the numbers (outline
width, shadow edge and softness, rim, shine, glow). ↺ puts a value back to the model's own. Colours multiply
the model's painted texture, so white keeps it as drawn.

The changes are stored on the object as `look`, by material name:
`"look": { "Tops_01_CLOTH": { "color": "#8e0f1c", "shade": "#4f0711" } }`.

![Recolouring a character](img/studio-recolour.png)

## After effects

**Look & FX** holds the shot's finish: the starting look (a preset), action effects (speed lines, impact
frame, flash, letterbox, camera shake), atmosphere (fog, snow, sky, clouds, sun), light, line art and the
grade (bloom, saturation, contrast, tints, vignette, grain). Every number can be keyed.

**Quick effects** stamp keys at the playhead in one click: an impact hit (impact frame, white flash and a
jolt), a flash, a shake, a second of speed lines, letterbox in and out. Tweak their keys in the dope sheet
afterwards.

![An impact hit stamped at the playhead](img/studio-impact.png)

## Render

**Render** writes an MP4 with ffmpeg in the background, on its own GPU renderer, so you keep working. Pick
the size, the whole clip, the cut under the playhead or a range, final or draft quality, and whether to mux
the soundtrack. The queue shows progress and lets you cancel.

## The pipeline and its gates

Each stage has a lead, what is up for review, and a history. **Submit for review** puts the stage at its
gate; there you **Approve** (the next stage starts), give **Notes**, or ask for a **Retake**. Notes and
retakes need a note. Agents submit at gates too, and then stop until you decide.

## Agents

The Agents tab talks to the agents installed on your PC. Each message runs the agent headless in the
project folder with Kalaa's MCP server attached, and tells it the stage, the open clip, the playhead and the
selection. The agent edits the project's files; the Studio sees the change and reloads the clip (if you
have unsaved edits it asks first). Unsaved work is saved before a message goes, so the agent sees what you
see.

- **Claude Code**: runs `claude -p … --output-format stream-json --mcp-config .kalaa/mcp.json
  --allowedTools mcp__kalaa`, so it can use only Kalaa's tools. Sign in to Claude Code once in a terminal
  first. Conversations continue until **New conversation**.
- **Codex**: runs `codex exec --json` with the server passed as `-c mcp_servers.kalaa…`. Its options are under
  **Setup** (default `--full-auto --skip-git-repo-check`). Some Codex versions cancel MCP tool calls in `exec`
  mode; if its replies say a Kalaa tool was cancelled, register the server once with
  `codex mcp add kalaa -- kalaa mcp --project <folder>` and allow it in Codex's settings.
- **Antigravity** has no headless mode. **Setup** shows the MCP entry to paste into its MCP settings; work
  you ask for in Antigravity shows up in the Studio as it lands.

### The MCP server

`kalaa mcp --project <folder>` serves these tools to any MCP client:

| Tool | What it does |
| --- | --- |
| `project_status` | the twelve stages, their status, leads and what is at each gate |
| `list_assets` | clips, models, sound, renders and images in the project |
| `read_clip` | a clip's summary (objects, cuts, tracks), or the whole JSON |
| `get_value` | a dotted path's value at a time, animation applied |
| `set_value` | set an unanimated value in the shot |
| `set_look` | a character's material overrides |
| `set_keys` | key a track (`[t, value, ease?]`) |
| `delete_track` | remove a track |
| `write_clip` | create or replace a clip (checked first) |
| `render_frame` | render a frame and return it as an image, so the agent can look at its work |
| `render_video` | render an MP4 in the background |
| `submit_for_review` | put a stage up at its gate and stop |

Paths are relative to the project folder; the server refuses any outside it.
