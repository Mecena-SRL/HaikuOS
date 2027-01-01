#!/usr/bin/env python3
"""Una scheda di rete USB (CDC-NCM o ECM) che non esiste, attaccata a QEMU col protocollo usbredir. I frame vanno e
vengono da una rete di QEMU per UDP. SIGUSR1 la stacca e la riattacca.

    usb-rete-finta.py presa.sock telefono|realtek|rtl8153 porta-qui porta-qemu [--staccata]

telefono: una configurazione, high speed. realtek: come un RTL8156, SuperSpeed, con la configurazione privata
per prima e quella NCM per seconda. Controlla ogni blocco che riceve: uno sbagliato la ferma. rtl8153: ECM nella seconda
configurazione, con gli avvisi del cavo (staccato all'inizio, dopo mezzo secondo collegato); SIGUSR2 stacca e riattacca
il cavo. Senza cavo non prende né dà frame, e un frame mandato lo stesso la ferma dopo un decimo di secondo.
"""
import os, select, signal, socket, struct, sys, time

sock, kind_, here_port, qemu_port = sys.argv[1], sys.argv[2], int(sys.argv[3]), int(sys.argv[4])
ECM = kind_ == "rtl8153"
RTL = kind_ == "realtek" or ECM
SPEED, MPS, CFG = (3, 1024, 2) if RTL else (2, 512, 1)
VID, PID, MAC = (0x0BDA, 0x8153, "02ABCDEF0153") if ECM else (0x0BDA, 0x8156, "02ABCDEF0156") if RTL else (0x18D1, 0x4EEC, "02ABCDEF0001")
NOTIFY, IN, OUT = 0x81, 0x82, 0x03
NAMES = ["", "Haiku", kind_, MAC]
NTB = 16384

def ep(addr, typ, size, every):
    # SuperSpeed: ogni endpoint ha il suo descrittore compagno.
    return [7, 5, addr, typ, size & 255, size >> 8, every] + ([6, 0x30, 0, 0, 0, 0] if RTL else [])

def config(n):
    if n != CFG:
        c = [9, 4, 0, 0, 2, 0xFF, 0xFF, 0, 0] + ep(0x81, 2, MPS, 0) + ep(0x02, 2, MPS, 0)
        ifaces = 1
    elif ECM:
        c = [8, 11, 0, 2, 2, 6, 0, 0, 9, 4, 0, 0, 1, 2, 6, 0, 0, 5, 0x24, 0, 0x10, 1, 5, 0x24, 6, 0, 1]
        c += [13, 0x24, 15, 3, 0, 0, 0, 0, 0xEA, 5, 0, 0, 0] + ep(NOTIFY, 3, 16, 8)
        c += [9, 4, 1, 0, 0, 10, 0, 0, 0, 9, 4, 1, 1, 2, 10, 0, 0, 0] + ep(IN, 2, MPS, 0) + ep(OUT, 2, MPS, 0)
        ifaces = 2
    else:
        c = [8, 11, 0, 2, 2, 13, 0, 0, 9, 4, 0, 0, 1, 2, 13, 0, 0, 5, 0x24, 0, 0x10, 1, 5, 0x24, 6, 0, 1]
        c += [13, 0x24, 15, 3, 0, 0, 0, 0, 0xEA, 5, 0, 0, 0, 6, 0x24, 0x1A, 0, 1, 0] + ep(NOTIFY, 3, 16, 9)
        c += [9, 4, 1, 0, 0, 10, 0, 1, 0, 9, 4, 1, 1, 2, 10, 0, 1, 0] + ep(IN, 2, MPS, 0) + ep(OUT, 2, MPS, 0)
        ifaces = 2
    return bytes([9, 2]) + struct.pack("<H", len(c) + 9) + bytes([ifaces, n, 0, 0x80, 50] + c)

DEVICE = struct.pack("<BBHBBBBHHHBBBB", 18, 1, 0x300 if RTL else 0x200, 0xEF, 2, 1, 9 if RTL else 64, VID, PID, 0x100, 1, 2, 0, CFG)
NTBP = struct.pack("<HHIHHHHIHHHH", 28, 1, 65536, 4, 0, 4, 0, NTB, 4, 2, 8, 0)
if os.path.exists(sock): os.unlink(sock)
srv = socket.socket(socket.AF_UNIX); srv.bind(sock); srv.listen(1)
net = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
net.setsockopt(socket.SOL_SOCKET, socket.SO_RCVBUF, 1 << 22)
net.bind(("127.0.0.1", here_port))
io = srv.accept()[0]

start = 0
ready, plugged, want = False, False, "--staccata" not in sys.argv
cfg, alt, ntb_in = 0, 0, 65536
waits, frames, buf, seq = [], [], b"", 0
count = {"blocchi": 0, "frame": 0, "vuoti": 0, "insieme": 0}

