"""Summit Duel: writes the clip (build/clip.json) that `kalaa animate` renders.

The film is written the way an animation director thinks about it: a cut list (camera per shot), key poses
per character on a beat sheet (from poses.py), effects keyed per cut, and lip sync from the voice tracks.
Everything here becomes plain keyframe tracks in Kalaa's clip JSON.

    python3 make.py            # writes build/clip.json (needs build/voice/*.wav from voices.sh)
"""

import json
import math
import os
import wave

from poses import MECH, POSES, to_kalaa

FPS = 24
DURATION = 35.0
HERE = os.path.dirname(os.path.abspath(__file__))
BUILD = os.path.join(HERE, "build")

tracks = {}


def key(target, t, value, ease=None):
    k = [round(t, 4), value]
    if ease:
        k.append(ease)
    tracks.setdefault(target, []).append(k)


# ---------------------------------------------------------------------------------------------------------
# Voices: when each line starts, and who says it (None: the narrator).

LINES = [
    ("vo1", None, 0.6),
    ("ren1", "ren", 6.0),
    ("seed1", "seed", 9.1),
    ("ren2", "ren", 22.5),
    ("vo2", None, 27.4),
]


def envelope(path):
    """Loudness per film frame, 0-1."""
    w = wave.open(path)
    sr, n = w.getframerate(), w.getnframes()
    data = w.readframes(n)
    samples = [int.from_bytes(data[i:i + 2], "little", signed=True) for i in range(0, len(data), 2)]
    hop = sr // FPS
    env = []
    for i in range(0, len(samples), hop):
        chunk = samples[i:i + hop]
        rms = math.sqrt(sum(s * s for s in chunk) / max(len(chunk), 1))
        env.append(rms)
    peak = max(env) or 1
    return [min(e / peak * 1.4, 1.0) for e in env]


def lip_sync(who, path, start):
    env = envelope(path)
    key(f"objects.{who}.expression.aa", start - 0.05, 0.0)
    for i, e in enumerate(env):
        t = start + i / FPS
        # Anime mouths snap between shapes: open on loud frames, half on mid, shut on quiet ones.
        v = 0.85 if e > 0.55 else 0.4 if e > 0.2 else 0.0
        key(f"objects.{who}.expression.aa", t, v, "step")
        key(f"objects.{who}.expression.oh", t, 0.35 if 0.2 < e <= 0.55 and i % 3 == 0 else 0.0, "step")
    end = start + len(env) / FPS
    key(f"objects.{who}.expression.aa", end + 0.05, 0.0, "step")
    key(f"objects.{who}.expression.oh", end + 0.05, 0.0, "step")


# ---------------------------------------------------------------------------------------------------------
# Characters: beats of (time, pose, x, z, yaw, height, ease). Positions are on the fight line (z = 0).

REN_X, SEED_X = -3.2, 3.2

ren_beats = [
    (0.0, "idle", REN_X, 0.0, 90),
    (12.2, "idle", REN_X, 0.0, 90),
    (12.7, "guard", REN_X, 0.0, 90),
    (14.8, "guard", REN_X, 0.0, 90),
    (15.0, "dash", REN_X + 0.2, 0.0, 90),
    (15.75, "dash", -0.9, 0.0, 90, 0.0, "linear"),
    (15.9, "windup", -0.6, 0.0, 90),
    (16.0, "slash", -0.5, 0.0, 90, 0.0, "linear"),
    (16.35, "slash", -0.55, 0.0, 90),
    (16.9, "guard", -1.1, 0.0, 90),
    (17.5, "guard", -1.1, 0.0, 90),
    (17.62, "block", -1.15, 0.0, 90, 0.0, "linear"),
    (17.95, "guard", -1.0, 0.0, 90),
    (18.12, "thrust", -0.6, 0.0, 90, 0.0, "linear"),
    (18.45, "guard", -0.8, 0.0, 90),
    (19.0, "guard", -0.8, 0.0, 90),
    (19.12, "block", -1.1, 0.0, 90, 0.0, "linear"),
    (19.45, "windup", -1.0, 0.0, 90),
    (19.7, "slash", -0.75, 0.0, 90, 0.0, "linear"),
    (20.1, "guard", -1.4, 0.0, 90),
    (20.75, "guard", -1.4, 0.0, 90),
    (20.95, "leap", -2.0, 0.0, 90, 0.9, "linear"),
    (21.25, "leap", -2.7, 0.0, 90, 0.7),
    (21.5, "kneel", -3.0, 0.0, 90, 0.0, "linear"),
    (23.6, "kneel", -3.0, 0.0, 90),
    (24.3, "guard", -3.0, 0.0, 90),
    (24.7, "dash", -2.8, 0.0, 90),
    (25.55, "dash", -0.9, 0.0, 90, 0.0, "linear"),
    (25.8, "windup", -0.6, 0.0, 90, 0.35),
    (25.95, "windup", -0.5, 0.0, 90, 0.3),
    (26.1, "slash", 1.7, 0.0, 90, 0.0, "linear"),
    (28.9, "slash", 1.75, 0.0, 90),
    (29.8, "idle", 1.8, 0.0, 90),
    (35.0, "idle", 1.8, 0.0, 90),
]

