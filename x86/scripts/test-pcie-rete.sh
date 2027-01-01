#!/usr/bin/env bash
# Schede di rete PCIe collegate a macchina accesa (docs/thunderbolt-usb4.md): dietro una porta con slot e una IOMMU
# (Intel, poi AMD). Una igb arriva, prende un indirizzo, scarica 2 MB, attraversa una sospensione S3, se ne va, torna allo stesso posto, se ne
# va appena accesa; poi una e1000e. Senza IOMMU la scheda resta spenta.
# Compila con la feature `usbnet-test`: poi serve build.sh per tornare all'immagine normale.
set -uo pipefail
cd "$(dirname "$0")/.."
mkdir -p build
KERNEL_FEATURES=iommu,usbnet-test bash scripts/build.sh >build/pcie-rete-build.log 2>&1 || { tail -20 build/pcie-rete-build.log; exit 1; }
python3 - <<'EOF' &
import http.server
B = (bytes(range(251)) * 8400)[:2 << 20]
class H(http.server.BaseHTTPRequestHandler):
    def do_GET(s):
        s.send_response(200); s.end_headers(); s.wfile.write(B)
    def log_message(*a): pass
http.server.ThreadingHTTPServer(("127.0.0.1", 8098), H).serve_forever()
EOF
web=$!
trap 'kill $web 2>/dev/null' EXIT
uno() { # IOMMU, nome del log
  local L=build/$2.log K=build/$2.sock; rm -f "$L" "$K"
  timeout 280 qemu-system-x86_64 -machine q35 ${1:+-device $1} -smp 2 -m 512M -snapshot -nic none \
    -global ICH9-LPC.acpi-pci-hotplug-with-bridge-support=off \
    -device pcie-root-port,id=rp1,chassis=1,slot=1 \
    -drive file=build/haikuos.img,format=raw,if=none,id=d0 -device ide-hd,drive=d0,bus=ide.0 \
    -fw_cfg name=opt/prova/rete-s3,string=1 -netdev user,id=u1 -netdev user,id=u2 \
    -display none -no-reboot -serial file:"$L" -qmp unix:"$K",server,nowait >/dev/null 2>"${L%.log}.err" &
  local pid=$!
  python3 - "$L" "$K" "${1:-}" <<'EOF'
import json, re, socket, sys, time
log, path, iommu = sys.argv[1:]
text = lambda: open(log, errors="replace").read()
def wait(pat, n=1, secs=40):
    end = time.time() + secs
    while time.time() < end:
        t = text()
        if len(re.findall(pat, t)) >= n: return True
        if "[PANIC]" in t or "[ECCEZIONE]" in t: return False
        time.sleep(0.1)
    return False
def say(ok, what): print("OK   " if ok else "FALLITO", what, flush=True)
for _ in range(100):
    try: s = socket.socket(socket.AF_UNIX); s.connect(path); break
    except OSError: time.sleep(0.1)
f = s.makefile("rw"); f.readline()
def qmp(cmd, **a):
    f.write(json.dumps({"execute": cmd, "arguments": a}) + "\n"); f.flush()
    while True:
        r = json.loads(f.readline())
        if "event" in r: continue
        if "error" in r: print("FALLITO QMP", cmd, r["error"]["desc"])
        return r.get("return")
qmp("qmp_capabilities")
say(wait("framebuffer VBE con desktop", secs=120), "scrivania")
time.sleep(2)
add = lambda drv, net: qmp("device_add", driver=drv, id="n", bus="rp1", netdev=net, mac="52:54:00:00:00:" + ("01" if drv == "igb" else "02"))
add("igb", "u1")
if not iommu:
    say(wait("BLOCCATO, senza IOMMU sicura"), "senza IOMMU la scheda resta spenta")
    say(not re.search("rete esterna|prova igb", text()), "senza IOMMU nessun driver")
    sys.exit()
good = "prova {} posto [0-9]: 2097152 byte giusti"
say(wait("rete esterna .*: igb nella sua finestra"), "igb accesa nella sua finestra")
say(wait(good.format("igb")), "igb: indirizzo e 2 MB")
# Il kernel dorme dopo il primo scaricamento, con la scheda collegata.
for _ in range(200):
    if qmp("query-status")["status"] == "suspended": time.sleep(1); qmp("system_wakeup"); break
    time.sleep(0.1)
say(wait("risveglio da S3") and wait(good.format("igb"), 2), "igb dopo la sospensione: indirizzo e 2 MB")
qmp("device_del", id="n")
say(wait("driver fermo, finestre revocate 1", 2) and wait("slot vuoto"), "igb tolta, finestra revocata")
time.sleep(1)
add("igb", "u1")
say(wait(good.format("igb"), 3), "igb ricollegata: indirizzo e 2 MB")
say(len(set(re.findall("prova igb posto ([0-9])", text()))) == 1, "igb ricollegata: stesso posto nel registro")
# Via appena accesa, mentre chiede un indirizzo.
qmp("device_del", id="n")
wait("slot vuoto", 2); time.sleep(1)
add("igb", "u1")
say(wait("rete esterna", 4), "igb: ancora una volta")
qmp("device_del", id="n")
say(wait("slot vuoto", 3), "igb tolta appena accesa")
time.sleep(1)
add("e1000e", "u2")
say(wait(good.format("e1000e")), "e1000e: indirizzo e 2 MB")
qmp("device_del", id="n")
say(wait("slot vuoto", 4), "e1000e tolta")
time.sleep(3)
say(not re.search("PANIC|ECCEZIONE|ERRORE\\]|ancora in uso|guasto", text()), "nessun errore, nessun accesso fuori dalla finestra")
EOF
  kill $pid 2>/dev/null; wait $pid 2>/dev/null
}
for s in "intel-iommu pcie-rete" "amd-iommu pcie-rete-amd" " pcie-rete-senza"; do
  IFS=' ' read -r a b <<<"$s"; [ -z "$b" ] && { b=$a; a=; }
  uno "$a" "$b" >build/$b.esito 2>&1 &
  pids="${pids:-} $!"
done
wait $pids
fail=0
for b in pcie-rete pcie-rete-amd pcie-rete-senza; do
  echo "--- $b"; cat build/$b.esito; grep -aE "hotplug|rete esterna|prova (igb|e1000e)|corazza|DHCP" build/$b.log | tail -25
  grep -q "^OK" build/$b.esito && ! grep -qE "FALLITO|Traceback" build/$b.esito || fail=1
done
exit $fail
