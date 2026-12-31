#!/usr/bin/env bash
# Cifratura di tutto il pool (docs/kintsugi.md §10), col kernel vero in QEMU: un pool a specchio in chiaro si cifra
# da Dischi a sistema in uso; al riavvio la password sbagliata non apre e quella giusta sì, anche da seriale senza
# schermo; Esc parte senza dischi e senza toccarli; sulle immagini non resta un file leggibile; poi si torna in
# chiaro e la password non serve più. Richiede build/haikuos.img. Schermate: build/velo-*.png (serve Pillow).
set -uo pipefail
cd "$(dirname "$0")/.."
V=build/velo; mkdir -p $V
(cd ../apps/disks && cargo run -q --release --example specchio -- "../../x86/$V") 2>/dev/null || { echo "FALLITO immagini"; exit 1; }
cp build/haikuos.img $V/ide.img # copia: può girare insieme agli altri test
fail=0
check() { if grep -aqF "$2" "$1"; then echo "OK    $2"; else echo "FALLITO $2"; fail=1; fi; }
absent() { if grep -aqF "$2" "$1"; then echo "FALLITO presente: $2"; fail=1; else echo "OK    assente: $2"; fi; }
aspetta() { for _ in $(seq $((${3:-60} * 4))); do grep -aqF -e "$2" -e "[PANIC]" "$1" 2>/dev/null && return; sleep 0.25; done; echo "FALLITO mai visto: $2"; fail=1; }
boot() { # $1 = registro, $2 = "" o "seriale" (senza schermo)
  rm -f "$1" $V/qmp $V/com
  local video=(-vga none -device virtio-gpu-pci,id=vgpu,xres=1280,yres=800)
  [ "${2:-}" = seriale ] && video=(-vga none)
  timeout 300 qemu-system-x86_64 -cpu "${HAIKU_CPU:-qemu64}" -drive file=$V/ide.img,format=raw,if=ide,index=0,media=disk,snapshot=on \
    -drive file=$V/spec-a.img,format=raw,if=ide,index=1,media=disk -device ahci,id=ahci0 \
    -drive file=$V/spec-b.img,format=raw,if=none,id=s1 -device ide-hd,drive=s1,bus=ahci0.0 -m 512M -display none -no-reboot \
    -chardev socket,id=com,path=$V/com,server=on,wait=off,logfile="$1" -serial chardev:com \
    -qmp unix:$V/qmp,server,nowait "${video[@]}" >$V/qemu.txt 2>&1 &
  pid=$!
}
spegni() { kill $pid 2>/dev/null; wait $pid 2>/dev/null; }
# click=x,y, shot=nome, key=tasto, scrivi=testo, sleep=secondi. Il puntatore si conta dal centro: i clic di un
# avvio stanno in una chiamata sola.
passi() {
python3 - $V "$@" <<'P'
import json, socket, sys, time
V = sys.argv[1]
s = socket.socket(socket.AF_UNIX); s.connect(V + "/qmp"); f = s.makefile("rw"); f.readline()
def cmd(c, a=None):
    f.write(json.dumps({"execute": c, **({"arguments": a} if a else {})}) + "\n"); f.flush()
    while "return" not in (r := json.loads(f.readline())) and "error" not in r: pass
def key(k): cmd("send-key", {"keys": [{"type": "qcode", "data": q} for q in k.split("-")]}); time.sleep(0.25)
pos = [640, 400]
def click(x, y):
    dx, dy = x - pos[0], y - pos[1]; pos[:] = [x, y]
    while dx or dy:
        sx, sy = max(-20, min(20, dx)), max(-20, min(20, dy))
        cmd("input-send-event", {"events": [{"type": "rel", "data": {"axis": a, "value": v}} for a, v in (("x", sx), ("y", sy)) if v]})
        time.sleep(0.05); dx -= sx; dy -= sy
    time.sleep(0.4)
    for down in (True, False):
        cmd("input-send-event", {"events": [{"type": "btn", "data": {"button": "left", "down": down}}]}); time.sleep(0.3)
    time.sleep(1)
def shot(n):
    cmd("screendump", {"filename": f"{V}/{n}.ppm", "device": "vgpu"}); time.sleep(0.5)
    try:
        from PIL import Image; Image.open(f"{V}/{n}.ppm").save(f"build/velo-{n}.png")
    except ImportError: pass
cmd("qmp_capabilities")
for a in sys.argv[2:]:
    k, _, v = a.partition("=")
    if k == "click": click(*map(int, v.split(",")))
    elif k == "shot": shot(v)
    elif k == "key": key(v)
    elif k == "scrivi": [key(c) for c in v]
    elif k == "sleep": time.sleep(float(v))
P
}
seriale() { python3 -c 'import socket,sys; s=socket.socket(socket.AF_UNIX); s.connect(sys.argv[1]); s.sendall(sys.argv[2].encode()+b"\r")' $V/com "$1"; }
dischi=(key=ret sleep=3 key=meta_l scrivi=dischi sleep=1 key=ret sleep=2 click=285,325)
# Copie leggibili dell'inizio di `/prova/0` (`apps/disks/examples/specchio.rs`), dati casuali che non si comprimono.
chiaro() {
  python3 -c 'import sys; m=bytes(((i*2654435761 & 0xFFFFFFFF) >> 13) & 255 for i in range(64)); print(sum(open(f,"rb").read().count(m) for f in sys.argv[1:]))' $V/spec-a.img $V/spec-b.img
}
[ "$(chiaro)" -gt 0 ] || { echo "FALLITO il file di prova non si trova nemmeno in chiaro"; fail=1; }

