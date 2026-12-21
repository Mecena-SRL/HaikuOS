#!/usr/bin/env python3
"""Costruisce la voce a pezzi (difoni) di HaikuOS da Kokoro-82M (Apache-2.0).

Kokoro legge una volta sola una parola finta per ogni coppia di suoni dell'italiano; il modello
dice anche quanto dura ogni suono (uscita /encoder/Round_output_0, 600 campioni a 24 kHz per passo).
Ogni difone va dalla metà del primo suono alla metà del secondo. Poi: 16 kHz, segni di periodo
(pyworld), volume pareggiato ai bordi, mu-law 8 bit. Uscita: un file .bin che `voce` legge.

uso: fai_voce.py VOCE uscita.bin   (VOCE = if_sara | im_nicola; servono kokoro-v1.0.int8.onnx e
voices-v1.0.bin dalle release GitHub di kokoro-onnx in $KOKORO, e `pip install kokoro-onnx onnx
onnxruntime pyworld scipy`)
"""
import os, sys, json, struct
import numpy as np, onnx, onnxruntime as ort, pyworld as pw, kokoro_onnx
from scipy.signal import resample_poly

D = os.environ.get('KOKORO', '/tmp/kok/')
VOC = 'aeiou'
CONS = 'pbtdkgfvszScjTmnNlLryw'
IPA = dict(zip(VOC + CONS, list(VOC) + ['p', 'b', 't', 'd', 'k', 'ɡ', 'f', 'v', 's', 'z', 'ʃ', 'ʧ', 'ʤ', 'ʦ',
                                       'm', 'n', 'ɲ', 'l', 'ʎ', 'r', 'j', 'w']))
FONI = '_' + VOC + CONS  # indice 0 = silenzio
CACHE = os.environ.get('CACHE', '/tmp/vdb/cache')
FORZA = int(os.environ.get('FORZA', 0))
TAGLIO = int(os.environ.get('TAGLIO', 1))
ANTICIPO = int(os.environ.get('ANTICIPO', 1200))  # 75 ms a 16 kHz
# Durate minime imposte (passi da 25 ms) per vocali e consonanti nelle parole finte.
MINIMO = {**{c: 5 for c in 'aeiou'}, **{c: 4 for c in 'pbtdkɡfvszʃʧʤʦ'}, **{c: 3 for c in 'mnɲlʎ'},
          'r': 2, 'j': 3, 'w': 3}
MARGINE = 200  # campioni in più ai due lati: i grani vicini ai bordi restano interi


def difoni():
    s = set()
    for x in VOC + CONS:
        s.add(('_', x)); s.add((x, '_'))
    for a in VOC:
        for b in VOC + CONS:
            if a != b: s.add((a, b))
    for a in CONS:
        for b in VOC: s.add((a, b))
    for a in 'lnrsmz':
        for b in CONS:
            if a != b: s.add((a, b))
    for a in CONS:
        for b in 'rlyw':
            if a != b: s.add((a, b))
    for a, b in ['ps', 'pt', 'ks', 'kt', 'tm', 'dv', 'bs', 'ft', 'gm', 'pn', 'ts', 'tl', 'kn']:
        s.add((a, b))
    return sorted(s)


def portante(x, y):
    """Parola finta (simboli IPA, con l'accento) e indici dei token di x e y."""
    tok = []
    def add(c, acc=False):
        if acc: tok.append('ˈ')
        tok.append(IPA[c] if c in IPA else c); return len(tok) - 1
    ix = iy = None
    if x == '_':
        if y in VOC: iy = add(y, True); add('t'); add('a')
        else: iy = add(y); add('a', True); add('t'); add('a')
    elif y == '_':
        add('t'); add('a', True)
        if x in VOC: add('t')
        ix = add(x)
    elif x in VOC:
        add('t'); ix = add(x, True); iy = add(y)
        add('t' if y in VOC else 'a')
        if y in VOC: add('a')
    elif y in VOC:
        add('t'); add('a'); ix = add(x); iy = add(y, True); add('t'); add('a')
    else:
        add('t'); add('a', True); ix = add(x); iy = add(y); add('a')
    return tok, ix, iy


def spettro(a):
    """Forma dello spettro ogni 5 ms (24 bande mel, logaritmo meno la media): per i tagli."""
    n, h = 320, 80
    f = np.fft.rfftfreq(n, 1 / 16000)
    mel = lambda x: 2595 * np.log10(1 + x / 700)
    c = np.interp(np.linspace(mel(80), mel(7600), 26), mel(f), f)
    M = np.array([np.clip(np.minimum((f - c[i]) / (c[i + 1] - c[i]), (c[i + 2] - f) / (c[i + 2] - c[i + 1])), 0, None)
                  for i in range(24)]).T
    w = np.hanning(n)
    F = np.array([np.log(np.abs(np.fft.rfft(a[i:i + n] * w)) ** 2 @ M + 1e-9) for i in range(0, len(a) - n, h)])
    return F - F.mean(1, keepdims=True), np.array([np.mean(a[i:i + n] ** 2) for i in range(0, len(a) - n, h)])


