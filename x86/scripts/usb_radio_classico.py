"""Tastiera Bluetooth classica per `usb_radio_le.py`: vuole il numero mostrato, ha i tasti del suono e una luce, e da
abbinata richiama lei. Le cuffie stanno in `usb_radio_cuffie.py`."""
import os, struct, time

KEYS = bytes.fromhex("05010906a101 8501 050719e029e71500250175019508 8102 950175088101 95057501050819012905 9102 95017503 9101 0507190029651500256575089506 8100c0"
                     "050c0901a101 8502 1900 2aff03 26ff03 7510 9501 8100 c0".replace(" ", ""))
u16 = lambda *v: struct.pack("<%dH" % len(v), *v)
de = lambda t, b: bytes([t, len(b)]) + b

class Tastiera:
    name, h, cod = "Tastiera classica", 0x51, 0x2540
    addr = bytes([h, 7, 7, 7, 7, 7])
    def __init__(s, le): s.le, s.key = le, None; s.drop()

    def drop(s):
        s.up = s.crypt = False; s.chans = {}; s.next = 0x90; s.part = b""; s.at = s.wake = 0; s.typing = False

    def say(s, cid, m): s.le.radio(s.h, struct.pack("<HH", len(m), cid) + m, 1021)
    def sig(s, op, id, *v): b = u16(*v); s.say(1, bytes([op, id, len(b), 0]) + b)
    def his(s, psm, k=0): return [c for c in sorted(s.chans.items()) if c[1][0] == psm][k][1][1]

    def dial(s, psm):
        s.next += 1; s.chans[s.next] = [psm, 0, 0]; s.sig(2, s.next, psm, s.next)

    def sdp(s, m):
        n = m[3] << 8 | m[4]; b = m[5:5 + n]
        hid = b"\x19\x11\x24" in b; r = b""
        if hid:
            d = de(0x35, de(0x35, b"\x08\x22" + de(0x25, KEYS))); r = b"\x09\x02\x06" + d
        all_ = de(0x35, de(0x35, r) if r else b"")
        i = b[-1] if b[-1] and b[-2] == 1 else 0
        p = all_[i:i + 50]; more = bytes([1, i + 50]) if i + 50 < len(all_) else b"\0"
        o = struct.pack(">H", len(p)) + p + more
        return b"\x07" + m[1:3] + struct.pack(">H", len(o)) + o

    def data(s, m):
        n, cid = struct.unpack("<HH", m[:4]); m = m[4:]
        if cid == 1: return s.signal(m)
        psm, his, _ = s.chans[cid]
        if psm == 1: s.say(his, s.sdp(m))
        elif not s.crypt: s.le.die("dati in chiaro")
        elif psm == 0x13: s.le.say(s.name, "luci", m.hex())

    def signal(s, m):
        op, id = m[0], m[1]; v = struct.unpack("<%dH" % (len(m) // 2 - 2), m[4:len(m) & ~1])
        if op == 2:
            if v[0] != 1 and not s.crypt: s.le.die("canale in chiaro")
            s.next += 1; s.chans[s.next] = [v[0], v[1], 0]
            s.sig(3, id, s.next, v[1], 0, 0); s.sig(4, 7, v[1], 0, 0x0201, 900)
        elif op == 3 and v[2] == 0: s.chans[v[1]][1] = v[0]; s.sig(4, 7, v[0], 0)
        elif op == 4:
            s.sig(5, id, s.chans[v[0]][1], 0, 0); s.chans[v[0]][2] = 1
            if s.chans[v[0]][0] == 0x13: s.at = time.time() + 0.6
        elif op == 6: s.chans.pop(v[0], None); s.sig(7, id, v[0], v[1])

    def tick(s):
        now = time.time()
        if s.typing:
            if s.shown(): s.typing = False; s.paired()
        if s.up and s.at and now > s.at:
            s.at = 0
            c = s.his(0x13)
            for r in (b"\xA1\x01\0\0\x39\0\0\0\0\0", b"\xA1\x01" + bytes(8), b"\xA1\x02\xEA\0", b"\xA1\x02\0\0", b"\xA1\x02\xE9\0", b"\xA1\x02\0\0"): s.say(c, r)
            s.le.say(s.name, "rapporti mandati")
        # Da abbinata e sola, la tastiera richiama.
        if not s.up and s.key and s.le.cuffie.scan & 2:
            if not s.wake: s.wake = now + 1
            elif now > s.wake: s.wake = now + 3; s.le.event(4, s.addr + struct.pack("<I", s.cod)[:3] + b"\x01")

    def paired(s):
        s.key = os.urandom(16)
        s.le.event(0x18, s.addr + s.key + b"\x05"); s.le.event(6, struct.pack("<BH", 0, s.h)); s.le.save()

    def arrive(s): s.drop(); s.up = True; s.le.event(3, struct.pack("<BH", 0, s.h) + s.addr + b"\x01\x00"); s.le.say(s.name, "collegato")

    def shown(s): return b"prova scrivi 654321" in open(s.le.log, "rb").read()

    def command(s, op, p):
        """Vero se il comando era per lei, o per una stampante senza nome che in aria non fa altro."""
        ev = s.le.event; h = struct.unpack("<H", p[:2])[0] & 0xFFF if len(p) > 1 else 0
        status = lambda: ev(0x0F, struct.pack("<BBH", 0, 1, op))
        done = lambda r=b"": ev(0x0E, struct.pack("<BHB", 1, op, 0) + r)
        if op == 0x0419 and p[:6] == bytes([8] * 6): status(); ev(7, b"\0" + p[:6] + b"Stampante\0".ljust(248, b"\0")); return True
        if p[:6] != s.addr and not (s.up and h == s.h and op in (0x0406, 0x0411, 0x0413, 0x1408)): return False
        if op == 0x0419: s.le.die("ha già detto il nome")
        elif op == 0x0405: status(); ev(3, b"\x04\0\0" + p[:6] + b"\x01\0") if s.key else s.arrive()
        elif op == 0x0408: done(p[:6])
        elif op == 0x0409: status(); s.arrive()
        elif op == 0x040A: status()
        elif op == 0x0411: status(); ev(0x17, s.addr)
        elif op == 0x040B:
            done(p[:6])
            if s.key != p[6:]: s.le.die("chiave classica")
            ev(6, struct.pack("<BH", 0, s.h)); s.le.say(s.name, "riconosciuto")
        elif op == 0x040C: done(p[:6]); ev(0x31, s.addr)
        elif op == 0x042B:
            done(p[:6]); ev(0x32, s.addr + bytes([2, 0, 4]))
            ev(0x3B, s.addr + struct.pack("<I", 654321)); s.typing = True
        elif op == 0x0413: status(); s.crypt = True; ev(8, struct.pack("<BHB", 0, h, 1)); s.le.say(s.name, "cifrato")
        elif op == 0x1408: done(struct.pack("<HB", h, 16))
        elif op == 0x0406: status(); s.drop(); ev(5, struct.pack("<BHB", 0, h, 0x16))
        else: return False
        return True
