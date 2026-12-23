"""Tastiera e cuffie Bluetooth classiche per `usb_radio_le.py`. La tastiera vuole il numero mostrato, ha i tasti
del suono e una luce, e da abbinata richiama lei; le cuffie ricevono SBC (salvato in un file, per riascoltarlo),
premono i loro tasti e aspettano di essere chiamate."""
import os, struct, time

KEYS = bytes.fromhex("05010906a101 8501 050719e029e71500250175019508 8102 950175088101 95057501050819012905 9102 95017503 9101 0507190029651500256575089506 8100c0"
                     "050c0901a101 8502 1900 2aff03 26ff03 7510 9501 8100 c0".replace(" ", ""))
u16 = lambda *v: struct.pack("<%dH" % len(v), *v)
de = lambda t, b: bytes([t, len(b)]) + b

class Dev:
    def __init__(s, le, name, h, cod, sbc):
        s.le, s.name, s.h, s.cod, s.sbc = le, name, h, cod, sbc
        s.addr = bytes([h, 7, 7, 7, 7, 7]); s.key = None; s.drop()

    def drop(s):
        s.up = s.crypt = False; s.chans = {}; s.next = 0x90; s.part = b""; s.at = s.wake = 0; s.typing = False
        s.media = None; s.n = 0

    def say(s, cid, m): s.le.radio(s.h, struct.pack("<HH", len(m), cid) + m, 1021)
    def sig(s, op, id, *v): b = u16(*v); s.say(1, bytes([op, id, len(b), 0]) + b)
    def his(s, psm, k=0): return [c for c in sorted(s.chans.items()) if c[1][0] == psm][k][1][1]

    def dial(s, psm):
        s.next += 1; s.chans[s.next] = [psm, 0, 0]; s.sig(2, s.next, psm, s.next)

    def sdp(s, m):
        n = m[3] << 8 | m[4]; b = m[5:5 + n]
        hid = b"\x19\x11\x24" in b; r = b""
        if hid and not s.sbc:
            d = de(0x35, de(0x35, b"\x08\x22" + de(0x25, KEYS))); r = b"\x09\x02\x06" + d
        elif b"\x19\x11\x0b" in b and s.sbc: r = b"\x09\x00\x01" + de(0x35, b"\x19\x11\x0b")
        all_ = de(0x35, de(0x35, r) if r else b"")
        i = b[-1] if b[-1] and b[-2] == 1 else 0
        p = all_[i:i + 50]; more = bytes([1, i + 50]) if i + 50 < len(all_) else b"\0"
        o = struct.pack(">H", len(p)) + p + more
        return b"\x07" + m[1:3] + struct.pack(">H", len(o)) + o

    def avdtp(s, m):
        op = m[1]; r = b""
        if op == 1: r = b"\x04\x08"
        elif op == 2: r = bytes([1, 0, 7, 6, 0, 0, 0xFF, 0xFF, 2, 53])
        elif op == 3:
            s.conf = m[8:12]
            if m[4:8] != b"\x01\x00\x07\x06": s.le.die("configurazione " + m.hex())
        elif op == 7: s.le.say(s.name, "comincia il suono", s.conf.hex()); open(s.sbc, "wb").close(); s.seq = None; s.n = 0; s.first = time.time()
        elif op == 9: s.le.say(s.name, "fermo dopo", s.n, "pezzi in", round(time.time() - s.first, 2), "s")
        return bytes([m[0] | 2, op]) + r

    def data(s, m):
        n, cid = struct.unpack("<HH", m[:4]); m = m[4:]
        if cid == 1: return s.signal(m)
        psm, his, _ = s.chans[cid]
        if psm == 1: s.say(his, s.sdp(m))
        elif not s.crypt: s.le.die("dati in chiaro")
        elif psm == 0x13: s.le.say(s.name, "luci", m.hex())
        elif psm == 0x19 and cid == s.media:
            seq = m[2] << 8 | m[3]
            if s.seq is not None and seq != s.seq + 1 & 0xFFFF: s.le.die("pacchetti di suono saltati")
            s.seq = seq; s.n += m[12]
            if s.n == m[12]: s.at = time.time() + 0.5
            open(s.sbc, "ab").write(m[13:])
        elif psm == 0x19: s.say(his, s.avdtp(m))

    def signal(s, m):
        op, id = m[0], m[1]; v = struct.unpack("<%dH" % (len(m) // 2 - 2), m[4:len(m) & ~1])
        if op == 2:
            if v[0] != 1 and not s.crypt: s.le.die("canale in chiaro")
            s.next += 1; s.chans[s.next] = [v[0], v[1], 0]
            if v[0] == 0x19 and any(c[0] == 0x19 for k, c in s.chans.items() if k != s.next): s.media = s.next
            s.sig(3, id, s.next, v[1], 0, 0); s.sig(4, 7, v[1], 0, 0x0201, 900)
        elif op == 3 and v[2] == 0: s.chans[v[1]][1] = v[0]; s.sig(4, 7, v[0], 0)
        elif op == 4:
            s.sig(5, id, s.chans[v[0]][1], 0, 0); s.chans[v[0]][2] = 1
            if s.chans[v[0]][0] == 0x13: s.at = time.time() + 0.6
        elif op == 6: s.chans.pop(v[0], None); s.sig(7, id, v[0], v[1])

    def tick(s):
        now = time.time()
        if s.typing:
            n = s.le.shown()
            if n: s.typing = False; s.paired()
        if s.up and s.at and now > s.at:
            s.at = 0
            if s.sbc:
                # Volume su, giù; pausa.
                for k in (0x41, 0xC1, 0x46, 0xC6):
                    s.say(s.his(0x17), bytes([0x20, 0x11, 0x0E, 0, 0x48, 0x7C, k, 0]))
                s.le.say(s.name, "tasti premuti")
            else:
                c = s.his(0x13)
                for r in (b"\xA1\x01\0\0\x39\0\0\0\0\0", b"\xA1\x01" + bytes(8), b"\xA1\x02\xEA\0", b"\xA1\x02\0\0", b"\xA1\x02\xE9\0", b"\xA1\x02\0\0"): s.say(c, r)
                s.le.say(s.name, "rapporti mandati")
        # Da abbinata e sola, la tastiera richiama.
        if not s.up and s.key and not s.sbc and s.le.listening:
            if not s.wake: s.wake = now + 1
            elif now > s.wake: s.wake = now + 3; s.le.event(4, s.addr + struct.pack("<I", s.cod)[:3] + b"\x01")

    def paired(s):
        s.key = os.urandom(16)
        s.le.event(0x18, s.addr + s.key + b"\x05"); s.le.event(6, struct.pack("<BH", 0, s.h)); s.le.save()

    def arrive(s): s.drop(); s.up = True; s.le.event(3, struct.pack("<BH", 0, s.h) + s.addr + b"\x01\x00"); s.le.say(s.name, "collegato")

class Classic:
    def __init__(s, le, sbc):
        s.le = le
        s.devs = [Dev(le, "Tastiera classica", 0x50, 0x2540, None), Dev(le, "Cuffie", 0x51, 0x240418, sbc)]

    def command(s, op, p):
        """Vero se il comando era per noi."""
        ev = s.le.event
        d = next((d for d in s.devs if d.addr == p[:6]), None)
        h = struct.unpack("<H", p[:2])[0] & 0xFFF if len(p) > 1 else 0
        dh = next((d for d in s.devs if d.h == h and d.up), None)
        status = lambda: ev(0x0F, struct.pack("<BBH", 0, 1, op))
        done = lambda r=b"": ev(0x0E, struct.pack("<BHB", 1, op, 0) + r)
        if op == 0x0C1A: s.le.listening = p[0] == 2; done()
        elif op == 0x0401:
            status()
            for d in s.devs:
                nm = d.name.encode(); eir = bytes([len(nm) + 1, 9]) + nm
                ev(0x2F, b"\x01" + d.addr + bytes([1, 0]) + struct.pack("<I", d.cod)[:3] + b"\0\0\xC0" + eir.ljust(240, b"\0"))
            ev(0x22, b"\x01" + bytes([9] * 6) + bytes([1, 0, 0x80, 6, 4, 0, 0, 0xC0])); ev(1, b"\0")
        elif op == 0x0419: status(); ev(7, b"\0" + p[:6] + b"Stampante\0".ljust(248, b"\0"))
        elif op == 0x0405:
            status()
            if d.sbc: d.arrive()
            else: ev(3, b"\x04\0\0" + p[:6] + b"\x01\0") if d.key else d.arrive()
        elif op == 0x0408: done(p[:6])
        elif op == 0x0409: status(); d.arrive()
        elif op == 0x040A: status()
        elif op == 0x0411 and dh: status(); ev(0x17, dh.addr)
        elif op == 0x040B:
            done(p[:6])
            if d.key != p[6:]: s.le.die("chiave classica")
            ev(6, struct.pack("<BH", 0, d.h)); s.le.say(d.name, "riconosciuto")
        elif op == 0x040C: done(p[:6]); ev(0x31, d.addr)
        elif op == 0x042B:
            done(p[:6]); ev(0x32, d.addr + bytes([3 if d.sbc else 2, 0, 4]))
            if d.sbc: ev(0x33, d.addr + struct.pack("<I", 111111))
            else: ev(0x3B, d.addr + struct.pack("<I", 654321)); d.typing = True
        elif op == 0x042C: done(p[:6]); d.paired()
        elif op == 0x0413 and dh: status(); dh.crypt = True; ev(8, struct.pack("<BHB", 0, h, 1)); s.le.say(dh.name, "cifrato")
        elif op == 0x1408: done(struct.pack("<HB", h, 16))
        elif op == 0x0406 and dh: status(); dh.drop(); ev(5, struct.pack("<BHB", 0, h, 0x16))
        else: return False
        return True
