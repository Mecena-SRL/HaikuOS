#!/usr/bin/env python3
"""ELF del kernel ARM64 -> immagine «Image» (docs/arm64-avvio.md): i segmenti da caricare, in fila dal
primo indirizzo. L'intestazione è già nel kernel (src/main.rs, `_start`).
Uso: immagine.py kernel.elf uscita.img"""
import struct
import sys

elf = open(sys.argv[1], "rb").read()
phoff, phentsize, phnum = struct.unpack_from("<Q", elf, 32)[0], *struct.unpack_from("<HH", elf, 54)
load = []
for i in range(phnum):
    kind, _, off, vaddr, _, size = struct.unpack_from("<IIQQQQ", elf, phoff + i * phentsize)
    if kind == 1 and size:
        load.append((vaddr, elf[off:off + size]))
base = min(a for a, _ in load)
out = bytearray(max(a + len(d) for a, d in load) - base)
for a, d in load:
    out[a - base:a - base + len(d)] = d
if out[56:60] != b"ARM\x64":
    sys.exit("manca l'intestazione Image all'inizio del kernel")
open(sys.argv[2], "wb").write(out)
