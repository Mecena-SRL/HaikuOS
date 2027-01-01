#!/usr/bin/env bash
# Sospensione ACPI (S3): il kernel con prova-s3 dorme, lo script lo sveglia via QMP, il kernel
# scrive "risveglio da S3", mostra di nuovo la stessa immagine, fa lavorare il secondo core, suona e registra di nuovo (Intel HDA, AC97, virtio e USB), riaccende
# la rete USB (audio e rete USB stanno dietro un hub), ricarica il firmware di una chiavetta Wi-Fi finta (addormentata a metà di una scansione) e prova a spegnersi (pc, q35).
# q35: SeaBIOS al risveglio non riaccende PMBASE dell'ICH9, quindi lo spegnimento dopo S3 non
# arriva e lo script chiude QEMU da sé. Nel primo secondo circa dopo il risveglio l'audio perde 20-40 ms, una volta
# sola; poi è regolare. «vuoti» e «orologio» contano da quando la scheda è aperta, quindi quella perdita si vede
# ancora nelle misure dopo: qui conta che le schede ripartano.
# 512 MB: con 128 il kernel ha 2 MB di heap, e le prove del suono spostano i conti di quelle dopo.
set -uo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
KERNEL_FEATURES="prova-s3 audio-test radio-test" bash scripts/build.sh >/dev/null 2>&1 || exit 1
fail=0
# Dischi NVMe e SATA con area di prova: dopo il risveglio si scrive, si rilegge e si verifica.
for d in nvme sata; do rm -f build/s3-$d.img; truncate -s 64M build/s3-$d.img; python3 scripts/blk-area.py build/s3-$d.img 2048 >/dev/null; done
# Con 12 core uno è della rete (`nic::start_core`): dopo S3 deve riprenderla.
# Un argomento ("pc 4") prova solo quella macchina.
[ $# -gt 0 ] || set -- "pc 4" "q35 4" "q35 12"
for pc in "$@"; do
  read -r m n <<<"$pc"
  # Con più CPU virtuali che core veri la misura breve della frequenza dopo il risveglio balla (anche col
  # kernel che ne usava 8): lì contano le sette riproduzioni e registrazioni da 2 s.
  # Lì lo schermo passa da virtio-gpu, che non si risveglia: deve restare la parte VGA.
  scusa="vuoti"; video="VGA,vgamem_mb=64"; [ "$n" -gt 4 ] && { scusa='vuoti\|"frequenza"'; video=virtio-vga; }
  rm -f build/s3.log build/s3.sock build/s3-w.sock
  python3 scripts/usb-radio-finta.py build/s3-w.sock wifi ../firmware/ath9k_htc/htc_9271-1.4.0.fw >build/s3-wifi.log 2>&1 & w=$!
  for _ in $(seq 50); do [ -S build/s3-w.sock ] && break; sleep 0.1; done
  timeout 120 qemu-system-x86_64 -M $m -smp $n -m 512M -display none -device $video -no-reboot \
    -drive file=build/haikuos.img,format=raw,if=none,id=b -device ide-hd,drive=b,bus=ide.0,bootindex=0 -serial file:build/s3.log \
    -drive file=build/s3-nvme.img,format=raw,if=none,id=d0,discard=unmap -device nvme,serial=s3,drive=d0 \
    -drive file=build/s3-sata.img,format=raw,if=none,id=d1,discard=unmap -device ahci,id=ah -device ide-hd,drive=d1,bus=ah.0 \
    -audiodev none,id=a,timer-period=1000 -device ich9-intel-hda -device hda-micro,audiodev=a -device AC97,audiodev=a -device virtio-sound-pci,audiodev=a \
    -device qemu-xhci,id=x -device usb-hub,bus=x.0,port=1 -device usb-audio,audiodev=a,bus=x.0,port=1.1 \
    -netdev user,id=n -device usb-net,netdev=n,bus=x.0,port=1.2 \
    -chardev socket,id=w,path=build/s3-w.sock -device usb-redir,chardev=w,bus=x.0,port=2 \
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
def cmd(c, **a):
    f.write(json.dumps({"execute": c, "arguments": a}) + "\n"); f.flush()
    while True:
        r = json.loads(f.readline())
        if "return" in r or "error" in r: return r.get("return")
def hmp(line): return cmd("human-monitor-command", **{"command-line": line}).split()[-1:]
def shot(name):
    # Anche i registri della scheda: QEMU tiene l'ultima immagine pure quando lo schermo è spento.
    cmd("screendump", filename=name)
    regs = []
    for i in (1, 2, 3, 6):
        hmp(f"o /h 0x1ce {i}"); regs += hmp("i /h 0x1cf")
    hmp("i /b 0x3da")
    return open(name, "rb").read(), regs, hmp("i /b 0x3c0")
def after(what):
    for _ in range(300):
        if what in open("build/s3.log", "rb").read().partition(b"sospensione S3")[2]: break
        time.sleep(0.1)
f.readline(); cmd("qmp_capabilities")
same = False
for _ in range(900):
    if cmd("query-status")["status"] == "suspended":
        before = shot("build/s3-prima.ppm")
        time.sleep(1); cmd("system_wakeup"); after(b"risveglio")
        same = shot("build/s3-dopo.ppm") == before and len(set(before[0][64:])) > 2
        after(b"registrati"); break
    time.sleep(0.1)
time.sleep(2)
try: cmd("quit")
except Exception: pass
os._exit(not same)
PY
  schermo=$?
  wait $q; rc=$?; kill $w 2>/dev/null
  # Ogni condizione ha un nome: se una manca si dice quale, e il registro resta.
  dopo() { sed '1,/risveglio da S3/d' build/s3.log; }
  no=""; vuole() { [ "$2" = "$3" ] || no="$no; $1 $2 invece di $3"; }
  [ $rc -ne 124 ] || no="; non finisce"
  vuole "schermo diverso" $schermo 0
  vuole "dischi verificati" "$(dopo | grep -acE '^\[blk\] (nvme|ahci)[0-9]: area di prova.*verifica ok')" 2
  vuole "registrazioni e riproduzioni" "$(dopo | grep -ac 'audio .* [0-9]\{5,\} fotogrammi')" 7
  for c in "1 [acpi] core secondari ripartiti" "1 [ok] audio dal vivo dopo S3" "1 [acpi] rete ripartita sul suo core" "1 [acpi] thread di app in corso ripresi dopo S3" \
    "2 [ok] rete USB 0525:a4a2" "1 si dorme durante una scansione" "2 radio calibrata"; do vuole "«${c#* }»" "$(grep -acF "${c#* }" build/s3.log)" "${c%% *}"; done
  for c in "2 firmware intero" "1 firmware riavviato"; do vuole "«${c#* }»" "$(grep -cF "${c#* }" build/s3-wifi.log)" "${c%% *}"; done
  ! grep -aF "[ERRORE]" build/s3.log | grep -v "$scusa" || no="$no; errori"
  if [ -z "$no" ]; then echo "OK    sospensione S3 ($m, $n core)"
  else echo "FALLITO sospensione S3 ($m, $n core)$no"; cp build/s3.log build/s3-fallito-$m-$n.log; fail=1; fi
done
bash scripts/build.sh >/dev/null 2>&1   # ripristina il kernel normale
exit $fail
