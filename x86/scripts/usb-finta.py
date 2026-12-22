#!/usr/bin/env python3
"""Un'interfaccia audio USB da studio che non esiste, attaccata a QEMU col protocollo usbredir: USB Audio 2
high speed, quattro uscite e quattro ingressi a 24 bit col suo orologio (storto quanto si vuole), endpoint
di ritorno, MIDI in e out. Quello che sente finisce in un WAV; nei suoi ingressi suona un 1 kHz, e dal MIDI un La ogni
secondo e mezzo: misura quanto passa dal tasto al suono.

    usb-finta.py presa.sock uscita.wav [--ppm N] [--attacca S] [--stacca S]
    qemu ... -chardev socket,id=f,path=presa.sock -device usb-redir,chardev=f
"""
import argparse, math, os, select, socket, struct, sys, time, wave

a = argparse.ArgumentParser()
a.add_argument("sock"); a.add_argument("wav")
a.add_argument("--ppm", type=float, default=300)
a.add_argument("--attacca", type=float, default=0, help="secondi dopo cui compare")
a.add_argument("--stacca", type=float, default=0, help="secondi dopo cui sparisce (0 = mai)")
a = a.parse_args()

CH, STEP = 4, 0.0005  # canali; un pacchetto ogni mezzo millisecondo
OUT, BACK, IN, MIDI_OUT, MIDI_IN = 0x01, 0x81, 0x82, 0x03, 0x83
RATES = [44100, 48000, 96000]
NAMES = ["", "Haiku", "Interfaccia di prova"]

def config():
    c = [9, 4, 0, 0, 0, 1, 1, 0x20, 0, 9, 0x24, 1, 0, 2, 8, 0, 0, 0]
    c += [8, 0x24, 0x0A, 10, 3, 7, 0, 0]
    c += [17, 0x24, 2, 1, 1, 1, 0, 10, CH] + [0] * 8 + [26, 0x24, 6, 2, 1] + [15, 0, 0, 0] * 5 + [0] + [12, 0x24, 3, 3, 1, 3, 0, 2, 10, 0, 0, 0]
    c += [17, 0x24, 2, 4, 3, 6, 0, 10, CH] + [0] * 8 + [12, 0x24, 3, 5, 1, 1, 0, 4, 10, 0, 0, 0]
    for iface, term, ep in ((1, 1, OUT), (2, 5, IN)):
        c += [9, 4, iface, 0, 0, 1, 2, 0x20, 0, 9, 4, iface, 1, 1 + (ep == OUT), 1, 2, 0x20, 0]
        c += [16, 0x24, 1, term, 0, 1, 1, 0, 0, 0, CH, 0, 0, 0, 0, 0, 6, 0x24, 2, 1, 4, 24, 7, 5, ep, 5, 0, 4, 3]
        if ep == OUT:
            c += [7, 5, BACK, 0x11, 4, 0, 4]
    c += [9, 4, 3, 0, 2, 1, 3, 0, 0, 7, 0x24, 1, 0, 1, 37, 0, 6, 0x24, 2, 1, 1, 0, 6, 0x24, 2, 2, 2, 0]
    c += [9, 0x24, 3, 1, 3, 1, 2, 1, 0, 9, 0x24, 3, 2, 4, 1, 1, 1, 0]
    c += [9, 5, MIDI_OUT, 2, 0, 2, 0, 0, 0, 5, 0x25, 1, 1, 1, 9, 5, MIDI_IN, 2, 0, 2, 0, 0, 0, 5, 0x25, 1, 1, 3]
    return bytes([9, 2]) + struct.pack("<H", len(c) + 9) + bytes([4, 1, 0, 0x80, 50] + c)

CONFIG = config()
DEVICE = struct.pack("<BBHBBBBHHHBBBB", 18, 1, 0x200, 0xEF, 2, 1, 64, 0x1209, 0x0001, 0x100, 1, 2, 0, 1)
hz, ready = 48000, False
alts = [0, 0, 0, 0]
t0 = time.monotonic()
now = lambda: (time.monotonic() - t0) * (1 + a.ppm / 1e6)  # l'orologio della scheda

srv = socket.socket(socket.AF_UNIX)
if os.path.exists(a.sock):
    os.unlink(a.sock)
