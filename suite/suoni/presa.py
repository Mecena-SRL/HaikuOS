#!/usr/bin/env python3
"""Dalla registrazione di un batterista vero a `suite/src/diapason/presa.bin` (docs/diapason.md §4).

    python3 -I suite/suoni/presa.py groove/drummer8/session1/14_hiphop_94_beat_4-4.mid suite/src/diapason/presa.bin

La raccolta è il Groove MIDI Dataset di Google Magenta (groove-v1.0.0-midionly.zip), CC BY 4.0. Un colpo,
quattro byte: tick a 960 al quarto << 14 | tasto << 7 | forza."""
import struct, sys

d = open(sys.argv[1], "rb").read()
div = struct.unpack(">H", d[12:14])[0]
# I bordi dei piatti e del rullante hanno un tasto loro sulla batteria elettronica: qui suonano come il centro.
TASTI = {22: 42, 26: 46, 40: 38, 50: 48, 47: 45, 58: 43, 55: 49, 57: 49, 52: 49, 59: 51, 53: 51}


def numero(p):
    v = 0
    while True:
        v, p = v << 7 | d[p] & 127, p + 1
        if d[p - 1] < 128:
            return v, p


p, t, stato, colpi = 22, 0, 0, []
while p < len(d):
    dt, p = numero(p)
    t += dt
    if d[p] >= 128:
        stato, p = d[p], p + 1
    if stato >= 0xF0:
        n, p = numero(p + (stato == 0xFF))
        p += n
    elif stato >> 4 in (0xC, 0xD):
        p += 1
    else:
        if stato >> 4 == 9 and d[p + 1] and t < div * 256:
            colpi.append((round(t * 960 / div), TASTI.get(d[p], d[p]), d[p + 1]))
        p += 2
open(sys.argv[2], "wb").write(b"".join(struct.pack("<I", a << 14 | k << 7 | v) for a, k, v in sorted(colpi)))
print(len(colpi), "colpi")
