#!/usr/bin/env python3
"""Fumetti d'esempio di Biblioteca, disegnati a vettori (personaggi originali di HaikuOS):
  - «Gatto Nebbia», manga in bianco e nero con retini, da destra a sinistra (3 capitoli);
  - «Pixel e il faro», fumetto a colori da sinistra a destra, con una tavola doppia;
  - «Su per la torre», webtoon a strisce lunghe (cartella di immagini);
  - «Haiku Magazine 1», rivista in PDF di pagine JPEG.
Le pagine hanno margini bianchi veri, per provare il rifilo automatico.
Uso: python3 tools/gen-fumetti.py  (scrive in suite/src/biblioteca/demo/)
"""
import io, math, os, random, zipfile
from PIL import Image, ImageDraw, ImageFilter, ImageFont

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
OUT = os.path.join(ROOT, "suite/src/biblioteca/demo")
S = 2  # sovracampionamento: si disegna al doppio e si riduce
W, H = 560, 840
COMIC = os.path.join(ROOT, "fonts/ComicNeue/ComicNeue-Regular.ttf")
INTER = os.path.join(ROOT, "fonts/Inter/Inter-Variable.ttf")
SERIF = os.path.join(ROOT, "fonts/SourceSerif4/SourceSerif4-Regular.ttf")


def font(path, size, bold=False):
    f = ImageFont.truetype(path, size * S)
    if bold and path == INTER:
        f.set_variation_by_axes([min(32, max(14, size)), 800])
    return f


def canvas(w=W, h=H, bg=(255, 255, 255), mode="RGB"):
    im = Image.new(mode, (w * S, h * S), bg)
    return im, ImageDraw.Draw(im)


def finish(im, w=W, h=H):
    return im.resize((w, h), Image.LANCZOS)


def jpeg(im, q=82):
    b = io.BytesIO()
    im.save(b, "JPEG", quality=q, optimize=True)
    return b.getvalue()


def png(im, colors=0):
    """PNG; con `colors` a tavolozza (le tavole in bianco e nero ne bastano 8)."""
    b = io.BytesIO()
    (im.quantize(colors) if colors else im).save(b, "PNG", optimize=True)
    return b.getvalue()


