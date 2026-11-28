"""Keynote: pannello diapositive 16:9 su 800x480 (anteprima host, non l'engine Rust).
Colonna di miniature a sinistra, anteprima 16:9 con titolo e corpo. Nessuna pagina A4.
Uso: python3 keynote_screen.py <deck.txt|deck.pptx> <out.png> [indice_0_based]
Formato txt: diapositive separate da una riga `---`. Titolo = prima riga (come slides::title_body)."""
import re, sys, zipfile, xml.etree.ElementTree as ET
from PIL import Image, ImageDraw, ImageFont
from render_doc import wrap

W, H = 800, 480
R = '/usr/share/fonts/opentype/inter/Inter-Regular.otf'
S = '/usr/share/fonts/opentype/inter/Inter-SemiBold.otf'
B = '/usr/share/fonts/opentype/inter/Inter-Bold.otf'
BAR, TOOL, BG, INK, MUTED, ACCENT = (52, 56, 64), (246, 246, 244), (232, 232, 228), (28, 28, 30), (120, 120, 126), (0, 122, 255)
A_NS = '{http://schemas.openxmlformats.org/drawingml/2006/main}'
COL_W = 176                      # colonna miniature
THUMB_W, THUMB_H, STEP = 150, 84, 96   # 16:9 e passo verticale
PREV_X, PREV_Y, PREV_W = 196, 100, 576
PREV_H = PREV_W * 9 // 16        # 324: anteprima 16:9
TITLE_PT, BODY_PT = 34, 20       # dimensioni nell'anteprima grande
MIN_BODY_PT = 11                 # sotto questa soglia il corpo non scende: si taglia con "+N righe"
IND_H = 30                       # altezza riservata all'indicatore (a scala 1)
WARN = (200, 48, 48)

def font(p, s): return ImageFont.truetype(p, s)

def load_slides(path):
    """Lista di diapositive; ognuna è la lista delle sue righe/paragrafi."""
    if path.endswith('.pptx'):
        z = zipfile.ZipFile(path)
        names = [n for n in z.namelist() if re.fullmatch(r'ppt/slides/slide\d+\.xml', n)]
        names.sort(key=lambda n: int(re.search(r'\d+', n.split('/')[-1]).group()))
        slides = []
        for n in names:
            root = ET.fromstring(z.read(n))
            paras = [''.join(t.text or '' for t in p.iter(A_NS + 't')) for p in root.iter(A_NS + 'p')]
            slides.append([p for p in paras if p])
        return slides
    text = open(path, encoding='utf-8').read().replace('\r\n', '\n')
    return [[l for l in s.strip('\n').split('\n') if l] for s in re.split(r'^---\s*$', text, flags=re.M)]

def body_rows(d, body, f, width, top):
    """Righe del corpo già a capo: lista di (y, testo), a partire da `top`."""
    rows, cy = [], top
    for para in body:
        for line in wrap(d, para, f, width):
            rows.append((cy, line))
            cy += int(f.size * 1.3)
        cy += int(f.size * 0.4)
    return rows

def fit_body(d, body, top, bottom, width, scale):
    """Autofit: il corpo parte da BODY_PT e scende di 1 pt finché entra tra `top` e `bottom`.
    Al minimo MIN_BODY_PT le righe che non entrano sono tagliate: ritorna (font, righe, righe_fuori).
    Con righe_fuori > 0 lo spazio sotto è riservato all'indicatore "+N righe"."""
    for pt in range(BODY_PT, MIN_BODY_PT - 1, -1):
        f = font(R, max(5, round(pt * scale)))
        rows = body_rows(d, body, f, width, top + int(f.size * 0.8))
        if not rows or rows[-1][0] + f.size <= bottom:
            return f, rows, 0
    f = font(R, max(5, round(MIN_BODY_PT * scale)))
    rows = body_rows(d, body, f, width, top + int(f.size * 0.8))
    keep = [r for r in rows if r[0] + f.size <= bottom - IND_H * scale]
    return f, keep, len(rows) - len(keep)

