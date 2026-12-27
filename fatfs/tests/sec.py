#!/usr/bin/env python3
"""Immagini di prova compatte: solo i settori non vuoti (tests/img/*.sec).

Uso: sec.py pack immagine.img uscita.sec  |  sec.py unpack file.sec immagine.img
Formato: "SEC1", byte dell'immagine (u64), poi record: settore (u32), tipo (u8);
tipo 1 = un byte ripetuto 512 volte, tipo 0 = 512 byte.
"""
import struct
import sys

op, src, dst = sys.argv[1:4]
if op == "pack":
    d = open(src, "rb").read()
    out = bytearray(b"SEC1" + struct.pack("<Q", len(d)))
    for k in range(len(d) // 512):
        s = d[k * 512:k * 512 + 512]
        if s == s[:1] * 512:
            if s[0]:
                out += struct.pack("<IBB", k, 1, s[0])
        else:
            out += struct.pack("<IB", k, 0) + s
    open(dst, "wb").write(out)
else:
    d = open(src, "rb").read()
    assert d[:4] == b"SEC1"
    with open(dst, "wb") as f:
        f.truncate(struct.unpack_from("<Q", d, 4)[0])
        i = 12
        while i < len(d):
            k, t = struct.unpack_from("<IB", d, i)
            i += 5
            n = 1 if t else 512
            f.seek(k * 512)
            f.write(d[i:i + 1] * 512 if t else d[i:i + 512])
            i += n