def scegli_tagli(pezzi):
    """Taglia ogni suono dove somiglia di più al suo spettro medio (nella metà centrale): due pezzi
    che si toccano in quel suono combaciano meglio. Occlusive e affricate: nel punto più quieto."""
    cand = {}
    for p in pezzi:
        p['F'], p['E'] = spettro(p['a'])
        for lato in ('zx', 'zy'):
            z = p[lato]
            if z is None: continue
            f = p['x'] if lato == 'zx' else p['y']
            a0, a1 = z[0] + (z[1] - z[0]) // 4, z[1] - (z[1] - z[0]) // 4
            k = [i for i in range(len(p['F'])) if a0 <= i * 80 + 160 < a1]
            if k: cand.setdefault(f, []).append((p, lato, k))
    for f, lst in cand.items():
        cen = np.mean(np.concatenate([p['F'][k] for p, _, k in lst]), 0)
        for p, lato, k in lst:
            if f in 'pbtdkgcjT':
                i = k[int(np.argmin(p['E'][k]))]
            else:
                i = k[int(np.argmin(((p['F'][k] - cen) ** 2).sum(1)))]
            pos = i * 80 + 160
            if lato == 'zx': p['l'] = pos
            else: p['r'] = pos
    for p in pezzi:
        if not p['l'] < p['cut'] < p['r']: p['cut'] = (p['l'] + p['r']) // 2


