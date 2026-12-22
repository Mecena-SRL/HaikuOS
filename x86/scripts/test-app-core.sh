#!/usr/bin/env bash
# App isolate della scrivania affidate all'organizzatore della CPU (docs/cpu-microkernel.md): Calcolatrice,
# Orologio e Foto aperte insieme su due processori e su un core solo. Con più core nessuna gira su quello di
# avvio; rispondono ai tasti (build/ac-<nome>.png: la Calcolatrice mostra 42), si chiudono e i core tornano.
# Richiede build/haikuos.img (scripts/build.sh). Circa un minuto.
set -uo pipefail
cd "$(dirname "$0")/.."
B=build
fail=0
boot() { # nome, opzioni di QEMU
  local n=$1; shift
  rm -f $B/ac-$n.*
  timeout 170 qemu-system-x86_64 "$@" -snapshot -drive file=$B/haikuos.img,format=raw,if=ide,index=0 -m 512M -display none \
    -no-reboot -serial file:$B/ac-$n.log -qmp unix:$B/ac-$n.sock,server,nowait -vga none \
    -device virtio-gpu-pci,id=vgpu,xres=1280,yres=800 >/dev/null 2>&1 &
  local pid=$!
  python3 - $B/ac-$n <<'P'
import json, os, re, socket, sys, time
base = sys.argv[1]
log = lambda: open(base + ".log", "rb").read().decode(errors="replace") if os.path.exists(base + ".log") else ""
def wait(pat, s=90, n=1):
    for _ in range(s * 5):
        if len(re.findall(pat, log())) >= n or "[PANIC]" in log(): return
        time.sleep(0.2)
wait("scrivania pronta")
s = socket.socket(socket.AF_UNIX); s.connect(base + ".sock"); f = s.makefile("rw"); f.readline()
def cmd(c, a=None):
    f.write(json.dumps({"execute": c, **({"arguments": a} if a else {})}) + "\n"); f.flush()
    while "return" not in (r := json.loads(f.readline())) and "error" not in r: pass
def keys(*k): cmd("send-key", {"keys": [{"type": "qcode", "data": x} for x in k]}); time.sleep(0.25)
cmd("qmp_capabilities")
keys("ret"); wait("accesso:", 20); time.sleep(2)
def apri(app):
    keys("meta_l"); time.sleep(0.5); [keys(c) for c in app]; keys("ret")
apri("orologio"); wait(r"\[iso\] Orologio", 20)
apri("foto"); time.sleep(2); keys("ret"); wait(r"\[iso\] Foto", 20)
apri("calcolatrice"); wait(r"\[iso\] Calcolatrice", 20); time.sleep(1)
[keys(c) for c in ("4", "0")]; keys("kp_add"); keys("2"); keys("ret"); time.sleep(1.5)
cmd("screendump", {"filename": base + ".ppm", "device": "vgpu"})
for i in range(1, 4):
    keys("alt", "f4"); wait("app isolata chiusa", 1 if i < 3 else 20, i + 1) # l'ultima dopo il tempo di «Annulla»
P
  kill $pid 2>/dev/null; wait $pid 2>/dev/null
  python3 -c "import sys; from PIL import Image; Image.open(sys.argv[1]+'.ppm').save(sys.argv[1]+'.png')" $B/ac-$n
}
boot due -cpu EPYC-Genoa -smp 8,sockets=2,cores=4 &
boot uno -smp 1 &
wait
for n in due uno; do
  [ $n = due ] && c='[1-9]' || c=0
  for a in Orologio Foto Calcolatrice; do
    if grep -qaE "^\[iso\] $a.*: core $c, processore" $B/ac-$n.log; then echo "OK    $n: $a, core $c"; else echo "FALLITO $n: $a, core $c"; fail=1; fi
  done
  if [ "$(grep -ac '^\[iso\] app isolata chiusa' $B/ac-$n.log)" = 4 ]; then echo "OK    $n: chiuse"; else echo "FALLITO $n: chiusura"; fail=1; fi
  if grep -aE "ERRORE.*(isolata|organizz)|sandbox\] app fermata.*rip|ECCEZIONE|PANIC" <(sed -n '/scrivania pronta/,$p' $B/ac-$n.log); then echo "FALLITO $n: errori"; fail=1; fi
done
exit $fail
