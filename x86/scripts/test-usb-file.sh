#!/usr/bin/env bash
# File delle chiavette USB nella scrivania (docs/atomic-protocols.md, §8), in QEMU.
# Quattro chiavette scritte da strumenti veri (fatfs/tests/make-images.sh): FAT12 senza partizioni,
# FAT16 in una partizione logica, FAT32 in MBR, exFAT in GPT; NTFS (mkntfs, ntfscp) ed ext4 (mke2fs -d). Dopo l'accesso si apre conti.csv
# dalla ricerca, poi si stacca la FAT32 e se ne collega un'altra a macchina accesa.
# Compila con la feature `usb-test`, poi rimette l'immagine normale.
set -uo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
KERNEL_FEATURES=usb-test bash scripts/build.sh >/dev/null 2>&1 || { echo "FALLITO build"; exit 1; }
F=build/usb-file.log
rm -f $F build/qmp-file.sock build/usb-file-*.ppm
CHIAVETTE=()
for k in fat12 fat16 fat32 exfat; do
  python3 ../fatfs/tests/sec.py unpack ../fatfs/tests/img/$k.sec build/usb-$k.img
  CHIAVETTE+=(-drive "file=build/usb-$k.img,format=raw,if=none,id=$k" -device "usb-storage,bus=xhci.0,drive=$k,id=u$k")
done
printf 'da un altro sistema\n' >build/altro.txt
rm -rf build/usb-ext && mkdir -p build/usb-ext/Foto && cp build/altro.txt build/usb-ext/Foto/
truncate -s 0 build/usb-ntfs.img build/usb-ext4.img && truncate -s 32M build/usb-ntfs.img build/usb-ext4.img
mkntfs -Fq -L WINDOWS build/usb-ntfs.img >/dev/null && ntfscp -fq build/usb-ntfs.img build/altro.txt altro.txt || { echo "FALLITO mkntfs"; exit 1; }
mke2fs -qF -t ext4 -L LINUX -d build/usb-ext build/usb-ext4.img || { echo "FALLITO mke2fs"; exit 1; }
truncate -s 0 build/usb-btrfs.img build/usb-hfs.img && truncate -s 128M build/usb-btrfs.img && truncate -s 32M build/usb-hfs.img
mkfs.btrfs -q -L BTR -r build/usb-ext build/usb-btrfs.img >/dev/null || { echo "FALLITO mkfs.btrfs"; exit 1; }
mkfs.hfsplus -v MELA build/usb-hfs.img >/dev/null || { echo "FALLITO mkfs.hfsplus"; exit 1; }
for k in ntfs ext4 btrfs hfs; do
  CHIAVETTE+=(-drive "file=build/usb-$k.img,format=raw,if=none,id=$k" -device "usb-storage,bus=xhci.0,drive=$k,id=u$k")
done
# Su exFAT, NTFS, ext4 e HFS+ il servizio scrive un file; le altre restano identiche.
sha256sum build/usb-{fat12,fat16,fat32,btrfs}.img >build/usb-file.sha
cp build/usb-fat32.img build/usb-dopo.img

timeout 400 qemu-system-x86_64 -smp 4 -m 512M -display none -device VGA,vgamem_mb=64 -no-reboot -nic none \
  -drive file=build/haikuos.img,format=raw,if=ide,index=0,media=disk,snapshot=on \
  -device qemu-xhci,id=xhci,p2=12,p3=12 "${CHIAVETTE[@]}" \
  -drive file=build/usb-dopo.img,format=raw,if=none,id=dopo \
  -serial file:$F -qmp unix:build/qmp-file.sock,server,nowait &
QEMU_PID=$!
for _ in $(seq 1 360); do
  grep -qF -e "[desk] scrivania pronta" -e "[PANIC]" -e "[ECCEZIONE]" $F 2>/dev/null && break
  sleep 0.5
done
python3 - build/qmp-file.sock $F <<'EOF'
import json, os, socket, sys, time
s = socket.socket(socket.AF_UNIX); s.connect(sys.argv[1])
f = s.makefile("rw"); f.readline()
def cmd(c, **a):
    f.write(json.dumps({"execute": c, "arguments": a}) + "\n"); f.flush()
    while True:
        r = json.loads(f.readline())
        if "return" in r or "error" in r:
            return r
def key(k):
    cmd("send-key", keys=[{"type": "qcode", "data": k}]); time.sleep(0.4)
def shot(n):
    cmd("screendump", filename=os.path.abspath(f"build/usb-file-{n}.ppm"))
def wait(t, n=1):
    end = time.time() + 60
    while open(sys.argv[2], errors="replace").read().count(t) < n and time.time() < end:
        time.sleep(0.05)
cmd("qmp_capabilities")
time.sleep(1); key("ret")  # accesso
wait("[usb] copia al primo MB")
cmd("device_del", id="uext4")  # staccata a metà copia
wait("[usb] staccata la chiavetta LINUX")
wait("[usb] chiavetta ", 8); time.sleep(2)
shot("arrivo")
key("meta_l")
for c in "conti": key(c)
time.sleep(2); shot("cerca")
key("down"); key("ret")  # il primo risultato è un'app, il secondo il file
wait("[usb] aperto dalla scrivania conti.csv"); time.sleep(3)
shot("aperto")
key("meta_l")
for c in "file": key(c)
time.sleep(2); key("ret"); time.sleep(4)
shot("file")
cmd("device_del", id="ufat32")
wait("[usb] staccata la chiavetta"); time.sleep(3)
shot("staccata")
print(cmd("device_add", driver="usb-storage", bus="xhci.0", drive="dopo", id="udopo"))
wait("[usb] chiavetta HAIKUUSB", 2); time.sleep(3)
shot("ricollegata")
EOF
kill "$QEMU_PID" 2>/dev/null
wait "$QEMU_PID" 2>/dev/null

