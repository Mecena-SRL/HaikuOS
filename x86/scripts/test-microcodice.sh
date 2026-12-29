#!/usr/bin/env bash
# Microcodice (docs/microcode.md) in QEMU: kernel `prova-microcodice` da GRUB con l'archivio vero. Il percorso è
# quello di un PC: modulo, scelta, copia, scrittura del registro. QEMU però non cambia revisione, quindi qui
# su Intel deve dire «rifiutato» e andare avanti, e su AMD il kernel di prova finge che sia andata; che la CPU accetti si vede solo su un PC vero.
# Uso: test-microcodice.sh [--no-build]. Requisiti: quelli di mkiso.sh, più ovmf per l'avvio UEFI.
set -uo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
D=build/ucode; rm -rf "$D"; mkdir -p "$D/iso/boot/grub"
[ "${1:-}" = --no-build ] || KERNEL_FEATURES=prova-microcodice bash scripts/build.sh >build/ucode-build.log 2>&1 || { echo "FALLITO build"; tail -5 build/ucode-build.log; exit 1; }
nasm -f elf32 boot/loader.asm -o "$D/loader.o" && ld -m elf_i386 -Ttext 0x4400000 -e _start -o "$D/iso/boot/loader.elf" "$D/loader.o" || exit 1
cp build/kernel.bin "$D/iso/boot/"
tar --format=ustar -cf "$D/iso/boot/ucode.tar" -C ../firmware --exclude='*.md' microcode
tar --format=ustar -cf "$D/iso/boot/nvfw.tar" -C ../firmware --exclude='*.md' ath9k_htc amdgpu bluetooth nvidia sof
cat > "$D/iso/boot/grub/grub.cfg" <<'CFG'
insmod all_video
set timeout=0
serial --unit=0 --speed=115200
menuentry x {
    multiboot2 /boot/loader.elf
    module2 /boot/kernel.bin kernel
    module2 /boot/nvfw.tar nvfw
    module2 /boot/ucode.tar ucod
    boot
}
CFG
grub-mkrescue -o "$D/t.iso" "$D/iso" >/dev/null 2>&1 || { echo "FALLITO ISO"; exit 1; }
run() { # nome, poi argomenti di QEMU
    local n=$1; shift
    timeout 55 qemu-system-x86_64 -m 512M -smp 2 -display none -no-reboot -cdrom "$D/t.iso" -serial "file:$D/$n.log" "$@" >/dev/null 2>&1
}
fail=0
ok() { if grep -qa -- "$2" "$D/$1.log"; then echo "OK    $1: $2"; else echo "FALLITO $1: $2"; fail=1; fi; }
cp /usr/share/OVMF/OVMF_VARS_4M.fd "$D/vars.fd"
# ucode-rev: per Intel la revisione sta nella metà alta del registro.
run intel -cpu Icelake-Server,model=106,stepping=6,ucode-rev=0x0d00010000000000 &
run milan -cpu EPYC-Milan,ucode-rev=0x0a001173 &
# UEFI: GRUB mette i moduli altrove, il kernel copre il posto degli altri e il loader deve farli passare da una zona libera.
run nuovo -cpu EPYC-Milan,ucode-rev=0x0a0011e1 -machine q35 -drive if=pflash,format=raw,readonly=on,file=/usr/share/OVMF/OVMF_CODE_4M.fd -drive "if=pflash,format=raw,file=$D/vars.fd" &
wait
cat "$D"/*.log | grep -qa "ECCEZIONE\|PANIC" && { echo "FALLITO: eccezione"; fail=1; }
for n in intel milan nuovo; do
    ok $n "microcodice: rifiuto della CPU gestito"
    ok $n "core attivi: 2"
    ok $n "HaikuOS 0.1"
done
ok intel "rifiutato il passaggio da 0x000000000d000100 a 0x000000000d000421"
ok milan "microcodice: da 0x000000000a001173 a 0x000000000a0011d5"
ok milan "aggiornato su tutti i core"
ok nuovo "microcodice: 0x000000000a0011e1, niente di più nuovo"
exit $fail