seed_beats = [
    (0.0, "idle", SEED_X, 0.0, -90),
    (12.3, "idle", SEED_X, 0.0, -90),
    (12.8, "guard", SEED_X, 0.0, -90),
    (14.8, "guard", SEED_X, 0.0, -90),
    (15.0, "dash", SEED_X - 0.2, 0.0, -90),
    (15.75, "dash", 0.9, 0.0, -90, 0.0, "linear"),
    (16.0, "block", 0.6, 0.0, -90, 0.0, "linear"),
    (16.35, "block", 0.65, 0.0, -90),
    (16.9, "guard", 1.1, 0.0, -90),
    (17.35, "windup", 1.05, 0.0, -90),
    (17.62, "slash", 0.65, 0.0, -90, 0.0, "linear"),
    (17.95, "guard", 1.0, 0.0, -90),
    (18.12, "block", 1.35, 0.0, -90, 0.0, "linear"),
    (18.45, "guard", 1.2, 0.0, -90),
    (18.85, "windup", 1.2, 0.0, -90),
    (19.12, "slash", 0.75, 0.0, -90, 0.0, "linear"),
    (19.45, "guard", 1.0, 0.0, -90),
    (19.7, "block", 1.25, 0.0, -90, 0.0, "linear"),
    (20.1, "guard", 1.4, 0.0, -90),
    (20.6, "guard", 1.4, 0.0, -90),
    (20.95, "thrust", 1.0, 0.0, -90, 0.0, "linear"),
    (21.5, "guard", 1.3, 0.0, -90),
    (24.6, "guard", 1.3, 0.0, -90),
    (25.6, "windup", 1.1, 0.0, -90),
    (26.1, "slash", -1.7, 0.0, -90, 0.0, "linear"),
    (28.2, "slash", -1.75, 0.0, -90),
    (28.5, "hit", -1.8, 0.0, -90),
    (29.2, "kneel", -1.8, 0.0, -90),
    (35.0, "kneel", -1.8, 0.0, -90),
]

# The mech arm on Seed's back (node rotations, Kalaa's [x, y, z]).
mech_beats = [
    (0.0, "rest"), (9.4, "rest"), (10.4, "raised"), (20.6, "raised"), (20.95, "strike"), (21.6, "raised"),
    (28.2, "raised"), (29.4, "rest"),
]

BONES = sorted({b for p in POSES.values() for b in p if b != "root"})


def beat_tracks(name, beats):
    for b in beats:
        t, pose, x, z, yaw = b[:5]
        lift = b[5] if len(b) > 5 else 0.0
        ease = b[6] if len(b) > 6 else None
        p = to_kalaa(POSES[pose])
        root = POSES[pose].get("root", [0, 0, 0])
        for bone in BONES:
            key(f"objects.{name}.pose.{bone}", t, p.get(bone, [0, 0, 0]), ease)
        # The root offset is in the character's facing; turn it onto the fight line.
        a = math.radians(yaw)
        dx = root[2] * math.sin(a) + root[0] * math.cos(a)
        dz = root[2] * math.cos(a) - root[0] * math.sin(a)
        key(f"objects.{name}.position", t, [x + dx, lift, z + dz], ease)
        key(f"objects.{name}.rotation_deg", t, [0, yaw, 0], ease)


def pos_at(beats, t):
    """Where a character stands at time t (for aiming cameras)."""
    prev = beats[0]
    for b in beats:
        if b[0] >= t:
            if b[0] == prev[0]:
                return (b[2], b[3])
            u = (t - prev[0]) / (b[0] - prev[0])
            return (prev[2] + (b[2] - prev[2]) * u, prev[3] + (b[3] - prev[3]) * u)
        prev = b
    return (prev[2], prev[3])


