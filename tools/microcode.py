#!/usr/bin/env python3
"""Prepara firmware/microcode/ dai pacchetti dei produttori (docs/microcode.md).

Uso: python3 -I tools/microcode.py <cartella intel-ucode> <cartella amd-ucode> <uscita>

I file si copiano così come sono. Dei file Intel si tengono quelli con un aggiornamento che nessun altro
file ha già, e nessuno più grande di MAX (solo server, che HaikuOS non ha come obiettivo).
"""
import os, shutil, struct, sys

MAX = 320 << 10


def updates(d):
    o = 0
    while o + 48 <= len(d):
        ver, rev, _, sig, _, _, pf, _, total = struct.unpack_from("<9I", d, o)
        total = total or 2048
        if ver != 1 or o + total > len(d) or sum(struct.unpack_from(f"<{total // 4}I", d, o)) & 0xFFFFFFFF:
            raise SystemExit("aggiornamento Intel rovinato")
        yield (sig, pf, rev), total
        o += total


def main(intel, amd, out):
    for d in ("intel", "amd"):
        shutil.rmtree(os.path.join(out, d), ignore_errors=True)
        os.makedirs(os.path.join(out, d))
    seen, left, size = set(), [], 0
    # I file con più aggiornamenti per primi: gli altri spesso ne contengono solo una parte.
    files = [(n, open(os.path.join(intel, n), "rb").read()) for n in sorted(os.listdir(intel))]
    for n, d in sorted(files, key=lambda f: -sum(1 for _ in updates(f[1]))):
        u = dict(updates(d))
        if set(u) <= seen:
            continue
        if max(u.values()) > MAX:
            left.append(n)
            continue
        seen |= set(u)
        size += len(d)
        open(os.path.join(out, "intel", n), "wb").write(d)
    for n in sorted(os.listdir(amd)):
        if n.endswith(".bin"):
            shutil.copyfile(os.path.join(amd, n), os.path.join(out, "amd", n))
    print(f"Intel: {len(seen)} aggiornamenti, {size >> 10} KB; esclusi perché grandi: {' '.join(left)}")


main(*sys.argv[1:])
