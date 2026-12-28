"""Cuffie classiche per `usb_radio_le.py`: chiavi, canali, suono (A2DP: SBC, e con `aac` anche AAC), tasti e volume (AVRCP); il microfono
è in `usb_radio_voce.py`. Il suono di ogni ascolto finisce, com'è, in un file (`…-musica-N.sbc`, o `.aac` coi messaggi LATM e
davanti a ognuno due byte di lunghezza), e si dice quanti pacchetti erano e il buco più lungo fra due."""
import os, struct, time
from usb_radio_voce import CARD, Voce

ME = bytes([9, 9, 9, 9, 9, 9])
H = 0x50
w = lambda *x: struct.pack(f"<{len(x)}H", *x)

class Cuffie:
    addr = ME
    def __init__(s, le, base, aac):
        s.aac, s.codec = aac, 0; s.voce = Voce(s, base)
        s.le, s.base, s.songs, s.key, s.scan = le, base, 0, None, 0; s.drop()

    def drop(s):
        s.up = s.crypt = False; s.paging = 0; s.part = b""; s.chans = {}; s.n = 0x60; s.off = time.time(); s.plays = None; s.vol = 64; s.voce.drop()

    say = lambda s, *x: s.le.say("Cuffie", *x)
    ev = lambda s, c, *p: s.le.event(c, b"".join(p))

    def connect(s):
        s.paging = 0; s.up = True; s.ev(3, b"\0", w(H), ME, b"\1\0"); s.say("collegate")

    def command(s, op, p):
        """Vero se il comando era per loro."""
        mine = p[:6] == ME or p[:2] == w(H)
        if op == 0x0C1A: s.scan = p[0]; return False
        if s.up and s.voce.command(op, p): return True
        if not mine or op not in (0x405, 0x406, 0x408, 0x409, 0x40B, 0x40C, 0x411, 0x413, 0x419, 0x42B, 0x42C, 0x1408): return False
        if op in (0x405, 0x406, 0x409, 0x411, 0x413, 0x419): s.ev(0x0F, b"\0\1", w(op))
        else: s.ev(0x0E, b"\1", w(op), b"\0", p[:2] + b"\x10" if op == 0x1408 else p[:6])
        if op == 0x405: s.paging = time.time() + 0.3
        elif op == 0x406: s.close(0x16)
        elif op == 0x408: s.paging = 0; s.ev(3, b"\2\0\0", ME, b"\1\0")
        elif op == 0x409: s.connect()
        elif op == 0x411: s.ev(0x17, ME)
        elif op == 0x40B: s.ev(6, bytes([0 if p[6:] == s.key else 6]), w(H))
        elif op == 0x40C: s.ev(0x31, ME)
        elif op == 0x42B: s.ev(0x32, ME, b"\3\0\4"); s.ev(0x33, ME, struct.pack("<I", 123456))
        elif op == 0x42C: s.key = os.urandom(16); s.le.save(); s.ev(0x18, ME, s.key, b"\4"); s.ev(6, b"\0", w(H))
        elif op == 0x413: s.crypt = True; s.ev(8, b"\0", w(H), b"\1"); s.say("cifrate")
        return True

    def close(s, why):
        if s.up: s.voce.hang(why); s.stop(); s.drop(); s.ev(5, b"\0", w(H), bytes([why])); s.say("lasciate")

    def send(s, cid, m):
        m = w(len(m), cid) + m
        for i in range(0, len(m), 300): x = m[i:i + 300]; s.le.acl(w(H | (1 if i else 2) << 12, len(x)) + x)

    def sig(s, code, id, d): s.send(1, struct.pack("<BBH", code, id, len(d)) + d)

    def data(s, first, b):
        s.part = b if first else s.part + b
        if len(s.part) < 4 or len(s.part) < 4 + struct.unpack("<H", s.part[:2])[0]: return
        cid, m, s.part = struct.unpack("<H", s.part[2:4])[0], s.part[4:], b""
        if cid == 1: return s.signal(m)
        if cid not in s.chans: s.le.die("canale delle cuffie")
        psm, ours = s.chans[cid]
        if psm == 0x17: s.keys(ours, m)
        elif psm == 3: s.voce.serial(ours, m)
        elif psm == 1 and m[0] == 6: s.send(ours, bytes([7]) + m[1:3] + bytes([0, len(CARD) + 3, 0, len(CARD)]) + CARD + b"\0")
        elif cid == min(c for c, x in s.chans.items() if x[0] == 0x19): s.avdtp(ours, m)
        else: s.sound(m)

    def signal(s, m):
        code, id, d = m[0], m[1], m[4:]
        if code == 2:
            if not s.crypt: s.le.die("canale prima della cifratura")
            psm, ours = struct.unpack("<HH", d); s.n += 1; s.chans[s.n] = (psm, ours)
            s.sig(3, id, w(s.n, ours, 0, 0)); s.sig(4, 9, w(ours, 0) + b"\1\2" + w(895))
        elif code == 6: s.chans.pop(struct.unpack("<HH", d)[0], None); s.sig(7, id, d)
        elif code == 4: s.sig(5, id, w(s.chans[struct.unpack("<H", d[:2])[0]][1], 0, 0))

    def avdtp(s, ours, m):
        h, sig, p = m[0], m[1], m[2:]
        if h & 3: return
        r = b""
        if sig == 1: r = b"\x04\x08" + (b"\x08\x08" if s.aac else b"")
        elif sig in (2, 12) and p[0] >> 2 == 2: r = bytes([1, 0, 7, 8, 0, 2, 0xC0, 1, 0x8C, 0x83, 0xE8, 0, 8, 0])
        elif sig in (2, 12): r = bytes([1, 0, 7, 6, 0, 0, 0xFF, 0xFF, 2, 53, 8, 0])
        elif sig == 3: s.codec = p[7]; s.say("suono scelto", "AAC" if s.codec else "SBC", p[8:6 + p[5]].hex())
        elif sig == 7: s.plays = [0, 0, 0, None]; s.lost = 0; s.songs += 1; s.file = f"{s.base}-musica-{s.songs}.{'aac' if s.codec else 'sbc'}"; open(s.file, "wb").close()
        elif sig == 9: s.stop()
        s.send(ours, bytes([h | 2, sig]) + r)
        if sig == 6: s.send(ours, b"\x50\x0D\x04\x07\x08")

    def stop(s):
        if s.plays: s.say(f"ascolto finito: {s.plays[0]} pacchetti, buco più lungo {s.plays[2] * 1000:.0f} ms, persi {s.lost}")
        s.plays = None

    def sound(s, m):
        seq, now = struct.unpack(">H", m[2:4])[0], time.time()
        if not s.plays: s.le.die("suono a cuffie che dormono")
        n, last, gap, was = s.plays
        if n: s.lost += seq - was - 1 & 0xFFFF; gap = max(gap, now - last)
        s.plays = [n + 1, now, gap, seq]
        if m[1] != (0xE0 if s.codec else 0x60): s.le.die("tipo RTP")
        open(s.file, "ab").write(struct.pack(">H", len(m) - 12) + m[12:] if s.codec else m[13:])
        if n == 20: s.press(0x4B)

    def press(s, k):
        ours = next(o for p, o in s.chans.values() if p == 0x17)
        for k in (k, k | 0x80): s.send(ours, bytes([0x10, 0x11, 0x0E, 0, 0x48, 0x7C, k, 0]))

    def keys(s, ours, m):
        if m[0] & 2: return
        r = lambda kind, d: s.send(ours, bytes([m[0] | 2, 0x11, 0x0E, kind, 0x48, 0, 0, 0x19, 0x58]) + d)
        pdu = m[9]
        if pdu == 0x10: r(0x0C, bytes([0x10, 0, 0, 3, 3, 1, 0x0D]))
        elif pdu == 0x31: r(0x0F, bytes([0x31, 0, 0, 2, 0x0D, s.vol]))
        elif pdu == 0x50: s.vol = m[13]; s.say("volume", s.vol); r(9, bytes([0x50, 0, 0, 1, s.vol]))

    def tick(s):
        now = time.time(); s.voce.tick()
        if s.paging and now > s.paging: s.connect()
        # Accese e sole: chiamano chi conoscono, se le ascolta.
        elif not s.up and s.key and s.scan & 2 and now - s.off > 1:
            s.off = now; s.say("chiamano"); s.ev(4, ME, b"\4\4\x24\1")
