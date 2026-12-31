#!/usr/bin/env python3
"""Tabella ACPI (corpo di una SSDT, per `-acpitable sig=SSDT,data=`) che dichiara rivolte all'esterno le porte
date, come fa il firmware dei portatili con le prese Thunderbolt. Uso: porte-esterne.py file dispositivo..."""
import struct, sys

def pkg(b):  # PkgLength conta anche sé stesso
    n = len(b)
    if n + 1 < 64: return bytes([n + 1]) + b
    n += 2
    return bytes([0x40 | n & 15, n >> 4]) + b

def package(*v): return b"\x12" + pkg(bytes([len(v)]) + b"".join(v))
def text(s): return b"\x0d" + s.encode() + b"\0"
def name(n, v): return b"\x08" + n + v

UUID = bytes.fromhex("cc06ccefac73c34bbff076143807c389")
dsd = package(b"\x11" + pkg(b"\x0a\x10" + UUID), package(package(text("ExternalFacingPort"), b"\x01")))
devs = b"".join(b"\x5b\x82" + pkg(b"EXT%d" % i + name(b"_ADR", b"\x0c" + struct.pack("<I", int(d, 0) << 16)) + name(b"_DSD", dsd))
                for i, d in enumerate(sys.argv[2:]))
open(sys.argv[1], "wb").write(b"\x10" + pkg(b"\\\x2e_SB_PCI0" + devs))
