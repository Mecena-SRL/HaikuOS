#!/usr/bin/env bash
# Sospensione ACPI (S3): il kernel con prova-s3 dorme, lo script lo sveglia via QMP, il kernel
# scrive "risveglio da S3", fa lavorare il secondo core e prova a spegnersi (pc, q35).
# q35: SeaBIOS al risveglio non riaccende PMBASE dell'ICH9, quindi lo spegnimento dopo S3 non
# arriva e lo script chiude QEMU da sé.
set -uo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
KERNEL_FEATURES=prova-s3 bash scripts/build.sh >/dev/null 2>&1 || exit 1
fail=0
for m in pc q35; do
  rm -f build/s3.log build/s3.sock
  timeout 120 qemu-system-x86_64 -M $m -smp 2 -m 128M -display none -device VGA,vgamem_mb=64 -no-reboot \
    -drive file=build/haikuos.img,format=raw,index=0,media=disk -serial file:build/s3.log \
    -qmp unix:build/s3.sock,server=on,wait=off &
  q=$!
  # Aspetta lo stato "suspended", poi system_wakeup.
  python3 - build/s3.sock <<'PY'
import json, os, socket, sys, time
for _ in range(600):
    try:
        s = socket.socket(socket.AF_UNIX); s.connect(sys.argv[1]); break
    except OSError: time.sleep(0.1)
f = s.makefile("rw")
def cmd(c):
    f.write(json.dumps({"execute": c}) + "\n"); f.flush()
    while True:
        r = json.loads(f.readline())
        if "return" in r or "error" in r: return r.get("return")
f.readline(); cmd("qmp_capabilities")
for _ in range(900):
    if cmd("query-status")["status"] == "suspended":
        time.sleep(1); cmd("system_wakeup"); break
    time.sleep(0.1)
for _ in range(300):
    if b"dopo S3" in open("build/s3.log", "rb").read(): break
    time.sleep(0.1)
time.sleep(2)
try: cmd("quit")
except Exception: pass
os._exit(0)
PY
  wait $q; rc=$?
  if [ $rc -ne 124 ] && grep -qaF "[acpi] core secondari ripartiti" build/s3.log && grep -qaF "[acpi] thread di app in corso ripresi dopo S3" build/s3.log && ! grep -qaF "[ERRORE]" build/s3.log
  then echo "OK    sospensione S3 ($m)"; else echo "FALLITO sospensione S3 ($m, uscita $rc)"; tail -5 build/s3.log; fail=1; fi
done
bash scripts/build.sh >/dev/null 2>&1   # ripristina il kernel normale
exit $fail
