#!/usr/bin/env bash
# Rifà tests/img/*.sec con gli strumenti di Linux: dosfstools, mtools, exfatprogs, exfat-fuse,
# fdisk (sfdisk), Python con Pillow. Serve root per l'exFAT (loop device e FUSE).
# I test non ne hanno bisogno: usano i file già fatti.
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
T="$(mktemp -d)"; L=""
fine() {
  mountpoint -q "$T/m" && umount "$T/m"
  [ -n "$L" ] && losetup -d "$L"
  rm -rf "$T"
}
trap fine EXIT
export LC_ALL=C.UTF-8 TZ=UTC MTOOLS_SKIP_CHECK=1
mkdir -p "$T/f/Cartella/Sotto" "$T/m" "$HERE/img"
python3 - "$T" <<'PY'
import sys
from PIL import Image
t = sys.argv[1]
def w(n, b): open(f"{t}/{n}", "wb").write(b)
w("f/Leggimi.txt", "Ciao dalla chiavetta.\nPerché no?\n".encode())
w("f/Un nome lungo con accenti è ù.txt", b"nome lungo\n")
w("f/vuoto.txt", b"")
w("f/Cartella/conti.csv", b"voce;euro\npane;3\n")
w("f/Cartella/Sotto/fondo.txt", b"in fondo\n")
# Settore k tutto di byte k+1; l'ultimo settore non è pieno.
w("grande.bin", bytes((i // 512 + 1) & 0xFF for i in range(100003)))
w("tappo", b"\x11" * 3000)
Image.new("RGB", (64, 48), (200, 80, 40)).save(f"{t}/f/quadro.png")
PY
find "$T/f" "$T/grande.bin" -exec touch -d "2026-12-20 10:30:00" {} +

# Riempie un volume in modo che grande.bin resti a pezzi: tanti tappi, uno sì e uno no tolti.
fat() { # $1 = immagine (con @@posizione), $2 = tappi
  for k in $(seq "$2"); do mcopy -i "$1" "$T/tappo" "::t$k"; done
  for k in $(seq 1 2 "$2"); do mdel -i "$1" "::t$k"; done
  mcopy -m -i "$1" "$T/grande.bin" ::
  for k in $(seq 2 2 "$2"); do mdel -i "$1" "::t$k"; done
  mcopy -m -s -i "$1" "$T/f/"* ::
  mattrib -i "$1" +h ::vuoto.txt
}
cd "$T"
# FAT12 senza partizioni, come un dischetto.
truncate -s 1440K a.img; mkfs.vfat -F 12 -n DISCHETTO a.img >/dev/null; fat a.img 20
# FAT16 in una partizione logica (dentro una estesa).
truncate -s 12M b.img; printf 'label: dos\nstart=2048,size=2048,type=83\nstart=4096,type=5\nstart=6144,type=6\n' | sfdisk -q b.img
mkfs.vfat -F 16 -s 1 -n LOGICA --offset 6144 b.img 9216 >/dev/null; fat b.img@@3145728 40
# FAT32 nella prima partizione MBR, come quasi tutte le chiavette.
truncate -s 40M c.img; printf 'label: dos\nstart=2048,type=c\n' | sfdisk -q c.img
mkfs.vfat -F 32 -s 1 -n HAIKUUSB --offset 2048 c.img $((39 * 1024)) >/dev/null; fat c.img@@1048576 40
# exFAT in una partizione GPT, scritto dal driver FUSE.
truncate -s 12M d.img; printf 'label: gpt\nstart=2048,size=20480,type=EBD0A0A2-B9E5-4433-87C0-68B6B72699C7\n' | sfdisk -q d.img
L=$(losetup -f --show -o 1048576 --sizelimit $((20480 * 512)) d.img)
mkfs.exfat -L "Chiavetta è" -c 4K "$L" >/dev/null
mount.exfat-fuse "$L" m >/dev/null 2>&1
for k in $(seq 40); do cp tappo "m/t$k"; done; sync
rm m/t{1..40..2}; cp -p grande.bin m/; rm m/t{2..40..2}; cp -rp f/. m/
umount m
fsck.exfat -n "$L" >/dev/null; losetup -d "$L"; L=""
fsck.vfat -n a.img >/dev/null
for p in a:fat12 b:fat16 c:fat32 d:exfat; do python3 "$HERE/sec.py" pack "${p%:*}.img" "$HERE/img/${p#*:}.sec"; done
ls -l "$HERE/img"
