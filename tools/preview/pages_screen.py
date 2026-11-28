"""Schermata Pages su 800x480 (anteprima host, non l'engine Rust).
Uso: python3 pages_screen.py <file.docx|file.odt> <out.png>"""
import sys
from PIL import Image, ImageDraw, ImageFilter, ImageFont
from render_doc import paragraphs, wrap

W, H = 800, 480
R = '/usr/share/fonts/opentype/inter/Inter-Regular.otf'
S = '/usr/share/fonts/opentype/inter/Inter-SemiBold.otf'
B = '/usr/share/fonts/opentype/inter/Inter-Bold.otf'
BAR, TOOL, BG, INK, MUTED, ACCENT = (52, 56, 64), (246, 246, 244), (232, 232, 228), (28, 28, 30), (120, 120, 126), (0, 122, 255)

def font(p, s): return ImageFont.truetype(p, s)

def button(d, x, y, label, f, w=None, active=False, enabled=True):
    w = w or d.textlength(label, font=f) + 20
    d.rounded_rectangle([x, y, x + w, y + 26], radius=6, fill=ACCENT if active else (255, 255, 255), outline=(200, 200, 204))
    ink = (255, 255, 255) if active else (INK if enabled else (170, 170, 176))
    d.text((x + w / 2, y + 13), label, font=f, fill=ink, anchor='mm')
    return x + w + 6

def screen(src, dst):
    img = Image.new('RGB', (W, H), BG)
    d = ImageDraw.Draw(img)
    f_small, f_body, f_title, f_h = font(R, 11), font(R, 15), font(B, 26), font(S, 12)
    # barra del titolo
    d.rectangle([0, 0, W, 28], fill=BAR)
    name = src.split('/')[-1]
    d.text((W / 2, 14), 'Pages  -  ' + name, font=font(S, 12), fill=(230, 230, 232), anchor='mm')
    # barra degli strumenti
    d.rectangle([0, 28, W, 72], fill=TOOL)
    d.line([0, 72, W, 72], fill=(210, 210, 206))
    x = 12
    for lab, act in [('Nuovo', 0), ('Apri', 0), ('Salva', 0)]:
        x = button(d, x, 36, lab, f_h, active=act)
    x += 14
    for lab in ['G', 'C', 'S']:
        x = button(d, x, 36, lab, font(S, 12), w=28)
    x += 14
    for lab in ['Sinistra', 'Centro', 'Destra']:
        x = button(d, x, 36, lab, f_h)
    # pagina
    px, py, pw, ph = 236, 96, 328, 370
    shadow = Image.new('L', (W, H), 0)
    ImageDraw.Draw(shadow).rectangle([px + 2, py + 6, px + pw + 6, py + ph + 8], fill=110)
    img.paste((150, 150, 150), mask=shadow.filter(ImageFilter.GaussianBlur(4)))
    d = ImageDraw.Draw(img)
    d.rectangle([px, py, px + pw, py + ph], fill=(255, 255, 255))
    paras = [p for p in paragraphs(src)]
    words = sum(len(p.split()) for p in paras)
    y, first = py + 36, True
    for para in paras:
        f = f_title if first else f_body
        for line in wrap(d, para, f, pw - 64) or ['']:
            if y + 24 > py + ph - 20:
                break
            d.text((px + 32, y), line, font=f, fill=INK if not first else (20, 20, 22))
            y += 34 if first else 22
        y += 8
        first = False
    # barra di stato
    d.rectangle([0, H - 26, W, H], fill=BAR)
    d.text((14, H - 13), 'Pagina 1 di 1', font=f_small, fill=(210, 210, 212), anchor='lm')
    d.text((W - 14, H - 13), '%d parole' % words, font=f_small, fill=(210, 210, 212), anchor='rm')
    img.save(dst)

if __name__ == '__main__':
    screen(sys.argv[1], sys.argv[2])