grep -aE "^\[usb\] (volume|chiavetta|staccat|aperto|letto|non letto|scrittura|da File|copia|errore|Espelli|espulsa)|PANIC|ECCEZIONE" $F
echo "--- verifica ---"
fail=0
check() { # $1 = riga attesa, $2 = volte almeno
  if [ "$(grep -acF -- "$1" $F)" -ge "${2:-1}" ]; then echo "OK    $1"; else echo "FALLITO $1 (volte: ${2:-1})"; fail=1; fi
}
check "[usb] volume DISCHETTO (FAT12, 1 MB) in sola lettura"
check "[usb] volume LOGICA (FAT16, 9 MB) in sola lettura"
check "[usb] volume HAIKUUSB (FAT32, 39 MB) in sola lettura"
check "[usb] volume Chiavetta è (exFAT, 10 MB) in sola lettura"
check "[usb] volume WINDOWS (NTFS, 31 MB) in sola lettura"
check "[usb] volume LINUX (ext4, 32 MB) in sola lettura"
check "[usb] volume BTR (Btrfs, 128 MB) in sola lettura"
check "[usb] volume MELA (HFS+, 32 MB) in sola lettura"
check "[usb] letto altro.txt byte 20 somma" 3
check "[usb] chiavetta DISCHETTO: 6 file e 2 cartelle"
check "[usb] chiavetta Chiavetta è: 7 file e 2 cartelle"
check "[usb] aperto dalla scrivania conti.csv: Ok(17) byte"
check "[usb] staccata la chiavetta HAIKUUSB"
check "[usb] chiavetta HAIKUUSB: 6 file e 2 cartelle" 2
# Le somme attese si calcolano qui, dal contenuto che i file devono avere: 4 chiavette più quella nuova.
while read -r riga; do check "$riga" 5; done < <(python3 - <<'EOF'
def fnv(b):
    h = 0x811C9DC5
    for x in b: h = (h ^ x) * 0x01000193 & 0xFFFFFFFF
    return h
for n, b in [("Leggimi.txt", "Ciao dalla chiavetta.\nPerché no?\n".encode()),
             ("Un nome lungo con accenti è ù.txt", b"nome lungo\n"),
             ("fondo.txt", b"in fondo\n"),
             ("grande.bin", bytes((i // 512 + 1) & 255 for i in range(100003)))]:
    print(f"[usb] letto {n} byte {len(b)} somma {fnv(b):08x}")
EOF
)
for v in "Chiavetta è" WINDOWS LINUX MELA; do check "[usb] scrittura $v: fatta"; done
check "[usb] scrittura BTR: rifiutata"
for v in "Chiavetta è" WINDOWS LINUX MELA; do check "[usb] da File $v: fatto"; done
check "[usb] copia in corso: avviata"
check "[usb] Espelli: fatto"
check "[usb] espulsa la chiavetta Chiavetta è"
check "[usb] errore: La chiavetta è stata staccata o non risponde"
check "[usb] staccata la chiavetta LINUX"
python3 -c 'import sys; sys.stdout.buffer.write(bytes((i // 512 + 1) & 255 for i in range(100000)))' >build/scritto.bin
ok() { if "${@:2}" >/dev/null 2>&1; then echo "OK    $1"; else echo "FALLITO $1"; fail=1; fi; }
# exFAT sta in GPT: fsck vuole la sola partizione.
python3 -c 'import struct; d=open("build/usb-exfat.img","rb").read(); a,b=struct.unpack_from("<QQ",d,1056); open("build/usb-p.img","wb").write(d[a*512:(b+1)*512])'
ok "exFAT sano" fsck.exfat -n build/usb-p.img
ok "NTFS sano e uguale" sh -c 'ntfsfix -n build/usb-ntfs.img && ntfscat build/usb-ntfs.img scritto.bin | cmp - build/scritto.bin'
# Staccata a metà: si ripara il solo registro (come farebbe Linux), poi dev'essere sana, col resto intero.
cp build/usb-ext4.img build/usb-r.img; e2fsck -p build/usb-r.img >/dev/null 2>&1
ok "ext4 sano dopo lo stacco, file di prima uguali" sh -c 'e2fsck -fn build/usb-r.img && debugfs -R "cat /scritto.bin" build/usb-r.img | cmp - build/scritto.bin'
ok "della copia interrotta non resta niente" sh -c '! debugfs -R "stat /grossa.txt" build/usb-r.img 2>&1 | grep -q Inode:'
printf 'copiato da File\n' >build/nota.txt
ok "cartella rinominata e file copiato (ext4)" sh -c 'debugfs -R "cat \"/Foto 2/nota.txt\"" build/usb-r.img | cmp - build/nota.txt'
ok "cartella rinominata e file copiato (NTFS)" sh -c 'ntfscat build/usb-ntfs.img "Foto 2/nota.txt" | cmp - build/nota.txt && ! ntfscat build/usb-ntfs.img via.txt' 
ok "HFS+ sano" fsck.hfsplus -fn build/usb-hfs.img
if sha256sum --quiet -c build/usb-file.sha; then echo "OK    chiavette non modificate"; else echo "FALLITO chiavette modificate"; fail=1; fi
if grep -aqE "PANIC|ECCEZIONE" $F; then echo "FALLITO panico"; fail=1; fi
# Immagine normale per gli altri test.
bash scripts/build.sh >/dev/null 2>&1
exit $fail
