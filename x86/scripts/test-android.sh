#!/usr/bin/env bash
# Il motore Java di Android (ART) nel kernel vero, in QEMU (docs/android.md). L'immagine non sta nel repo: la dà chi prova.
# Uso: test-android.sh system.img   (LineageOS 20 di Waydroid, x86_64). Senza KVM ci mettono minuti.
set -uo pipefail
cd "$(dirname "$0")/.."
img=$(realpath "$1")
KERNEL_FEATURES=android-test bash scripts/build.sh > build/android-build.log 2>&1 || { tail -20 build/android-build.log; echo "FALLITO build"; exit 1; }
cp build/haikuos.img build/android.img
log=build/android.log; rm -f $log
kvm=(); [ -w /dev/kvm ] && kvm=(-enable-kvm)
timeout "${2:-900}" qemu-system-x86_64 -snapshot "${kvm[@]}" -drive file=build/android.img,format=raw,if=ide -m 4096M -cpu "${CPU:-max}" -smp 4 \
  -drive file="$img",format=raw,if=none,id=a -device nvme,drive=a,serial=android -display none -no-reboot -serial file:$log >/dev/null 2>&1 &
pid=$!
for _ in $(seq 1 1800); do grep -qF -e "[android] fine" -e "[ERRORE] Android" -e "[PANIC]" -e "[ECCEZIONE]" $log 2>/dev/null && break; kill -0 $pid 2>/dev/null || break; sleep 0.5; done
kill $pid 2>/dev/null; wait $pid 2>/dev/null
grep -E -A0 "Ciao da|\[android\]|Android|PANIC|ECCEZIONE" $log; grep -qF "Ciao da Java su Android, somma 5050" $log
