#!/usr/bin/env bash
# Avvia HaikuOS in QEMU con finestra e seriale nel terminale.
# Con 512 MB parte la scrivania vettoriale (haiku-desk); CLASSICA=1 usa 128 MB e la scrivania classica.
# Audio (scheda AC97): AUDIO=pa|alsa|sdl|pipewire per sentirlo, AUDIO_WAV=out.wav per registrarlo.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
MEM=512M
[ "${CLASSICA:-0}" = 1 ] && MEM=128M
KVM=()
[ -e /dev/kvm ] && KVM=(-enable-kvm)
SND=()
if [ -n "${AUDIO_WAV:-}" ]; then
  SND=(-audiodev "wav,id=snd0,path=$AUDIO_WAV" -device AC97,audiodev=snd0)
elif [ -n "${AUDIO:-}" ]; then
  SND=(-audiodev "$AUDIO,id=snd0" -device AC97,audiodev=snd0)
fi
qemu-system-x86_64 ${KVM[@]+"${KVM[@]}"} ${SND[@]+"${SND[@]}"} \
  -drive file=build/haikuos.img,format=raw,if=ide,index=0,media=disk \
  -m "$MEM" -device VGA,vgamem_mb=16 -no-reboot -serial stdio
