#!/usr/bin/env python3
"""Legge un lavoro di stampa PWG Raster (PWG 5102.4) o URF, scritto senza guardare il codice del sistema:
dice quante pagine ha, con che misure e quanto inchiostro, e ne salva un PNG per pagina.

    leggi-raster.py lavoro.ras [prefisso-png]
"""
import struct, sys

b = open(sys.argv[1], "rb").read()

def rows(b, i, w, h, unit, white):
    """Le righe compresse da `i`: i byte della pagina e dove finisce."""
    out, bpl = bytearray(), w * unit if unit else (w + 7) // 8
    u = unit or 1
    while len(out) < bpl * h:
        rep = b[i] + 1; i += 1
        line = bytearray()
        while len(line) < bpl:
            c = b[i]; i += 1
            if c < 128: line += b[i:i + u] * (c + 1); i += u
            elif c == 128: line += bytes([white]) * (bpl - len(line))
            else: n = (257 - c) * u; line += b[i:i + n]; i += n
        assert len(line) == bpl, "riga più lunga della pagina"
        out += line * rep
    assert len(out) == bpl * h, "righe oltre la fine della pagina"
    return bytes(out), i

pages, i = [], 0
if b[:4] == b"RaS2":
    i = 4
    while i < len(b):
        h = b[i:i + 1796]
        assert h[:9] == b"PwgRaster", f"intestazione della pagina {len(pages) + 1}"
        g = lambda o: struct.unpack(">I", h[o:o + 4])[0]
        dpi, w, hh, bpc, bpp, bpl, cs = g(276), g(372), g(376), g(384), g(388), g(392), g(400)
        assert bpl == (w * bpp + 7) // 8 and g(280) == dpi
        unit = bpp // 8
        d, i = rows(b, i + 1796, w, hh, unit, 0 if bpp == 1 else 255)
        pages.append((w, hh, dpi, {1: "1", 8: "L", 24: "RGB"}[bpp], d))
        name = h[1732:1796].split(b"\0")[0].decode()
        print(f"pagina {len(pages)}: {w}x{hh} a {dpi} dpi, {bpp} bit, colore {cs}, foglio {name or '?'}, di {g(452)}")
elif b[:8] == b"UNIRAST\0":
    n = struct.unpack(">I", b[8:12])[0]; i = 12
    while i < len(b):
        bpp, cs = b[i], b[i + 1]
        w, hh, dpi = struct.unpack(">III", b[i + 12:i + 24])
        d, i = rows(b, i + 32, w, hh, bpp // 8, 255)
        pages.append((w, hh, dpi, {8: "L", 24: "RGB"}[bpp], d))
        print(f"pagina {len(pages)}: {w}x{hh} a {dpi} dpi, {bpp} bit, URF, di {n}")
else:
    sys.exit(f"formato sconosciuto: {b[:8]!r}")
for k, (w, h, dpi, mode, d) in enumerate(pages, 1):
    step = 3 if mode == "RGB" else 1
    dark = sum(v < 128 for v in d[::step * 7]) / len(d[::step * 7]) if mode != "1" else sum(map(int.bit_count, d)) / (len(d) * 8)
    print(f"inchiostro pagina {k}: {dark * 100:.1f}%")
    if len(sys.argv) > 2:
        from PIL import Image
        m = Image.frombytes(mode, (w, h), bytes(255 - v for v in d) if mode == "1" else d)
        m.convert("RGB").resize((w // 4, h // 4), Image.LANCZOS).save(f"{sys.argv[2]}-{k}.png")
