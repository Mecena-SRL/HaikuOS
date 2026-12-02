#!/usr/bin/env bash
# Avvia HaikuOS in QEMU headless, salva seriale e screenshot, verifica le righe attese.
set -uo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
cp build/haikuos.img build/sata.img
# Disco dati Kintsugi (ATA primario slave): si conserva tra un test e l'altro.
[ -f build/kintsugi.img ] || truncate -s 64M build/kintsugi.img
rm -f build/serial.log build/screen.ppm build/qmp.sock

timeout 120 qemu-system-x86_64 -smp 4 \
  -drive file=build/haikuos.img,format=raw,if=ide,index=0,media=disk -drive file=build/kintsugi.img,format=raw,if=ide,index=1,media=disk -device ahci,id=ahci0 -drive file=build/sata.img,format=raw,if=none,id=sata0 -device ide-hd,drive=sata0,bus=ahci0.0 \
  -m 128M -display none -device VGA,vgamem_mb=64 -no-reboot \
  -serial file:build/serial.log \
  -qmp unix:build/qmp.sock,server,nowait &
QEMU_PID=$!

# Attende la fine dell'avvio (riga del desktop o del ripiego a testo) invece di un tempo fisso:
# senza KVM la calibrazione del profilo macchina può superare di molto i 4 secondi di prima.
for _ in $(seq 1 180); do
  grep -qF -e "[ok] framebuffer VBE con desktop" -e "Sistema fermo" -e "[ECCEZIONE]" -e "[PANIC]" build/serial.log 2>/dev/null && break
  sleep 0.5
done
sleep 1
python3 - <<'EOF'
import json, socket, time
s = socket.socket(socket.AF_UNIX); s.connect("build/qmp.sock")
f = s.makefile("rw")
f.readline()  # saluto QMP
for cmd in ({"execute": "qmp_capabilities"},
            {"execute": "screendump", "arguments": {"filename": "build/screen.ppm"}}):
    f.write(json.dumps(cmd) + "\n"); f.flush(); f.readline()
EOF
kill "$QEMU_PID" 2>/dev/null
wait "$QEMU_PID" 2>/dev/null

echo "--- seriale ---"
cat build/serial.log
echo "--- verifica ---"
fail=0
<<<<<<< Updated upstream
for pat in "[ok] IDT" "[ok] microkernel: 6 attivi" "[ok] canale mk: code condivise, guasti, watchdog" "[ok] core attivi: 4" "[ok] core secondari: GDT, TSS e IDT propri" "[ok] heap e pagine fisiche: allocazioni da tutti i core insieme" "[ok] scheduler: 3 core pesanti" "[ok] monolite: quote, riserva 10%, revoca" "[ok] sandbox app: minimo, crescita, riserva, revoca" "[ok] app in ring 3: quote dal monolite, kernel non raggiungibile, guasti isolati" "[ok] app a piu' thread in ring 3: " "[ok] prelazione: 2 app infinite a turni sul core 0" "[ok] prelazione tra core: app fermata sul core 1" "[ok] quote elastiche: app su 3 core, ristretta a 1, riallargata a 3" "[ok] monolite dall'uso: 3 core concessi, l'app ne usa 1" "HaikuOS 0.1" "firma 0x55AA presente" "file system HAIKUFS1 letto" "Benvenuto in HaikuOS" "PCI: " "AHCI: " "[profilo] impronta" "[profilo] isa x86-64-" "[profilo] autotest blit" "[profilo] intento interattivo" "[ok] Kintsugi: pool"; do
=======
for pat in "[ok] IDT" "[ok] microkernel: 6 attivi" "[ok] canale mk: code condivise, guasti, watchdog" "[ok] VRAM misurata: 64 MB" "[ok] core attivi: 4" "[ok] core secondari: GDT, TSS e IDT propri" "[ok] heap e pagine fisiche: allocazioni da tutti i core insieme" "[ok] scheduler: 3 core pesanti" "[ok] monolite: quote, riserva 10%, revoca" "[ok] sandbox app: minimo, crescita, riserva, revoca" "[ok] app in ring 3: quote dal monolite, kernel non raggiungibile, guasti isolati" "[ok] app a piu' thread in ring 3: " "[ok] prelazione: 2 app infinite a turni sul core 0" "[ok] prelazione tra core: app fermata sul core 1" "HaikuOS 0.1" "firma 0x55AA presente" "file system HAIKUFS1 letto" "Benvenuto in HaikuOS" "PCI: " "AHCI: " "[profilo] impronta" "[profilo] isa x86-64-" "[profilo] autotest blit" "[profilo] intento interattivo" "[ok] Kintsugi: pool"; do
>>>>>>> Stashed changes
  if grep -qF "$pat" build/serial.log; then echo "OK    $pat"; else echo "FALLITO $pat"; fail=1; fi
done
exit $fail
