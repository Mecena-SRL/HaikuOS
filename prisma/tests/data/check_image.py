#!/usr/bin/env python3
# Verifica con PIL i file scritti da `PRISMA_DUMP=dir cargo test -- --ignored dump`.
import sys, os, numpy as np
from PIL import Image

d = sys.argv[1]
for f in sorted(os.listdir(d)):
    if f.endswith('.raw'):
        continue
    im = Image.open(os.path.join(d, f))
    im.load()
    got = np.array(im.convert('RGBA')).astype(int)
    raw = os.path.join(d, f + '.raw')
    if not os.path.exists(raw):
        n = getattr(im, 'n_frames', 1)
        info = []
        for k in range(n):
            im.seek(k)
            fr = np.array(im.convert('RGBA')).astype(int)
            rp = os.path.join(d, f'{f}.{k}.raw')
            err = None
            if os.path.exists(rp):
                a = np.frombuffer(open(rp, 'rb').read(), '>u4').reshape(fr.shape[:2]).astype(np.int64)
                w = np.stack([(a >> 16) & 255, (a >> 8) & 255, a & 255, a >> 24], -1)
                vis = w[..., 3] >= 128
                err = np.abs(fr - w)[vis][:, :3].mean().round(2)
            info.append((im.info.get('duration'), err))
        print(f, im.format, im.size, n, 'frames (ritardo, errore medio)', info)
        continue
    a = np.frombuffer(open(raw, 'rb').read(), '>u4').reshape(got.shape[:2]).astype(np.int64)
    want = np.stack([(a >> 16) & 255, (a >> 8) & 255, a & 255, a >> 24], -1)
    if f.endswith('.pgm'):
        want[..., :3] = ((want[..., 0] * 299 + want[..., 1] * 587 + want[..., 2] * 114 + 500) // 1000)[..., None]
    if f.endswith(('.ppm', '.pgm')):
        want[..., 3] = 255
    diff = np.abs(got - want)
    if f.endswith('.gif'):  # trasparenza binaria e colori quantizzati
        vis = want[..., 3] >= 128
        print(f, im.mode, 'alpha ok', bool(((got[..., 3] == 255) == vis).all()), 'mean err', diff[vis][:, :3].mean().round(2))
    else:
        print(f, im.mode, 'max diff', diff.max())
