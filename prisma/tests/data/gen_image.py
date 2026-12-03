#!/usr/bin/env python3
# Rigenera le immagini di prova di prisma::image con PIL, ImageMagick e ffmpeg.
# Per ogni file X scrive X.rgba = attesa decodificata da PIL:
#   u32le w, u32le h, u32le n, poi n volte (u32le ritardo_ms, w*h*4 byte RGBA).
import os, struct, subprocess, numpy as np
from PIL import Image

os.chdir(os.path.dirname(os.path.abspath(__file__)))
T = 'tmp_src'
os.makedirs(T, exist_ok=True)
W, H = 32, 24
y, x = np.mgrid[0:H, 0:W]

def run(*a):
    subprocess.run(a, check=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)

src = np.zeros((H, W, 4), np.uint8)
src[..., 0] = x * 8
src[..., 1] = y * 10
src[..., 2] = np.where((x // 4 + y // 4) % 2 == 0, 40, 200)
src[..., 3] = np.clip((x + y) * 6, 0, 255)
src[0, 0, 3] = 0
src[-1, -1, 3] = 255
rgba = Image.fromarray(src, 'RGBA'); rgba.save(f'{T}/rgba.png')
opq = rgba.convert('RGB'); opq.save(f'{T}/rgb.png')
gray = Image.fromarray(((x * 5 + y * 3) % 256).astype(np.uint8), 'L'); gray.save(f'{T}/gray.png')
few = np.zeros((H, W, 4), np.uint8)
cols = [(255, 0, 0, 255), (0, 255, 0, 255), (0, 0, 255, 255), (0, 0, 0, 0), (250, 250, 20, 255), (9, 99, 199, 128)]
for i in range(H):
    for j in range(W):
        few[i, j] = cols[(i // 3 + j // 5) % len(cols)]
fewi = Image.fromarray(few, 'RGBA'); fewi.save(f'{T}/few.png')
# immagine "fotografica" più grande per WebP/GIF
Y, X = np.mgrid[0:64, 0:96]
rng = np.random.default_rng(7)
ph = np.zeros((64, 96, 3), np.float64)
ph[..., 0] = 128 + 100 * np.sin(X / 9.0) * np.cos(Y / 13.0)
ph[..., 1] = 90 + X * 1.2
ph[..., 2] = 200 - Y * 2
ph += rng.normal(0, 6, ph.shape)
photo = Image.fromarray(np.clip(ph, 0, 255).astype(np.uint8), 'RGB'); photo.save(f'{T}/photo.png')

def expect(path):
    im = Image.open(f'{T}/rgba.png' if path.endswith('.pam') else path)  # PIL non legge PAM
    n = getattr(im, 'n_frames', 1)
    out = b''
    for k in range(n):
        im.seek(k)
        if im.mode in ('I;16', 'I;16B', 'I'):
            a = (np.array(im).astype(np.uint32) >> 8).astype(np.uint8)
            fr = Image.fromarray(a, 'L').convert('RGBA')
        else:
            fr = im.convert('RGBA')
        out += struct.pack('<I', int(im.info.get('duration', 0)) if n > 1 else 0) + fr.tobytes()
    with open(path + '.rgba', 'wb') as f:
        f.write(struct.pack('<III', im.size[0], im.size[1], n) + out)

files = []
def mk(name, fn):
    fn(name)
    files.append(name)

# PNG
mk('png_rgba.png', lambda o: run('convert', f'{T}/rgba.png', f'PNG32:{o}'))
mk('png_rgba16_i.png', lambda o: run('convert', f'{T}/rgba.png', '-depth', '16', '-interlace', 'PNG', f'PNG64:{o}'))
mk('png_rgb16.png', lambda o: run('convert', f'{T}/rgb.png', '-depth', '16', f'PNG48:{o}'))
mk('png_rgb_i.png', lambda o: run('convert', f'{T}/rgb.png', '-interlace', 'PNG', f'PNG24:{o}'))
mk('png_pal.png', lambda o: run('convert', f'{T}/few.png', f'PNG8:{o}'))
mk('png_g1.png', lambda o: gray.point(lambda v: 255 if v > 120 else 0).convert('1').save(o))
for d in (2, 4):
    mk(f'png_g{d}.png', lambda o, d=d: run('convert', f'{T}/gray.png', '-depth', str(d), '-define', f'png:bit-depth={d}', '-define', 'png:color-type=0', o))
mk('png_g16_i.png', lambda o: run('convert', f'{T}/gray.png', '-depth', '16', '-interlace', 'PNG', '-define', 'png:color-type=0', o))
mk('png_ga.png', lambda o: rgba.convert('LA').save(o))
mk('png_rgb_trns.png', lambda o: opq.save(o, transparency=(0, 0, 40)))
mk('png_g_trns.png', lambda o: gray.save(o, transparency=0))
def apng(o):
    fr = [rgba.copy() for _ in range(3)]
    fr[1].paste((255, 0, 0, 255), (4, 4, 12, 10)); fr[2].paste((0, 0, 0, 0), (10, 2, 20, 20))
    fr[0].save(o, save_all=True, append_images=fr[1:], duration=[100, 200, 300], loop=0, disposal=[0, 1, 2], blend=[0, 1, 0])
mk('png_anim.png', apng)

# GIF
mk('gif_photo.gif', lambda o: run('convert', f'{T}/photo.png', o))
mk('gif_few_i.gif', lambda o: run('convert', f'{T}/few.png', '-interlace', 'GIF', o))
def gif_anim(o):
    fr = []
    for k in range(4):
        f = fewi.copy()
        f.paste((255, 255, 255, 255), (k * 6, 2, k * 6 + 6, 8))
        if k == 2: f.paste((0, 0, 0, 0), (0, 0, 8, 8))
        fr.append(f)
    fr[0].save(o, save_all=True, append_images=fr[1:], duration=[50, 100, 150, 200], loop=0, disposal=[1, 2, 1, 3])
mk('gif_anim.gif', gif_anim)
mk('gif_anim_im.gif', lambda o: run('convert', '-delay', '10', '-dispose', 'Background', f'{T}/few.png', f'{T}/rgba.png', '-delay', '20', f'{T}/gray.png', '-loop', '0', o))

# BMP
mk('bmp1.bmp', lambda o: run('convert', f'{T}/gray.png', '-monochrome', f'BMP3:{o}'))
def bmp4(o, rle):
    # né PIL né ImageMagick scrivono BMP a 4 bit: lo si costruisce a mano
    pal = [(i * 17, 255 - i * 17, (i * 40) % 256) for i in range(16)]
    idx = (((x // 3) + (y // 5) * 2) % 16).astype(np.uint8)
    idx[5, 3:9] = np.array([1, 2, 3, 4, 5, 6])
    rows = b''
    for r in idx[::-1]:
        r = list(r)
        if not rle:
            b = bytes((r[i] << 4) | r[i + 1] for i in range(0, W, 2))
            rows += b + b'\0' * (-len(b) % 4)
            continue
        i = 0
        while i < W:
            n = 1
            while i + n < W and r[i + n] == r[i] and n < 255: n += 1
            if n >= 2 or i + 2 >= W:
                rows += bytes([n, r[i] << 4 | r[i]]); i += n; continue
            j = i
            while j < W and (j + 1 >= W or r[j + 1] != r[j]) and j - i < 255: j += 1
            lit = r[i:j]
            if len(lit) < 3:
                rows += bytes([1, r[i] << 4]); i += 1; continue
            lit2 = lit + [0] * (len(lit) % 2)
            b = bytes((lit2[k] << 4) | lit2[k + 1] for k in range(0, len(lit2), 2))
            rows += bytes([0, len(lit)]) + b + b'\0' * (len(b) % 2); i = j
        rows += b'\0\0'
    if rle: rows += b'\0\1'
    off = 14 + 40 + 64
    hdr = b'BM' + struct.pack('<IHHI', off + len(rows), 0, 0, off)
    hdr += struct.pack('<IiiHHIIiiII', 40, W, H, 1, 4, 2 if rle else 0, len(rows), 2835, 2835, 16, 0)
    with open(o, 'wb') as f:
        f.write(hdr + b''.join(bytes([b, g, r, 0]) for r, g, b in pal) + rows)
mk('bmp4.bmp', lambda o: bmp4(o, False))
mk('bmp4_rle.bmp', lambda o: bmp4(o, True))
mk('bmp8_rle.bmp', lambda o: run('convert', f'{T}/photo.png', '-colors', '200', '-type', 'Palette', '-compress', 'RLE', f'BMP3:{o}'))
mk('bmp8.bmp', lambda o: run('convert', f'{T}/gray.png', '-type', 'Palette', '-compress', 'none', f'BMP3:{o}'))
mk('bmp16.bmp', lambda o: run('ffmpeg', '-y', '-i', f'{T}/rgb.png', '-pix_fmt', 'rgb565le', o))
mk('bmp15.bmp', lambda o: run('ffmpeg', '-y', '-i', f'{T}/rgb.png', '-pix_fmt', 'rgb555le', o))
mk('bmp24.bmp', lambda o: run('ffmpeg', '-y', '-i', f'{T}/rgb.png', '-pix_fmt', 'bgr24', o))
mk('bmp32.bmp', lambda o: run('convert', f'{T}/rgba.png', f'BMP:{o}'))
mk('bmp32_ff.bmp', lambda o: run('ffmpeg', '-y', '-i', f'{T}/rgba.png', '-pix_fmt', 'bgra', o))

# TGA
mk('tga32.tga', lambda o: run('convert', f'{T}/rgba.png', o))
mk('tga32_rle.tga', lambda o: run('convert', f'{T}/rgba.png', '-compress', 'RLE', o))
mk('tga24_ff.tga', lambda o: run('ffmpeg', '-y', '-i', f'{T}/rgb.png', '-pix_fmt', 'bgr24', o))
mk('tga_gray_rle.tga', lambda o: run('convert', f'{T}/gray.png', '-type', 'Grayscale', '-compress', 'RLE', o))
mk('tga_pal.tga', lambda o: run('convert', f'{T}/few.png', '-background', 'white', '-flatten', '-type', 'Palette', o))
mk('tga16_ff.tga', lambda o: run('ffmpeg', '-y', '-i', f'{T}/rgb.png', '-pix_fmt', 'rgb555le', o))

# PNM
mk('pnm_p6.ppm', lambda o: run('convert', f'{T}/rgb.png', o))
mk('pnm_p3.ppm', lambda o: run('convert', f'{T}/rgb.png', '-compress', 'none', o))
mk('pnm_p6_16.ppm', lambda o: run('convert', f'{T}/rgb.png', '-depth', '16', o))
mk('pnm_p5.pgm', lambda o: run('convert', f'{T}/gray.png', o))
mk('pnm_p2.pgm', lambda o: run('convert', f'{T}/gray.png', '-compress', 'none', o))
mk('pnm_p4.pbm', lambda o: run('convert', f'{T}/gray.png', '-monochrome', o))
mk('pnm_p1.pbm', lambda o: run('convert', f'{T}/gray.png', '-monochrome', '-compress', 'none', o))
mk('pnm_rgba.pam', lambda o: run('convert', f'{T}/rgba.png', o))

# QOI
mk('qoi_rgba.qoi', lambda o: run('ffmpeg', '-y', '-i', f'{T}/rgba.png', '-pix_fmt', 'rgba', o))
mk('qoi_photo.qoi', lambda o: run('ffmpeg', '-y', '-i', f'{T}/photo.png', '-pix_fmt', 'rgb24', o))

# WebP lossless
mk('webp_rgba.webp', lambda o: rgba.save(o, lossless=True, exact=True))
mk('webp_photo.webp', lambda o: photo.save(o, lossless=True, quality=100, method=6))
mk('webp_photo_fast.webp', lambda o: photo.save(o, lossless=True, quality=0, method=0))
mk('webp_few.webp', lambda o: fewi.save(o, lossless=True, exact=True))
mk('webp_two.webp', lambda o: gray.point(lambda v: 255 if v > 120 else 0).convert('RGB').save(o, lossless=True))
mk('webp_gray.webp', lambda o: gray.convert('RGB').save(o, lossless=True, method=4))
def webp_anim(o):
    fr = []
    for k in range(3):
        f = rgba.copy()
        f.paste((255, 255, 255, 255), (k * 8, 4, k * 8 + 8, 12))
        fr.append(f)
    fr[0].save(o, save_all=True, append_images=fr[1:], duration=[70, 80, 90], loop=0, lossless=True, exact=True)
mk('webp_anim.webp', webp_anim)
mk('webp_ff.webp', lambda o: run('ffmpeg', '-y', '-i', f'{T}/rgba.png', '-c:v', 'libwebp', '-lossless', '1', o))

# ICO
mk('ico_png.ico', lambda o: rgba.resize((32, 32)).save(o, sizes=[(16, 16), (32, 32)]))
mk('ico_bmp.ico', lambda o: rgba.resize((32, 32)).save(o, sizes=[(16, 16), (32, 32)], bitmap_format='bmp'))
mk('ico_im.ico', lambda o: run('convert', f'{T}/few.png', '-resize', '16x16!', o))

for f in files:
    expect(f)
    assert os.path.getsize(f) < 60000 and os.path.getsize(f + '.rgba') < 60000, f
# ridimensionamenti di riferimento (PIL) della foto, per ops::resize
for name, flt, size in [('lanczos', Image.LANCZOS, (37, 23)), ('bilinear', Image.BILINEAR, (37, 23)), ('up', Image.LANCZOS, (150, 100))]:
    r = photo.resize(size, flt).convert('RGBA')
    with open(f'resize_{name}.rgba', 'wb') as f:
        f.write(struct.pack('<IIII', size[0], size[1], 1, 0) + r.tobytes())
subprocess.run(['rm', '-rf', T])
print(len(files), 'files')
