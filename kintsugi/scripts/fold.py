#!/usr/bin/env python3
"""Genera kintsugi/src/fold_gen.rs dai dati Unicode di Python. Le tabelle decidono dove sta un nome sul
disco: una volta pubblicate non si rigenerano con un'altra versione di Unicode (vedi src/fold.rs)."""
import sys, unicodedata as u

assert u.unidata_version == "15.1.0", "le tabelle sul disco sono di Unicode 15.1"
chars = [c for c in map(chr, range(0x80, 0x110000)) if not 0xD800 <= ord(c) < 0xE000]


def table(name, doc, pairs):
    pool, seen, rows = "", {}, []
    for c, to in pairs:
        if to not in seen:
            seen[to] = len(pool.encode())
            pool += to
        rows.append(f"({ord(c) | len(to.encode()) << 24:#x}, {seen[to]})")
    assert len(pool.encode()) < 65536
    esc = "".join(f"\\u{{{ord(c):x}}}" if ord(c) > 126 or c in "\"\\" else c for c in pool)
    lines = "\n".join("    " + ", ".join(rows[i:i + 10]) + "," for i in range(0, len(rows), 10))
    return f"/// {doc}\npub static {name}: [(u32, u16); {len(rows)}] = [\n{lines}\n];\npub static {name}_TEXT: &str = \"{esc}\";\n"


hangul = lambda c: 0xAC00 <= ord(c) < 0xAC00 + 11172
nfd = [(c, u.normalize("NFD", c)) for c in chars if not hangul(c) and u.normalize("NFD", c) != c]
fold = [(c, c.casefold()) for c in chars if c.casefold() != c]
ccc = []
for c in chars:
    k = u.combining(c)
    if k:
        if ccc and ccc[-1][2] == k and ccc[-1][1] == ord(c) - 1:
            ccc[-1][1] = ord(c)
        else:
            ccc.append([ord(c), ord(c), k])
rows = [f"({a:#x}, {b:#x}, {k})" for a, b, k in ccc]
with open(sys.argv[1], "w") as f:
    f.write("//! Generato da `scripts/fold.py` (Unicode 15.1). Non modificare: decide dove stanno i nomi sul disco.\n//! Carattere nei 24 bit bassi e lunghezza in quello alto, poi dove comincia nel testo.\n\n")
    f.write(table("NFD", "Scomposizione canonica completa.", nfd))
    f.write(table("FOLD", "Confronto senza maiuscole (`CaseFolding.txt`, C e F).", fold))
    f.write(f"/// Classe di combinazione: da, a, classe.\npub static CCC: [(u32, u32, u8); {len(rows)}] = [\n" + "\n".join("    " + ", ".join(rows[i:i + 8]) + "," for i in range(0, len(rows), 8)) + "\n];\n")

# Nomi di prova con la risposta di Python, per tests/fold.rs.
if len(sys.argv) > 2:
    import random
    r = random.Random(1)
    f_ = lambda s: u.normalize("NFD", u.normalize("NFD", s).casefold())
    pool = [c for c, _ in nfd + fold] + [chr(a) for a, _, _ in ccc] + [chr(0xAC00 + i * 97) for i in range(100)] + list("AbZ. 9-_") * 40
    names = ["Città.TXT", "Citta\u0300.txt", "STRASSE", "Straße", "ΣΊΣΥΦΟΣ", "\u0345\u0301Α", "한글 Å", "İi", "ﬁ"] + ["".join(r.choice(pool) for _ in range(r.randint(1, 12))) for _ in range(1500)]
    names += ["".join(c for c, _ in (nfd + fold)[i:i + 20]) for i in range(0, len(nfd + fold), 20)]
    with open(sys.argv[2], "w") as f:
        for n in names:
            f.write(n.encode().hex() + " " + f_(n).encode().hex() + "\n")
