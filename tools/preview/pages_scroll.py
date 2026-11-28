"""Pagine A4 multiple con scorrimento su 800x480 (anteprima host, non l'engine Rust).
Uso: python3 pages_scroll.py <file.docx|file.odt> <out.png> [scroll_px]"""
import sys
from PIL import Image, ImageDraw, ImageFilter, ImageFont
from render_doc import paragraphs, wrap
from pages_screen import W, H, R, S, B, BAR, TOOL, BG, INK, font, button

TOP, BOT = 74, H - 26          # area visibile tra barra strumenti e barra di stato
PW, PH, GAP = 595, 842, 24      # A4 a 100% (72 dpi: 595 x 842 px), zoom reale
M = 72                          # margine 1 pollice

def layout(src):
    """Impagina i paragrafi in pagine A4: lista di pagine, ciascuna lista di (testo, font, y)."""
    d = ImageDraw.Draw(Image.new('RGB', (1, 1)))
    f_body, f_title = font(R, 15), font(B, 22)   # 11 pt a 100% = 15 px
    pages, cur, y = [], [], M + 4
    first = True
    for para in paragraphs(src):
        head = first and len(para) < 60
        f = f_title if head else f_body
        for line in wrap(d, para, f, PW - 2 * M) or ['']:
            step = 32 if head else 20
            if y + step > PH - M:
                pages.append(cur); cur, y = [], M + 4
            cur.append((line, f, y, head))
            y += step
        y += 8
        first = False
    pages.append(cur)
    return pages

def screen(src, dst, scroll=0):
    pages = layout(src)
    img = Image.new('RGB', (W, H), BG)
    d = ImageDraw.Draw(img)
    d.rectangle([0, 0, W, 28], fill=BAR)
    d.text((W / 2, 14), 'Pages  -  ' + src.split('/')[-1], font=font(S, 12), fill=(230, 230, 232), anchor='mm')
    d.rectangle([0, 28, W, 72], fill=TOOL)
    d.line([0, 72, W, 72], fill=(210, 210, 206))
    x = 12
    for lab in ['Nuovo', 'Apri', 'Salva']:
        x = button(d, x, 36, lab, font(S, 12))
    x += 14
    for lab in ['G', 'C', 'S']:
        x = button(d, x, 36, lab, font(S, 12), w=28)
    x += 14
    for lab in ['Sinistra', 'Centro', 'Destra']:
        x = button(d, x, 36, lab, font(S, 12))
    # pagine con ombra
    total = len(pages) * (PH + GAP) - GAP
    maxscroll = max(0, total - (BOT - TOP))
    scroll = min(scroll, maxscroll)
    px = (W - PW) // 2
    for n, lines in enumerate(pages):
        py = TOP + 10 + n * (PH + GAP) - scroll
        if py + PH < TOP or py > BOT:
            continue
        sh = Image.new('L', (W, H), 0)
        ImageDraw.Draw(sh).rectangle([px + 2, py + 5, px + PW + 5, py + PH + 7], fill=110)
        img.paste((150, 150, 150), mask=sh.filter(ImageFilter.GaussianBlur(4)))
        d = ImageDraw.Draw(img)
        d.rectangle([px, py, px + PW, py + PH], fill=(255, 255, 255))
        for text, f, ly, is_title in lines:
            yy = py + ly
            if TOP <= yy <= BOT - 22:
                d.text((px + M, yy), text, font=f, fill=(20, 20, 22) if is_title else INK)
        d.text((px + PW / 2, py + PH - 14), str(n + 1), font=font(R, 10), fill=(150, 150, 150), anchor='mm')
    # barra di scorrimento
    if maxscroll:
        th = max(30, (BOT - TOP) * (BOT - TOP) // total)
        ty = TOP + int((BOT - TOP - th) * scroll / maxscroll)
        d.rounded_rectangle([W - 8, ty, W - 3, ty + th], radius=3, fill=(160, 160, 165))
    # barra di stato
    d.rectangle([0, H - 26, W, H], fill=BAR)
    d.text((14, H - 13), 'Pagina 1 di %d' % len(pages), font=font(R, 11), fill=(210, 210, 212), anchor='lm')
    img.save(dst)

if __name__ == '__main__':
    screen(sys.argv[1], sys.argv[2], int(sys.argv[3]) if len(sys.argv) > 3 else 0)
