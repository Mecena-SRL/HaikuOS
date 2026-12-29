#!/usr/bin/env bash
# L'IA dentro il sistema (docs/ia-locale.md): mette il modello in un disco Kintsugi, avvia la
# scrivania in caratteri sulla seriale e chiede `ia …` dal Terminale. Uso: test-ia.sh qwen3.5-0.8b-q4.gguf
# (il file di `ia/scarica.sh`).
# Senza KVM è lentissima (processore emulato): si aspetta fino a ATTESA secondi.
set -uo pipefail
MODELLO=$(realpath "${1:?uso: test-ia.sh modello.gguf}")
cd "$(dirname "$0")/.."
scripts/build.sh >/dev/null 2>&1 || exit 1
disk=$PWD/build/ia.img
rm -rf build/ia-grandi && python3 scripts/grandi.py iso ../sistema/grandi.txt "$(dirname "$MODELLO")" build/ia-grandi || exit 1
(cd ../kintsugi && cargo run -q --release --example metti -- "$disk" 4096 \
  $(for f in ../x86/build/ia-grandi/*; do echo "$f=/sistema/grandi/${f##*/}"; done)) || exit 1
rm -f build/ia.sock build/ia.log
acc=(-cpu max); [ -w /dev/kvm ] && acc=(-enable-kvm -cpu host)
timeout "${ATTESA:-3600}" qemu-system-x86_64 -snapshot -drive file=build/haikuos.img,format=raw,if=ide,index=0,media=disk \
  -drive file="$disk",format=raw,if=ide,index=1,media=disk -m 6G -smp "${CORE:-4}" "${acc[@]}" -display none -no-reboot -vga none \
  -chardev socket,id=s0,path=build/ia.sock,server=on,wait=off,logfile=build/ia.log -serial chardev:s0 >/dev/null 2>&1 &
pid=$!
python3 - <<'P'
import os, socket, sys, threading, time, pyte
log = "build/ia.log"
def text(): return open(log, "rb").read() if os.path.exists(log) else b""
def until(s, t):
    end = time.time() + t
    while s not in text() and time.time() < end: time.sleep(1)
    return s in text()
def show(name):
    scr = pyte.Screen(80, 24); pyte.ByteStream(scr).feed(text())
    print(f"--- {name} ---"); print("\n".join(l.rstrip() for l in scr.display if l.strip()))
if not until(b"[ok] scrivania in caratteri", 900): show("avvio"); sys.exit("niente terminale")
s = socket.socket(socket.AF_UNIX); s.connect("build/ia.sock")
threading.Thread(target=lambda: [None for _ in iter(lambda: s.recv(65536), b"")], daemon=True).start()
time.sleep(5); s.sendall(b"\r"); time.sleep(10); s.sendall(b"\0"); time.sleep(5)
s.sendall(b"terminale"); time.sleep(3); s.sendall(b"\r"); time.sleep(8)
s.sendall(b"ia Qual e' la capitale d'Italia?"); time.sleep(3); s.sendall(b"\r")
# A schermo in caratteri il registro del kernel tace: si legge lo schermo. Finita = di nuovo il prompt.
def risposta():
    scr = pyte.Screen(80, 24); pyte.ByteStream(scr).feed(text())
    righe = [l.strip() for l in scr.display if l.strip()]
    q = next((i for i, l in enumerate(righe) if "% ia " in l), None)
    if q is None: return None
    dopo = righe[q + 1:]
    fine = next((i for i, l in enumerate(dopo) if l.startswith("admin@haiku")), None)
    return None if fine is None else "\n".join(dopo[:fine])
t0 = time.time(); r = None
while r is None and time.time() - t0 < 3000: time.sleep(10); r = risposta()
print("dopo", int(time.time() - t0), "s:", r); show("risposta")
sys.exit(0 if r and "Roma" in r else 1)
P
res=$?
kill $pid 2>/dev/null; wait $pid 2>/dev/null
grep -a -E "PANIC|ECCEZIONE" build/ia.log && res=1
exit $res