srv.bind(a.sock); srv.listen(1)
io = srv.accept()[0]
io.setsockopt(socket.SOL_SOCKET, socket.SO_SNDBUF, 1 << 20)

def send(kind, id, body=b"", data=b""):
    io.sendall(struct.pack("<IIQ" if ready else "<III", kind, len(body) + len(data), id) + body + data)

def tables():
    """Interfacce ed endpoint come sono adesso, nel formato di usbredir."""
    iface, cls, sub, proto = [bytearray(32) for _ in range(4)]
    kind, every, owner, size = bytearray(b"\xff" * 32), bytearray(32), bytearray(32), [0] * 32
    kind[0] = kind[16] = 0
    for i in range(4):
        iface[i], cls[i], sub[i] = i, 1, (1, 2, 2, 3)[i]
    on = [(e, 1, n, i, s) for e, n, i, s in ((OUT, 4, 1, 1024), (BACK, 8, 1, 4), (IN, 4, 2, 1024)) if alts[i]]
    for e, k, n, i, s in on + [(MIDI_OUT, 2, 0, 3, 512), (MIDI_IN, 2, 0, 3, 512)]:
        x = (e & 0x80) >> 3 | e & 15
        kind[x], every[x], owner[x], size[x] = k, n, i, s
    send(4, 0, struct.pack("<I", 4) + iface + cls + sub + proto)
    send(5, 0, bytes(kind + every + owner) + struct.pack("<32H", *size))

def control(req, typ, val, idx, n, data):
    """Risposta a una richiesta: i byte, o None se la scheda la rifiuta."""
    global hz
    if (typ, req) == (0x80, 6):
        k, i = val >> 8, val & 255
        if k == 1: return DEVICE
        if k == 2: return CONFIG
        if k == 3 and i < len(NAMES):
            s = NAMES[i].encode("utf-16le") if i else b"\x09\x04"
            return bytes([len(s) + 2, 3]) + s
        return None
    unit, sel = idx >> 8, val >> 8
    if (unit, sel) == (10, 1):
        if typ == 0x21:
            f = struct.unpack("<I", data[:4])[0]
            if f not in RATES: return None
            hz = f; print(f"[finta] frequenza {hz}", flush=True)
            return b""
        return struct.pack("<I", hz) if req == 1 else struct.pack("<H", len(RATES)) + b"".join(struct.pack("<III", r, r, 0) for r in RATES)
    if unit == 2 and sel in (1, 2):
        if typ == 0x21: return b""
        return (bytes(1) if sel == 1 else bytes(2)) if req == 1 else struct.pack("<Hhhh", 1, -12800, 0, 256)
    return b"" if typ == 0 else None

heard, notes, waits = bytearray(), [], []
streams = {}  # endpoint: [quando è partito, pacchetti mandati, fotogrammi mandati]
got = low = 0
level = []
buf, here = b"", False

def tick():
    global here
    t = now()
    if ready and not here and t >= a.attacca and not (a.stacca and t >= a.stacca):
        here = True
        tables()
        send(1, 0, struct.pack("<BBBBHHH", 2, 0xEF, 2, 1, 0x1209, 0x0001, 0x100))
        print("[finta] attaccata", flush=True)
    if here and a.stacca and t >= a.stacca:
        here, a.attacca = False, 1e9
        send(2, 0); streams.clear(); waits.clear()
        print("[finta] staccata", flush=True)
    for ep, s in streams.items():
        every = STEP * 2 if ep == BACK else STEP
        while ep & 0x80 and s[0] + (s[1] + 1) * every <= t:
            s[1] += 1
            if ep == BACK:
                d = struct.pack("<I", round(hz * (1 + a.ppm / 1e6) / 8000 * 65536))
            else:
                n = int(s[1] * every * hz) - s[2]
                d = b"".join(struct.pack("<i", int(0.25 * 2**31 * math.sin(2 * math.pi * 1000 * (s[2] + i) / hz)) & ~255) * CH for i in range(n))
                s[2] += n
            send(102, s[1], struct.pack("<BBH", ep, 0, len(d)), d)
    # Un tasto (La, 440 Hz) giù e su, a chi ha già chiesto; e indietro ciò che arriva.
    if waits and (notes or t - tick.last > (0.5 if tick.down else 1)):
        if not notes:
            tick.last, tick.down = t, not tick.down
            notes.append(bytes([0x09, 0x90, 69, 100]) if tick.down else bytes([0x08, 0x80, 69, 0]))
            if tick.down and time.monotonic() - tick.loud > 0.3: tick.sent = time.monotonic()
        d = b"".join(notes); notes.clear()
        send(101, waits.pop(0), struct.pack("<BBHIH", MIDI_IN, 0, len(d), 0, 0), d)
