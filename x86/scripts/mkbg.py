#!/usr/bin/env python3
"""Disegna le immagini del tema GRUB in DIR: sfondo a sfumatura e barra della voce scelta (PNG, solo stdlib)."""
import os, struct, sys, zlib

def png(path, w, h, rows):
    chunk = lambda t, d: struct.pack('>I', len(d)) + t + d + struct.pack('>I', zlib.crc32(t + d))
    raw = b''.join(b'\0' + r for r in rows)
    with open(path, 'wb') as f:
        f.write(b'\x89PNG\r\n\x1a\n' + chunk(b'IHDR', struct.pack('>IIBBBBB', w, h, 8, 2, 0, 0, 0))
                + chunk(b'IDAT', zlib.compress(raw, 9)) + chunk(b'IEND', b''))

def mix(a, b, t):
    return bytes(round(x + (y - x) * t) for x, y in zip(a, b))

d = sys.argv[1]
os.makedirs(d, exist_ok=True)
W, H = 1920, 1080
top, bottom = (14, 20, 34), (26, 58, 74)          # notte blu -> verde acqua
png(f'{d}/background.png', W, H, (mix(top, bottom, y / (H - 1)) * W for y in range(H)))
png(f'{d}/sel_c.png', 1, 1, [bytes((52, 120, 160))])  # voce scelta
