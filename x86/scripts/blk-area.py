#!/usr/bin/env python3
"""Marca un'immagine disco con l'area di prova di HaikuOS (blk/src/area.rs).

Il marcatore va nell'ultimo settore. Le prove del kernel scrivono solo tra START e
START+COUNT; senza marcatore il disco si legge e basta.
Uso: blk-area.py [--scambio] immagine START [COUNT]   (COUNT: di default fino al penultimo settore)
Con --scambio l'area è quella della memoria unificata (docs/fusion-memory.md): il kernel ci mette,
cifrate, le pagine che non stanno in RAM.
"""
import os
import struct
import sys

SECTOR = 512
MAGIC, NAME = b"HAIKU-PROVA-BLK1", "area di prova"


def fnv1a(data, h=0x811C9DC5):
    for b in data:
        h ^= b
        h = (h * 0x01000193) & 0xFFFFFFFF
    return h


if "--scambio" in sys.argv:
    sys.argv.remove("--scambio")
    MAGIC, NAME = b"HAIKU-SCAMBIO-01", "area di scambio"
path, start = sys.argv[1], int(sys.argv[2])
sectors = os.path.getsize(path) // SECTOR
count = int(sys.argv[3]) if len(sys.argv) > 3 else sectors - 1 - start
assert start >= 1 and count > 0 and start + count < sectors, "area fuori dal disco"
head = MAGIC + struct.pack("<QQ", start, count)
sec = (head + struct.pack("<I", fnv1a(head))).ljust(SECTOR, b"\0")
with open(path, "r+b") as f:
    f.seek((sectors - 1) * SECTOR)
    f.write(sec)
print(f"{path}: {NAME} LBA {start}..{start + count} ({count * SECTOR >> 20} MB)")
