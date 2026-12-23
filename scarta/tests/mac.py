#!/usr/bin/env python3
"""Rifà i pacchetti di prova del Mac (`prova-hfs.dmg`, `prova-apfs.dmg`, `prova.pkg`) senza un Mac: serve `xorriso`.
I programmi dentro sono nostri (`apps/bin/mac-*`). Ogni pezzo delle immagini usa un compressore diverso, scritto qui o di Python."""
import base64, bz2, gzip, lzma, os, plistlib, shutil, struct, subprocess, tempfile, zlib

QUI = os.path.dirname(os.path.abspath(__file__))
PROG = open(QUI + '/../../apps/bin/mac-cpp-x86_64', 'rb').read()
INFO = plistlib.dumps(dict(CFBundleExecutable='prova', CFBundleShortVersionString='1.2.3', CFBundleIconFile='icona', CFBundleName='Prova'))
ICONA = b'\x89PNG\r\n\x1a\n' + b'finta'
ICNS = b'icns' + struct.pack('>I', 8 + 8 + len(ICONA)) + b'ic08' + struct.pack('>I', 8 + len(ICONA)) + ICONA
TESTO = ''.join(f'riga {i * i}\n' for i in range(9000)).encode()
A = 'Prova.app/Contents/'
FILE = {A + 'Info.plist': (INFO, 0o644), A + 'MacOS/prova': (PROG, 0o755), A + 'Resources/icona.icns': (ICNS, 0o644), A + 'Resources/testo.txt': (TESTO, 0o644), 'Leggimi — così.txt': (b'ciao\n', 0o644)}
LINK = {'Applicazioni': '/Applications', A + 'Resources/link': 'testo.txt'}

# LZFSE: la macchina a stati si percorre all'incontrario, cercando a ogni simbolo da che stato si arriva.
def tavola(stati, freq):
    t = []
    for s, f in enumerate(freq):
        if f:
            k = stati.bit_length() - f.bit_length()
            j0 = (2 * stati >> k) - f
            t += [(s, k, ((f + j) << k) - stati) if j < j0 else (s, k - 1, (j - j0) << (k - 1)) for j in range(f)]
    return t
