#!/usr/bin/env python3
"""Un telefono Android che non esiste, col «Debug USB» acceso: attaccato a QEMU col protocollo usbredir, o in
ascolto sulla rete per il vero `adb` (così si controlla che il finto si comporti come uno vero).
Chiede il permesso la prima volta e ricorda le chiavi; ha una shell con pochi comandi e una scheda SD.
Fa anche la fotocamera (PTP, senza memorie), come quasi tutti: foto e comandi sullo stesso cavo.

    usb-telefono-finto.py presa.sock [--consenso S] [--vecchio] [--solo-adb] [--muto]
    usb-telefono-finto.py --rete PORTA     poi: adb connect 127.0.0.1:PORTA
"""
import argparse, base64, os, select, socket, struct, time

a = argparse.ArgumentParser()
a.add_argument("sock", nargs="?"); a.add_argument("--rete", type=int)
a.add_argument("--consenso", type=float, default=0, help="secondi che la persona ci mette a toccare Consenti")
a.add_argument("--vecchio", action="store_true", help="senza shell v2: niente codice d'uscita")
a.add_argument("--muto", action="store_true", help="non risponde mai a chi gli chiede le memorie")
a.add_argument("--solo-adb", action="store_true", help="senza fotocamera")
a = a.parse_args()
say = lambda *x: print("[telefono]", *x, flush=True)
FILES = {"/sdcard/nota.txt": b"Appunti dal telefono\n", "/sdcard/grande.bin": bytes((k * 7 + k // 251) & 255 for k in range(3_000_000)), "/sdcard/pari.bin": bytes(1024 - 16)}
MODEL = "Pixel di prova"

def shell(cmd):
    """Uscita, errori, codice."""
    if cmd == "getprop ro.product.model": return MODEL.encode() + b"\n", b"", 0
    if cmd.startswith("echo "): return cmd[5:].encode() + b"\n", b"", 0
    if cmd.startswith("cat "): f = FILES.get(cmd[4:]); return (f, b"", 0) if f is not None else (b"", f"cat: {cmd[4:]}: No such file or directory\n".encode(), 1)
    if cmd.startswith("pm install -r "):
        f = cmd[14:].split(";")[0]; n = len(FILES.pop(f, b"")); say("installato", f, n)
        return (b"Success\n", b"", 0) if n else (b"", b"Failure\n", 1)
    if cmd == "dorme": return None
    return b"", f"/system/bin/sh: {cmd}: inaccessible or not found\n".encode(), 127

class Adb:
    """L'altra parte del protocollo. `out(bytes intestazione, bytes dati)` manda un messaggio."""
    keys = set()
    def __init__(s, out): s.out, s.token, s.on, s.max, s.st, s.n, s.ask = out, None, False, 4096, {}, 0, None
    def msg(s, c, x, y, d=b""):
        s.out(struct.pack("<4sIIIII", c, x, y, len(d), sum(d) & 0xFFFFFFFF, struct.unpack("<I", c)[0] ^ 0xFFFFFFFF), d)
    def challenge(s): s.token = os.urandom(20); s.msg(b"AUTH", 1, 0, s.token)
    def online(s):
        s.on, s.ask = True, None
        s.msg(b"CNXN", 0x01000001, 1 << 20, b"device::ro.product.name=prova;ro.product.model=" + MODEL.encode() + b";features=" + (b"cmd" if a.vecchio else b"shell_v2,cmd"))
    def tick(s):
        if s.ask and time.monotonic() >= s.ask: say("consentito"); s.online()
    def signed(s, sig):
        """RSASSA-PKCS1-v1_5 col token come impronta SHA-1, a mano: la chiave è quella mandata prima."""
        want = b"\0\1" + b"\xff" * 218 + b"\0" + bytes.fromhex("3021300906052b0e03021a05000414") + s.token
        return any(pow(int.from_bytes(sig, "big"), e, n).to_bytes(256, "big") == want for n, e in s.keys)
    def key(s, d):
        text, name = d.rstrip(b"\0").split(b" ", 1); b = base64.b64decode(text, validate=True)
        words, n0 = struct.unpack("<II", b[:8]); n, rr = (int.from_bytes(b[k:k + 256], "little") for k in (8, 264)); e, = struct.unpack("<I", b[520:])
        good = len(b) == 524 and words == 64 and n.bit_length() == 2048 and (n * n0 + 1) % 2**32 == 0 and rr == 2**4096 % n and e in (3, 65537)
        say("chiave di", name.decode(), "giusta" if good else "SBAGLIATA")
        if good: s.keys.add((n, e)); s.ask = time.monotonic() + a.consenso
    def write(s, id, d):
        """Dati verso il computer: un messaggio per volta."""
        s.st[id]["q"] += [d[k:k + s.max] for k in range(0, len(d), s.max)]; s.go(id)
    def go(s, id):
        t = s.st[id]
        if t["free"] and t["q"]: t["free"] = False; s.msg(b"WRTE", id, t["peer"], t["q"].pop(0))
        elif t["free"] and t["end"]: s.msg(b"CLSE", id, t["peer"]); del s.st[id]
    def got(s, c, x, y, d):
        if c == b"CNXN":
            say("si presenta"); s.max, s.st, s.on = min(y, 1 << 20), {}, False; s.challenge()
        elif c == b"AUTH" and x == 2:
            if s.signed(d): say("firma riconosciuta"); s.online()
            else: say("firma sconosciuta"); s.challenge()
        elif c == b"AUTH" and x == 3: s.key(d)
        elif not s.on: say("MESSAGGIO SENZA PERMESSO", c)
        elif c == b"OPEN":
            s.n += 1; id = s.n; name = d.rstrip(b"\0").decode()
            s.st[id] = t = {"peer": x, "q": [], "free": True, "end": False, "sync": name == "sync:", "in": b"", "up": None}
            say("apre", name[:60])
            s.msg(b"OKAY", id, x)
            if t["sync"]: return
            r = shell(name.split(":", 1)[1])
            if r is None: return
            if name.startswith("shell,v2"):
                for k, v in ((1, r[0]), (2, r[1]), (3, bytes([r[2]]))):
                    if v: s.write(id, struct.pack("<BI", k, len(v)) + v if len(v) < 60000 else b"".join(struct.pack("<BI", k, len(v[j:j + 30000])) + v[j:j + 30000] for j in range(0, len(v), 30000)))
            else: s.write(id, r[0] + r[1])
            t["end"] = True; s.go(id)
        elif c == b"OKAY" and y in s.st: s.st[y]["free"] = True; s.go(y)
        elif c == b"CLSE":
            if y in s.st: s.st.pop(y); say("chiude")
        elif c == b"WRTE" and y in s.st:
            s.msg(b"OKAY", y, x); s.st[y]["in"] += d; s.sync(y)
    def sync(s, id):
        t = s.st[id]
        while len(b := t["in"]) >= 8:
            k, n = b[:4], struct.unpack("<I", b[4:8])[0]
            if k == b"DONE":
                path, data = t["up"]; FILES[path] = bytes(data); t["up"] = None; t["in"] = b[8:]
                say("ricevuto", path, len(data)); s.write(id, b"OKAY\0\0\0\0"); continue
            if k == b"QUIT": t["in"] = b[8:]; t["end"] = True; s.go(id); return
            if len(b) < 8 + n: return
            d, t["in"] = b[8:8 + n], b[8 + n:]
            if k == b"DATA": t["up"][1] += d
            elif k == b"SEND":
                path = d.rsplit(b",", 1)[0].decode()
                if path.startswith("/sdcard/") or path.startswith("/data/local/tmp/"): t["up"] = [path, bytearray()]
                else: m = b"couldn't create file: Permission denied"; s.write(id, b"FAIL" + struct.pack("<I", len(m)) + m); t["up"] = ["/dev/null", bytearray()]
            elif k == b"STAT": f = FILES.get(d.decode()); s.write(id, b"STAT" + struct.pack("<III", *((0o100644, len(f), 1) if f is not None else (0o40755, 0, 1) if d.rstrip(b"/") == b"/sdcard" else (0, 0, 0))))
            elif k == b"RECV":
                f = FILES.get(d.decode())
                if f is None: m = b"open failed: No such file or directory"; s.write(id, b"FAIL" + struct.pack("<I", len(m)) + m)
                else: s.write(id, b"".join(b"DATA" + struct.pack("<I", len(f[j:j + 65536])) + f[j:j + 65536] for j in range(0, len(f), 65536)) + b"DONE\0\0\0\0")
            else: say("RECORD SCONOSCIUTO", k)

def feed(adb, buf):
    while len(buf) >= 24:
        c, x, y, n, _, m = struct.unpack("<4sIIIII", buf[:24])
        assert m == struct.unpack("<I", c)[0] ^ 0xFFFFFFFF, "intestazione"
        if len(buf) < 24 + n: break
        adb.got(c, x, y, buf[24:24 + n]); buf = buf[24 + n:]
    return buf

if a.rete:
    srv = socket.create_server(("127.0.0.1", a.rete))
    while True:
        io = srv.accept()[0]; adb = Adb(lambda h, d: io.sendall(h + d)); buf = b""
        try:
            while True:
                if select.select([io], [], [], 0.1)[0]:
                    b = io.recv(1 << 17)
                    if not b: break
                    buf = feed(adb, buf + b)
                adb.tick()
        except OSError: pass

NAMES = ["", "Haiku", MODEL]
PTP = b"" if a.solo_adb else bytes([9, 4, 0, 0, 3, 6, 1, 1, 0, 7, 5, 0x81, 2, 0, 2, 0, 7, 5, 0x01, 2, 0, 2, 0, 7, 5, 0x82, 3, 28, 0, 10])
I = 0 if a.solo_adb else 1
BODY = PTP + bytes([9, 4, I, 0, 2, 0xFF, 0x42, 1, 0, 7, 5, 0x83, 2, 0, 2, 0, 7, 5, 0x03, 2, 0, 2, 0])
CONFIG = bytes([9, 2]) + struct.pack("<H", len(BODY) + 9) + bytes([I + 1, 1, 0, 0x80, 250]) + BODY
DEVICE = struct.pack("<BBHBBBBHHHBBBB", 18, 1, 0x200, 0, 0, 0, 64, 0x1209, 0x0004, 0x100, 1, 2, 0, 1)
srv = socket.socket(socket.AF_UNIX)
if os.path.exists(a.sock): os.unlink(a.sock)
srv.bind(a.sock); srv.listen(1)
ready, waits, ready_in = False, {0x81: [], 0x83: []}, {0x81: [], 0x83: []}

def send(kind, id, body=b"", data=b""):
    io.sendall(struct.pack("<IIQ" if ready else "<III", kind, len(body) + len(data), id) + body + data)

def tables():
    cls, sub, proto, num = [bytearray(32) for _ in range(4)]
    kind, every, owner, size = bytearray(b"\xff" * 32), bytearray(32), bytearray(32), [0] * 32
    kind[0] = kind[16] = 0
    if I: cls[0], sub[0], proto[0] = 6, 1, 1
    num[I], cls[I], sub[I], proto[I] = I, 0xFF, 0x42, 1
    for e, i, k, n in ([(0x81, 0, 2, 512), (0x01, 0, 2, 512), (0x82, 0, 3, 28)] if I else []) + [(0x83, I, 2, 512), (0x03, I, 2, 512)]:
        x = (e & 0x80) >> 3 | e & 15
        kind[x], owner[x], size[x], every[x] = k, i, n, 10 if k == 3 else 0
    send(4, 0, struct.pack("<I", I + 1) + num + cls + sub + proto)
    send(5, 0, bytes(kind + every + owner) + struct.pack("<32H", *size))

def give(ep, d=None):
    """Un trasferimento in arrivo al computer: a pacchetti da 512, chiuso da uno corto o vuoto."""
    if d is not None: ready_in[ep] += [d[k:k + 512] for k in range(0, len(d) + 1, 512)]
    while waits[ep] and ready_in[ep]:
        id, p = waits[ep].pop(0), ready_in[ep].pop(0)
        send(101, id, struct.pack("<BBHIH", ep, 0, len(p), 0, 0), p)

def ptp(d):
    n, kind, op, tid = struct.unpack("<IHHI", d[:12])
    if a.muto and op == 0x1004: return say("chiede le memorie")
    s = lambda t: bytes([len(t) + 1]) + (t + "\0").encode("utf-16le")
    data = {0x1001: struct.pack("<HIH", 100, 6, 100) + b"\0" + struct.pack("<HIHHHIIIII", 0, 3, 0x1001, 0x1002, 0x1004, 0, 0, 0, 0, 0)[:-4] + s("Haiku") + s(MODEL) + s("1") + s("1"), 0x1004: struct.pack("<I", 0)}.get(op)
    if data is not None: give(0x81, struct.pack("<IHHI", 12 + len(data), 2, op, tid) + data)
    give(0x81, struct.pack("<IHHI", 12, 3, 0x2001, tid))

def control(req, typ, val, idx, n):
    if (typ, req) == (0x80, 6):
        k, i = val >> 8, val & 255
        if k == 1: return DEVICE
        if k == 2 and i == 0: return CONFIG
        if k == 3 and i < len(NAMES):
            s = NAMES[i].encode("utf-16le") if i else b"\x09\x04"
            return bytes([len(s) + 2, 3]) + s
        return None
    if typ & 0x60 == 0x40: say("RICHIESTA VENDOR", hex(typ), req)
    return b"" if typ == 0 else None

head, zero = None, False
def transfer(d):
    """Il telefono legge intestazione e dati separati, e un pacchetto vuoto dopo i dati a misura di pacchetto."""
    global head, zero
    if zero:
        if d: say("FORMA: manca il pacchetto vuoto")
        zero = False
        return
    if head is None:
        if len(d) != 24: return say("FORMA: intestazione di", len(d), "byte")
        head = d
        if struct.unpack("<I", d[12:16])[0]: return
        d = b""
    if head + d and len(d) != struct.unpack("<I", head[12:16])[0]: say("FORMA: dati di", len(d), "byte")
    zero = len(d) > 0 and len(d) % 512 == 0
    h, head = head, None
    feed(adb, h + d)

def packet(kind, id, b):
    global ready
    if kind == 0:
        send(0, 0, b"telefono-finto".ljust(64, b"\0"), struct.pack("<I", 1 << 1 | 1 << 4 | 1 << 5 | 1 << 6)); ready = True
        tables(); send(1, 0, struct.pack("<BBBBHHH", 2, 0, 0, 0, 0x1209, 0x0004, 0x100)); say("attaccato")
    elif kind in (6, 7): tables(); send(8, id, bytes([0, 1]))
    elif kind in (9, 10): send(11, id, bytes([0, b[0], 0]))
    elif kind in (15, 16): send(17, id, bytes([0, b[0]]))
    elif kind == 21:
        for ep, w in waits.items():
            if id in w: w.remove(id); send(101, id, struct.pack("<BBHIH", ep, 1, 0, 0, 0))
    elif kind == 100:
        ep, req, typ, _, val, idx, n = struct.unpack("<BBBBHHH", b[:10])
        r = control(req, typ, val, idx, n)
        r = None if r is None else r[:n]
        send(100, id, struct.pack("<BBBBHHH", ep, req, typ, 4 if r is None else 0, val, idx, len(r or b"")), r or b"")
    elif kind == 101:
        ep, _, lo, _, hi = struct.unpack("<BBHIH", b[:10])
        if ep & 0x80: waits[ep].append(id); give(ep); return
        d = b[10:]
        send(101, id, struct.pack("<BBHIH", ep, 0, len(d) & 0xFFFF, 0, len(d) >> 16))
        if ep == 0x01: ptp(d)
        else: transfer(d)

# Le chiavi restano anche staccando e riattaccando il cavo.
while True:
    io = srv.accept()[0]; ready, head, zero, buf = False, None, False, b""
    for d in (waits, ready_in): [v.clear() for v in d.values()]
    def out(h, d): give(0x83, h); d and give(0x83, d)
    adb = Adb(out)
    try:
        while True:
            if select.select([io], [], [], 0.05)[0]:
                b = io.recv(1 << 18)
                if not b: break
                buf += b
                while len(buf) >= (h := 16 if ready else 12):
                    kind, n, id = struct.unpack("<IIQ" if h == 16 else "<III", buf[:h])
                    if len(buf) < h + n: break
                    b = buf[h:h + n]; buf = buf[h + n:]
                    packet(kind, id, b)
            adb.tick()
    except (BrokenPipeError, ConnectionResetError): pass
    except KeyboardInterrupt: break