def blinks(name, times):
    for t in times:
        key(f"objects.{name}.expression.blink", t, 0.0)
        key(f"objects.{name}.expression.blink", t + 0.06, 1.0, "linear")
        key(f"objects.{name}.expression.blink", t + 0.16, 0.0, "linear")


# ---------------------------------------------------------------------------------------------------------
# Camera: the cut list. Each shot moves from (eye, target, fov) to (eye, target, fov) and cuts hard.

shots = []


def shot(t0, t1, eye0, tgt0, eye1=None, tgt1=None, fov0=35, fov1=None, roll0=0, roll1=None, ease="smooth"):
    shots.append((t0, t1, eye0, tgt0, eye1 or eye0, tgt1 or tgt0, fov0, fov1 or fov0, roll0, roll0 if roll1 is None else roll1, ease))


def head(beats, t, h=1.32, dx=0.0, dz=0.0):
    x, z = pos_at(beats, t)
    return [x + dx, h, z + dz]


# S1 Establishing: from high over the ranges down to the summit.
shot(0.0, 5.6, [-34, 20, 46], [0, 1, 0], [-11, 4.2, 14], [0, 1.1, 0], 38, 32)
# S2 Ren, medium close-up, slow push.
shot(5.6, 8.6, [REN_X + 1.35, 1.42, 1.25], head(ren_beats, 6, 1.33), [REN_X + 1.05, 1.4, 0.95], head(ren_beats, 8, 1.35), 30, 28)
# S3 Seed, medium close-up from below; her mech arm rises behind her.
shot(8.6, 11.8, [SEED_X - 1.6, 1.0, 1.5], head(seed_beats, 9, 1.4), [SEED_X - 1.35, 0.95, 1.3], head(seed_beats, 11, 1.5), 34, 32)
# S4 Low wide profile: both take their guard.
shot(11.8, 14.0, [0, 0.35, 7.6], [0, 1.05, 0], [0, 0.4, 7.0], [0, 1.0, 0], 42, 40)
# S5 Tight on Ren's eyes.
shot(14.0, 14.8, [REN_X + 0.55, 1.36, 0.35], head(ren_beats, 14.4, 1.36), [REN_X + 0.48, 1.36, 0.3], head(ren_beats, 14.4, 1.36), 22, 18)
# S6 The dash: low and tracking, speed lines.
shot(14.8, 15.98, [-2.0, 0.55, 3.6], [-1.8, 0.95, 0], [-0.5, 0.6, 3.0], [0, 1.0, 0], 46, 40, 0, -4, "linear")
# S7 Clash: close two-shot, dutch angle.
shot(15.98, 17.2, [0.2, 1.25, 2.4], [0, 1.25, 0], [0.15, 1.2, 2.9], [0, 1.15, 0], 38, 40, 9, 7)
# S8 Exchange: orbit round the fighters.
for k in range(8):
    a0 = math.radians(70 - k * 15)
    a1 = math.radians(70 - (k + 1) * 15)
    t0 = 17.2 + k * 3.4 / 8
    t1 = 17.2 + (k + 1) * 3.4 / 8
    shots.append((t0, t1, [3.4 * math.cos(a0), 1.35, 3.4 * math.sin(a0)], [0, 1.1, 0], [3.4 * math.cos(a1), 1.35, 3.4 * math.sin(a1)], [0, 1.1, 0], 36, 36, 0, 0, "linear"))
# S9 High angle: the mech arm strikes, Ren leaps clear.
shot(20.6, 22.0, [-0.5, 6.5, 5.0], [-1.2, 0.6, 0], [-1.2, 6.0, 4.6], [-1.8, 0.5, 0], 40, 42)
# S10 Ren on one knee, looking up: "Not bad."
shot(22.0, 24.6, [REN_X + 1.6, 0.6, 1.2], [REN_X, 0.85, 0], [REN_X + 1.4, 0.75, 1.05], [REN_X, 1.1, 0], 36, 33)
# S11 The charge: low behind Ren, into the sun.
shot(24.6, 25.98, [-5.8, 1.1, -2.4], [0.8, 1.2, 0.3], [-4.0, 1.2, -2.0], [1.2, 1.35, 0.2], 40, 34, -3, 3, "linear")
# S12 They pass through each other: wide profile.
shot(25.98, 26.9, [0, 1.0, 5.4], [0, 1.0, 0], [0, 1.05, 5.8], [0, 1.0, 0], 42, 42)
# S13 Aftermath: slow dolly between their backs.
shot(26.9, 31.0, [0.2, 0.5, 3.2], [0, 1.05, 0], [0.4, 0.75, 2.4], [0, 1.1, 0], 46, 42)
# S14 Pull away into the sky.
shot(31.0, DURATION, [-3, 2.2, 8], [0, 1.0, 0], [-16, 12, 30], [0, 2.0, -20], 40, 46)