def giusti(conti, stati):
    n = sum(conti) or 1
    f = [max(1, c * stati // n) if c else 0 for c in conti]
    f[f.index(max(f))] += stati - sum(f)
    assert min(f) >= 0
    return f
def lzfse(b):
    L = ([*range(16), 16, 20, 28, 60], [0] * 16 + [2, 3, 5, 8]); M = ([*range(16), 16, 24, 56, 312], [0] * 16 + [3, 5, 8, 11])
    D = ([((4 + i % 4) << (i // 4)) - 4 for i in range(64)], [i // 4 for i in range(64)])
    sim = lambda t, v: max(i for i, x in enumerate(t[0]) if x <= v)
    lett, passi, i, visto, da = bytearray(), [], 0, {}, 0
    while i < len(b):
        q = visto.get(b[i:i + 4]) if i + 4 <= len(b) else None
        visto[b[i:i + 4]] = i
        if q not in (None, i) and i - q < 200000:
            m = 4
            while i + m < len(b) and m < 2000 and b[q + m] == b[i + m]: m += 1
        elif i - da < 300: i += 1; continue
        else: q, m = i - 1, 0
        lett += b[da:i]; passi.append((i - da, m, i - q)); i += m; da = i
    if da < len(b): lett += b[da:]; passi.append((len(b) - da, 0, 1))
    n = len(lett); lett += bytes(-n % 4)
    conta = lambda v, k: [v.count(i) for i in range(k)]
    sl, sm, sd = ([sim(t, p[i]) for p in passi] for i, t in enumerate((L, M, D)))
    F = [giusti(conta(sl, 20), 64), giusti(conta(sm, 20), 64), giusti(conta(sd, 64), 256), giusti(conta(list(lett), 256), 1024)]
    T = [tavola(k, f) for k, f in zip((64, 64, 256, 1024), F)]
    def indietro(t, s, va):
        return next((i, k, va - d) for i, (x, k, d) in enumerate(t) if x == s and d <= va < d + (1 << k))
    def chiudi(bit):
        n = len(bit); by = (n + 7) // 8
        return sum(1 << i for i, x in enumerate(bit) if x).to_bytes(by, 'little'), n - 8 * by + 7
    def metti(bit, v, k): bit += [v >> j & 1 for j in range(k)]
    st, bit = [0] * 4, []
    for i in range(len(lett) - 1, -1, -1): st[i % 4], k, v = indietro(T[3], lett[i], st[i % 4]); metti(bit, v, k)
    pl, bl = chiudi(bit)
    s, bit = [0] * 3, []
    for j in range(len(passi) - 1, -1, -1):
        for i, (sy, t) in reversed(list(enumerate(((sl, L), (sm, M), (sd, D))))):
            x = sy[j]; metti(bit, passi[j][i] - t[0][x], t[1][x])
            s[i], k, v = indietro(T[i], x, s[i]); metti(bit, v, k)
    pm, bm = chiudi(bit)
    # Le frequenze, coi numeri piccoli in meno bit.
    fb = []
    for f in sum(F, []):
        c = {0: (0, 2), 1: (2, 2), 2: (1, 3), 3: (5, 3), 4: (3, 5), 5: (11, 5), 6: (19, 5), 7: (27, 5)}.get(f) or ((7 | f - 8 << 4, 8) if f < 24 else (15 | f - 24 << 4, 14))
        metti(fb, *c)
    fb += [0] * (-len(fb) % 8); fb = sum(1 << i for i, x in enumerate(fb) if x).to_bytes(len(fb) // 8, 'little')
    v0 = len(lett) | len(pl) << 20 | len(passi) << 40 | bl << 60
    v1 = st[0] | st[1] << 10 | st[2] << 20 | st[3] << 30 | len(pm) << 40 | bm << 60
    v2 = 32 + len(fb) | s[0] << 32 | s[1] << 42 | s[2] << 52
    return b'bvx2' + struct.pack('<IQQQ', len(b), v0, v1, v2) + fb + pl + pm + b'bvx$'
def lzvn(b):
    o, i = bytearray(), 0
    while i < len(b):
        k = min(len(b) - i, 15); o += bytes([0xE0 | k]) + b[i:i + k]; i += k
        r = 0
        while r < 270 and i + r < len(b) and b[i + r] == b[i - 1]: r += 1
        if r >= 26:
            # Prima una copia corta che dice da dove (un byte indietro), poi una lunga dallo stesso posto.
            o += bytes([7 << 3, 1, 0xF0, r - 10 - 16]); i += r
    p = bytes(o) + b'\x06' + bytes(7)
    return b'bvxn' + struct.pack('<II', len(b), len(p)) + p + b'bvx$'
def adc(b):
    o, i = bytearray(), 0
    while i < len(b):
        r = 0
        while i and r < 67 and i + r < len(b) and b[i + r] == b[i - 1]: r += 1
        if r >= 4: o += bytes([0x40 | r - 4, 0, 0]); i += r; continue
        k = min(len(b) - i, 9); o += bytes([0x80 | k - 1]) + b[i:i + k]; i += k
    return bytes(o)

def udif(img, nome):
    """L'immagine a pezzi da 8 KB."""
    modi = [(0x80000005, zlib.compress), (0x80000007, lzfse), (0x80000006, bz2.compress), (0x80000008, lzma.compress), (0x80000004, adc), (0x80000007, lzvn), (1, bytes)]
    img += bytes(-len(img) % 512); dati, pezzi, g = bytearray(), [], 0
    for at in range(0, len(img), 8192):
        p = img[at:at + 8192]
        if not any(p): t, c = 0, b''
        else: t, f = modi[g % len(modi)]; c = f(p); g += 1
        pezzi.append(struct.pack('>IIQQQQ', t, 0, at // 512, len(p) // 512, len(dati), len(c))); dati += c
    assert g >= len(modi), g
    pezzi.append(struct.pack('>IIQQQQ', 0xFFFFFFFF, 0, len(img) // 512, 0, len(dati), 0))
    m = b'mish' + struct.pack('>IQQQII', 1, 0, len(img) // 512, 0, 0, 0) + bytes(24) + struct.pack('>III', 2, 32, zlib.crc32(img)) + bytes(124) + struct.pack('>I', len(pezzi)) + b''.join(pezzi)
    x = plistlib.dumps({'resource-fork': {'blkx': [{'Attributes': '0x0050', 'Data': m, 'ID': '0', 'Name': nome}]}})
    k = bytearray(512); k[:4] = b'koly'; struct.pack_into('>II', k, 4, 4, 512); struct.pack_into('>QQ', k, 32, len(dati), 0)
    struct.pack_into('>QQ', k, 216, len(dati), len(x)); struct.pack_into('>Q', k, 492, len(img) // 512)
    return bytes(dati) + x + bytes(k)

def hfs():
    d = tempfile.mkdtemp()
    for p, (b, modo) in FILE.items(): os.makedirs(os.path.dirname(f'{d}/{p}'), exist_ok=True); open(f'{d}/{p}', 'wb').write(b); os.chmod(f'{d}/{p}', modo)
    for p, a in LINK.items(): os.symlink(a, f'{d}/{p}')
    subprocess.run(['xorriso', '-as', 'mkisofs', '-hfsplus', '-V', 'Prova', '-quiet', '-o', d + '.iso', d], check=True)
    b = bytearray(open(d + '.iso', 'rb').read()); os.remove(d + '.iso'); shutil.rmtree(d)
    da = b.index(b'H+\0\x04') - 1024  # la metà ISO davanti non serve
    return bytes(b[da:])

def apfs():
    """Il minimo di un APFS: un capo, due mappe, un volume e un albero di una foglia per ogni manciata di voci."""
    N = 4096; nodi = {}
    def nodo(at, id, tipo, corpo): nodi[at] = (bytes(8) + struct.pack('<QQII', id, 5, tipo, 0) + corpo).ljust(N, b'\0')
    def albero(at, id, voci, fisso, modo, fine=True):
        t, k, v = b'', b'', b''; fondo = N - (40 if fine else 0)
        for a, b in voci:
            v = b + v; t += struct.pack('<HH', len(k), len(v)) if fisso else struct.pack('<HHHH', len(k), len(a), len(v), len(b)); k += a
        c = struct.pack('<HHIHH', modo | (1 if fine else 0) | (4 if fisso else 0), 0 if modo & 2 else 1, len(voci), 0, len(t)) + bytes(12) + t + k
        assert 32 + len(c) + len(v) <= fondo, (32 + len(c), len(v))
        nodo(at, id, 2, c.ljust(fondo - 32 - len(v), b'\0') + v)
    def mappa(at, coppie): nodo(at, at, 11, bytes(16) + struct.pack('<Q', at + 1)); albero(at + 1, at + 1, [(struct.pack('<QQ', i, x), struct.pack('<IIQ', 0, N, p)) for i, x, p in sorted(coppie)], True, 2)
    voci, dati, id = [], [], 16; liberi = 40
    chiave = lambda i, t, r=b'': struct.pack('<Q', i | t << 60) + r
    def dentro(padre, nome, id, tipo): n = nome.encode() + b'\0'; voci.append((chiave(padre, 9, struct.pack('<I', len(n) | 0x12345 << 10) + n), struct.pack('<QQH', id, 0, tipo)))
    def inodo(id, padre, modo, n=None, stretto=False):
        x = b'' if n is None else struct.pack('<HHBBH', 1, 40, 8, 0, 40) + struct.pack('<QQQQQ', n, n, 0, 0, 0)
        voci.append((chiave(id, 3), struct.pack('<QQ', padre, id) + bytes(32) + struct.pack('<QiIIIIIHHQ', 0, 1, 0, 0, 0x20 if stretto else 0, 0, 0, modo, 0, 0) + x))
    def attr(id, nome, b): n = nome.encode() + b'\0'; voci.append((chiave(id, 4, struct.pack('<H', len(n)) + n), struct.pack('<HH', 2, len(b)) + b))
    inodo(2, 1, 0o40755); cart = {'': 2}
    def cartella(p):
        nonlocal id
        if p not in cart: su, _, n = p.rpartition('/'); q = cartella(su); id += 1; cart[p] = id; dentro(q, n, id, 4); inodo(id, q, 0o40755)
        return cart[p]
    for p, (b, modo) in FILE.items():
        d, _, n = p.rpartition('/'); d = cartella(d); id += 1; dentro(d, n, id, 8)
        if n == 'Info.plist': inodo(id, d, 0o100000 | modo, None, True); attr(id, 'com.apple.decmpfs', b'fpmc' + struct.pack('<IQ', 3, len(b)) + zlib.compress(b)); continue
        inodo(id, d, 0o100000 | modo, len(b)); k = (len(b) + N - 1) // N; meta = k // 2 * N
        # In due pezzi, il secondo messo prima sul disco.
        for da, q in ((meta, b[meta:]), (0, b[:meta])):
            if q: voci.append((chiave(id, 8, struct.pack('<Q', da)), struct.pack('<QQQ', (len(q) + N - 1) // N * N, liberi, 0))); dati.append((liberi, q)); liberi += (len(q) + N - 1) // N
    for p, a in LINK.items(): d, _, n = p.rpartition('/'); d = cartella(d); id += 1; dentro(d, n, id, 10); inodo(id, d, 0o120755); attr(id, 'com.apple.fs.symlink', a.encode() + b'\0')
    voci.sort(key=lambda v: (struct.unpack('<Q', v[0][:8])[0] & (1 << 60) - 1, v[0][7] >> 4, v[0][8:]))
    foglie = [voci[i:i + 8] for i in range(0, len(voci), 8)]
    for i, f in enumerate(foglie): albero(20 + i, 1100 + i, f, False, 2, False)
    albero(12, 1099, [(f[0][0], struct.pack('<Q', 1100 + i)) for i, f in enumerate(foglie)], False, 0)
    mappa(6, [(1026, 5, 5)]); mappa(8, [(1099, 3, 11), (1099, 5, 12)] + [(1100 + i, 5, 20 + i) for i in range(len(foglie))])
    v = bytearray(N - 32); v[:4] = b'APSB'; w = lambda f, at, *x: struct.pack_into(f, v, at - 32, *x)
    w('<Q', 56, 1); w('<QQ', 128, 8, 1099); w('<Q', 264, 1); v[704 - 32:709 - 32] = b'Prova'; nodo(5, 1026, 13, bytes(v))
    def capo(at, x, mappa):
        c = bytearray(N - 32); w = lambda f, at, *a: struct.pack_into(f, c, at - 32, *a)
        c[:4] = b'NXSB'; w('<IQ', 36, N, liberi); w('<II', 104, 2, 2); w('<QQ', 112, 1, 3); w('<Q', 160, mappa); w('<I', 180, 1); w('<Q', 184, 1026); nodo(at, 1, 1, bytes(c)); nodi[at] = nodi[at][:16] + struct.pack('<Q', x) + nodi[at][24:]
    capo(0, 3, 99); capo(1, 4, 99); capo(2, 5, 6)
    o = bytearray(liberi * N)
    for at, b in nodi.items(): assert len(b) == N, (at, len(b)); o[at * N:at * N + N] = b
    for at, b in dati: o[at * N:at * N + len(b)] = b
    return bytes(o)

def pkg():
    def cpio(v):
        o = b''
        for p, b, m in v + [('TRAILER!!!', b'', 0)]: n = p.encode() + b'\0'; o += b'070707' + b'%06o%06o%06o%06o%06o%06o%06o%011o%06o%011o' % (0, 1, m, 0, 0, 1, 0, 0, len(n), len(b)) + n + b
        return o
    def pbzx(b):
        o = b'pbzx' + struct.pack('>Q', 65536)
        for i in range(0, len(b), 65536): p = b[i:i + 65536]; c = lzma.compress(p, preset=6) if i else p; o += struct.pack('>QQ', len(p), len(c)) + c
        return o
    uno = gzip.compress(cpio([('.', b'', 0o40755), ('./bin', b'', 0o40755), ('./bin/prova', PROG, 0o100755), ('./bin/altro', b'prova', 0o120755), ('./bin/._prova', b'x', 0o100644)]), mtime=0)
    due = pbzx(cpio([('./testo.txt', TESTO, 0o100644)]))
    info = lambda i, d: f'<?xml version="1.0"?>\n<pkg-info format-version="2" identifier="it.prova.{i}" version="4.5" install-location="{d}"><payload/></pkg-info>'.encode()
    dentro = [('Distribution', None, b'<?xml version="1.0"?><installer-gui-script><!-- <title>no</title> --><title>Prova &amp; altro</title></installer-gui-script>')]
    for n, d, p in (('uno.pkg', '/usr/local', uno), ('due.pkg', '/usr/local/share/prova/', due)): dentro += [('PackageInfo', n, info(n, d)), ('Payload', n, p)]
    heap, x, i = b'', '', 0
    def file(n, b):
        nonlocal heap, i
        i += 1; stile = 'octet-stream' if n == 'Payload' else 'x-gzip'; c = b if n == 'Payload' else zlib.compress(b); da = 20 + len(heap); heap += c
        # Come fa Apple: prima i dati, poi il nome.
        return f'<file id="{i}"><data><length>{len(c)}</length><offset>{da}</offset><size>{len(b)}</size><encoding style="application/{stile}"/></data><ea><name>com.apple.x</name></ea><type>file</type><name>{n}</name></file>'
    x = file(dentro[0][0], dentro[0][2])
    for d in ('uno.pkg', 'due.pkg'): i += 1; x += f'<file id="{i}">' + ''.join(file(n, b) for n, q, b in dentro if q == d) + f'<type>directory</type><name>{d}</name></file>'
    t = f'<?xml version="1.0" encoding="UTF-8"?><xar><toc><checksum style="sha1"><offset>0</offset><size>20</size></checksum>{x}</toc></xar>'.encode(); c = zlib.compress(t)
    return b'xar!' + struct.pack('>HHQQI', 28, 1, len(c), len(t), 1) + c + bytes(20) + heap

if __name__ == '__main__':
    for n, b in (('prova-hfs.dmg', lambda: udif(hfs(), 'disk image (Apple_HFS : 4)')), ('prova-apfs.dmg', lambda: udif(apfs(), 'Apple_APFS')), ('prova.pkg', pkg)):
        b = b(); open(f'{QUI}/{n}', 'wb').write(b); print(n, len(b))
