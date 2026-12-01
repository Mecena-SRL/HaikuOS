#!/usr/bin/env python3
"""Genera i PNG di prova per web/src/image/png.rs in web/testdata/png/.
Ogni immagine ha pixel calcolabili da una formula, verificata dal test Rust.
L'interlacciato Adam7 e il 16 bit sono codificati a mano (zlib + filtri)."""
import os, struct, sys, zlib

out = sys.argv[1] if len(sys.argv) > 1 else "web/testdata/png"
os.makedirs(out, exist_ok=True)
W, H = 13, 7  # dimensioni dispari: mettono alla prova Adam7 e i bit sotto il byte

def rgb(x, y):
    return ((x * 19) & 255, (y * 37) & 255, ((x + y) * 11) & 255)

def chunk(t, d):
    return struct.pack(">I", len(d)) + t + d + struct.pack(">I", zlib.crc32(t + d) & 0xffffffff)

def png(w, h, depth, ctype, rows, interlace=0, extra=b""):
    raw = b""
    for f, r in rows:
        raw += bytes([f]) + r
    ihdr = struct.pack(">IIBBBBB", w, h, depth, ctype, 0, 0, interlace)
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", ihdr) + extra + chunk(b"IDAT", zlib.compress(raw, 9)) + chunk(b"IEND", b"")

def filt(kind, row, prev, bpp):
    o = bytearray()
    for i, v in enumerate(row):
        a = row[i - bpp] if i >= bpp else 0
        b = prev[i] if prev else 0
        c = prev[i - bpp] if prev and i >= bpp else 0
        if kind == 0: p = 0
        elif kind == 1: p = a
        elif kind == 2: p = b
        elif kind == 3: p = (a + b) // 2
        else:
            pa, pb, pc = abs(b - c), abs(a - c), abs(a + b - 2 * c)
            p = a if pa <= pb and pa <= pc else (b if pb <= pc else c)
        o.append((v - p) & 255)
    return bytes(o)

def rows_for(pixel_bytes, w, h, bpp, xs=None, ys=None):
    xs = xs or range(w); ys = ys or range(h)
    rows, prev = [], None
    for k, y in enumerate(ys):
        row = b"".join(pixel_bytes(x, y) for x in xs)
        f = k % 5  # tutti e cinque i filtri
        rows.append((f, filt(f, row, prev, bpp)))
        prev = row
    return rows

def save(name, data):
    open(os.path.join(out, name), "wb").write(data)

# RGB 8 bit, RGBA 8 bit, grigio 8, grigio+alfa 8, RGB 16 bit.
save("rgb8.png", png(W, H, 8, 2, rows_for(lambda x, y: bytes(rgb(x, y)), W, H, 3)))
save("rgba8.png", png(W, H, 8, 6, rows_for(lambda x, y: bytes(rgb(x, y) + ((x * 20) & 255,)), W, H, 4)))
save("gray8.png", png(W, H, 8, 0, rows_for(lambda x, y: bytes([(x * 19 + y) & 255]), W, H, 1)))
save("graya8.png", png(W, H, 8, 4, rows_for(lambda x, y: bytes([(x * 19) & 255, (y * 40) & 255]), W, H, 2)))
save("rgb16.png", png(W, H, 16, 2, rows_for(lambda x, y: b"".join(struct.pack(">H", c * 257) for c in rgb(x, y)), W, H, 6)))

# Palette a 4 bit con tRNS, e grigio a 1 bit (righe impacchettate).
pal = [(i * 16, 255 - i * 16, (i * 40) & 255) for i in range(16)]
plte = chunk(b"PLTE", b"".join(bytes(p) for p in pal))
trns = chunk(b"tRNS", bytes([0, 128]))
def packed(vals, depth):
    o, acc, n = bytearray(), 0, 0
    for v in vals:
        acc = (acc << depth) | v; n += depth
        if n == 8: o.append(acc); acc, n = 0, 0
    if n: o.append(acc << (8 - n))
    return bytes(o)
rows = [(0, packed([(x + y) % 16 for x in range(W)], 4)) for y in range(H)]
save("pal4.png", png(W, H, 4, 3, rows, extra=plte + trns))
rows = [(0, packed([(x ^ y) & 1 for x in range(W)], 1)) for y in range(H)]
save("gray1.png", png(W, H, 1, 0, rows))

# RGB 8 bit interlacciato Adam7.
passes = [(0, 0, 8, 8), (4, 0, 8, 8), (0, 4, 4, 8), (2, 0, 4, 4), (0, 2, 2, 4), (1, 0, 2, 2), (0, 1, 1, 2)]
allrows = []
for x0, y0, dx, dy in passes:
    xs = list(range(x0, W, dx)); ys = list(range(y0, H, dy))
    if xs and ys:
        allrows += rows_for(lambda x, y: bytes(rgb(x, y)), W, H, 3, xs, ys)
save("adam7.png", png(W, H, 8, 2, allrows, interlace=1))
print("ok")
