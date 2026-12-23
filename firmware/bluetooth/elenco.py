#!/usr/bin/env python3
"""Rifà `bt/src/files.txt`: i programmi dei controller Bluetooth che il sistema sa scaricare, con misura e impronta.
Uso: elenco.py CARTELLA  (con dentro WHENCE e i file di linux-firmware al commit scritto in SOURCE.md)
Riga: nome, byte, SHA-256; oppure nome -> file vero."""
import hashlib, os, re, sys

qui, via = sys.argv[1], re.compile(r"/mt7928/|_eu\.bin$")
testo = open(os.path.join(qui, "WHENCE"), encoding="utf-8", errors="replace").read()
file = {}
for n in re.findall(r"^File: \"?((?:intel/ibt|rtl_bt|qca|mediatek)[^\s\"]*)", testo, re.M):
    if os.path.exists(p := os.path.join(qui, n)) and not via.search(n):
        file[n] = (os.path.getsize(p), hashlib.sha256(open(p, "rb").read()).hexdigest())
righe = [f"{n} {a} {b}" for n, (a, b) in file.items()]
for n, a in re.findall(r"^Link: (\S+) -> (\S+)", testo, re.M):
    vero = os.path.normpath(os.path.join(os.path.dirname(n), a))
    if vero in file:
        righe.append(f"{n} -> {vero}")
print("\n".join(sorted(righe)))
