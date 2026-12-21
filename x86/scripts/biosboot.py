#!/usr/bin/env python3
"""Avvio BIOS su disco GPT senza grub-install: prepara i due blocchi che l'installer scrive.
  biosboot.py boot.img core.img OUTDIR   ->   OUTDIR/mbr.bin (440 byte) e OUTDIR/core.bin
Il nucleo sta all'inizio della partizione «BIOS boot» (settore 2048 del disco, `install::BIOS`):
boot.img punta al primo settore (offset 0x5C), il primo settore del nucleo elenca gli altri
(ultimi 12 byte: inizio u64, lunghezza u16, segmento u16), come fa grub-bios-setup.
"""
import struct, sys

LBA = 2048
boot, core, out = open(sys.argv[1], "rb").read(), bytearray(open(sys.argv[2], "rb").read()), sys.argv[3]
core += bytes(-len(core) % 512)
n = len(core) // 512
boot = bytearray(boot[:512])
boot[0x5C:0x64] = struct.pack("<Q", LBA)
core[500:512] = struct.pack("<QHH", LBA + 1, n - 1, 0x820)
open(out + "/mbr.bin", "wb").write(boot[:440])
open(out + "/core.bin", "wb").write(core)
print(f"BIOS: nucleo {n} settori")