def draw_slide(d, x, y, w, h, lines, scale):
    """Diapositiva 16:9 in (x, y, w, h); `scale` riduce i caratteri per le miniature."""
    d.rectangle([x, y, x + w, y + h], fill=(255, 255, 255), outline=(200, 200, 204))
    pad = int(w * 0.07)
    f_t = font(B, max(6, round(TITLE_PT * scale)))
    title, body = (lines[0] if lines else ''), lines[1:]
    cy = y + pad
    for line in wrap(d, title, f_t, w - 2 * pad) or ['']:
        d.text((x + pad, cy), line, font=f_t, fill=INK)
        cy += int(f_t.size * 1.25)
    bottom = y + h - pad
    f_b, rows, over = fit_body(d, body, cy, bottom, w - 2 * pad, scale)
    for ry, line in rows:
        d.text((x + pad, ry), line, font=f_b, fill=INK if scale >= 1 else MUTED)
    if over:  # overflow visibile, non silenzioso
        d.text((x + w - pad, bottom), '+%d righe' % over,
               font=font(S, max(5, round(MIN_BODY_PT * scale))), fill=WARN, anchor='rb')

def button(d, x, y, label, f, w=None, active=False):
    w = w or d.textlength(label, font=f) + 20
    d.rounded_rectangle([x, y, x + w, y + 26], radius=6, fill=ACCENT if active else (255, 255, 255), outline=(200, 200, 204))
    d.text((x + w / 2, y + 13), label, font=f, fill=(255, 255, 255) if active else INK, anchor='mm')
    return x + w + 6

def screen(src, dst, idx=0):
    slides = load_slides(src)
    if not slides:
        raise SystemExit('nessuna diapositiva in ' + src)
    idx = min(max(idx, 0), len(slides) - 1)
    img = Image.new('RGB', (W, H), BG)
    d = ImageDraw.Draw(img)
    f_small, f_h = font(R, 11), font(S, 12)
    # barra del titolo e barra degli strumenti
    d.rectangle([0, 0, W, 28], fill=BAR)
    d.text((W / 2, 14), 'Keynote  -  ' + src.split('/')[-1], font=font(S, 12), fill=(230, 230, 232), anchor='mm')
    d.rectangle([0, 28, W, 72], fill=TOOL)
    d.line([0, 72, W, 72], fill=(210, 210, 206))
    x = 12
    for lab in ['Nuova', 'Apri', 'Salva']:
        x = button(d, x, 36, lab, f_h)
    x += 14
    x = button(d, x, 36, 'Nuova diapositiva', f_h)
    x = button(d, x, 36, 'Presenta', f_h, active=True)
    # colonna miniature: finestra che contiene la diapositiva selezionata
    d.rectangle([0, 73, COL_W, H - 26], fill=(238, 238, 234))
    d.line([COL_W, 73, COL_W, H - 26], fill=(210, 210, 206))
    first = max(0, min(idx - 3, len(slides) - 4))
    for k in range(first, min(len(slides), first + 4)):
        ty = 84 + (k - first) * STEP
        tx = (COL_W - THUMB_W) // 2
        draw_slide(d, tx, ty, THUMB_W, THUMB_H, slides[k], THUMB_W / PREV_W)
        if k == idx:
            d.rectangle([tx, ty, tx + THUMB_W, ty + THUMB_H], outline=ACCENT, width=3)
    # anteprima 16:9
    d.text((PREV_X, 80), 'Diapositiva %d' % (idx + 1), font=f_h, fill=MUTED)
    draw_slide(d, PREV_X, PREV_Y, PREV_W, PREV_H, slides[idx], 1.0)
    # barra di stato
    d.rectangle([0, H - 26, W, H], fill=BAR)
    d.text((14, H - 13), 'Diapositiva %d di %d' % (idx + 1, len(slides)), font=f_small, fill=(210, 210, 212), anchor='lm')
    d.text((W - 14, H - 13), '16:9  800 x 480', font=f_small, fill=(210, 210, 212), anchor='rm')
    img.save(dst)

if __name__ == '__main__':
    screen(sys.argv[1], sys.argv[2], int(sys.argv[3]) if len(sys.argv) > 3 else 0)
