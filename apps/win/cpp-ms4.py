#!/usr/bin/env python3
"""Riscrive le tabelle delle eccezioni di clang (`__CxxFrameHandler3`) nella forma compressa di Visual C++ dal 2019
(`__CxxFrameHandler4`), che nessun compilatore libero sa scrivere: ogni blocco `catch` ha la sua. Serve a provare
`apps/hcrt/src/cxx.rs`. Uso: cpp-ms4.py ENTRATA.s USCITA.s"""
import re, sys

righe = open(sys.argv[1]).read().split('\n')
dove = {}
for i, l in enumerate(righe):
    if m := re.match(r'^("?[^\s#]+"?):', l):
        dove[m[1].strip('"')] = i
numero = {n: i for i, n in enumerate(dove)}


def parole(nome):
    o = []
    for l in righe[dove[nome] + 1:]:
        c = l.split('#')[0].strip()
        if c.startswith('.long'):
            o.append(c[5:].strip())
        elif c:
            break
    return o


def gruppi(v, n):
    return [v[i:i + n] for i in range(0, len(v), n)]


def nudo(s):
    return re.sub(r'@IMGREL(\+1)?$', '', s).strip('()').strip('"')


def num(v):
    """Un numero nella forma più corta: da 1 a 4 byte, la lunghezza nei bit bassi."""
    n = next(n for n in range(4) if int(v) < 1 << 7 * (n + 1))
    return ['.byte ' + ','.join(map(str, (int(v) << n + 1 | (1 << n) - 1).to_bytes(n + 1, 'little')))]


def lungo(e):
    return ['.byte 15', '.long ' + e]


fatte, uscita = {}, []


def tabella(f, qui):
    """La tabella di `qui`: la funzione `f`, o uno dei suoi `catch`."""
    if (f, qui) in fatte:
        return fatte[f, qui]
    n = fatte[f, qui] = '$fh4$%d' % len(fatte)
    w = parole('$cppxdata$' + f)
    stati = gruppi(parole(nudo(w[2])), 2)
    prove = [(int(a), int(b), int(c), gruppi(parole(nudo(h)), 5)) for a, b, c, _, h in gruppi(parole(nudo(w[4])), 5)] if int(w[3]) else []
    nomi = {nudo(h[3]) for t in prove for h in t[3]}
    lo, hi, legame = 0, len(stati) - 1, None
    for _, b, c, presi in prove:
        for h in presi:
            if nudo(h[3]) == qui:
                lo, hi, legame = b + 1, c, h[4]
    if legame is not None:
        prove = [t for t in prove if t[0] >= lo and t[2] <= hi]
    stato = lambda s: s - lo if lo <= s <= hi else -1
    o = ['"%s":' % n, '.byte %d' % (8 | 32 | bool(prove) * 16 | (legame is not None)), '.long "%s$u"@IMGREL' % n]
    o += ['.long "%s$t"@IMGREL' % n] if prove else []
    o += ['.long "%s$i"@IMGREL' % n] + (num(legame) if legame is not None else [])
    o += ['"%s$u":' % n] + num(hi - lo + 1)
    for i, (a, azione) in enumerate(stati[lo:hi + 1]):
        a, si = stato(int(a)), azione != '0'
        o += ['"%s$u%d":' % (n, i)] + lungo('("%s$u%d"-("%s$u%d"%s))*4+%d' % (n, i, n, max(a, 0), '-1' if a < 0 else '', 3 * si))
        o += ['.long ' + azione] if si else []
    if prove:
        o += ['"%s$t":' % n] + num(len(prove))
        for j, t in enumerate(prove):
            o += num(stato(t[0])) + num(stato(t[1])) + num(stato(t[2])) + ['.long "%s$h%d"@IMGREL' % (n, j)]
        for j, t in enumerate(prove):
            o += ['"%s$h%d":' % (n, j)] + num(len(t[3]))
            for come, tipo, posto, codice, _ in t[3]:
                o += ['.byte %d' % ((come != '0') | (tipo != '0') * 2 | (posto != '0') * 4)]
                o += (num(come) if come != '0' else []) + (['.long ' + tipo] if tipo != '0' else []) + (num(posto) if posto != '0' else []) + ['.long ' + codice]
    pezzo, mio = [], legame is None
    for a, s in gruppi(parole(nudo(w[6])), 2):
        if nudo(a) in nomi:
            mio = nudo(a) == qui
        elif nudo(a).startswith('.Lfunc_begin'):
            mio = legame is None
        if mio:
            pezzo.append((nudo(a) if nudo(a).startswith('.') else '.Lz%d' % numero[nudo(a)], a.endswith('+1'), int(s)))
    o += ['"%s$i":' % n] + num(len(pezzo))
    prima = '.Lz%d' % numero[qui]
    for a, uno, s in pezzo:
        a += '+1' * uno
        o += lungo('(%s)-(%s)' % (a, prima)) + num(stato(s) + 1)
        prima = a
    uscita.extend(o)
    return n


qui, testo = None, []
for l in righe:
    if m := re.match(r'\s*\.seh_proc (.*)', l):
        qui = m[1].strip().strip('"')
    if m := re.match(r'\s*\.long\s+\("?\$cppxdata\$(.*?)"?\)@IMGREL', l):
        l = '\t.long "%s"@IMGREL' % tabella(m[1], qui)
    # Nomi che finiscono per `@`: senza virgolette l'assemblatore li legge male.
    testo.append(re.sub(r'(?<!["\w])(_[CT]\S*?)@IMGREL', r'"\1"@IMGREL', l).replace('FrameHandler3', 'FrameHandler4'))
    if (m := re.match(r'^("?[^\s#]+"?):', l)) and not m[1].startswith(('.', '"$', '$')):
        testo.append('.Lz%d:' % numero[m[1].strip('"')])
open(sys.argv[2], 'w').write('\n'.join(testo + ['\t.section .xdata,"dr"'] + uscita) + '\n')
