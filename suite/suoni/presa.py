#!/usr/bin/env python3
"""Dalle registrazioni di batteristi veri a `suite/src/diapason/prese/` (docs/diapason.md §4).

    python3 -I suite/suoni/presa.py groove suite/src/diapason/prese

La raccolta è il Groove MIDI Dataset di Google Magenta (groove-v1.0.0-midionly.zip), CC BY 4.0. Un colpo, tre
byte: sedicesimi dal colpo prima << 19 | pezzo (`PEZZI`) << 15 | forza << 8 | tick dal sedicesimo + 128."""
import struct, sys

PEZZI = [36, 37, 38, 42, 44, 46, 49, 51, 48, 45, 43]
# I bordi dei piatti e del rullante hanno un tasto loro sulla batteria elettronica: qui suonano come il centro.
TASTI = {22: 42, 26: 46, 40: 38, 50: 48, 47: 45, 58: 43, 55: 49, 57: 49, 52: 49, 59: 51, 53: 51}
# Chi, quale registrazione, i pezzi che ne prendiamo (dalla battuta, quante) e quanto si alza la cassa: su qualche
# batteria il suo pedale era tarato basso, e un colpo pieno segnava 40 su 127.
PRESE = [
    ("sara", "drummer8/session1/14_hiphop_94", [(0, 64)], 1),
    ("luca", "drummer1/session3/18_rock_128", [(25, 16), (9, 16)], 1),
    ("giada", "drummer7/session3/11_pop-soft_83", [(0, 16), (24, 16)], 2.4),
    ("marco", "drummer6/session3/3_rock_100", [(13, 16), (29, 16)], 1),
    ("nina", "drummer8/session2/9_hiphop_86", [(0, 16), (16, 16)], 1.3),
    ("bruno", "drummer1/session1/49_jazz_125", [(1, 16), (17, 16)], 1.3),
    ("tony", "drummer5/session1/15_funk_100", [(4, 16), (28, 16)], 2),
    ("rosa", "drummer5/session1/19_middleeastern_126", [(0, 16), (24, 16)], 2.4),
    ("leo", "drummer8/session1/23_hiphop_70", [(8, 16), (24, 16)], 1.1),
]


def leggi(d):
    """I colpi di un file MIDI a una traccia: (tick a 960 al quarto, tasto, forza)."""
    def numero(p):
        v = 0
        while True:
            v, p = v << 7 | d[p] & 127, p + 1
            if d[p - 1] < 128:
                return v, p

    div, p, t, stato, colpi = struct.unpack(">H", d[12:14])[0], 22, 0, 0, []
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
            if stato >> 4 == 9 and d[p + 1]:
                colpi.append((round(t * 960 / div), TASTI.get(d[p], d[p]), d[p + 1]))
            p += 2
    return sorted(colpi)


for nome, file, tratti, cassa in PRESE:
    colpi, o, prima, base = leggi(open(f"{sys.argv[1]}/{file}_beat_4-4.mid", "rb").read()), b"", 0, 0
    for da, n in tratti:
        for t, k, v in colpi:
            passo = (t + 120) // 240
            # Un piatto o un tom sfiorato appena è la batteria che vibra, non un colpo.
            if da * 16 <= passo < (da + n) * 16 and not (v < 14 and k in (49, 51, 48, 45, 43)):
                v = min(127, round(v * cassa)) if k == 36 else v
                qui = passo - da * 16 + base
                while qui - prima > 31:
                    o, prima = o + (31 << 19).to_bytes(3, "little"), prima + 31
                o += (qui - prima << 19 | PEZZI.index(k) << 15 | v << 8 | t - passo * 240 + 128).to_bytes(3, "little")
                prima = qui
        base += n * 16
    open(f"{sys.argv[2]}/{nome}.bin", "wb").write(o)
    print(nome, len(o) // 3, "colpi")
