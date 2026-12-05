#!/usr/bin/env bash
# Build first: KERNEL_FEATURES=virgl-resize-test bash x86/scripts/build.sh
# Without a display try SDL offscreen; set display options with VIRGL_DISPLAY
# and pass any remaining arguments directly to QEMU.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
IMG="$ROOT/build/haikuos.img"
SERIAL="$ROOT/build/virgl_resize.serial"
QLOG="$ROOT/build/virgl_resize.qemu"
TIME_LIMIT=${BOOT_TIMEOUT:-180}
QEMU=${QEMU_BIN:-qemu-system-x86_64}

if [[ ! -s "$IMG" ]]; then
    echo "Missing image: KERNEL_FEATURES=virgl-resize-test bash x86/scripts/build.sh" >&2
    exit 1
fi

if [[ -z ${DISPLAY:-} && -z ${WAYLAND_DISPLAY:-} ]]; then
    export SDL_VIDEODRIVER="${SDL_VIDEODRIVER:-offscreen}"
    default_display=sdl,gl=on
else
    default_display=gtk,gl=on
fi
rm -f -- "$SERIAL" "$QLOG"
timeout "$TIME_LIMIT" "$QEMU" -machine q35 -m 512M -snapshot -no-reboot \
    -drive "file=$IMG,format=raw,if=ide,index=0,media=disk" -nic none \
    -vga none -device virtio-vga-gl -display "${VIRGL_DISPLAY:-$default_display}" \
    -serial "file:$SERIAL" "$@" >"$QLOG" 2>&1 &
pid=$!
trap 'kill "$pid" 2>/dev/null || true; wait "$pid" 2>/dev/null || true' EXIT

success='^\[ok\] resize virgl: 5063 pixel uguali alla CPU, due fasce; CPU ns [0-9]+, virgl ns \(staging incluso\) [0-9]+[[:space:]]*$'
while kill -0 "$pid" 2>/dev/null; do
    if grep -E "$success" "$SERIAL" 2>/dev/null &&
       grep -F "[ok] fp32 virgl: 67 pixel RGBA uguali alla CPU" "$SERIAL"; then
        exit 0
    fi
    if grep -Eq '\[resize\] FALLO|\[vgpu\] (resize|fp32).*errore|\[fp32\] FALLO|\[PANIC\]|\[ECCEZIONE\]' "$SERIAL" 2>/dev/null; then
        break
    fi
    sleep 0.25
done

printf 'No successful virgl comparison. Serial log: %s\nQEMU log: %s\n' "$SERIAL" "$QLOG" >&2
if [[ -e "$SERIAL" ]]; then tail -30 "$SERIAL" >&2; fi
tail -15 "$QLOG" >&2
exit 1
