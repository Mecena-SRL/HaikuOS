#!/usr/bin/env python3
"""Genera desk/src/segni.rs dai segni di icone.js (griglia 16, 1/32 di unità): tratti e pieni già
appiattiti in poligonali. Uso: node -e "require('fs').writeFileSync('/tmp/segni.json',JSON.stringify(require('./icone.js').SEGNI))"
poi python3 segni_rs.py /tmp/segni.json ../../desk/src/segni.rs"""
import json, math, re, sys

def num(s): return [float(x) for x in re.findall(r'-?(?:\d+\.?\d*|\.\d+)(?:e-?\d+)?', s)]

def arc(p0, rx, ry, rot, fa, fs, p1):
    (x1, y1), (x2, y2) = p0, p1
    if rx == 0 or ry == 0: return [p1]
    phi = math.radians(rot); c, s = math.cos(phi), math.sin(phi)
    dx, dy = (x1 - x2) / 2, (y1 - y2) / 2
    xp, yp = c * dx + s * dy, -s * dx + c * dy
    rx, ry = abs(rx), abs(ry)
    l = xp * xp / rx / rx + yp * yp / ry / ry
    if l > 1: rx *= math.sqrt(l); ry *= math.sqrt(l)
    n = (rx*rx*ry*ry - rx*rx*yp*yp - ry*ry*xp*xp) / (rx*rx*yp*yp + ry*ry*xp*xp)
    k = (-1 if fa == fs else 1) * math.sqrt(max(n, 0))
    cxp, cyp = k * rx * yp / ry, -k * ry * xp / rx
    cx, cy = c * cxp - s * cyp + (x1 + x2) / 2, s * cxp + c * cyp + (y1 + y2) / 2
    ang = lambda ux, uy, vx, vy: math.atan2(ux*vy - uy*vx, ux*vx + uy*vy)
    t1 = ang(1, 0, (xp - cxp) / rx, (yp - cyp) / ry)
    dt = ang((xp - cxp) / rx, (yp - cyp) / ry, (-xp - cxp) / rx, (-yp - cyp) / ry)
    if not fs and dt > 0: dt -= 2 * math.pi
    if fs and dt < 0: dt += 2 * math.pi
    m = max(3, int(abs(dt) / (math.pi / 8)) + 1)
    out = []
    for i in range(1, m + 1):
        t = t1 + dt * i / m
        x, y = rx * math.cos(t), ry * math.sin(t)
        out.append((c * x - s * y + cx, s * x + c * y + cy))
    return out

def path(d):
    """-> lista di (punti, chiuso)."""
    toks = re.findall(r'[MmLlHhVvCcSsQqAaZz]|-?(?:\d+\.?\d*|\.\d+)', d)
    subs, cur, i = [], [], 0
    x = y = sx = sy = 0.0; cmd = None; last_c = None
    def take(n):
        nonlocal i
        v = [float(t) for t in toks[i:i + n]]; i += n; return v
    while i < len(toks):
        if re.match(r'[A-Za-z]', toks[i]): cmd = toks[i]; i += 1
        elif cmd in 'Mm': cmd = 'L' if cmd == 'M' else 'l'
        rel = cmd.islower(); C = cmd.upper()
        if C == 'Z':
            if cur: subs.append((cur, True))
            cur = []; x, y = sx, sy; continue
        if C == 'M':
            if cur: subs.append((cur, False))
            a, b = take(2); x, y = (x + a, y + b) if rel else (a, b); sx, sy = x, y; cur = [(x, y)]; last_c = None
        elif C in 'LHV':
            if not cur: cur = [(x, y)]
            if C == 'L': a, b = take(2); x, y = (x + a, y + b) if rel else (a, b)
            elif C == 'H': a, = take(1); x = x + a if rel else a
            else: b, = take(1); y = y + b if rel else b
            cur.append((x, y)); last_c = None
        elif C in 'CSQ':
            if not cur: cur = [(x, y)]
            if C == 'C': v = take(6)
            elif C == 'S':
                v = take(4); p = last_c or (x, y)
                v = [2*x - p[0], 2*y - p[1]] + v if not rel else [2*x - p[0] - x, 2*y - p[1] - y] + v
            else: v = take(4)
            o = (x, y) if rel else (0, 0)
            pts = [(v[j] + o[0], v[j+1] + o[1]) for j in range(0, len(v), 2)]
            if C == 'Q': pts = [(x + 2/3*(pts[0][0]-x), y + 2/3*(pts[0][1]-y)), (pts[1][0] + 2/3*(pts[0][0]-pts[1][0]), pts[1][1] + 2/3*(pts[0][1]-pts[1][1])), pts[1]]
            (x1, y1), (x2, y2), (x3, y3) = pts
            for t in [k / 8 for k in range(1, 9)]:
                u = 1 - t
                cur.append((u**3*x + 3*u*u*t*x1 + 3*u*t*t*x2 + t**3*x3, u**3*y + 3*u*u*t*y1 + 3*u*t*t*y2 + t**3*y3))
            last_c = (x2, y2); x, y = x3, y3
        elif C == 'A':
            if not cur: cur = [(x, y)]
            rx, ry, rot, fa, fs, a, b = take(7)
            nx, ny = (x + a, y + b) if rel else (a, b)
            cur += arc((x, y), rx, ry, rot, int(fa), int(fs), (nx, ny)); x, y = nx, ny; last_c = None
    if cur: subs.append((cur, False))
    return subs

