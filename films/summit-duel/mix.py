"""Sound for the summit duel, all synthesized: wind, a music bed (drone, taiko, a closing bell), sword
whooshes, clashes and impacts, the voice tracks with a touch of mountain air, mixed to build/audio.wav.

    python3 mix.py     # after make.py (it reads build/lines.json and build/voice/*.wav)
"""

import json
import os
import wave

import numpy as np

SR = 48000
HERE = os.path.dirname(os.path.abspath(__file__))
BUILD = os.path.join(HERE, "build")
DUR = 35.0
N = int(SR * DUR)
rng = np.random.default_rng(7)


def t_axis(n):
    return np.arange(n) / SR


def onepole_lp(x, cutoff):
    """One-pole low-pass; cutoff may be a constant or an array per sample."""
    cutoff = np.broadcast_to(np.asarray(cutoff, dtype=float), x.shape)
    a = np.exp(-2 * np.pi * cutoff / SR)
    y = np.empty_like(x)
    acc = 0.0
    for i in range(len(x)):
        acc = (1 - a[i]) * x[i] + a[i] * acc
        y[i] = acc
    return y


def fast_lp(x, cutoff):
    """Constant-cutoff low-pass via FFT (brick-ish with a soft knee)."""
    X = np.fft.rfft(x)
    f = np.fft.rfftfreq(len(x), 1 / SR)
    X *= 1 / (1 + (f / cutoff) ** 4)
    return np.fft.irfft(X, len(x))


def fast_bp(x, lo, hi):
    X = np.fft.rfft(x)
    f = np.fft.rfftfreq(len(x), 1 / SR)
    X *= (1 / (1 + (lo / np.maximum(f, 1)) ** 4)) * (1 / (1 + (f / hi) ** 4))
    return np.fft.irfft(X, len(x))


def env_adsr(n, attack, release, curve=4.0):
    t = t_axis(n)
    a = np.clip(t / max(attack, 1e-4), 0, 1)
    r = np.exp(-curve * np.clip(t - attack, 0, None) / max(release, 1e-4))
    return a * r


class Bus:
    def __init__(self):
        self.l = np.zeros(N)
        self.r = np.zeros(N)

    def add(self, sig, at, gain=1.0, pan=0.0):
        i = int(at * SR)
        if i >= N:
            return
        sig = sig[: N - i]
        if i < 0:
            sig = sig[-i:]
            i = 0
        gl = gain * np.sqrt(0.5 * (1 - pan))
        gr = gain * np.sqrt(0.5 * (1 + pan))
        self.l[i:i + len(sig)] += sig * gl
        self.r[i:i + len(sig)] += sig * gr


# ---------------------------------------------------------------------------------------------------------
# Sounds

def wind():
    """Two layers of filtered noise with slow gusts; a howl that rises with the snow."""
    n = N
    t = t_axis(n)
    low = fast_bp(rng.standard_normal(n), 80, 700)
    high = fast_bp(rng.standard_normal(n), 900, 4000)
    gust = 0.55 + 0.25 * np.sin(t * 0.37) * np.sin(t * 0.11 + 1) + 0.2 * np.sin(t * 1.3 + 2) ** 2
    # The squall as they take their guard, and calm after the final pass.
    swell = 1 + 1.2 * np.exp(-((t - 13.0) / 1.0) ** 2)
    calm = np.where(t > 26.9, 0.55, 1.0)
    shape = gust * swell * calm
    out = (low * 0.6 + high * 0.12) * shape
    return out / np.abs(out).max()


def whoosh(length=0.35, hi=True):
    n = int(SR * length)
    t = t_axis(n)
    noise = rng.standard_normal(n)
    # A band that sweeps up and back down, like air cut by a blade.
    sweep = 400 + 2600 * np.sin(np.pi * t / length) ** 2 if hi else 200 + 900 * np.sin(np.pi * t / length) ** 2
    x = onepole_lp(noise, sweep) - onepole_lp(noise, sweep * 0.25)
    e = np.sin(np.pi * np.clip(t / length, 0, 1)) ** 2
    x = x * e
    return x / (np.abs(x).max() + 1e-9)


def clang(big=False):
    """Steel on steel: inharmonic partials ringing out over a bright noise burst."""
    length = 2.6 if big else 1.4
    n = int(SR * length)
    t = t_axis(n)
    out = np.zeros(n)
    base = 620 if big else 760 + rng.uniform(-60, 60)
    for k, (ratio, amp, decay) in enumerate([(1.0, 1.0, 2.2), (2.76, 0.6, 3.0), (5.4, 0.4, 4.0), (8.93, 0.25, 6.0), (13.3, 0.15, 8.0), (1.5, 0.3, 2.6)]):
        f = base * ratio * (1 + rng.uniform(-0.004, 0.004))
        out += amp * np.sin(2 * np.pi * f * t + rng.uniform(0, 6)) * np.exp(-decay * t * (1.5 if not big else 1.0))
    burst = fast_bp(rng.standard_normal(n), 2000, 12000) * np.exp(-t * 40)
    out = out * 0.6 + burst * 0.8
    return out / np.abs(out).max()