tick.last, tick.down, tick.loud, tick.sent, delays = 0, False, 0, 0, []

def packet(kind, id, b):
    global ready, got
    if kind == 0:
        send(0, 0, b"usb-finta".ljust(64, b"\0"), struct.pack("<I", 1 << 1 | 1 << 4 | 1 << 5 | 1 << 6)); ready = True
    elif kind == 6 or kind == 7:
        tables(); send(8, id, bytes([0, 1]))
    elif kind == 9:
        alts[b[0]] = b[1]
        if b[0] == 1 and b[1]: got = 0; level.clear()
        tables(); send(11, id, bytes([0, b[0], b[1]]))
    elif kind == 10:
        send(11, id, bytes([0, b[0], alts[b[0]]]))
    elif kind == 12:
        streams[b[0]] = [now(), 0, 0]; send(14, id, bytes([0, b[0]]))
    elif kind == 13:
        streams.pop(b[0], None); send(14, id, bytes([0, b[0]]))
    elif kind == 21:
        if id in waits: waits.remove(id)
        send(101, id, struct.pack("<BBHIH", MIDI_IN, 1, 0, 0, 0))
    elif kind == 100:
        ep, req, typ, _, val, idx, n = struct.unpack("<BBBBHHH", b[:10])
        r = control(req, typ, val, idx, n, b[10:])
        r = None if r is None else r[:n]
        size = n if typ < 0x80 and r is not None else len(r or b"")
        send(100, id, struct.pack("<BBBBHHH", ep, req, typ, 4 if r is None else 0, val, idx, size), r or b"")
    elif kind == 101:
        if b[0] & 0x80:
            waits.append(id)
        else:
            d = b[10:]
            print("[finta] MIDI", d.hex(" "), flush=True)
            notes.extend(d[i:i + 4] for i in range(0, len(d), 4))
            send(101, id, struct.pack("<BBHIH", b[0], 0, len(d), 0, 0))
    elif kind == 102 and b[0] == OUT:
        d = b[4:]
        # Il primo canale, 16 bit: quanto basta per riascoltare.
        for i in range(0, len(d), 4 * CH): heard.extend(d[i + 2:i + 4])
        got += len(d) // (4 * CH)
        # Dal tasto al primo suono che esce.
        if any(abs(v) > 200 for v, in struct.iter_unpack("<h", bytes(heard[-(len(d) // (2 * CH)):]))):
            if tick.sent: delays.append((time.monotonic() - tick.sent) * 1000)
            tick.sent, tick.loud = 0, time.monotonic()
        s = streams.get(OUT)
        if s: level.append(got - (now() - s[0]) * hz)

try:
    while True:
        if select.select([io], [], [], STEP)[0]:
            b = io.recv(1 << 16)
            if not b: break
            buf += b
            while len(buf) >= (h := 16 if ready else 12):  # dopo i saluti i numeri sono a 64 bit
                kind, n, id = struct.unpack("<IIQ" if h == 16 else "<III", buf[:h])
                if len(buf) < h + n: break
                packet(kind, id, buf[h:h + n]); buf = buf[h + n:]
        tick()
except (BrokenPipeError, ConnectionResetError, KeyboardInterrupt):
    pass
with wave.open(a.wav, "wb") as w:
    w.setparams((1, 2, hz, 0, "NONE", "")); w.writeframes(bytes(heard))
if delays:
    # La prima può aspettare che il pianoforte sia pronto.
    print(f"[finta] dal tasto al suono: {len(delays)} note, di solito {sorted(delays)[len(delays) // 2]:.1f} ms, la prima {delays[0]:.0f} ms")
if len(level) > 2000:
    k = len(level) // 4
    print(f"[finta] fotogrammi in pancia: {sum(level[k:2 * k]) / k:.0f} a un quarto, {sum(level[-k:]) / k:.0f} alla fine")