def rot(pts, t):
    m = re.match(r'rotate\(([-\d.]+) ([-\d.]+) ([-\d.]+)\)', t)
    a, cx, cy = [float(v) for v in m.groups()]; c, s = math.cos(math.radians(a)), math.sin(math.radians(a))
    return [(cx + c*(x-cx) - s*(y-cy), cy + s*(x-cx) + c*(y-cy)) for x, y in pts]

def rrect(x, y, w, h, r):
    if r <= 0: return [(x, y), (x+w, y), (x+w, y+h), (x, y+h)]
    pts = []
    for cx, cy, a0 in [(x+w-r, y+r, -90), (x+w-r, y+h-r, 0), (x+r, y+h-r, 90), (x+r, y+r, 180)]:
        for k in range(5):
            a = math.radians(a0 + 90 * k / 4); pts.append((cx + r*math.cos(a), cy + r*math.sin(a)))
    return pts

def shapes(frag):
    """-> [(punti, chiuso, riempi, tratta)]"""
    out = []
    for m in re.finditer(r'<(path|circle|rect)\b([^>]*)/>', frag):
        kind, attr = m.groups(); a = dict(re.findall(r'([\w-]+)="([^"]*)"', attr))
        cl = a.get('class', ''); fill = cl in ('p', 'pf'); stroke = cl != 'p'
        if kind == 'path':
            for pts, closed in path(a['d']):
                if 'transform' in a: pts = rot(pts, a['transform'])
                out.append((pts, closed or fill, fill, stroke))
        elif kind == 'circle':
            cx, cy, r = float(a['cx']), float(a['cy']), float(a['r'])
            out.append(([(cx + r*math.cos(t*math.pi/12), cy + r*math.sin(t*math.pi/12)) for t in range(24)], True, fill, stroke))
        else:
            out.append((rrect(float(a['x']), float(a['y']), float(a['width']), float(a['height']), float(a.get('rx', 0))), True, fill, stroke))
    return out

S = json.load(open(sys.argv[1])); data, idx = [], []
for sid, _, _, frag in S:
    st = len(data)
    for pts, closed, fill, stroke in shapes(frag):
        q = [(round(px * 32), round(py * 32)) for px, py in pts]
        for k, (rec, on) in enumerate([(2, fill), (1 if closed else 0, stroke)]):
            if on:
                data += [rec, len(q)] + [v for p in q for v in p]
    idx.append((sid, st, len(data) - st))
rows = ''
for i in range(0, len(data), 24): rows += '    ' + ', '.join(map(str, data[i:i+24])) + ',\n'
open(sys.argv[2], 'w').write('''//! Segni delle icone (griglia 16, 1/32 di unità): generato da design/manuale/segni_rs.py, non a mano.
//! Records: tipo (0 tratto aperto, 1 chiuso, 2 pieno), n punti, poi n coppie x y.
pub static IDX: &[(&str, u16, u16)] = &[
''' + ''.join(f'    ("{s}", {a}, {n}),\n' for s, a, n in idx) + '''];
pub static DATI: &[i16] = &[
''' + rows + '''];

pub fn cerca(id: &str) -> Option<&'static [i16]> {
    IDX.iter().find(|e| e.0 == id).map(|e| &DATI[e.1 as usize..(e.1 + e.2) as usize])
}
''')
print(len(data), 'valori')