def toggle(*_):
    global want
    want = not want
signal.signal(signal.SIGUSR1, toggle)
# Cavo: com'è, da quando, avvisi da mandare e se l'ospite li ascolta.
cable, since, notes, hears = not ECM, 0, [], False

def plug(*_):
    global cable, since
    cable, since = not cable, time.time()
    notes.append(bytes([0xA1, 0, int(cable), 0, 0, 0, 0, 0]))
    if cable: notes.append(bytes([0xA1, 0x2A, 0, 0, 0, 0, 8, 0]) + struct.pack("<II", 10**9, 10**9))
    say("cavo", "collegato" if cable else "staccato")
if ECM: signal.signal(signal.SIGUSR2, plug)
say = lambda *x: print(f"[{kind_}]", *x, flush=True)

def die(why):
    say("BLOCCO SBAGLIATO:", why); sys.exit(1)

def send(k, id, body=b"", data=b""):
    io.sendall(struct.pack("<IIQ" if ready else "<III", k, len(body) + len(data), id) + body + data)

def tables():
    iface, cls, sub, proto = [bytearray(32) for _ in range(4)]
    kind, every, owner, size = bytearray(b"\xff" * 32), bytearray(32), bytearray(32), [0] * 32
    kind[0] = kind[16] = 0
    if cfg in (0, CFG):
        n = 2; iface[1] = 1; cls[0], sub[0], cls[1] = 2, 6 if ECM else 13, 10; proto[1] = int(not ECM)
        on = [(NOTIFY, 3, 9, 0, 16)] + ([(IN, 2, 0, 1, MPS), (OUT, 2, 0, 1, MPS)] if alt else [])
    else:
        n = 1; cls[0] = sub[0] = 0xFF
        on = [(0x81, 2, 0, 0, MPS), (0x02, 2, 0, 0, MPS)]
    for e, k, v, i, s in on:
        x = (e & 0x80) >> 3 | e & 15
        kind[x], every[x], owner[x], size[x] = k, v, i, s
    send(4, 0, struct.pack("<I", n) + iface + cls + sub + proto)
    send(5, 0, bytes(kind + every + owner) + struct.pack("<32H", *size))

def control(req, typ, val, idx, n, data):
    global ntb_in
    if (typ, req) == (0x80, 6):
        k, i = val >> 8, val & 255
        if k == 1: return DEVICE
        if k == 2 and i < CFG: return config(i + 1)
        if k == 3 and i < len(NAMES):
            s = NAMES[i].encode("utf-16le") if i else b"\x09\x04"
            return bytes([len(s) + 2, 3]) + s
        return None
    if cfg != CFG: return None
    if ECM: return b"" if (typ, req) == (0x21, 0x43) else None
    if (typ, req) == (0xA1, 0x80): return NTBP
    if (typ, req) == (0x21, 0x86):
        ntb_in = struct.unpack("<I", data[:4])[0]; say("blocchi in entrata fino a", ntb_in); return b""
    if (typ, req) == (0x21, 0x84):
        if alt: die("formato cambiato a interfaccia accesa")
        return b""
    return b"" if (typ, req) == (0x21, 0x43) else None

def unpack(b):
    """Un blocco NTB, controllato riga per riga: i frame vanno in rete."""
    if not b:
        count["vuoti"] += 1; return
    count["blocchi"] += 1
    if ECM:
        if not cable:
            if time.time() - since > 0.1: die("frame senza cavo")
            return
        if not 14 <= len(b) <= 1514: die(f"frame lungo {len(b)}")
        count["frame"] += 1
        net.sendto(b, ("127.0.0.1", qemu_port)); return
    sig, hl, _, size, t = struct.unpack("<4sHHHH", b[:12])
    if sig != b"NCMH" or hl != 12 or size != len(b) or len(b) > NTB or t % 8: die("intestazione")
    sig, tl, nxt = struct.unpack("<4sHH", b[t:t + 8])
    if sig != b"NCM0" or tl < 16 or tl % 4 or nxt: die("tabella")
    v = struct.unpack(f"<{(tl - 8) // 2}H", b[t + 8:t + tl])
    if v[-2:] != (0, 0): die("tabella senza fine")
    for at, n in zip(v[:-2:2], v[1:-2:2]):
        if at % 4 != 2 or at + n > len(b) or not 14 <= n <= 1514: die(f"frame a {at} lungo {n}")
        count["frame"] += 1
        net.sendto(b[at:at + n], ("127.0.0.1", qemu_port))