def main(voce, out):
    if not os.path.exists(D + 'kd.onnx'):
        m = onnx.load(D + 'kokoro-v1.0.int8.onnx')
        m.graph.output.append(onnx.helper.make_tensor_value_info('/encoder/Round_output_0', onnx.TensorProto.FLOAT, None))
        onnx.save(m, D + 'kd.onnx')
    os.makedirs(CACHE, exist_ok=True)
    so = ort.SessionOptions(); so.intra_op_num_threads = 4
    S = ort.InferenceSession(D + 'kd.onnx', so)
    if not os.path.exists(D + 'kf.onnx'):
        m = onnx.load(D + 'kokoro-v1.0.int8.onnx')
        for n in m.graph.node:
            if n.name == '/encoder/Clip': n.input[0] = 'durs'
        m.graph.input.append(onnx.helper.make_tensor_value_info('durs', onnx.TensorProto.FLOAT, None))
        onnx.save(m, D + 'kf.onnx')
    SF = ort.InferenceSession(D + 'kf.onnx', so)
    V = json.load(open(os.path.join(os.path.dirname(kokoro_onnx.__file__), 'config.json')))['vocab']
    st = np.load(D + 'voices-v1.0.bin')[voce]
    R = 16000
    pezzi = []
    for (x, y) in difoni():
        tok, ix, iy = portante(x, y)
        tok = tok + ['.']
        ids = [V[c] for c in tok]
        # Prima le durate naturali di Kokoro, poi la stessa parola con i suoni brevi allungati
        # (durate imposte al modello): metà dei suoni più ferme, tagli più sicuri.
        cache = f'{CACHE}/{voce}-{FONI.index(x)}-{FONI.index(y)}.npz'
        if os.path.exists(cache):
            d = np.load(cache)['d']
        else:
            _, d = S.run(None, {'tokens': np.array([[0, *ids, 0]], dtype=np.int64), 'style': st[len(ids)],
                                'speed': np.array([1.0], dtype=np.float32)})
        d = d.reshape(-1).astype(int)
        lab = ['^'] + tok + ['$']
        if FORZA:
            d = np.array([max(k, MINIMO.get(c, 1)) for k, c in zip(d, lab)])
            d[0] = 8
        cache = f'{CACHE}/{voce}-{FONI.index(x)}-{FONI.index(y)}{"-f" if FORZA else ""}.npz'
        if os.path.exists(cache) and 'a' in np.load(cache):
            a = np.load(cache)['a']
        else:
            a, _ = SF.run(None, {'tokens': np.array([[0, *ids, 0]], dtype=np.int64), 'style': st[len(ids)],
                                 'speed': np.array([1.0], dtype=np.float32), 'durs': np.array([d], dtype=np.float32)})
            np.savez(cache, a=a)
        # Confini in campioni a 16 kHz. Il suono di Kokoro anticipa le durate di 3 passi (75 ms:
        # lo stesso scarto che usa Kokoro per i tempi delle parole, e quello misurato qui).
        cum = np.maximum(np.concatenate([[0], np.cumsum(d)]) * 600 * R // 24000 - ANTICIPO, 0)
        a = resample_poly(a.astype(np.float64), 2, 3)
        # Zona del token k (k nel testo → k+1 col pad): inizia prima dell'accento che lo precede.
        def zona(k):
            s = k + 1
            if k > 0 and tok[k - 1] == 'ˈ': s -= 1
            return int(cum[s]), int(cum[k + 2])
        if x == '_':
            ys, ye = zona(iy); l = max(ys - 640, 0); r = (ys + ye) // 2; cut = ys
        elif y == '_':
            xs, xe = zona(ix); l = (xs + xe) // 2; r = min(xe + 640, len(a)); cut = xe
        else:
            xs, xe = zona(ix); ys, ye = zona(iy); l = (xs + xe) // 2; r = (ys + ye) // 2; cut = ys
        zx = zona(ix) if x != '_' else None
        zy = zona(iy) if y != '_' else None
        pezzi.append(dict(x=x, y=y, a=a, l=l, r=r, cut=cut, zx=zx, zy=zy))
        print(x, y, ''.join(tok), r - l, file=sys.stderr)
    if TAGLIO:
        scegli_tagli(pezzi)
    # Segni di periodo su tutta la parola finta (pyworld), poi ritagliati sul difone.
    f0s = []
    for p in pezzi:
        a = p['a']
        f0, t = pw.harvest(a, R, f0_floor=60, f0_ceil=400, frame_period=5)
        f0s += list(f0[f0 > 0])
        segni = []
        i = 0
        while i < len(a):
            fr = min(int(i / 80), len(f0) - 1)
            if f0[fr] > 0:
                per = int(R / f0[fr])
                if segni and segni[-1][1] and i - segni[-1][0] < per * 3 // 2:
                    c = segni[-1][0] + per
                    lo, hi = c - per // 4, c + per // 4
                else:
                    lo, hi = i, i + per
                hi = min(hi, len(a))
                if hi <= lo: break
                k = lo + int(np.argmax(a[lo:hi])) if hi > lo else lo
                segni.append((k, True)); i = k + per * 3 // 4
            else:
                segni.append((i, False)); i += 80
        p['s0'] = max(p['l'] - MARGINE, 0); p['s1'] = min(p['r'] + MARGINE, len(a))
        p['segni'] = [(k - p['s0'], v) for k, v in segni if p['s0'] <= k < p['s1']]
    # Volume: ai due bordi lo stesso per ogni suono (mediana), con una rampa lungo il difone.
    def rms(a): return float(np.sqrt(np.mean(a * a)) + 1e-6)
    W = 320
    bordo = {}
    for p in pezzi:
        a = p['a']
        p['rl'] = rms(a[p['l']:p['l'] + W]); p['rr'] = rms(a[p['r'] - W:p['r']])
        bordo.setdefault(p['x'], []).append(p['rl']); bordo.setdefault(p['y'], []).append(p['rr'])
    med = {k: float(np.median(v)) for k, v in bordo.items()}
    picco = 0
    for p in pezzi:
        gl = med[p['x']] / p['rl'] if p['x'] != '_' else None
        gr = med[p['y']] / p['rr'] if p['y'] != '_' else None
        gl = gl if gl is not None else gr; gr = gr if gr is not None else gl
        gl, gr = np.clip([gl, gr], 0.25, 4)
        seg = p['a'][p['s0']:p['s1']]
        x = np.arange(p['s0'], p['s1'])
        p['s'] = seg * np.interp(x, [p['l'], p['r']], [gl, gr])
        if p['y'] == '_':  # coda: si spegne negli ultimi 20 ms
            p['s'] *= np.interp(x, [p['r'] - 320, p['r']], [1, 0])
        if p['x'] == '_':  # attacco: si accende nei primi 10 ms
            p['s'] *= np.interp(x, [p['l'], p['l'] + 160], [0, 1])
        picco = max(picco, np.abs(p['s']).max())
    # Mu-law 8 bit.
    def mulaw(x):
        x = np.clip(x / picco, -1, 1)
        y = np.sign(x) * np.log1p(255 * np.abs(x)) / np.log1p(255)
        return np.clip(np.round((y + 1) * 127.5), 0, 255).astype(np.uint8)
    tab, segni, campioni = [], [], []
    off = 0
    for p in pezzi:
        m = mulaw(p['s'])
        s0 = p['s0']
        tab.append(struct.pack('<BBIHHHHHI', FONI.index(p['x']), FONI.index(p['y']), off, len(m), p['l'] - s0,
                               p['cut'] - s0, p['r'] - s0, len(p['segni']), len(segni)))
        segni += [k | (0x8000 if v else 0) for k, v in p['segni']]
        campioni.append(m.tobytes()); off += len(m)
    f0m = int(np.median(f0s))
    testa = b'HVOC' + struct.pack('<BHHB', 2, R, f0m, len(FONI)) + FONI.encode() + struct.pack('<HI', len(tab), len(segni))
    y = np.arange(256) / 127.5 - 1
    testa += struct.pack('<256h', *np.round(np.sign(y) * (256 ** np.abs(y) - 1) / 255 * 30000).astype(int))
    blob = testa + b''.join(tab) + struct.pack(f'<{len(segni)}H', *segni) + b''.join(campioni)
    open(out, 'wb').write(blob)
    print(f'{len(tab)} difoni, {off} campioni, {len(blob)} byte, f0 {f0m} Hz', file=sys.stderr)


if __name__ == '__main__':
    main(sys.argv[1], sys.argv[2])
