#!/usr/bin/env python3
"""Fixture minuscole per i test del campionatore: tiny.sf2 (SoundFont 2) e tiny.sfz
con due wav. Rigenerare: python3 tests/data/gen_sampler.py (dalla cartella prisma)."""
import math, os, struct

D = os.path.dirname(os.path.abspath(__file__))
RATE = 22050


def tone(f, n, a=12000):
    return [int(a * math.sin(2 * math.pi * f * i / RATE)) for i in range(n)]


def chunk(tag, data):
    pad = b"\0" if len(data) % 2 else b""
    return tag + struct.pack("<I", len(data)) + data + pad


def lst(tag, data):
    return chunk(b"LIST", tag + data)


def name(s):
    return s.encode()[:19].ljust(20, b"\0")


def sf2():
    # due campioni: La3 (220 Hz, con loop) e La4 (440 Hz, senza loop); 46 zeri dopo ognuno
    a = tone(220.0, 4410)
    b = tone(440.0, 2205)
    smpl = a + [0] * 46 + b + [0] * 46
    sa, sb = 0, len(a) + 46
    shdr = b"".join([
        name("A3") + struct.pack("<IIIIIBbHH", sa, sa + len(a), sa + 1000, sa + 1000 + 100 * 10, RATE, 57, 0, 0, 1),
        name("A4") + struct.pack("<IIIIIBbHH", sb, sb + len(b), sb + 10, sb + 20, RATE, 69, 0, 0, 1),
        name("EOS") + struct.pack("<IIIIIBbHH", 0, 0, 0, 0, 0, 0, 0, 0, 0),
    ])
    g = lambda op, v: struct.pack("<Hh", op, v)
    rng = lambda op, lo, hi: struct.pack("<HBB", op, lo, hi)
    # strumento 0: zona globale (rilascio 0,5 s), zona grave (0-63, loop) e acuta (64-127)
    igen = [
        g(38, int(1200 * math.log2(0.5))),
        rng(43, 0, 63), rng(44, 0, 127), g(54, 1), g(34, int(1200 * math.log2(0.01))), g(37, 60), g(53, 0),
        rng(43, 64, 127), g(51, 0), g(52, 10), g(48, 30), g(17, 250), g(53, 1),
        g(0, 0),
    ]
    ibag = [(0, 0), (1, 0), (7, 0), (13, 0)]
    inst = name("Tono") + struct.pack("<H", 0) + name("EOI") + struct.pack("<H", 3)
    # preset 0:0 "Tono" su tutto; preset 0:1 "Acuto" solo da 70 in su
    pgen = [g(41, 0), rng(43, 70, 127), g(41, 0), g(0, 0)]
    pbag = [(0, 0), (1, 0), (3, 0)]
    phdr = name("Tono") + struct.pack("<HHHIII", 0, 0, 0, 0, 0, 0) + name("Acuto") + struct.pack("<HHHIII", 1, 0, 1, 0, 0, 0) + name("EOP") + struct.pack("<HHHIII", 0, 0, 2, 0, 0, 0)
    bag = lambda v: b"".join(struct.pack("<HH", x, y) for x, y in v)
    pdta = lst(b"pdta", chunk(b"phdr", phdr) + chunk(b"pbag", bag(pbag)) + chunk(b"pmod", b"\0" * 10) + chunk(b"pgen", b"".join(pgen))
               + chunk(b"inst", inst) + chunk(b"ibag", bag(ibag)) + chunk(b"imod", b"\0" * 10) + chunk(b"igen", b"".join(igen)) + chunk(b"shdr", shdr))
    info = lst(b"INFO", chunk(b"ifil", struct.pack("<HH", 2, 1)) + chunk(b"INAM", b"Tiny\0\0"))
    sdta = lst(b"sdta", chunk(b"smpl", struct.pack("<%dh" % len(smpl), *smpl)))
    body = b"sfbk" + info + sdta + pdta
    open(os.path.join(D, "tiny.sf2"), "wb").write(b"RIFF" + struct.pack("<I", len(body)) + body)


def wav(path, data):
    raw = struct.pack("<%dh" % len(data), *data)
    fmt = struct.pack("<HHIIHH", 1, 1, RATE, RATE * 2, 2, 16)
    body = b"WAVE" + chunk(b"fmt ", fmt) + chunk(b"data", raw)
    open(path, "wb").write(b"RIFF" + struct.pack("<I", len(body)) + body)


def sfz():
    os.makedirs(os.path.join(D, "..", "sfz"), exist_ok=True)
    wav(os.path.join(D, "..", "sfz", "low.wav"), tone(220.0, 2205))
    wav(os.path.join(D, "..", "sfz", "high.wav"), tone(440.0, 2205, 6000))
    open(os.path.join(D, "..", "sfz", "tiny.sfz"), "w").write("""// SFZ minuscolo: strati di intensità e giro
<control> default_path=./
<global> ampeg_release=0.3 loop_mode=no_loop
<group> lokey=c2 hikey=b3 pitch_keycenter=a3
<region> sample=low.wav hivel=64 seq_length=2 seq_position=1
<region> sample=low.wav hivel=64 seq_length=2 seq_position=2 tune=-10
<region> sample=high.wav lovel=65 volume=-6 pan=-50
<group> key=c4 pitch_keycenter=a4 loop_mode=loop_continuous loop_start=100 loop_end=1100
<region> sample=high.wav ampeg_attack=0.02 ampeg_sustain=50
""")


sf2()
sfz()