def camera_tracks():
    for (t0, t1, e0, g0, e1, g1, f0, f1, r0, r1, ease) in shots:
        first = t0 == 0
        cut = None if first else "step"
        key("camera.eye", t0, e0, cut)
        key("camera.target", t0, g0, cut)
        key("camera.fov_deg", t0, f0, cut)
        key("camera.roll_deg", t0, r0, cut)
        e = None if ease == "smooth" else ease
        end = t1 - 0.5 / FPS
        key("camera.eye", end, e1, e)
        key("camera.target", end, g1, e)
        key("camera.fov_deg", end, f1, e)
        key("camera.roll_deg", end, r1, e)


# ---------------------------------------------------------------------------------------------------------
# Effects: speed lines, impact frames, flashes, shake, sparks where blades meet.

CLASHES = [16.0, 17.62, 18.12, 19.12, 19.7]


def pulse(target, t, peak, attack=0.0, hold=0.06, release=0.2, base=0.0):
    key(target, t - 0.001 - attack, base, "step" if attack == 0 else None)
    key(target, t, peak, "step" if attack == 0 else "linear")
    key(target, t + hold, peak)
    key(target, t + hold + release, base, "linear")


def effects():
    S = "shot.style"
    key("style.speed_lines", 0, 0.0)
    key("style.impact", 0, 0.0)
    key("style.flash", 0, 0.0)
    key("camera.shake", 0, 0.0)
    key("style.letterbox", 0, 0.12)
    key("style.snow", 0, 0.45)
    key("style.snow_wind", 0, 0.12)
    # Gust as they take their guard.
    key("style.snow", 11.9, 0.45)
    key("style.snow", 12.6, 0.8)
    key("style.snow_wind", 12.6, 0.35)
    key("style.snow", 14.0, 0.55, "step")
    key("style.snow_wind", 14.0, 0.18, "step")
    # Dash: speed lines into the middle.
    key("style.speed_x", 0, 0.5)
    key("style.speed_y", 0, 0.47)
    key("style.speed_lines", 14.799, 0.0)
    key("style.speed_lines", 14.8, 0.85, "step")
    key("style.speed_lines", 15.98, 0.85)
    key("style.speed_lines", 15.981, 0.0, "step")
    # Clashes: impact frames on the big one, flashes and shake on all.
    for i, t in enumerate(CLASHES):
        big = i == 0
        pulse("style.flash", t, 0.85 if big else 0.45, hold=0.0, release=0.12)
        if big:
            pulse("style.impact", t + 0.04, 1.0, hold=0.09, release=0.0)
        pulse("camera.shake", t, 0.05 if big else 0.025, hold=0.1, release=0.35)
        spark(t, big)
    # Mech strike hits the ground.
    pulse("camera.shake", 21.0, 0.06, hold=0.12, release=0.5)
    pulse("style.flash", 21.0, 0.3, hold=0.0, release=0.15)
    # Charge: lines converge on Seed.
    key("style.speed_x", 24.6, 0.62, "step")
    key("style.speed_y", 24.6, 0.42, "step")
    key("style.speed_lines", 24.799, 0.0)
    key("style.speed_lines", 24.8, 0.7, "step")
    key("style.speed_lines", 25.97, 0.9)
    key("style.speed_lines", 25.98, 0.0, "step")
    # The final pass: white flash, a red ink impact frame, a long ringing shake.
    key("style.speed_x", 25.98, 0.5, "step")
    pulse("style.flash", 26.02, 1.0, hold=0.04, release=0.25)
    pulse("style.impact", 26.1, 1.0, hold=0.17, release=0.0)
    pulse("camera.shake", 26.05, 0.06, hold=0.15, release=0.8)
    spark(26.02, True, (0.0, 1.25, 0.0))
    # The calm after: snow thins, then the frame closes like a curtain.
    key("style.snow", 26.9, 0.3, "step")
    key("style.snow_wind", 26.9, 0.08, "step")
    key("style.letterbox", 33.2, 0.12)
    key("style.letterbox", 35.0, 0.5)