def deliver():
    """Tutti i frame pronti in un blocco solo, a chi aspetta: due tabelle se sono più di uno."""
    global seq
    while waits and frames and alt:
        id, room = waits.pop(0)
        if ECM:
            b = frames.pop(0)
            send(101, id, struct.pack("<BBHIH", IN, 0, len(b), 0, 0), b); continue
        room = min(room, ntb_in, NTB)
        take, size = [], 12
        while frames and size + len(frames[0]) + 48 <= room:
            take.append(frames.pop(0)); size += len(take[-1]) + 12
        count["insieme"] = max(count["insieme"], len(take))
        b = bytearray(b"NCMH" + struct.pack("<HHHH", 12, seq, 0, 0)); seq = seq + 1 & 0xFFFF
        link = 10
        half = [take[:len(take) // 2], take[len(take) // 2:]]
        for group in [g for g in half if g]:
            refs = []
            for f in group:
                b += bytes(-len(b) % 4); refs += [len(b), len(f)]; b += f
            b += bytes(-len(b) % 4)
            struct.pack_into("<H", b, link, len(b))
            link = len(b) + 6
            b += b"NCM0" + struct.pack(f"<HH{len(refs) + 2}H", 12 + 2 * len(refs), 0, *refs, 0, 0)
        struct.pack_into("<H", b, 8, len(b))
        send(101, id, struct.pack("<BBHIH", IN, 0, len(b) & 0xFFFF, 0, len(b) >> 16), bytes(b))

def packet(k, id, b):
    global ready, cfg, alt, hears, since, start
    if k == 0:
        send(0, 0, b"usb-rete-finta".ljust(64, b"\0"), struct.pack("<I", 1 << 1 | 1 << 4 | 1 << 5 | 1 << 6)); ready = True
    elif k in (6, 7):
        if k == 6: cfg, alt = b[0], 0; say("configurazione", cfg); tables()
        send(8, id, bytes([0, cfg]))
    elif k == 9:
        if b[0] == 1: alt = b[1]
        say("interfaccia", b[0], "impostazione", b[1]); tables(); send(11, id, bytes([0, b[0], b[1]]))
    elif k == 10:
        send(11, id, bytes([0, b[0], alt if b[0] == 1 else 0]))
    elif k == 15:
        hears = True; say("ascolta gli avvisi")
        # Come quelli veri: prima «staccato», e quando il collegamento si è accordato «collegato».
        if ECM: notes.append(bytes([0xA1, 0, 0, 0, 0, 0, 0, 0])); since = time.time(); start = since + 0.5
        send(17, id, bytes([0, b[0]]))
    elif k == 16:
        hears = False; send(17, id, bytes([0, b[0]]))
    elif k == 21:
        waits[:] = [w for w in waits if w[0] != id]
        send(101, id, struct.pack("<BBHIH", IN, 1, 0, 0, 0))
    elif k == 100:
        e, req, typ, _, val, idx, n = struct.unpack("<BBBBHHH", b[:10])
        r = control(req, typ, val, idx, n, b[10:])
        r = None if r is None else r[:n]
        size = n if typ < 0x80 and r is not None else len(r or b"")
        send(100, id, struct.pack("<BBBBHHH", e, req, typ, 4 if r is None else 0, val, idx, size), r or b"")
    elif k == 101:
        e, _, n, _, hi = struct.unpack("<BBHIH", b[:10])
        if e & 0x80: waits.append((id, n | hi << 16))
        else:
            unpack(b[10:]); send(101, id, struct.pack("<BBHIH", e, 0, n, 0, hi))

try:
    while True:
        if ready and want != plugged:
            plugged = want
            if want:
                cfg = alt = 0; ntb_in = 65536; tables()
                send(1, 0, struct.pack("<BBBBHHH", SPEED, 0xEF, 2, 1, VID, PID, 0x100))
            else:
                send(2, 0); waits.clear(); frames.clear()
                cfg = alt = 0
            say("attaccata" if want else "staccata")
        for s in select.select([io, net], [], [], 0.1)[0]:
            if s is net:
                frames.append(net.recv(2048)); del frames[:-512]
            else:
                d = io.recv(1 << 16)
                if not d: raise BrokenPipeError
                buf += d
                while len(buf) >= (h := 16 if ready else 12):
                    k, n, id = struct.unpack("<IIQ" if h == 16 else "<III", buf[:h])
                    if len(buf) < h + n: break
                    packet(k, id, buf[h:h + n]); buf = buf[h + n:]
        # Senza rete (staccata o non ancora accesa) i frame si perdono.
        if not alt or not cable: frames.clear()
        if start and time.time() > start:
            start = 0
            if not cable: plug()
        while hears and notes:
            b = notes.pop(0); seq += 1
            send(103, seq, struct.pack("<BBH", NOTIFY, 0, len(b)), b)
        deliver()
except (BrokenPipeError, ConnectionResetError, KeyboardInterrupt):
    pass
say(", ".join(f"{k} {v}" for k, v in count.items()))