def cbz(path, pages, info=None):
    with zipfile.ZipFile(path, "w", zipfile.ZIP_DEFLATED) as z:
        for i, (data, ext) in enumerate(pages):
            # le immagini sono già compresse: si mettono così come sono
            z.writestr(zipfile.ZipInfo(f"{i + 1:03}.{ext}", (2026, 11, 20, 9, 0, 0)), data, zipfile.ZIP_STORED)
        if info:
            z.writestr(zipfile.ZipInfo("ComicInfo.xml", (2026, 11, 20, 9, 0, 0)), info)
    print(path, os.path.getsize(path) // 1024, "kB")


def comicinfo(title, series, n, manga, summary, genre):
    return f"""<?xml version="1.0" encoding="utf-8"?>
<ComicInfo>
  <Title>{title}</Title>
  <Series>{series}</Series>
  <Number>{n}</Number>
  <Summary>{summary}</Summary>
  <Writer>Studio Haiku</Writer>
  <Genre>{genre}</Genre>
  <LanguageISO>it</LanguageISO>
  <Manga>{"YesAndRightToLeft" if manga else "No"}</Manga>
</ComicInfo>"""


# ------------------------------------------------------------------ strumenti di disegno

def wrap(d, text, f, width):
    lines, cur = [], ""
    for w in text.split():
        t = (cur + " " + w).strip()
        if d.textlength(t, font=f) <= width:
            cur = t
        else:
            lines.append(cur)
            cur = w
    lines.append(cur)
    return lines


def balloon(d, x, y, text, tail=None, w=170, size=15, shout=False, box=False, ink=(0, 0, 0), paper=(255, 255, 255)):
    """Nuvoletta (o didascalia `box`) centrata in (x, y), coda verso `tail`."""
    if d.mode == "L":
        ink, paper = 0, 255
    f = font(COMIC, size)
    lines = wrap(d, text, f, w * S)
    lh = size * S * 1.18
    tw = max(d.textlength(l, font=f) for l in lines)
    bw, bh = tw + 26 * S, lh * len(lines) + 18 * S
    x0, y0 = x * S - bw / 2, y * S - bh / 2
    if box:
        d.rectangle([x0, y0, x0 + bw, y0 + bh], fill=(255, 250, 220) if paper != (255, 255, 255) else paper, outline=ink, width=2 * S)
    else:
        if tail:
            tx, ty = tail[0] * S, tail[1] * S
            d.polygon([(x * S - 10 * S, y * S), (x * S + 10 * S, y * S), (tx, ty)], fill=paper, outline=ink)
            d.line([(x * S - 10 * S, y * S + bh / 3), (tx, ty), (x * S + 10 * S, y * S + bh / 3)], fill=ink, width=2 * S)
        if shout:
            pts = []
            for k in range(28):
                a = k / 28 * 2 * math.pi
                r = 1.0 if k % 2 == 0 else 1.18
                pts.append((x * S + math.cos(a) * bw / 2 * 1.12 * r, y * S + math.sin(a) * bh / 2 * 1.25 * r))
            d.polygon(pts, fill=paper, outline=ink)
        else:
            d.ellipse([x0 - 8 * S, y0 - 6 * S, x0 + bw + 8 * S, y0 + bh + 6 * S], fill=paper, outline=ink, width=2 * S)
    for i, l in enumerate(lines):
        d.text((x * S - d.textlength(l, font=f) / 2, y0 + 9 * S + i * lh), l, font=f, fill=ink)


def tone(im, box, step=6, r=1.3, ink=0):
    """Retino a punti (manga) dentro `box`."""
    d = ImageDraw.Draw(im)
    x0, y0, x1, y1 = [v * S for v in box]
    st = step * S
    for yy in range(int(y0), int(y1), st):
        off = st // 2 if (yy // st) % 2 else 0
        for xx in range(int(x0) + off, int(x1), st):
            d.ellipse([xx - r * S, yy - r * S, xx + r * S, yy + r * S], fill=ink)


def panel(d, box, ink=0, width=3):
    d.rectangle([v * S for v in box], outline=ink, width=width * S)


def clip(im, box):
    """Sotto-tela di un riquadro: si disegna e poi si incolla (i disegni non escono)."""
    x0, y0, x1, y1 = box
    sub = Image.new(im.mode, ((x1 - x0) * S, (y1 - y0) * S), 255 if im.mode == "L" else (255, 255, 255))
    return sub, ImageDraw.Draw(sub), (x0, y0, x1 - x0, y1 - y0)


def paste(im, sub, box):
    im.paste(sub, (box[0] * S, box[1] * S))


# ------------------------------------------------------------------ personaggi

def cat(d, cx, cy, s, ink=0, fur=150, mood="calma", look=1):
    """Nebbia: gatta grigia con la sciarpa. (cx, cy) = centro del corpo, s = scala."""
    P = lambda x, y: ((cx + x * s) * S, (cy + y * s) * S)
    E = lambda x0, y0, x1, y1: [P(x0, y0), P(x1, y1)]
    w = max(1, int(2.2 * s / 10)) * S
    # coda
    d.line([P(30, 20), P(55, 5), P(62, -25), P(52, -40)], fill=ink, width=int(7 * s / 10) * S, joint="curve")
    d.line([P(30, 20), P(55, 5), P(62, -25), P(52, -40)], fill=fur, width=int(4 * s / 10) * S, joint="curve")
    d.ellipse(E(-32, -20, 34, 38), fill=fur, outline=ink, width=w)  # corpo
    d.ellipse(E(-18, 20, -4, 36), fill=fur, outline=ink, width=w)  # zampe
    d.ellipse(E(4, 20, 18, 36), fill=fur, outline=ink, width=w)
    # testa
    hx = 4 * look
    d.polygon([P(-30 + hx, -52), P(-26 + hx, -84), P(-8 + hx, -62)], fill=fur, outline=ink)
    d.polygon([P(30 + hx, -52), P(26 + hx, -84), P(8 + hx, -62)], fill=fur, outline=ink)
    d.ellipse(E(-34 + hx, -74, 34 + hx, -14), fill=fur, outline=ink, width=w)
    d.polygon([P(-24 + hx, -56), P(-24 + hx, -76), P(-12 + hx, -62)], fill=230 if isinstance(fur, int) else (240, 200, 210))
    d.polygon([P(24 + hx, -56), P(24 + hx, -76), P(12 + hx, -62)], fill=230 if isinstance(fur, int) else (240, 200, 210))
    # sciarpa
    d.rounded_rectangle(E(-26, -22, 26, -12), radius=int(4 * s / 10) * S, fill=60 if isinstance(fur, int) else (200, 60, 70), outline=ink)
    d.polygon([P(10, -14), P(22, 10), P(14, 12), P(4, -12)], fill=60 if isinstance(fur, int) else (200, 60, 70), outline=ink)
    # occhi
    ey = -46
    if mood == "sorpresa":
        for ex in (-12, 12):
            d.ellipse(E(ex - 7 + hx, ey - 9, ex + 7 + hx, ey + 9), fill=255 if isinstance(fur, int) else (255, 255, 255), outline=ink, width=w)
            d.ellipse(E(ex - 3 + hx + look, ey - 3, ex + 3 + hx + look, ey + 5), fill=ink)
    elif mood == "felice":
        for ex in (-12, 12):
            d.arc(E(ex - 7 + hx, ey - 4, ex + 7 + hx, ey + 8), 200, 340, fill=ink, width=w)
    else:
        for ex in (-12, 12):
            d.ellipse(E(ex - 5 + hx, ey - 6, ex + 5 + hx, ey + 6), fill=ink)
            d.ellipse(E(ex - 2 + hx, ey - 4, ex + 1 + hx, ey - 1), fill=255 if isinstance(fur, int) else (255, 255, 255))
    d.polygon([P(-3 + hx, -36), P(3 + hx, -36), P(hx, -32)], fill=ink)
    d.arc(E(-6 + hx, -34, hx, -28), 0, 180, fill=ink, width=w)
    d.arc(E(hx, -34, 6 + hx, -28), 0, 180, fill=ink, width=w)
    for sgn in (-1, 1):
        for dy in (-34, -30):
            d.line([P(sgn * 14 + hx, dy), P(sgn * 34 + hx, dy - 3 + (dy + 32))], fill=ink, width=max(1, w // 2))


def gull(d, cx, cy, s, ink=0, body=255):
    P = lambda x, y: ((cx + x * s) * S, (cy + y * s) * S)
    d.ellipse([P(-20, -10), P(20, 12)], fill=body, outline=ink, width=2 * S)
    d.ellipse([P(10, -24), P(30, -4)], fill=body, outline=ink, width=2 * S)
    d.polygon([P(29, -15), P(42, -12), P(29, -9)], fill=(240, 180, 40) if not isinstance(body, int) else 120)
    d.ellipse([P(20, -18), P(24, -14)], fill=ink)
    d.polygon([P(-10, -6), P(-34, -30), P(4, -4)], fill=body, outline=ink)
    d.line([P(-4, 12), P(-6, 22)], fill=ink, width=2 * S)
    d.line([P(6, 12), P(8, 22)], fill=ink, width=2 * S)


def robot(d, cx, cy, s, ink=(30, 30, 40), body=(90, 170, 230), glow=(255, 220, 90), mood="ok"):
    """Pixel: robottino a cubo con l'antenna e lo schermo per faccia."""
    P = lambda x, y: ((cx + x * s) * S, (cy + y * s) * S)
    w = max(2, int(2.5 * s / 10)) * S
    d.line([P(0, -62), P(0, -80)], fill=ink, width=w)
    d.ellipse([P(-6, -90), P(6, -78)], fill=glow, outline=ink, width=w)
    d.rounded_rectangle([P(-34, -62), P(34, -10)], radius=int(10 * s / 10) * S, fill=body, outline=ink, width=w)
    d.rounded_rectangle([P(-26, -54), P(26, -18)], radius=int(6 * s / 10) * S, fill=(20, 30, 50), outline=ink, width=w)
    if mood == "felice":
        for ex in (-11, 11):
            d.arc([P(ex - 7, -44), P(ex + 7, -30)], 200, 340, fill=glow, width=w)
    elif mood == "sorpresa":
        for ex in (-11, 11):
            d.ellipse([P(ex - 6, -44), P(ex + 6, -30)], outline=glow, width=w)
    else:
        for ex in (-11, 11):
            d.rounded_rectangle([P(ex - 4, -44), P(ex + 4, -32)], radius=2 * S, fill=glow)
    d.rounded_rectangle([P(-26, -8), P(26, 34)], radius=int(8 * s / 10) * S, fill=body, outline=ink, width=w)
    d.ellipse([P(-7, 4), P(7, 18)], fill=glow, outline=ink, width=w)
    for sx in (-1, 1):
        d.line([P(sx * 26, 0), P(sx * 42, 16)], fill=ink, width=w * 2)
        d.ellipse([P(sx * 42 - 6, 12), P(sx * 42 + 6, 24)], fill=body, outline=ink, width=w)
        d.rounded_rectangle([P(sx * 12 - 9, 34), P(sx * 12 + 9, 48)], radius=3 * S, fill=(60, 70, 90), outline=ink, width=w)


def lighthouse(d, cx, base, s, ink=0, a=255, b=60, lit=False, beam=None):
    P = lambda x, y: ((cx + x * s) * S, (base + y * s) * S)
    w = max(1, int(2 * s / 10)) * S
    d.polygon([P(-22, 0), P(22, 0), P(14, -120), P(-14, -120)], fill=a, outline=ink)
    for k in range(3):
        y0 = -20 - k * 36
        d.polygon([P(-21 + k * 2.4, y0), P(21 - k * 2.4, y0), P(19.6 - k * 2.4, y0 - 14), P(-19.6 + k * 2.4, y0 - 14)], fill=b)
    d.rectangle([P(-18, -128), P(18, -120)], fill=b, outline=ink, width=w)
    d.rectangle([P(-11, -152), P(11, -128)], fill=(beam or (255, 236, 140)) if lit else (a if isinstance(a, int) else (70, 80, 100)), outline=ink, width=w)
    d.polygon([P(-15, -152), P(15, -152), P(0, -170)], fill=b, outline=ink)
    d.line([P(-22, 0), P(22, 0)], fill=ink, width=w)


# ------------------------------------------------------------------ Gatto Nebbia (manga, RTL)

M = 34  # margine bianco della pagina


def sea(d, box, y, ink=0):
    x0, y0, x1, y1 = box
    for k in range(6):
        yy = y + k * 14
        for xx in range(x0 - 20, x1, 34):
            d.arc([(xx + (k % 2) * 17) * S, yy * S, (xx + 30 + (k % 2) * 17) * S, (yy + 10) * S], 200, 340, fill=ink, width=2 * S)


def town(d, box, horizon, ink=0, fill=235):
    x0, y0, x1, y1 = box
    rnd = random.Random(7)
    x = x0 - 10
    while x < x1:
        w = rnd.randint(34, 60)
        h = rnd.randint(40, 110)
        roof = fill - 40 if isinstance(fill, int) else (190, 90, 80)
        d.rectangle([x * S, (horizon - h) * S, (x + w) * S, horizon * S], fill=fill, outline=ink, width=2 * S)
        d.polygon([(x * S, (horizon - h) * S), ((x + w / 2) * S, (horizon - h - 18) * S), ((x + w) * S, (horizon - h) * S)], fill=roof, outline=ink)
        for wy in range(horizon - h + 12, horizon - 14, 22):
            for wx in range(x + 8, x + w - 10, 16):
                d.rectangle([wx * S, wy * S, (wx + 7) * S, (wy + 10) * S], fill=ink if rnd.random() < 0.3 else (255 if isinstance(fill, int) else (255, 240, 200)), outline=ink)
        x += w + rnd.randint(-4, 6)


def scene(im, box, kind, txt=(), color=False):
    """Una vignetta di Gatto Nebbia: (tipo di scena, nuvolette)."""
    sub, d, (bx, by, bw, bh) = clip(im, box)
    lb = (0, 0, bw, bh)
    if kind == "citta":
        tone(sub, (0, 0, bw, bh * 0.55), step=7, r=1.0)
        d.ellipse([(bw * 0.7) * S, 16 * S, (bw * 0.7 + 40) * S, 56 * S], fill=255, outline=0, width=2 * S)
        town(d, lb, int(bh * 0.72))
        sea(d, lb, int(bh * 0.76))
    elif kind == "tetto":
        tone(sub, (0, 0, bw, bh), step=6, r=1.6)
        d.polygon([(0, bh * 0.7 * S), (bw * 0.6 * S, bh * 0.45 * S), (bw * S, bh * 0.7 * S), (bw * S, bh * S), (0, bh * S)], fill=200, outline=0)
        for k in range(8):
            d.line([(k * bw / 7 * S, bh * S), ((bw * 0.6 + (k - 3.5) * 10) * S, bh * 0.45 * S)], fill=90, width=2 * S)
        cat(d, bw * 0.6, bh * 0.45 - 38 * bh / 300, bh / 300 * 10 / 10 * 1.0, mood="calma")
    elif kind == "postino":
        d.rectangle([0, bh * 0.75 * S, bw * S, bh * S], fill=215)
        d.rectangle([bw * 0.1 * S, bh * 0.2 * S, bw * 0.45 * S, bh * 0.75 * S], fill=245, outline=0, width=3 * S)
        d.rectangle([bw * 0.18 * S, bh * 0.35 * S, bw * 0.37 * S, bh * 0.55 * S], fill=120, outline=0, width=2 * S)
        # busta che cade
        for k, (ex, ey, rot) in enumerate([(0.7, 0.25, 0), (0.62, 0.5, 1)]):
            d.rectangle([bw * ex * S, bh * ey * S, (bw * ex + 46) * S, (bh * ey + 30) * S], fill=255, outline=0, width=2 * S)
            d.line([(bw * ex * S, bh * ey * S), ((bw * ex + 23) * S, (bh * ey + 16) * S), ((bw * ex + 46) * S, bh * ey * S)], fill=0, width=2 * S)
            if k == 0:
                for j in range(3):
                    d.line([((bw * ex + 50) * S, (bh * ey + 4 + j * 9) * S), ((bw * ex + 66) * S, (bh * ey + 4 + j * 9) * S)], fill=0, width=2 * S)
    elif kind == "sorpresa":
        for k in range(48):
            a = k / 48 * 2 * math.pi
            d.line([(bw / 2 * S, bh / 2 * S), ((bw / 2 + math.cos(a) * bw) * S, (bh / 2 + math.sin(a) * bw) * S)], fill=0 if k % 2 else 255, width=3 * S)
        d.ellipse([(bw / 2 - bh * 0.42) * S, bh * 0.08 * S, (bw / 2 + bh * 0.42) * S, bh * 0.92 * S], fill=255)
        cat(d, bw / 2, bh * 0.78, bh / 200, mood="sorpresa")
    elif kind == "lettera":
        tone(sub, lb, step=5, r=1.2)
        d.rectangle([bw * 0.12 * S, bh * 0.12 * S, bw * 0.88 * S, bh * 0.88 * S], fill=250, outline=0, width=3 * S)
        f = font(COMIC, 17)
        y = bh * 0.2
        for l in wrap(d, txt[0][2] if txt else "", f, int(bw * 0.66 * S)):
            d.text((bw * 0.18 * S, y * S), l, font=f, fill=0)
            y += 24
        d.line([(bw * 0.55 * S, (bh * 0.78) * S), (bw * 0.82 * S, (bh * 0.78) * S)], fill=0, width=2 * S)
        txt = ()
    elif kind == "molo":
        tone(sub, (0, 0, bw, bh * 0.6), step=7, r=1.0)
        sea(d, lb, int(bh * 0.55))
        d.polygon([(bw * 0.2 * S, bh * S), (bw * 0.45 * S, bh * 0.58 * S), (bw * 0.6 * S, bh * 0.58 * S), (bw * 0.95 * S, bh * S)], fill=200, outline=0)
        for k in range(1, 7):
            t = k / 7
            d.line([((bw * (0.45 - 0.25 * t)) * S, (bh * (0.58 + 0.42 * t)) * S), ((bw * (0.6 + 0.35 * t)) * S, (bh * (0.58 + 0.42 * t)) * S)], fill=90, width=2 * S)
        cat(d, bw * 0.55, bh * 0.82, bh / 330, mood="felice", look=-1)
        gull(d, bw * 0.2, bh * 0.25, bh / 240)
    elif kind == "faro":
        tone(sub, lb, step=6, r=1.0)
        d.rectangle([0, bh * 0.7 * S, bw * S, bh * S], fill=255)
        sea(d, lb, int(bh * 0.74))
        d.polygon([(bw * 0.45 * S, bh * 0.72 * S), (bw * 0.85 * S, bh * 0.72 * S), (bw * 0.78 * S, bh * 0.62 * S), (bw * 0.52 * S, bh * 0.6 * S)], fill=120, outline=0)
        lighthouse(d, bw * 0.66, bh * 0.62, bh / 320, b=60)
        for k in range(5):  # nebbia che si alza
            d.ellipse([(k * bw / 4 - 60) * S, (bh * 0.66 - k % 2 * 10) * S, (k * bw / 4 + 70) * S, (bh * 0.8) * S], fill=255)
    elif kind == "notte":
        d.rectangle([0, 0, bw * S, bh * S], fill=25)
        rnd = random.Random(3)
        for _ in range(60):
            x, y = rnd.random() * bw, rnd.random() * bh * 0.6
            d.ellipse([x * S, y * S, (x + 2) * S, (y + 2) * S], fill=255)
        lighthouse(d, bw * 0.5, bh * 0.95, bh / 260, a=200, b=70, lit=True, beam=255)
        d.polygon([(bw * 0.5 * S, bh * 0.37 * S), (bw * 1.2 * S, bh * 0.1 * S), (bw * 1.2 * S, bh * 0.45 * S)], fill=230)
    elif kind == "faccia":
        tone(sub, lb, step=4, r=1.4)
        cat(d, bw * 0.5, bh * 1.25, bh / 110, mood=txt[0][3] if txt and len(txt[0]) > 3 else "calma")
    for t in txt:
        balloon(d, t[0] * bw, t[1] * bh, t[2], tail=(t[0] * bw + 10, t[1] * bh + 40), w=int(bw * 0.42), size=14)
    paste(im, sub, box)
    panel(ImageDraw.Draw(im), box)


def manga_page(rows, rtl=True):
    """Pagina a righe di vignette; `rows` = [(altezza relativa, [vignette da destra])]."""
    im, d = canvas(mode="L", bg=255)
    gap = 10
    tot = sum(r[0] for r in rows)
    y = M
    avail = H - 2 * M - gap * (len(rows) - 1)
    for h, cells in rows:
        ph = int(avail * h / tot)
        n = len(cells)
        cw = (W - 2 * M - gap * (n - 1)) // n
        for i, (kind, txt) in enumerate(cells):
            k = n - 1 - i if rtl else i
            x = M + k * (cw + gap)
            scene(im, (x, y, x + cw, y + ph), kind, txt)
        y += ph + gap
    f = font(COMIC, 11)
    return im


def manga_cover(title, sub, n):
    im, d = canvas(bg=(250, 246, 238))
    W2, H2 = W * S, H * S
    for y in range(H2):  # cielo all'alba
        t = y / H2
        d.line([(0, y), (W2, y)], fill=(int(250 - 90 * t), int(220 - 110 * t), int(200 - 40 * t)))
    d.ellipse([W2 * 0.55, H2 * 0.12, W2 * 0.85, H2 * 0.32], fill=(255, 245, 220))
    town(d, (0, 0, W, H), int(H * 0.72), ink=(40, 40, 60), fill=(226, 206, 184))
    d.rectangle([0, H2 * 0.72, W2, H2], fill=(70, 90, 130))
    sea(d, (0, 0, W, H), int(H * 0.75), ink=(200, 210, 230))
    cat(d, W * 0.5, H * 0.66, 2.2, ink=(30, 30, 40), fur=(150, 150, 160), mood="calma")
    ft = font(INTER, 58, bold=True)
    for i, l in enumerate(title.split()):
        tw = d.textlength(l, font=ft)
        d.text(((W2 - tw) / 2 + 3 * S, (60 + i * 64) * S + 3 * S), l, font=ft, fill=(40, 30, 40))
        d.text(((W2 - tw) / 2, (60 + i * 64) * S), l, font=ft, fill=(255, 255, 255))
    fs = font(INTER, 18, bold=True)
    for i, l in enumerate([f"CAPITOLO {n}", sub]):
        tw = d.textlength(l, font=fs)
        d.text(((W2 - tw) / 2, (H - 70 + i * 26) * S), l, font=fs, fill=(255, 255, 255))
    return im


NEBBIA = [
    ("La lettera", "Una gatta grigia, una città sul mare, una lettera senza mittente.", [
        [(1.0, [("citta", [(0.3, 0.2, "Porto Grigio. Ogni mattina, la nebbia.")])]),
         (1.2, [("tetto", [(0.3, 0.2, "Un'altra mattina uguale alle altre…")]), ("faccia", [(0.5, 0.22, "Mmh?", "calma")])])],
        [(1.0, [("postino", [(0.75, 0.82, "Posta per Nebbia!")]), ("sorpresa", [(0.25, 0.18, "Per me?!")])]),
         (1.2, [("lettera", [(0, 0, "«Vieni al faro quando la nebbia si alza. Un amico.»")])])],
        [(1.1, [("faccia", [(0.5, 0.2, "Un amico… al faro?", "sorpresa")]), ("molo", [(0.3, 0.15, "Dove vai, Nebbia?")])]),
         (1.1, [("molo", [(0.7, 0.18, "Al faro! Vieni anche tu?")])])],
        [(1.0, [("faro", [(0.3, 0.18, "La nebbia si alza…")])]),
         (1.4, [("notte", [(0.25, 0.85, "Continua…")])])],
    ]),
    ("Il porto vecchio", "La mappa del nonno porta al porto vecchio.", [
        [(1.0, [("molo", [(0.35, 0.18, "Il faro è spento da anni.")]), ("faccia", [(0.5, 0.2, "Allora chi scrive?", "calma")])]),
         (1.0, [("citta", [(0.6, 0.2, "Il nonno aveva una mappa…")])])],
        [(1.2, [("lettera", [(0, 0, "Mappa: dal molo, trenta passi verso la luce.")])]),
         (1.0, [("tetto", [(0.4, 0.2, "Trenta passi. Uno, due…")]), ("sorpresa", [(0.3, 0.18, "Una porta!")])])],
        [(1.0, [("faro", [(0.3, 0.2, "Il porto vecchio.")])]),
         (1.2, [("notte", [(0.3, 0.85, "C'è una luce lassù!")])])],
    ]),
    ("La luce", "Il faro si accende da solo, e Nebbia deve scoprire chi c'è lassù.", [
        [(1.0, [("notte", [(0.3, 0.85, "Il faro è acceso!")]), ("faccia", [(0.5, 0.2, "Chi c'è?", "sorpresa")])]),
         (1.1, [("molo", [(0.65, 0.16, "Ti aspettavo, Nebbia.")])])],
        [(1.2, [("sorpresa", [(0.3, 0.18, "Il gabbiano?!")])]),
         (1.0, [("faccia", [(0.5, 0.2, "Allora l'amico eri tu.", "felice")]), ("citta", [(0.4, 0.2, "Da lassù si vede tutto il porto.")])])],
        [(1.0, [("faro", [(0.35, 0.2, "Domani la nebbia tornerà.")])]),
         (1.0, [("tetto", [(0.4, 0.2, "E noi saremo qui. Fine.")])])],
    ]),
]


def gatto_nebbia():
    for n, (sub, summary, pages) in enumerate(NEBBIA, 1):
        out = [(jpeg(finish(manga_cover("Gatto Nebbia", sub, n)), 84), "jpg")]
        for k, rows in enumerate(pages):
            im = finish(manga_page(rows))
            # tavole in PNG a tavolozza, l'ultima in JPEG: il lettore li apre entrambi
            out.append((jpeg(im, 72), "jpg") if k == len(pages) - 1 else (png(im, 8), "png"))
        cbz(f"{OUT}/nebbia-{n}.cbz", out, comicinfo(f"Capitolo {n}: {sub}", "Gatto Nebbia", n, True, summary, "Manga, Avventura, Mare"))


# ------------------------------------------------------------------ Pixel e il faro (colori, LTR)

def sky(d, w, h, top, bot, y1=1.0):
    for y in range(int(h * y1 * S)):
        t = y / (h * y1 * S)
        d.line([(0, y), (w * S, y)], fill=tuple(int(a + (b - a) * t) for a, b in zip(top, bot)))


def color_scene(im, box, kind, txt):
    sub, d, (bx, by, bw, bh) = clip(im, box)
    if kind == "officina":
        d.rectangle([0, 0, bw * S, bh * S], fill=(240, 226, 200))
        d.rectangle([0, bh * 0.75 * S, bw * S, bh * S], fill=(170, 120, 80))
        for k in range(4):
            d.rectangle([(20 + k * 40) * S, (bh * 0.2) * S, (44 + k * 40) * S, (bh * 0.2 + 26) * S], fill=[(230, 90, 70), (80, 160, 220), (250, 200, 60), (120, 190, 120)][k], outline=(60, 40, 30), width=2 * S)
        robot(d, bw * 0.62, bh * 0.66, bh / 260, mood="ok")
    elif kind == "spiaggia":
        sky(d, bw, bh, (120, 190, 240), (250, 230, 200), 0.6)
        d.rectangle([0, bh * 0.6 * S, bw * S, bh * 0.75 * S], fill=(40, 120, 190))
        d.rectangle([0, bh * 0.75 * S, bw * S, bh * S], fill=(240, 215, 160))
        lighthouse(d, bw * 0.82, bh * 0.62, bh / 360, ink=(40, 40, 50), a=(250, 250, 250), b=(220, 60, 60))
        robot(d, bw * 0.3, bh * 0.82, bh / 300, mood="felice")
    elif kind == "faro_buio":
        sky(d, bw, bh, (30, 40, 80), (110, 90, 140))
        d.rectangle([0, bh * 0.8 * S, bw * S, bh * S], fill=(30, 60, 100))
        lighthouse(d, bw * 0.5, bh * 0.85, bh / 230, ink=(20, 20, 30), a=(210, 210, 220), b=(160, 50, 60))
        robot(d, bw * 0.2, bh * 0.92, bh / 420, mood="sorpresa")
    elif kind == "scale":
        d.rectangle([0, 0, bw * S, bh * S], fill=(90, 80, 110))
        for k in range(9):
            y = bh - k * bh / 8
            d.polygon([((bw * 0.1 + k * 18) * S, y * S), ((bw * 0.55 + k * 18) * S, y * S), ((bw * 0.55 + k * 18) * S, (y - 14) * S), ((bw * 0.1 + k * 18) * S, (y - 14) * S)], fill=(160, 140, 120), outline=(40, 30, 30))
        robot(d, bw * 0.55, bh * 0.55, bh / 300, mood="ok")
    elif kind == "lampada":
        d.rectangle([0, 0, bw * S, bh * S], fill=(40, 40, 60))
        for k in range(14):
            a = k / 14 * 2 * math.pi
            d.line([(bw * 0.5 * S, bh * 0.4 * S), ((bw * 0.5 + math.cos(a) * bw) * S, (bh * 0.4 + math.sin(a) * bw) * S)], fill=(255, 220, 110), width=6 * S)
        d.ellipse([(bw * 0.5 - 40) * S, (bh * 0.4 - 40) * S, (bw * 0.5 + 40) * S, (bh * 0.4 + 40) * S], fill=(255, 245, 190), outline=(80, 60, 20), width=3 * S)
        robot(d, bw * 0.3, bh * 0.9, bh / 330, mood="felice")
    for t in txt:
        balloon(d, t[0] * bw, t[1] * bh, t[2], tail=(t[0] * bw - 10, t[1] * bh + 44), w=int(bw * 0.42), size=15, shout=len(t) > 3)
    paste(im, sub, box)
    panel(ImageDraw.Draw(im), box, ink=(30, 30, 40))


def color_page(rows):
    im, d = canvas(bg=(255, 255, 255))
    m, gap = 28, 12
    tot = sum(r[0] for r in rows)
    y = m
    avail = H - 2 * m - gap * (len(rows) - 1)
    for h, cells in rows:
        ph = int(avail * h / tot)
        cw = (W - 2 * m - gap * (len(cells) - 1)) // len(cells)
        for i, (kind, txt) in enumerate(cells):
            x = m + i * (cw + gap)
            color_scene(im, (x, y, x + cw, y + ph), kind, txt)
        y += ph + gap
    return finish(im)


def spread():
    """Tavola doppia: il faro acceso sul mare di notte."""
    w = W * 2
    im, d = canvas(w=w)
    m = 28
    sub, dd, box = clip(im, (m, m, w - m, H - m))
    bw, bh = w - 2 * m, H - 2 * m
    sky(dd, bw, bh, (12, 20, 60), (70, 60, 120), 0.7)
    rnd = random.Random(5)
    for _ in range(140):
        x, y = rnd.random() * bw, rnd.random() * bh * 0.6
        dd.ellipse([x * S, y * S, (x + 2.5) * S, (y + 2.5) * S], fill=(255, 255, 230))
    dd.rectangle([0, bh * 0.7 * S, bw * S, bh * S], fill=(20, 50, 100))
    for k in range(9):
        y = bh * 0.72 + k * 16
        for x in range(-20, bw, 46):
            dd.arc([(x + k % 2 * 23) * S, y * S, (x + 40 + k % 2 * 23) * S, (y + 12) * S], 200, 340, fill=(120, 160, 220), width=2 * S)
    dd.polygon([(bw * 0.62 * S, bh * 0.28 * S), (-40 * S, bh * 0.02 * S), (-40 * S, bh * 0.5 * S)], fill=(255, 240, 170))
    dd.polygon([(bw * 0.62 * S, bh * 0.28 * S), (bw * 1.1 * S, bh * 0.1 * S), (bw * 1.1 * S, bh * 0.4 * S)], fill=(255, 240, 170))
    dd.polygon([(bw * 0.52 * S, bh * 0.74 * S), (bw * 0.75 * S, bh * 0.74 * S), (bw * 0.7 * S, bh * 0.64 * S), (bw * 0.56 * S, bh * 0.63 * S)], fill=(60, 60, 70))
    lighthouse(dd, bw * 0.62, bh * 0.66, bh / 270, ink=(20, 20, 30), a=(240, 240, 240), b=(200, 50, 60), lit=True)
    robot(dd, bw * 0.67, bh * 0.38, bh / 700, mood="felice")
    balloon(dd, bw * 0.28, bh * 0.82, "Il faro è tornato a brillare!", tail=(bw * 0.4, bh * 0.7), w=220, size=18, box=True, ink=(30, 30, 40), paper=(255, 250, 220))
    paste(im, sub, (m, m, w - m, H - m))
    panel(ImageDraw.Draw(im), (m, m, w - m, H - m), ink=(30, 30, 40))
    return finish(im, w, H)


def pixel():
    im, d = canvas()
    sky(d, W, H, (255, 200, 120), (120, 190, 240))
    d.rectangle([0, H * 0.7 * S, W * S, H * S], fill=(40, 120, 190))
    lighthouse(d, W * 0.72, H * 0.72, 3.2, ink=(40, 40, 50), a=(250, 250, 250), b=(220, 60, 60))
    robot(d, W * 0.32, H * 0.66, 3.0, mood="felice")
    ft = font(INTER, 54, bold=True)
    for i, l in enumerate(["PIXEL", "E IL FARO"]):
        d.text((40 * S, (50 + i * 60) * S), l, font=ft, fill=(30, 40, 80))
    d.text((40 * S, (H - 60) * S), "Studio Haiku", font=font(INTER, 18, bold=True), fill=(255, 255, 255))
    pages = [finish(im),
             color_page([(1.0, [("officina", [(0.35, 0.18, "Oggi ripariamo qualcosa di grande!")])]), (1.0, [("spiaggia", [(0.4, 0.2, "Il faro! È spento da un secolo.")]), ("faro_buio", [(0.5, 0.15, "Che buio…")])])]),
             color_page([(1.2, [("scale", [(0.4, 0.15, "Trecento gradini…")]), ("scale", [(0.5, 0.15, "…duecentonovantanove!")])]), (1.0, [("lampada", [(0.5, 0.12, "Eccola: la lampada!", "x")])])]),
             spread(),
             color_page([(1.0, [("spiaggia", [(0.4, 0.2, "Le barche tornano a casa.")])]), (1.0, [("officina", [(0.4, 0.2, "Domani: il campanile!")]), ("lampada", [(0.5, 0.15, "FINE", "x")])])])]
    cbz(f"{OUT}/pixel.cbz", [(jpeg(p, 82), "jpg") for p in pages], comicinfo("Pixel e il faro", "Pixel", 1, False, "Un robottino curioso e un faro che ha perso la luce.", "Avventura, Ragazzi"))


# ------------------------------------------------------------------ Su per la torre (webtoon)

def torre():
    n, sh = 4, 1500
    tot = n * sh
    big = Image.new("RGB", (W * S, tot * S))
    d = ImageDraw.Draw(big)
    stops = [(0.0, (20, 24, 60)), (0.3, (70, 60, 140)), (0.6, (240, 150, 120)), (0.85, (150, 210, 250)), (1.0, (120, 200, 120))]
    for y in range(0, tot * S, 2):
        t = y / (tot * S)
        for (a, ca), (b, cb) in zip(stops, stops[1:]):
            if a <= t <= b:
                u = (t - a) / (b - a)
                d.rectangle([0, y, W * S, y + 2], fill=tuple(int(x + (z - x) * u) for x, z in zip(ca, cb)))
    rnd = random.Random(11)
    for _ in range(120):
        x, y = rnd.random() * W, rnd.random() * tot * 0.3
        d.ellipse([x * S, y * S, (x + 2) * S, (y + 2) * S], fill=(255, 255, 230))
    for _ in range(10):  # nuvole a metà
        x, y = rnd.random() * W, tot * (0.45 + rnd.random() * 0.3)
        for k in range(4):
            d.ellipse([(x + k * 30 - 60) * S, (y - 20 - k % 2 * 14) * S, (x + k * 30 + 10) * S, (y + 30) * S], fill=(255, 255, 255))
    # la torre al centro, dal prato alla cima
    tx = W * 0.5
    d.rectangle([(tx - 70) * S, 260 * S, (tx + 70) * S, tot * S], fill=(196, 170, 140), outline=(60, 40, 30), width=3 * S)
    for y in range(300, tot, 60):
        off = 0 if (y // 60) % 2 else 35
        for x in range(int(tx - 70) - off, int(tx + 70), 70):
            d.rectangle([max(x, tx - 70) * S, y * S, min(x + 70, tx + 70) * S, (y + 60) * S], outline=(150, 120, 95), width=2 * S)
    for y in range(500, tot - 200, 420):
        d.rounded_rectangle([(tx - 22) * S, y * S, (tx + 22) * S, (y + 60) * S], radius=20 * S, fill=(255, 230, 150), outline=(60, 40, 30), width=3 * S)
    d.polygon([((tx - 90) * S, 260 * S), ((tx + 90) * S, 260 * S), (tx * S, 120 * S)], fill=(180, 60, 70), outline=(60, 30, 30))
    d.rectangle([0, (tot - 120) * S, W * S, tot * S], fill=(90, 170, 90))
    # Pixel che sale, a varie altezze, con le didascalie
    steps = [(tot - 200, "Pixel guarda in su. La torre non finisce mai.", "ok"), (sh * 3 - 600, "Un piano, poi un altro. Le nuvole sono vicine.", "ok"), (sh * 2 - 500, "Oltre le nuvole il cielo diventa rosa.", "felice"), (sh + 800, "Ancora un po'… le stelle!", "sorpresa"), (420, "In cima. Tutto il mondo dorme, e brilla.", "felice")]
    for k, (y, t, mood) in enumerate(steps):
        side = -1 if k % 2 else 1
        robot(d, tx + side * 120, y, 1.6, mood=mood)
        balloon(d, W / 2 - side * 140, y - 130, t, w=200, size=16, box=True, ink=(30, 30, 40), paper=(255, 250, 220))
    big = big.resize((W, tot), Image.LANCZOS)
    strips = [(jpeg(big.crop((0, k * sh, W, (k + 1) * sh)), 80), "jpg") for k in range(n)]
    cbz(f"{OUT}/torre.cbz", strips)


# ------------------------------------------------------------------ Haiku Magazine (PDF)

def magazine():
    pages = []
    # copertina
    im, d = canvas()
    sky(d, W, H, (20, 90, 170), (120, 200, 230))
    lighthouse(d, W * 0.7, H * 0.9, 3.4, ink=(20, 20, 30), a=(250, 250, 250), b=(30, 60, 120))
    cat(d, W * 0.3, H * 0.8, 1.8, ink=(20, 20, 30), fur=(160, 160, 170))
    d.text((30 * S, 26 * S), "HAIKU", font=font(INTER, 86, bold=True), fill=(255, 255, 255))
    d.text((34 * S, 120 * S), "MAGAZINE  ·  N. 1  ·  DICEMBRE 2026", font=font(INTER, 16, bold=True), fill=(220, 240, 255))
    for i, l in enumerate(["Leggere i fumetti", "su HaikuOS", "La guida completa"]):
        d.text((34 * S, (190 + i * 34) * S), l, font=font(INTER, 26 if i < 2 else 18, bold=i < 2), fill=(255, 255, 255))
    pages.append(finish(im))
    # articoli: titolo, colonne di testo, illustrazione
    arts = [("Manga, da destra", "Nei manga si legge al contrario: la prima pagina sta in fondo al volume e le vignette vanno da destra a sinistra. Biblioteca lo sa da sola quando il fumetto lo dichiara, e gira le pagine nel verso giusto. Le frecce, i clic sui lati e lo scorrimento seguono il verso del libro: a sinistra si va avanti. Le pagine doppie restano intere, la copertina sta da sola.", "cat"),
            ("Webtoon senza fine", "Le strisce coreane non hanno pagine: sono un unico rotolo da scorrere con la rotella o le dita. In modo Webtoon le immagini si attaccano una sotto l'altra, senza bordi, alla larghezza della finestra. Biblioteca riconosce da sola le strisce più alte che larghe e sceglie il modo giusto.", "robot"),
            ("Margini addio", "Le scansioni hanno spesso bordi bianchi larghi: il rifilo automatico li trova e li toglie, così le vignette riempiono lo schermo. Funziona anche con i bordi neri. La polvere sul foglio non lo inganna: conta solo una riga davvero disegnata.", "faro")]
    for title, body, pic in arts:
        im, d = canvas()
        d.rectangle([0, 0, W * S, 8 * S], fill=(20, 90, 170))
        d.text((40 * S, 40 * S), title, font=font(INTER, 34, bold=True), fill=(20, 30, 50))
        d.text((40 * S, 90 * S), "HAIKU MAGAZINE · N. 1", font=font(INTER, 11, bold=True), fill=(20, 90, 170))
        ill = (40, 120, W - 40, 420)
        sub, dd, box = clip(im, ill)
        bw, bh = ill[2] - ill[0], ill[3] - ill[1]
        sky(dd, bw, bh, (230, 240, 250), (190, 215, 240))
        if pic == "cat":
            cat(dd, bw * 0.5, bh * 0.8, 2.6, ink=(30, 30, 40), fur=(150, 150, 165), mood="felice")
        elif pic == "robot":
            robot(dd, bw * 0.5, bh * 0.66, 2.6, mood="felice")
        else:
            lighthouse(dd, bw * 0.5, bh * 0.98, 1.7, ink=(30, 30, 40), a=(250, 250, 250), b=(200, 60, 60), lit=True)
        paste(im, sub, ill)
        f = font(SERIF, 14)
        cw = (W - 80 - 24) // 2
        lines = wrap(d, body, f, cw * S)
        half = (len(lines) + 1) // 2
        for k, l in enumerate(lines):
            col, row = divmod(k, half)
            d.text(((40 + col * (cw + 24)) * S, (444 + row * 21) * S), l, font=f, fill=(40, 40, 45))
        d.text(((W - 60) * S, (H - 40) * S), str(len(pages) + 1), font=font(INTER, 12, bold=True), fill=(120, 120, 130))
        pages.append(finish(im))
    path = f"{OUT}/magazine.pdf"
    pages[0].save(path, "PDF", save_all=True, append_images=pages[1:], resolution=72, quality=80, title="Haiku Magazine 1", author="Studio Haiku")
    print(path, os.path.getsize(path) // 1024, "kB")


if __name__ == "__main__":
    os.makedirs(OUT, exist_ok=True)
    gatto_nebbia()
    pixel()
    torre()
    magazine()
