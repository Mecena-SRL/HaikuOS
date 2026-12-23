"""Controller Bluetooth nati vuoti, per `usb-radio-finta.py`: un Realtek (RTL8761B) e un Intel (AX201) che rispondono
come quelli veri finché non hanno il loro programma, e controllano che arrivi intero."""
import os, struct

class Chip:
    IDS = {"realtek": (0x0BDA, 0x8771), "intel": (0x8087, 0x0026)}

    def __init__(s, kind, fw, le, event, bulk, say, die):
        s.kind, s.fw, s.le, s.event, s.bulk, s.say, s.die = kind, fw, le, event, bulk, say, die
        s.empty()

    def empty(s): s.on, s.got, s.kinds, s.n = False, bytearray(), [], 0

    def file(s, n): return open(os.path.join(s.fw, n), "rb").read()

    def command(s, op, p):
        done = lambda r=b"", st=0: s.event(0x0E, struct.pack("<BHB", 1, op, st) + r)
        if s.kind == "intel" and op == 0xFC05: return done(bytes([0x37, 0x14, 1, 0x23 if s.on else 6, 3, 1, 21, 0, 0]))
        if s.on: return done() if op >> 10 == 0x3F else s.le.command(op, p)
        if op == 0x0C03 and s.kind == "realtek": return done()
        if s.kind == "realtek":
            if op == 0x1001: return done(struct.pack("<BHBHH", 10, 0x0B, 10, 0x5D, 0x8761))
            if op == 0xFC6D: return done(b"\x01")
            if op == 0xFC61: return s.event(0x0F, struct.pack("<BBH", 1, 1, op))
            if op == 0xFC20:
                i = s.n; s.n += 1
                if p[0] & 0x7F != (i if i < 128 else (i - 1) % 127 + 1): s.die("pezzo fuori posto")
                s.got += p[1:]
                if p[0] & 0x80:
                    f, c, g = s.file("rtl_bt/rtl8761bu_fw.bin"), s.file("rtl_bt/rtl8761bu_config.bin"), bytes(s.got)
                    if g[-len(c):] != c or g[-len(c) - 4:-len(c)] != f[8:12] or f.find(g[:-len(c) - 4]) < 0: s.die("programma Realtek")
                    s.say("programma intero,", len(g), "byte"); s.on = True
                return done(p[:1])
        elif op == 0xFC0D: return done(bytes(22))
        elif op == 0xFC01:
            if not s.kinds or bytes(s.got) != s.file("intel/ibt-20-1-3.sfi")[644:]: s.die("avvio prima del programma")
            s.say("programma intero,", len(s.got), "byte, si parte"); s.on = True
            return s.event(0xFF, bytes([2, 0, 1, 0, 0, 0, 0]))
        s.die(f"comando {op:04x} a un controller vuoto")

    def data(s, b):
        """La strada dei dati: finché è vuoto ci passa il programma Intel, un comando per volta."""
        if s.on: return s.le.data(b)
        op, n, kind = struct.unpack("<HBB", b[:4])
        if op != 0xFC09 or n != len(b) - 3: s.die("pezzo del programma")
        if kind == 1: s.got += b[4:]
        else: s.kinds.append((kind, n - 1))
        if len(s.kinds) > 5: s.die("firma")
        s.bulk(bytes([0x0E, 4, 1, 9, 0xFC, 0]))
        if len(s.got) == len(s.file("intel/ibt-20-1-3.sfi")) - 644: s.bulk(bytes([0xFF, 5, 6, 0, 9, 0xFC, 0]))