def spark(t, big, at=None):
    """A glint where the blades meet: a hot core and crossed streaks that flare for a few frames."""
    if at is None:
        rx, _ = pos_at(ren_beats, t)
        sx, _ = pos_at(seed_beats, t)
        at = ((rx + sx) / 2, 1.3, 0.1)
    s = 1.0 if big else 0.6
    shapes = {"spark_core": [0.07, 0.07, 0.07], "spark_a": [0.55, 0.012, 0.012], "spark_b": [0.42, 0.01, 0.01], "spark_c": [0.3, 0.008, 0.008]}
    for name, sc in shapes.items():
        key(f"objects.{name}.position", t - 0.001, list(at), "step")
        key(f"objects.{name}.scale", t - 0.001, [0, 0, 0], "step")
        key(f"objects.{name}.scale", t, [v * s for v in sc], "step")
        key(f"objects.{name}.scale", t + 0.09, [v * s * 1.3 for v in sc], "linear")
        key(f"objects.{name}.scale", t + 0.17, [0, 0, 0], "linear")


# ---------------------------------------------------------------------------------------------------------

def build():
    tracks.clear()
    beat_tracks("ren", ren_beats)
    beat_tracks("seed", seed_beats)
    for t, m in mech_beats:
        for node, v in MECH[m].items():
            key(f"objects.seed.pose.{node}", t, v)
        for node in {n for d in MECH.values() for n in d}:
            if node not in MECH[m]:
                key(f"objects.seed.pose.{node}", t, [0, 0, 0])
    blinks("ren", [1.9, 4.2, 7.4, 10.5, 13.1, 23.8, 28.0, 31.6])
    blinks("seed", [2.6, 5.1, 9.9, 13.6, 24.2, 30.0])
    # Ren's face hardens for the fight and softens at the end.
    key("objects.ren.expression.angry", 0, 0.0)
    key("objects.ren.expression.angry", 11.8, 0.0)
    key("objects.ren.expression.angry", 12.6, 0.55)
    key("objects.ren.expression.angry", 22.3, 0.55)
    key("objects.ren.expression.angry", 22.6, 0.0)
    key("objects.ren.expression.happy", 22.3, 0.0)
    key("objects.ren.expression.happy", 22.7, 0.45)
    key("objects.ren.expression.happy", 24.2, 0.0)
    key("objects.ren.expression.angry", 24.3, 0.6)
    key("objects.ren.expression.angry", 29.5, 0.6)
    key("objects.ren.expression.angry", 30.5, 0.0)
    key("objects.ren.expression.relaxed", 29.5, 0.0)
    key("objects.ren.expression.relaxed", 30.5, 0.5)
    key("objects.seed.expression.angry", 12.4, 0.0)
    key("objects.seed.expression.angry", 13.0, 0.5)
    key("objects.seed.expression.angry", 28.4, 0.5)
    key("objects.seed.expression.sad", 28.4, 0.0)
    key("objects.seed.expression.sad", 29.0, 0.5)
    key("objects.seed.expression.angry", 29.0, 0.0)
    for name, who, t in LINES:
        if who:
            lip_sync(who, os.path.join(BUILD, "voice", name + ".wav"), t)
    camera_tracks()
    effects()

    shot_json = json.load(open(os.path.join(HERE, "set.json")))
    clip = {
        "fps": FPS,
        "duration_s": DURATION,
        "width": 1920,
        "height": 1080,
        "shot": shot_json,
        "tracks": [{"target": t, "keys": sorted(k, key=lambda x: x[0])} for t, k in tracks.items()],
    }
    os.makedirs(BUILD, exist_ok=True)
    with open(os.path.join(BUILD, "clip.json"), "w") as f:
        json.dump(clip, f)
    with open(os.path.join(BUILD, "lines.json"), "w") as f:
        json.dump({"lines": LINES, "clashes": CLASHES}, f)
    print(f"{len(tracks)} tracks, {sum(len(k) for k in tracks.values())} keys -> build/clip.json")


if __name__ == "__main__":
    build()
