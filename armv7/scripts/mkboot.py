#!/usr/bin/env python3
"""boot.img Android (versione 0) per `fastboot boot`: kernel grezzo coi firmware in coda, nessun ramdisk.
Uso: mkboot.py <kernel.bin> <firmware.tar> <boot.img>. Indirizzi del Nexus 7 2013 (base 0x80200000)."""
import hashlib, struct, sys

PAGE, BASE = 2048, 0x80200000
pad = lambda b, n: b + b"\0" * (-len(b) % n)
kernel, firmware = (open(p, "rb").read() for p in sys.argv[1:3])
if len(firmware) > 64 << 10:
    sys.exit("firmware oltre i 64 KB che gli lascia flo.ld")
kernel = pad(kernel, 4096) + firmware  # dove flo.ld mette __firmware
ramdisk = b""
sha = hashlib.sha1()
for blob in (kernel, ramdisk, b""):
    sha.update(blob)
    sha.update(struct.pack("<I", len(blob)))
hdr = struct.pack("<8s10I16s512s32s1024s", b"ANDROID!",
                  len(kernel), BASE + 0x8000, len(ramdisk), BASE + 0x2000000, 0, BASE + 0xF00000,
                  BASE + 0x100, PAGE, 0, 0, b"haikuos", b"", sha.digest().ljust(32, b"\0"), b"")
open(sys.argv[3], "wb").write(pad(hdr, PAGE) + pad(kernel, PAGE))
print(f"{sys.argv[3]}: kernel {len(kernel)} byte a {BASE + 0x8000:#x}")
