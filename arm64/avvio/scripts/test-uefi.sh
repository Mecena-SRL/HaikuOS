#!/usr/bin/env bash
# Il kernel ARM64 avviato da un firmware UEFI vero (EDK2) col caricatore, come su un server Arm: disco
# GPT, solo ACPI, uno o due processori, da EL1 e da EL2; poi firmware col device tree e dischi guasti.
# Servono qemu-system-aarch64, qemu-efi-aarch64, mtools, dosfstools, gdisk, python3.
set -uo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
cargo test --lib --target "$(rustc -vV | sed -n 's/^host: //p')" || exit 1
bash scripts/disco.sh || exit 1
IMG=build/haikuos-arm64-kernel.img
FW=/usr/share/qemu-efi-aarch64/QEMU_EFI.fd
fail=0

boot() { # $1 = nome, $2 = disco, poi gli argomenti di QEMU
  local name=$1 log=build/uefi-$1.log img=$2
  shift 2
  rm -f "$log"
  timeout 90 qemu-system-aarch64 "$@" -nographic -bios "$FW" -snapshot \
    -drive if=none,id=d,format=raw,file="$img" -device virtio-blk-device,drive=d > "$log" 2>&1 </dev/null &
  local pid=$!
  while kill -0 $pid 2>/dev/null && ! grep -aqE "tablet virtio-input|\[avvio\] ERRORE|fermo.?$" "$log"; do sleep 0.2; done
  sleep 0.5
  kill $pid 2>/dev/null
  wait $pid 2>/dev/null
}

check() { # $1 = nome, $2 = riga attesa (regex estesa)
  if grep -aqE "$2" "build/uefi-$1.log"; then echo "OK    $1: $2"; else echo "FALLITO $1: $2"; fail=1; fi
}

common() {
  for r in "MMU attiva" "timer con interrupt: 3 tick" "app in EL0: quote dal monolite, kernel non raggiungibile" \
    "app da file ELF in EL0" "\[cpu\] ok: organizzatore, " "\[ok\] scheduler: "; do check "$1" "$r"; done
  if grep -aqE "ERRORE|\[errore\]|\[PANIC\]|\[avviso\]" "build/uefi-$1.log"; then echo "FALLITO $1: errori nel seriale"; fail=1; fi
}

# 1. Un processore, GICv2, solo ACPI.
boot acpi "$IMG" -M virt -cpu cortex-a72 -smp 4 -m 1G
check acpi "\[avvio\] device tree ricavato da ACPI"
check acpi "core attivi: 4"
check acpi "device tree: 4 CPU, 4 con posizione da cpu-map"
common acpi

# 2. Server: due processori con thread, due nodi NUMA, GICv3, da EL2.
boot server "$IMG" -M virt,gic-version=3,virtualization=on -cpu neoverse-n1 -smp 16,sockets=2,cores=4,threads=2 -m 2G \
  -object memory-backend-ram,id=m0,size=1G -object memory-backend-ram,id=m1,size=1G \
  -numa node,nodeid=0,cpus=0-7,memdev=m0 -numa node,nodeid=1,cpus=8-15,memdev=m1
check server "\[avvio\] device tree ricavato da ACPI"
check server "avvio da EL2"
check server "GICv3 a "
check server "core attivi: 16"
check server "2 pacchetti, 16 CPU logiche, 8 core fisici, nodi NUMA 2"
check server "processore [0-3] guasto, liberato in [0-9]+ ms e thread ripresi sugli altri"
common server

# 3. Il firmware dà il device tree.
boot dt "$IMG" -M virt,acpi=off,gic-version=3 -cpu cortex-a72 -smp 2 -m 1G
check dt "\[avvio\] device tree dal firmware"
check dt "core attivi: 2"
common dt

# 4. Dischi guasti: il caricatore lo dice e torna al firmware.
bad() { # $1 = nome, $2 = file del kernel (vuoto: assente), $3 = messaggio
  local fat=build/esp-$1.img
  rm -f "$fat"
  mkfs.vfat -C "$fat" 65536 >/dev/null
  mmd -i "$fat" ::/EFI ::/EFI/BOOT ::/haikuos
  mcopy -i "$fat" target/aarch64-unknown-uefi/release/avvio.efi ::/EFI/BOOT/BOOTAA64.EFI
  [ -n "$2" ] && mcopy -i "$fat" "$2" ::/haikuos/kernel.img
  boot "$1" "$fat" -M virt -cpu cortex-a72 -m 512M
  check "$1" "\[avvio\] ERRORE: $3"
  rm -f "$fat"
}
bad assente "" "manca haikuos/kernel.img"
bad estraneo scripts/test-uefi.sh "haikuos/kernel.img non e' un'immagine ARM64"
exit $fail