def boom(length=2.5, pitch=55):
    """A low impact: a falling sine thump with a dusty tail."""
    n = int(SR * length)
    t = t_axis(n)
    f = pitch + 70 * np.exp(-t * 18)
    phase = 2 * np.pi * np.cumsum(f) / SR
    body = np.sin(phase) * np.exp(-t * 3.2)
    dust = fast_lp(rng.standard_normal(n), 500) * np.exp(-t * 2.0) * 0.5
    x = body + dust
    return x / np.abs(x).max()


def crunch(length=0.25):
    n = int(SR * length)
    t = t_axis(n)
    x = fast_bp(rng.standard_normal(n), 300, 3000) * np.exp(-t * 18) * (0.6 + 0.4 * (rng.random(n) > 0.7))
    return x / np.abs(x).max()


def taiko(pitch=70):
    n = int(SR * 1.6)
    t = t_axis(n)
    f = pitch * (1 + 0.6 * np.exp(-t * 30))
    phase = 2 * np.pi * np.cumsum(f) / SR
    body = np.sin(phase) * np.exp(-t * 4.5) + 0.4 * np.sin(phase * 1.52) * np.exp(-t * 7)
    skin = fast_bp(rng.standard_normal(n), 150, 2500) * np.exp(-t * 35) * 0.6
    x = body + skin
    return x / np.abs(x).max()


def drone(length, notes, attack=2.0, release=2.0, bright=900):
    """Pad: detuned saw stacks, low-passed, fading in and out."""
    n = int(SR * length)
    t = t_axis(n)
    out = np.zeros(n)
    for f in notes:
        for d in (-0.12, 0.0, 0.11):
            ff = f * 2 ** (d / 12)
            out += 2 * ((t * ff + rng.random()) % 1.0) - 1
    out = fast_lp(out, bright)
    e = np.clip(t / attack, 0, 1) * np.clip((length - t) / release, 0, 1)
    out = out * e
    return out / (np.abs(out).max() + 1e-9)


def bell(f=587.33, length=6.0):
    n = int(SR * length)
    t = t_axis(n)
    out = np.zeros(n)
    for ratio, amp, dec in [(1, 1, 0.7), (2.0, 0.5, 1.0), (2.76, 0.35, 1.4), (5.4, 0.2, 2.2), (0.5, 0.3, 0.5)]:
        out += amp * np.sin(2 * np.pi * f * ratio * t) * np.exp(-dec * t)
    out *= np.clip(t / 0.005, 0, 1)
    return out / np.abs(out).max()


def reverb(x, size=1.6, mix=0.25):
    """Cheap hall: convolve with decaying noise."""
    n = int(SR * size)
    t = t_axis(n)
    ir = rng.standard_normal(n) * np.exp(-t * 5.5 / size)
    ir = fast_lp(ir, 5000)
    ir[0] = 0
    wet = np.fft.irfft(np.fft.rfft(x, len(x) + n) * np.fft.rfft(ir, len(x) + n), len(x) + n)
    wet = wet / (np.abs(wet).max() + 1e-9) * np.abs(x).max()
    out = np.zeros(len(x) + n)
    out[: len(x)] += x * (1 - mix)
    out += wet * mix
    return out


def read_wav(path):
    w = wave.open(path)
    sr = w.getframerate()
    x = np.frombuffer(w.readframes(w.getnframes()), dtype=np.int16).astype(float) / 32768
    if w.getnchannels() == 2:
        x = x.reshape(-1, 2).mean(axis=1)
    # Resample to 48 kHz.
    m = int(len(x) * SR / sr)
    return np.interp(np.linspace(0, len(x) - 1, m), np.arange(len(x)), x)


# ---------------------------------------------------------------------------------------------------------

