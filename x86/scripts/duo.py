#!/usr/bin/env python3
# Messaggi fra più HaikuOS avviati in QEMU, comandati da tastiera; il relay gira sull'host.
# Prima: KERNEL_FEATURES=duo-test ./scripts/build.sh ; (cd ../trama && cargo build --example relay)
# Uso: scripts/duo.py <cartella delle schermate>. Richiede Pillow.
import json, os, socket, subprocess, sys, time
from PIL import Image

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
OUT = sys.argv[1] if len(sys.argv) > 1 else os.path.join(ROOT, "build", "duo")
os.makedirs(OUT, exist_ok=True)


def relay():
    return subprocess.Popen([ROOT + "/../trama/target/debug/examples/relay", "4651"], stderr=open(OUT + "/relay.log", "a"))


class Vm:
    """Una macchina: `seme` è l'identità (32 byte uguali), `clip` il testo che trova negli appunti."""

    def __init__(self, name, seme, clip=""):
        self.name, self.log = name, f"{OUT}/{name}.log"
        sock = f"{OUT}/{name}.qmp"
        for p in (sock, self.log):
            if os.path.exists(p):
                os.remove(p)
        # Il disco dei dati resta fra un avvio e l'altro della stessa macchina.
        data = f"{OUT}/{name}.dati"
        if not os.path.exists(data):
            open(data, "wb").truncate(64 << 20)
        args = ["qemu-system-x86_64", "-drive", f"file={ROOT}/build/haikuos.img,format=raw,if=ide,snapshot=on",
                "-drive", f"file={data},format=raw,if=none,id=d1", "-device", "ahci,id=ahci", "-device", "ide-hd,drive=d1,bus=ahci.0",
                "-m", "512M", "-display", "none", "-device", "VGA,vgamem_mb=16", "-no-reboot",
                "-netdev", "user,id=n0", "-device", "virtio-net-pci,netdev=n0,id=net0",
                "-audiodev", "none,id=a0", "-device", "intel-hda", "-device", "hda-duplex,audiodev=a0",
                "-serial", f"file:{self.log}", "-qmp", f"unix:{sock},server,nowait"]
        for k, v in (("seme", bytes([seme]).decode("latin1")), ("incolla", clip)):
            if v:
                path = f"{OUT}/{name}.{k}"
                open(path, "w").write(v)
                args += ["-fw_cfg", f"name=opt/prova/duo-{k},file={path}"]
        self.p = subprocess.Popen(args + (["-enable-kvm"] if os.path.exists("/dev/kvm") else []))
        self.s = socket.socket(socket.AF_UNIX)
        for _ in range(100):
            try:
                self.s.connect(sock)
                break
            except OSError:
                time.sleep(0.2)
        self.rd = self.s.makefile("r")
        self.rd.readline()
        self.cmd("qmp_capabilities")

    def cmd(self, name, /, **a):
        self.s.sendall((json.dumps({"execute": name, "arguments": a}) + "\n").encode())
        while True:
            r = json.loads(self.rd.readline())
            if "return" in r or "error" in r:
                return r

    def key(self, *q, wait=1.0):
        self.cmd("send-key", keys=[{"type": "qcode", "data": x} for x in q], **{"hold-time": 40})
        time.sleep(wait)

    def text(self, t):
        for c in t:
            self.key({" ": "spc", "/": "slash"}.get(c, c), wait=0.15)

    def link(self, up):
        self.cmd("set_link", name="net0", up=up)

    def shot(self, what):
        ppm = f"{OUT}/{self.name}.ppm"
        self.cmd("screendump", filename=ppm)
        time.sleep(0.5)
        Image.open(ppm).save(f"{OUT}/{self.name}-{what}.png")
        os.remove(ppm)

    def wait(self, needle, secs=240, count=1):
        end = time.time() + secs
        while time.time() < end:
            if os.path.exists(self.log) and open(self.log, errors="replace").read().count(needle) >= count:
                return True
            time.sleep(1)
        return False

    def stop(self):
        self.p.kill()

    def unlock(self):
        self.key("ret", wait=6)

    def mouse(self, x, y, button="left", wait=3):
        """Clic in (x, y), in punti logici (1280x800): prima nell'angolo in basso a destra (quello in alto
        a sinistra apre la panoramica), poi i passi fino lì."""
        for dx, dy in ((3000, 3000), ((x - 1280) * 2, (y - 800) * 2)):
            while dx or dy:
                sx, sy = max(-100, min(100, dx)), max(-100, min(100, dy))
                dx, dy = dx - sx, dy - sy
                self.cmd("input-send-event", events=[{"type": "rel", "data": {"axis": a, "value": v}} for a, v in (("x", sx), ("y", sy))])
                time.sleep(0.05)
        time.sleep(0.5)
        for down in (True, False):
            self.cmd("input-send-event", events=[{"type": "btn", "data": {"down": down, "button": button}}])
            time.sleep(1.0)  # in emulazione un clic breve si perde
        time.sleep(wait)

    def messages(self):
        """Apre Messaggi dall'Indice."""
        self.mouse(28, 771, wait=5)
        self.mouse(447, 304, wait=8)
