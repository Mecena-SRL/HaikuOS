"""Pagine A4 reali su 800x480, 135 ppi (anteprima host, non l'engine Rust).
Scala 100%: 11 pt = 20 px, A4 = 1116 x 1578 px, scorrimento orizzontale e verticale.
Uso: python3 pages_scroll.py <file.docx|file.odt> <out.png> [sy] [sx] [dirty]"""
import sys
from PIL import Image, ImageDraw, ImageFilter, ImageFont
from render_doc import paragraphs, wrap
from pages_screen import W, H, R, S, B, BAR, TOOL, BG, INK, font, button

PPI = 135
PT = PPI / 72                       # px per punto
TOP, BOT = 74, H - 26               # area visibile tra strumenti e stato
PW, PH = round(210 / 25.4 * PPI), round(297 / 25.4 * PPI)   # A4 fisico: 1116 x 1578
GAP = 28
M = PPI                              # margine di 1 pollice
BODY, TITLE = round(11 * PT), round(16 * PT)  # 11 pt = 20,6 px (21 arrotondati), titolo 16 pt = 30 px
LINE = round(BODY * 1.35)

def layout(src):
    d = ImageDraw.Draw(Image.new('RGB', (1, 1)))
    f_body, f_title = font(R, BODY), font(B, TITLE)
    pages, cur, y = [], [], M
    for n, para in enumerate(paragraphs(src)):
        head = n == 0 and len(para) < 60
        f = f_title if head else f_body
        step = round(TITLE * 1.3) if head else LINE
        for line in wrap(d, para, f, PW - 2 * M) or ['']:
            if y + step > PH - M:
                pages.append(cur); cur, y = [], M
            cur.append((line, f, y, head))
            y += step
        y += LINE // 2
    pages.append(cur)
    words = sum(len(p.split()) for p in paragraphs(src))
    return pages, words

def toolbar(d, sx, dirty=False):
    x = 10
    for lab in ['Annulla', 'Ripeti', 'Cerca']:
        x = button(d, x, 36, lab, font(S, 12))
    x = button(d, x, 36, 'Salva', font(S, 12), enabled=dirty)
    x += 10
    for lab in ['11 pt', 'Zoom 100%']:
        x = button(d, x, 36, lab, font(S, 12))
    x += 10
    for lab in ['G', 'C', 'S', 'Sin', 'Cen', 'Des', 'Elenco']:
        x = button(d, x, 36, lab, font(S, 12), w=max(28, d.textlength(lab, font=font(S, 12)) + 16))

def current_page(sy, n):
    """Pagina (1-based) al centro della vista, con scorrimento verticale sy."""
    centre = sy + (BOT - TOP) / 2
    return min(n, int(centre // (PH + GAP)) + 1)

def screen(src, dst, sy=0, sx=0, dirty=False):
    """dirty: il documento ha modifiche non salvate (punto accanto al nome, Salva attivo)."""
    pages, words = layout(src)
    total_h = len(pages) * (PH + GAP) - GAP
    max_sy = max(0, total_h - (BOT - TOP))
    max_sx = max(0, PW - W)
    sy, sx = min(sy, max_sy), min(sx, max_sx)
    img = Image.new('RGB', (W, H), BG)
    d = ImageDraw.Draw(img)
    d.rectangle([0, 0, W, 28], fill=BAR)
    name = src.split('/')[-1]
    f_title = font(S, 12)
    tw = d.textlength('Pages  -  ' + name, font=f_title)
    left = W / 2 - tw / 2
    d.text((left, 14), 'Pages  -  ' + name, font=f_title, fill=(230, 230, 232), anchor='lm')
    if dirty:
        d.ellipse([left + tw + 6, 10, left + tw + 12, 16], fill=(230, 230, 232))
    d.rectangle([0, 28, W, 72], fill=TOOL)
    d.line([0, 72, W, 72], fill=(210, 210, 206))
    toolbar(d, sx, dirty)
    d.rectangle([0, TOP, W, BOT], fill=BG)
    current = current_page(sy, len(pages))
    for n, lines in enumerate(pages):
        py = TOP + n * (PH + GAP) - sy
        px = (W - PW) // 2 - sx if PW < W else -sx
        if py + PH < TOP or py > BOT:
            continue
        sh = Image.new('L', (W, H), 0)
        ImageDraw.Draw(sh).rectangle([px + 3, py + 6, px + PW + 6, py + PH + 8], fill=110)
        img.paste((150, 150, 150), mask=sh.filter(ImageFilter.GaussianBlur(5)))
        d = ImageDraw.Draw(img)
        d.rectangle([px, py, px + PW, py + PH], fill=(255, 255, 255))
        for text, f, ly, is_title in lines:
            yy = py + ly
            if TOP <= yy <= BOT - LINE:
                d.text((px + M, yy), text, font=f, fill=(20, 20, 22) if is_title else INK)
    if max_sy:
        th = max(30, (BOT - TOP) * (BOT - TOP) // total_h)
        ty = TOP + int((BOT - TOP - th) * sy / max_sy)
        d.rounded_rectangle([W - 8, ty, W - 3, ty + th], radius=3, fill=(160, 160, 165))
    d.rectangle([0, H - 26, W, H], fill=BAR)
    d.text((14, H - 13), 'Pagina %d di %d' % (current, len(pages)), font=font(R, 11), fill=(210, 210, 212), anchor='lm')
    d.text((W - 14, H - 13), '%d parole' % words, font=font(R, 11), fill=(210, 210, 212), anchor='rm')
    img.save(dst)

if __name__ == '__main__':
    a = sys.argv
    screen(a[1], a[2], int(a[3]) if len(a) > 3 else 0, int(a[4]) if len(a) > 4 else 0,
           dirty=len(a) > 5 and a[5] == 'dirty')
