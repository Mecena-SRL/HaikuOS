#!/usr/bin/env python3
"""Rifà `src/librerie.txt`: per ogni libreria (soname) il pacchetto di Ubuntu che la porta, dove il nome non lo dice (`di_ubuntu`).

librerie.py Contents-amd64.gz (24.04) Contents-i386.gz (18.04) Contents-i386.gz (5.10) > src/librerie.txt"""
import collections, gzip, re, sys

POSTO = re.compile(r'(usr/)?(X11R6/)?lib(/(x86_64|i386)-linux-gnu)?(/nss)?/([^/ ]+)$')
# Chi porta tante librerie che servono solo a lui; e chi invece serve a tutti.
MOLTI = 'libc6 libwxgtk2.6-0 libsvn1 libgstreamer-plugins-bad1.0-0 kdelibs4c2'.split()
SUOI = re.compile(r'lua-|libns3|libgphobos|libopenmpi|libmpich|libgnat')


def regola(n, v):
    n = n.lower().replace('_', '-')
    r = [f'{n}{v}', f'{n}-{v}']
    if m := re.fullmatch(r'(.+)-(\d.*)', n):
        r.append(f'{m[1]}{m[2]}-{v}')
    return [x + c for x in r for c in ('t64', '', 'v5', 'c2', 'c2a')]


def epoca(f):
    di = collections.defaultdict(set)
    for l in gzip.open(f, 'rt', errors='replace'):
        p, _, k = l.rstrip().rpartition(' ')
        if '.so' in p and (m := POSTO.match(p.strip())) and re.fullmatch(r'.+\.so(\.[0-9.]+)?', m[6]):
            for x in k.split(','):
                n = x.split('/')[-1]
                if x.split('/')[0] not in ('multiverse', 'restricted') and not re.search(r'-(dev|dbg|dbgsym|cross|udeb)$|^lib(32|64|x32)|-cross|-udeb', n):
                    di[m[6]].add(n)
    for so, ps in di.items():
        if m := re.fullmatch(r'(.+)\.so\.([0-9.]+)', so):
            v = m[2].split('.')
            corti = ['.'.join([m[1] + '.so'] + v[:i]) for i in range(1, len(v))]
            # Il nome intero di una libreria che ha già quello corto non lo chiede nessuno.
            if any(r in ps for r in regola(m[1], m[2])) or any(di.get(c, set()) & ps for c in corti):
                continue
        elif not re.match(r'lib(nss3|nssutil3|smime3|ssl3|nspr4|plc4|plds4|db-\d)', so):
            continue
        yield so, min(ps, key=lambda x: (bool(re.search('nas|svgalib1-|jackd1|-compat|-alt|test|bin$|tools|minimal|perl|python|-mpi|openmpi|mpich', x)), len(x), x))


t = {'libjack.so.0': ['libjack-jackd2-0']}
for f in sys.argv[1:]:
    for so, p in epoca(f):
        p = p.removesuffix('t64')
        if p not in t.setdefault(so, []):
            t[so].append(p)
quante = collections.Counter(p for v in t.values() for p in v)
for so in sorted(t):
    if v := [p for p in t[so] if p in MOLTI or quante[p] < 9 and not SUOI.match(p)]:
        print(so, *v)