echo "--- avvio 1: in chiaro, si cifra da Dischi ---"
boot $V/1.log
aspetta $V/1.log "[desk] scrivania pronta" 120
passi "${dischi[@]}" shot=1 click=950,134 sleep=1 scrivi=segreta1 key=tab scrivi=segreta1 shot=2 key=ret sleep=3 shot=3
aspetta $V/1.log "[ok] Kintsugi: dischi tutti cifrati" 120
passi key=ret sleep=2 shot=4
spegni
check $V/1.log "[ok] Kintsugi: cifratura dei dischi: Cifra tutto"
absent $V/1.log "[PANIC]"
n=$(chiaro); [ "$n" = 0 ] && echo "OK    niente di leggibile sulle immagini" || { echo "FALLITO $n tratti leggibili"; fail=1; }
prima=$(cat $V/spec-a.img $V/spec-b.img | sha256sum)

echo "--- avvio 2: Esc, si parte senza dischi e non si toccano ---"
boot $V/2.log
aspetta $V/2.log "dischi cifrati, aspetto la password" 120
sleep 1; passi shot=5 key=esc
aspetta $V/2.log "[desk] scrivania pronta" 120
spegni
check $V/2.log "dischi cifrati rimasti chiusi"
[ "$prima" = "$(cat $V/spec-a.img $V/spec-b.img | sha256sum)" ] && echo "OK    dischi non toccati" || { echo "FALLITO dischi toccati"; fail=1; }

echo "--- avvio 3: senza schermo, la password dalla seriale ---"
boot $V/3.log seriale
aspetta $V/3.log "Password dei dischi" 120
seriale sbagliata; aspetta $V/3.log "password dei dischi sbagliata"
seriale segreta1; aspetta $V/3.log "pool di sistema su" 60
spegni
check $V/3.log "(2 dispositivi)"

echo "--- avvio 4: password sbagliata, poi giusta; si toglie la cifratura ---"
boot $V/4.log
aspetta $V/4.log "dischi cifrati, aspetto la password" 120
sleep 1; passi scrivi=sbagliata key=ret
aspetta $V/4.log "password dei dischi sbagliata"
passi shot=6 scrivi=segreta1 key=ret
aspetta $V/4.log "[desk] scrivania pronta" 120
check $V/4.log "(2 dispositivi)"
passi "${dischi[@]}" click=950,134 shot=7 scrivi=segreta1 key=up key=right key=right shot=8 key=ret sleep=2 shot=9
aspetta $V/4.log "[ok] Kintsugi: dischi in chiaro" 120
sleep 1; spegni
check $V/4.log "[ok] Kintsugi: cifratura dei dischi: Togli la cifratura"
absent $V/4.log "[PANIC]"

echo "--- avvio 5: di nuovo in chiaro, nessuna password ---"
boot $V/5.log
aspetta $V/5.log "[desk] scrivania pronta" 120
aspetta $V/5.log "metadati controllati"
spegni
check $V/5.log "(2 dispositivi)"
absent $V/5.log "aspetto la password"
check $V/5.log "0 riparati, 0 persi"
[ "$(chiaro)" -gt 0 ] && echo "OK    file leggibili di nuovo" || { echo "FALLITO file ancora cifrati"; fail=1; }
exit $fail
