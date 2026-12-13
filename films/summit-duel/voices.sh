#!/bin/sh
# Temp voices for the summit duel with Piper (offline neural TTS, MIT). Downloads Piper and three voices
# from Piper's GitHub releases into ./build/piper the first time, then writes build/voice/*.wav.
set -e
cd "$(dirname "$0")"
P=build/piper
R=https://github.com/rhasspy/piper/releases/download
mkdir -p "$P" build/voice
if [ ! -x "$P/piper/piper" ]; then
  curl -fsSL "$R/2023.11.14-2/piper_linux_x86_64.tar.gz" | tar xz -C "$P"
  for v in en-us-ryan-high en-us-libritts-high; do curl -fsSL "$R/v0.0.2/voice-$v.tar.gz" | tar xz -C "$P"; done
fi
say() { echo "$3" | "$P/piper/piper" -m "$P/$1" $2 -f "build/voice/$4" 2>/dev/null; }
# Narrator: Ryan. Ren: LibriTTS speaker 207. Seed: LibriTTS speaker 529.
say en-us-ryan-high.onnx "--length_scale 1.18 --sentence_silence 0.5" "Above the clouds, where even the wind forgets its name... two blades remember." vo1.wav
say en-us-libritts-high.onnx "-s 207 --length_scale 1.1" "You climbed all this way... for a summit?" ren1.wav
say en-us-libritts-high.onnx "-s 529 --length_scale 1.05" "No. For the one who stands on it." seed1.wav
say en-us-libritts-high.onnx "-s 207 --length_scale 1.15" "Heh. Not bad." ren2.wav
say en-us-ryan-high.onnx "--length_scale 1.2 --sentence_silence 0.45" "One summit. Two paths. And the wind takes no side." vo2.wav
echo build/voice
