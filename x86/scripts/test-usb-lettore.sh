#!/usr/bin/env bash
# Lettore di schede USB a due fessure in QEMU (docs/atomic-protocols.md, §8), finto: `usb-lettore-finto.py`.
# Fessura vuota, scheda messa e tolta a macchina accesa, cambiata al volo, e cambiata a metà di una scrittura:
# quella nuova non deve cambiare di un byte.
# Compila con la feature `usb-test`; con SENZA_BUILD=1 usa l'immagine che c'è. Requisiti: qemu-system-x86_64
# con usb-redir, dosfstools.
set -uo pipefail
cd "$(dirname "$0")/.."
[ -n "${SENZA_BUILD:-}" ] || KERNEL_FEATURES=usb-test bash scripts/build.sh >/dev/null 2>&1 || { echo "FALLITO build"; exit 1; }
D=build/lettore; rm -rf $D; mkdir -p $D
for n in UNO DUE TRE QUATTRO VELOCE SCRITTA; do
  truncate -s 64M $D/$n
  mkfs.vfat -F 32 -n "$([ $n = SCRITTA ] && echo VELOCE || echo $n)" $D/$n >/dev/null || exit 1
done
D=$D python3 - <<'P'
import hashlib, json, os, socket, subprocess, sys, time
D = os.environ["D"]
lettore = subprocess.Popen([sys.executable, "scripts/usb-lettore-finto.py", f"{D}/l.sock"], stdin=subprocess.PIPE, stdout=open(f"{D}/lettore.txt", "w"), text=True)
while not os.path.exists(f"{D}/l.sock"): time.sleep(0.1)
q = subprocess.Popen(["timeout", "200", "qemu-system-x86_64", "-snapshot", "-drive", "file=build/haikuos.img,format=raw,if=ide,index=0,media=disk", "-smp", "2", "-m", "768M",
    "-display", "none", "-no-reboot", "-nic", "none", "-device", "VGA,vgamem_mb=64", "-serial", f"file:{D}/log", "-qmp", f"unix:{D}/qmp,server,nowait",
    "-device", "qemu-xhci,id=xhci,p2=4", "-chardev", f"socket,id=l,path={D}/l.sock", "-device", "usb-redir,chardev=l,bus=xhci.0"])
esito = 0
def ok(nome, si):
    global esito
    print("OK   " if si else "FALLITO", nome, flush=True); esito |= not si
leggi = lambda: open(f"{D}/log", errors="replace").read() if os.path.exists(f"{D}/log") else ""
def aspetta(t, secondi=30, volte=1):
    for _ in range(secondi * 5):
        if leggi().count(t) >= volte: return True
        time.sleep(0.2)
    print("      mai visto:", t); return False
def ordina(t): lettore.stdin.write(t + "\n"); lettore.stdin.flush()
impronta = lambda n: hashlib.sha256(open(f"{D}/{n}", "rb").read()).hexdigest()
prima = {n: impronta(n) for n in ("UNO", "DUE", "TRE", "QUATTRO")}
try:
    ordina(f"metti 1 {D}/UNO")
    aspetta("[desk] scrivania pronta", 100)
    s = socket.socket(socket.AF_UNIX); s.connect(f"{D}/qmp"); time.sleep(1)
    s.sendall(b'{"execute":"qmp_capabilities"}{"execute":"send-key","arguments":{"keys":[{"type":"qcode","data":"ret"}]}}')
    ok("la fessura vuota non ferma l'altra", aspetta("[usb] fessura 0: vuota") and aspetta("[usb] chiavetta UNO:"))
    ordina(f"metti 0 {D}/DUE"); ok("scheda messa a macchina accesa", aspetta("[usb] chiavetta DUE:"))
    ordina("togli 1"); ok("scheda tolta: l'altra resta", aspetta("[usb] staccata la chiavetta UNO") and "staccata la chiavetta DUE" not in leggi())
    ordina(f"metti 0 {D}/TRE"); ok("cambiata al volo: via la vecchia, ecco la nuova", aspetta("[usb] staccata la chiavetta DUE") and aspetta("[usb] chiavetta TRE:"))
    ordina("togli 0"); aspetta("[usb] staccata la chiavetta TRE")
    ordina(f"scambia 1 {D}/QUATTRO 20"); ordina(f"metti 1 {D}/VELOCE")
    ok("cambiata a metà di una scrittura: la scrittura fallisce", aspetta("[usb] velocita' 1: ERRORE", 60) and "scambiata a metà" in open(f"{D}/lettore.txt").read())
    ok("e la scheda nuova compare", aspetta("[usb] chiavetta QUATTRO:"))
    ordina(f"metti 0 {D}/SCRITTA"); ok("tre file da 8 MB scritti e riletti uguali", aspetta("[usb] velocita' 3: uguale", 90) and all(f"velocita' {k}: uguale" in leggi() for k in (1, 2, 3)))
    time.sleep(1)
    ok("niente panico", not any(x in leggi() for x in ("PANIC", "ECCEZIONE")))
finally:
    q.terminate(); q.wait(); lettore.kill()
ok("nelle schede solo lette, e in quella arrivata a metà, nessun byte cambiato", all(impronta(n) == h for n, h in prima.items()))
ok("fsck: volume scritto pulito", subprocess.run(["fsck.vfat", "-n", f"{D}/SCRITTA"], stdout=subprocess.DEVNULL).returncode == 0)
sys.exit(esito)
P
