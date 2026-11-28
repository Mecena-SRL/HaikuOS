"""Schermata Numbers su 800x480 con barra formula e stato errore (anteprima host, non l'engine Rust).
La barra mostra indirizzo, contenuto e messaggio di `Sheet::bar` / `FormulaError::message` in office/src/sheet.rs.
Uso: python3 numbers_screen.py <out.png>"""
import sys
from PIL import Image, ImageDraw, ImageFont

W, H = 800, 480
R = '/usr/share/fonts/opentype/inter/Inter-Regular.otf'
S = '/usr/share/fonts/opentype/inter/Inter-SemiBold.otf'
BAR, TOOL, INK, MUTED, GRID, RED = (52, 56, 64), (246, 246, 244), (28, 28, 30), (120, 120, 126), (214, 214, 210), (200, 40, 40)
ROW_H, COL_W, HEAD_W = 28, 150, 40
COLS = 'ABCD'

# Dati del foglio di esempio (come in una cella: testo, numero o formula).
CELLS = {
    (0, 0): 'Voce', (0, 1): 'Importo', (0, 2): 'IVA',
    (1, 0): 'Affitto', (1, 1): '450', (1, 2): '=B2*0.22',
    (2, 0): 'Totale', (2, 1): '=B2/0', (2, 2): '=SUM(B2:B2)',
}
# Codice cella e messaggio barra da office/src/sheet.rs (FormulaError::code / message).
ERRORS = {(2, 1): ('#DIV/0!', 'Divisione per zero')}
VALUES = {(1, 2): '99', (2, 2): '450'}

def font(p, s): return ImageFont.truetype(p, s)

def screen(dst):
    img = Image.new('RGB', (W, H), (255, 255, 255))
    d = ImageDraw.Draw(img)
    f_small, f_body, f_h = font(R, 11), font(R, 13), font(S, 12)
    # barra del titolo
    d.rectangle([0, 0, W, 28], fill=BAR)
    d.text((W / 2, 14), 'Numbers  -  Bilancio.numbers', font=f_h, fill=(230, 230, 232), anchor='mm')
    # barra degli strumenti
    d.rectangle([0, 28, W, 66], fill=TOOL)
    d.line([0, 66, W, 66], fill=(210, 210, 206))
    x = 12
    for lab in ['Inserisci', 'Tabella', 'Formula', 'Ordina']:
        w = d.textlength(lab, font=f_h) + 20
        d.rounded_rectangle([x, 35, x + w, 61], radius=6, fill=(255, 255, 255), outline=(200, 200, 204))
        d.text((x + w / 2, 48), lab, font=f_h, fill=INK, anchor='mm')
        x += w + 6
    # barra formula: indirizzo, contenuto, messaggio di errore
    d.rectangle([0, 66, W, 104], fill=(255, 255, 255))
    d.rectangle([12, 72, 76, 98], fill=TOOL, outline=(200, 200, 204))
    d.text((44, 85), 'B3', font=f_h, fill=INK, anchor='mm')
    d.text((88, 85), '=B2/0', font=f_body, fill=INK, anchor='lm')
    d.line([240, 74, 240, 96], fill=GRID)
    err = ERRORS[(2, 1)][1]
    d.ellipse([250, 78, 264, 92], fill=RED)
    d.text((257, 85), '!', font=f_h, fill=(255, 255, 255), anchor='mm')
    d.text((272, 85), err, font=f_body, fill=RED, anchor='lm')
    d.line([0, 104, W, 104], fill=GRID)
    # intestazioni colonne e righe
    top = 112
    d.rectangle([0, top, W, top + ROW_H], fill=(242, 242, 240))
    d.rectangle([0, top, HEAD_W, H - 26], fill=(242, 242, 240))
    for c, name in enumerate(COLS):
        cx = HEAD_W + c * COL_W
        d.text((cx + COL_W / 2, top + ROW_H / 2), name, font=f_small, fill=MUTED, anchor='mm')
    for r in range(10):
        y = top + ROW_H + r * ROW_H
        d.text((HEAD_W / 2, y + ROW_H / 2), str(r + 1), font=f_small, fill=MUTED, anchor='mm')
        d.line([0, y + ROW_H, W, y + ROW_H], fill=GRID)
    for c in range(len(COLS) + 1):
        x = HEAD_W + c * COL_W
        d.line([x, top, x, H - 26], fill=GRID)
    # celle
    for (r, c), text in CELLS.items():
        x0 = HEAD_W + c * COL_W + 8
        yc = top + ROW_H + r * ROW_H + ROW_H / 2
        if (r, c) in ERRORS:
            # codice corto allineato a destra, in rosso; il messaggio sta nella barra
            d.text((HEAD_W + (c + 1) * COL_W - 8, yc), ERRORS[(r, c)][0], font=f_body, fill=RED, anchor='rm')
            continue
        if (r, c) in VALUES:
            d.text((HEAD_W + (c + 1) * COL_W - 8, yc), VALUES[(r, c)], font=f_body, fill=INK, anchor='rm')
        elif text.lstrip('-').replace('.', '').isdigit():
            d.text((HEAD_W + (c + 1) * COL_W - 8, yc), text, font=f_body, fill=INK, anchor='rm')
        else:
            d.text((x0, yc), text, font=f_body, fill=INK, anchor='lm')
    # cella selezionata con errore (B3)
    bx = HEAD_W + 1 * COL_W
    by = top + ROW_H + 2 * ROW_H
    d.rectangle([bx + 1, by + 1, bx + COL_W - 1, by + ROW_H - 1], outline=RED, width=2)
    # barra di stato
    d.rectangle([0, H - 26, W, H], fill=BAR)
    d.text((14, H - 13), 'Foglio 1', font=f_small, fill=(210, 210, 212), anchor='lm')
    d.text((W - 14, H - 13), '1 errore', font=f_small, fill=(255, 170, 160), anchor='rm')
    img.save(dst)

if __name__ == '__main__':
    screen(sys.argv[1])