def main():
    meta = json.load(open(os.path.join(BUILD, "lines.json")))
    sfx, music, amb, vox = Bus(), Bus(), Bus(), Bus()

    w = wind()
    amb.add(w, 0, 0.32, -0.2)
    amb.add(np.roll(w, SR * 3), 0, 0.32, 0.2)

    # Music: a low D-minor drone under the standoff, taiko through the fight, a held bell after.
    music.add(drone(16.0, [73.42, 110.0, 146.83], attack=4, release=2.5, bright=700), 0.0, 0.55)
    music.add(drone(12.5, [73.42, 87.31, 110.0, 174.61], attack=1.0, release=1.5, bright=1400), 14.6, 0.45)
    beat = 60 / 132
    t = 14.8
    k = 0
    while t < 25.9:
        accent = k % 4 == 0
        music.add(taiko(62 if accent else 78), t, 0.9 if accent else 0.45, -0.15 if k % 2 else 0.15)
        if k % 8 == 6:
            music.add(taiko(90), t + beat / 2, 0.35, 0.3)
        t += beat
        k += 1
    # The charge: a roll that builds into the final pass.
    for i in range(14):
        music.add(taiko(84), 24.7 + i * 0.09, 0.25 + i * 0.04, (-1) ** i * 0.2)
    music.add(drone(8.5, [73.42, 110.0, 138.59, 220.0], attack=3.0, release=3.0, bright=1100), 26.6, 0.45)
    music.add(bell(587.33), 27.2, 0.35, 0.1)
    music.add(bell(440.0), 30.5, 0.25, -0.1)
    music.add(bell(293.66, 5.0), 33.0, 0.25, 0.0)

    # Blades.
    for i, tc in enumerate(meta["clashes"]):
        big = i == 0
        sfx.add(clang(big), tc, 0.9 if big else 0.6, rng.uniform(-0.3, 0.3))
        sfx.add(whoosh(0.28), tc - 0.22, 0.5, rng.uniform(-0.4, 0.4))
        if big:
            sfx.add(boom(2.2, 50), tc, 0.8)
    for tw, length, gain, pan in [(14.8, 1.1, 0.55, -0.4), (14.85, 1.1, 0.55, 0.4), (20.85, 0.4, 0.6, 0.0), (20.95, 0.5, 0.5, -0.3),
                                  (24.7, 0.9, 0.6, -0.3), (25.55, 0.35, 0.55, 0.2), (12.25, 0.4, 0.3, -0.5), (12.35, 0.4, 0.3, 0.5)]:
        sfx.add(whoosh(length, length < 0.6), tw, gain, pan)
    # Mech arm slams the ground; Ren lands on one knee.
    sfx.add(boom(2.6, 42), 21.0, 0.9)
    sfx.add(crunch(0.4), 21.0, 0.6)
    sfx.add(crunch(0.25), 21.5, 0.5, -0.3)
    sfx.add(crunch(0.2), 15.0, 0.3, -0.5)
    sfx.add(crunch(0.2), 15.05, 0.3, 0.5)
    # The final pass: a white-hot ring, a deep boom, then near silence.
    sfx.add(clang(True), 26.02, 1.0)
    sfx.add(boom(3.5, 38), 26.02, 1.0)
    sfx.add(whoosh(0.5), 25.8, 0.7)
    sfx.add(crunch(0.3), 29.2, 0.4, 0.4)

    # Voices, with a little mountain air (the narrator more).
    for name, who, start in meta["lines"]:
        x = read_wav(os.path.join(BUILD, "voice", name + ".wav"))
        x = x / (np.abs(x).max() + 1e-9)
        if who is None:
            x = reverb(x, 2.4, 0.28)
            vox.add(x, start, 0.85)
        else:
            x = reverb(x, 1.2, 0.14)
            vox.add(x, start, 0.95, -0.15 if who == "ren" else 0.15)

    # Duck music and wind under the voices.
    v = np.abs(vox.l) + np.abs(vox.r)
    hold = int(SR * 0.25)
    env = np.convolve(v, np.ones(hold) / hold, mode="same")
    duck = 1 - 0.55 * np.clip(env / (env.max() + 1e-9) * 6, 0, 1)
    # A beat of silence right after the final impact, before the ring and the wind come back.
    tt = t_axis(N)
    hush = np.where((tt > 26.25) & (tt < 26.9), 0.15, 1.0)
    hush = np.convolve(hush, np.ones(2400) / 2400, mode="same")
    L = (music.l * 0.55 + amb.l * 0.6) * duck * hush + sfx.l * 0.8 * np.where(tt > 26.3, hush, 1.0) + vox.l
    R = (music.r * 0.55 + amb.r * 0.6) * duck * hush + sfx.r * 0.8 * np.where(tt > 26.3, hush, 1.0) + vox.r
    # Fade in and out; soft limiter.
    fade = np.clip(tt / 1.5, 0, 1) * np.clip((DUR - tt) / 2.0, 0, 1)
    L, R = L * fade, R * fade
    peak = max(np.abs(L).max(), np.abs(R).max())
    L, R = np.tanh(L / peak * 1.3) * 0.89, np.tanh(R / peak * 1.3) * 0.89
    out = (np.stack([L, R], axis=1) * 32767).astype(np.int16)
    with wave.open(os.path.join(BUILD, "audio.wav"), "w") as f:
        f.setnchannels(2)
        f.setsampwidth(2)
        f.setframerate(SR)
        f.writeframes(out.tobytes())
    print("build/audio.wav")


if __name__ == "__main__":
    main()
