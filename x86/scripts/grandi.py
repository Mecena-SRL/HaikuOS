#!/usr/bin/env python3
"""File grandi del sistema (docs/file-di-sistema.md).
  grandi.py riga FILE...             le righe per sistema/grandi.txt
  grandi.py iso LISTA DIR DEST       copia in DEST i file della lista presenti in DIR, con le loro NOME.SHA"""
import hashlib, os, re, shutil, sys

PEZZO = 4 << 20

def impronte(path):
    with open(path, "rb") as f:
        return b"".join(hashlib.sha256(p).digest() for p in iter(lambda: f.read(PEZZO), b""))

def riga(path):
    nome = os.path.basename(path)
    assert re.fullmatch(r"[A-Za-z0-9._-]{1,30}", nome) and os.path.getsize(path) < 2 << 30, f"{nome}: nome o misura"
    return f"{nome} {os.path.getsize(path)} {hashlib.sha256(impronte(path)).hexdigest()}"

if sys.argv[1] == "riga":
    print("\n".join(map(riga, sys.argv[2:])))
else:
    lista, da, dest = sys.argv[2:]
    for r in open(lista):
        if not r.strip() or r.startswith("#"):
            continue
        nome = r.split()[0]
        f = os.path.join(da, nome)
        if not os.path.isfile(f):
            print(f"avviso: {nome} non c'è: la ISO esce senza")
            continue
        assert riga(f) == r.strip(), f"{nome}: non è il file della lista"
        os.makedirs(dest, exist_ok=True)
        shutil.copyfile(f, os.path.join(dest, nome))
        open(os.path.join(dest, nome + ".SHA"), "wb").write(impronte(f))
