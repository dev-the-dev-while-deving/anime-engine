# Summit Duel

A 35-second cinematic made entirely in code with Kalaa: two swordfighters on a snowy summit at dusk.
14 cuts, hand-keyed fight choreography, spring-bone hair and clothes in a mountain wind, speed lines,
impact frames, lip-synced voices and a synthesized score.

| File | What it is |
| --- | --- |
| `set.json` | The set and look: summit terrain, distant ranges, rocks, sky, fog, snow, the two fighters and their swords |
| `poses.py` | The pose library (guard, windup, slash, thrust, block, dash, hit, kneel, leap, point) |
| `make.py` | The film: cut list, beat sheet per character, lip sync, effects; writes `build/clip.json` |
| `voices.sh` | Temp voices with Piper (offline TTS) |
| `mix.py` | Sound design and mix: wind, taiko and drones, whooshes, clangs, impacts, voices; writes `build/audio.wav` |
| `sheet.py` | Contact sheet of the pose library, for posing |

```sh
../../scripts/fetch-sample-vrm.sh ../../samples     # the two sample characters (VRM Public License)
./voices.sh && python3 make.py && python3 mix.py    # needs numpy
cd build && ../../../target/release/kalaa animate clip.json -o silent.mp4
ffmpeg -i silent.mp4 -i audio.wav -c:v copy -c:a aac -b:a 192k -shortest summit-duel.mp4
```

Characters: "Ren" is the VRoid sample model (pixiv) and "Seed" is Seed-san (VirtualCast), both from the VRM
consortium's samples under the VRM Public License 1.0. They are stand-ins for Kalaa's own characters.
