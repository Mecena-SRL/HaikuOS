#!/usr/bin/env bash
# Compila stage1, stage2 e kernel, poi crea build/haikuos.img.
# Requisiti: rustup (il resto di Rust lo scarica da sé), nasm, binutils (objcopy), python3.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
mkdir -p build

# Bersaglio nostro, con `core` compilato insieme al kernel (kernel/.cargo/config.toml).
(cd kernel && HAIKU_PACCO="$ROOT/build/sistema.pak" RUSTC_BOOTSTRAP=1 cargo build --release ${KERNEL_FEATURES:+--features "$KERNEL_FEATURES"})
nasm -f bin boot/stage1.asm -o build/stage1.bin
nasm -f bin boot/stage2.asm -o build/stage2.bin
ELF=kernel/target/x86_64-haikuos/release/haiku-kernel
objcopy -O binary "$ELF" build/kernel.nudo
# Il pacco dei file grandi (sistema/) va in coda al kernel, da `__pak`: pacco, lunghezza, 'PAKT'.
indirizzo() { echo $((16#$(nm "$ELF" | awk -v s="$1" '$3 == s {print $1}'))); }
truncate -s $(($(indirizzo __pak) - 0x100000)) build/kernel.nudo
python3 -c 'import sys,struct; p=open(sys.argv[1],"rb").read(); sys.stdout.buffer.write(p+struct.pack("<I4s",len(p),b"PAKT"))' build/sistema.pak > build/kernel.coda
cat build/kernel.nudo build/kernel.coda > build/kernel.bin
# Dopo l'avvio il pacco sta sopra lo stack, sotto il loader (68 MB).
[ $(($(indirizzo __stack_top) + $(stat -c %s build/sistema.pak))) -le $((0x4400000 - 4096)) ] \
    || { echo "kernel e pacco superano i 68 MB"; exit 1; }
python3 scripts/mkimage.py build/stage1.bin build/stage2.bin build/kernel.bin build/haikuos.img
