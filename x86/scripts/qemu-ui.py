#!/usr/bin/env python3
# Scrivania in QEMU (512 MB, disco Kintsugi build/kintsugi.img) guidata da tastiera.
# Uso: qemu-ui.py <seriale.log> <passi...>, con i passi:
#   wait:<testo> (una volta in più sulla seriale)  absent:<testo>  key:<qcode>[+qcode]  type:<testo>
#   shot:<file.ppm>  wake (risveglia da S3)  sleep:<secondi>  rel:<dx>,<dy> (mouse PS/2, a pezzi piccoli)  click  rclick.   Esce con 1 al primo passo fallito.
# QEMU_EXTRA = altri argomenti per QEMU (es. la rete).
import json, os, socket, subprocess, sys, time
X = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
LOG, steps = sys.argv[1], sys.argv[2:]
SOCK = f"{X}/build/qmp-ui.sock"
for f in (LOG, SOCK):
    if os.path.exists(f): os.remove(f)
# QEMU_DRIVES sostituisce i due dischi (es. ISO live + disco vuoto per l'installazione).
drives = os.environ.get("QEMU_DRIVES", "").split() or [
    "-drive", f"file={X}/build/haikuos.img,format=raw,if=ide,index=0,media=disk",
    "-drive", f"file={X}/build/kintsugi.img,format=raw,if=ide,index=1,media=disk"]
q = subprocess.Popen(["qemu-system-x86_64", "-smp", "2", *drives,
    "-m", "512M", "-display", "none", "-device", "VGA,vgamem_mb=64", "-no-reboot",
    "-serial", f"file:{LOG}", "-qmp", f"unix:{SOCK},server,nowait", *os.environ.get("QEMU_EXTRA", "").split()])
s = socket.socket(socket.AF_UNIX)
for _ in range(100):
    try: s.connect(SOCK); break
    except OSError: time.sleep(0.1)
rd = s.makefile("r"); rd.readline()
def cmd(name, **a):
    s.sendall((json.dumps({"execute": name, "arguments": a}) + "\n").encode())
    while True:
        r = json.loads(rd.readline())
        if "return" in r or "error" in r: return r
cmd("qmp_capabilities")
def key(*k):
    cmd("send-key", keys=[{"type": "qcode", "data": x} for x in k]); time.sleep(0.4)
# Tastiera italiana, quella del sistema: i nomi di QEMU sono i tasti di quella americana.
IT = {" ": "spc", ".": "dot", ":": "shift+dot", "/": "shift+7", "-": "slash"}
ok, seen = True, {}
for st in steps:
    op, _, arg = st.partition(":")
    if op == "wait":  # una riga nuova: le volte già viste non contano
        t0, n = time.time(), seen.get(arg, 0)
        while open(LOG, errors="replace").read().count(arg) <= n:
            if time.time() - t0 > 300: print("TIMEOUT", arg); ok = False; break
            time.sleep(0.5)
        else: print("visto:", arg, f"({time.time()-t0:.1f} s)"); seen[arg] = n + 1
    elif op == "absent" and arg in open(LOG, errors="replace").read(): print("NON ATTESO", arg); ok = False
    elif op == "key": key(*arg.split("+"))
    elif op == "type":
        for c in arg: key(*IT.get(c, c).split("+"))
    elif op == "rel":  # a pezzi piccoli: il PS/2 perde le raffiche
        dx, dy = map(int, arg.split(","))
        while dx or dy:
            sx, sy = max(-20, min(20, dx)), max(-20, min(20, dy))
            cmd("input-send-event", events=[{"type": "rel", "data": {"axis": a, "value": v}} for a, v in (("x", sx), ("y", sy)) if v])
            time.sleep(0.08); dx -= sx; dy -= sy
        time.sleep(0.5)
    elif op in ("click", "rclick"):
        for down in (True, False):
            cmd("input-send-event", events=[{"type": "btn", "data": {"button": "right" if op[0] == "r" else "left", "down": down}}]); time.sleep(0.2)
        time.sleep(0.6)
    elif op == "press" or op == "release":  # tasto sinistro giù e su, per trascinare
        cmd("input-send-event", events=[{"type": "btn", "data": {"button": "left", "down": op == "press"}}]); time.sleep(0.6)
    elif op == "shot": cmd("screendump", filename=arg)
    elif op == "wake":  # aspetta che la macchina dorma (S3), poi la sveglia
        for _ in range(100):
            if cmd("query-status")["return"]["status"] == "suspended": break
            time.sleep(0.5)
        else: print("NON DORME"); ok = False; break
        time.sleep(1); cmd("system_wakeup"); time.sleep(3)
    elif op == "sleep": time.sleep(float(arg))
    if not ok: break
q.kill(); q.wait()
sys.exit(0 if ok else 1)
