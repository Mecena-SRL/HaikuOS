#!/usr/bin/env python3
"""boot.img Android (versione 0) per `fastboot boot`: kernel grezzo, nessun ramdisk.
Uso: mkboot.py <kernel.bin> <boot.img>. Indirizzi del Nexus 7 2013 (base 0x80200000)."""
import hashlib, struct, sys

PAGE, BASE = 2048, 0x80200000
kernel = open(sys.argv[1], "rb").read()
ramdisk = b""
sha = hashlib.sha1()
for blob in (kernel, ramdisk, b""):
    sha.update(blob)
    sha.update(struct.pack("<I", len(blob)))
hdr = struct.pack("<8s10I16s512s32s1024s", b"ANDROID!",
                  len(kernel), BASE + 0x8000, len(ramdisk), BASE + 0x1000000, 0, BASE + 0xF00000,
                  BASE + 0x100, PAGE, 0, 0, b"haikuos", b"", sha.digest().ljust(32, b"\0"), b"")
pad = lambda b: b + b"\0" * (-len(b) % PAGE)
open(sys.argv[2], "wb").write(pad(hdr) + pad(kernel))
print(f"{sys.argv[2]}: kernel {len(kernel)} byte a {BASE + 0x8000:#x}")
