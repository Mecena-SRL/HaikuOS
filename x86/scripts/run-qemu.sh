#!/usr/bin/env bash
# Avvia HaikuOS in QEMU con finestra e seriale nel terminale.
# Audio (scheda AC97): AUDIO=pa|alsa|sdl|pipewire per sentirlo, AUDIO_WAV=out.wav per registrarlo.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
SND=()
if [ -n "${AUDIO_WAV:-}" ]; then
  SND=(-audiodev "wav,id=snd0,path=$AUDIO_WAV" -device AC97,audiodev=snd0)
elif [ -n "${AUDIO:-}" ]; then
  SND=(-audiodev "$AUDIO,id=snd0" -device AC97,audiodev=snd0)
fi
qemu-system-x86_64 ${SND[@]+"${SND[@]}"} \
  -drive file=build/haikuos.img,format=raw,if=ide,index=0,media=disk \
  -m 128M -device VGA,vgamem_mb=64 -no-reboot -serial stdio
