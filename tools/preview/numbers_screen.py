"""Schermata Numbers su 800x480 (anteprima host). Valori calcolati come nel test Rust funzioni_su_intervallo_e_if.
Uso: python3 numbers_screen.py <out.png>"""
import sys
from PIL import Image, ImageDraw
from pages_screen import W, H, R, S, BAR, TOOL, BG, INK, font, button

COLS, ROWS = 6, 12
CW, RH, RX, RY = 126, 26, 40, 130
# Valori già calcolati con le stesse formule di sheet.rs (AVERAGE, MIN, IF)
DATA = [['Voce', 'Gennaio', 'Febbraio', 'Marzo', 'Media', 'Stato'],
        ['Affitto', 500, 500, 500, 500, 1],
        ['Cibo', 210, 260, 230, 233, 1],
        ['Trasporti', 80, 95, 60, 60, 0]]

def screen(dst):
    img = Image.new('RGB', (W, H), BG)
    d = ImageDraw.Draw(img)
    d.rectangle([0, 0, W, 28], fill=BAR)
    d.text((W / 2, 14), 'Numbers  -  Bilancio.numbers', font=font(S, 12), fill=(230, 230, 232), anchor='mm')
    d.rectangle([0, 28, W, 72], fill=TOOL)
    d.line([0, 72, W, 72], fill=(210, 210, 206))
    x = 10
    for lab in ['Annulla', 'Ripeti', 'Cerca', 'Formula', 'Dimensione', 'Zoom 100%']:
        x = button(d, x, 36, lab, font(S, 12))
    # barra formula
    d.rectangle([0, 76, W, 100], fill=(255, 255, 255))
    d.text((12, 88), 'E2   =AVERAGE(B2:D2)', font=font(R, 14), fill=INK, anchor='lm')
    d.text((W - 14, 88), 'Media mensile', font=font(R, 12), fill=(120, 120, 126), anchor='rm')
    # intestazioni
    for c in range(COLS):
        cx = RX + c * CW
        d.rectangle([cx, RY - RH, cx + CW, RY], fill=(236, 236, 234), outline=(200, 200, 204))
        d.text((cx + CW / 2, RY - RH / 2), chr(65 + c), font=font(S, 12), fill=INK, anchor='mm')
    for r in range(ROWS):
        ry = RY + r * RH
        d.rectangle([0, ry, RX, ry + RH], fill=(236, 236, 234), outline=(200, 200, 204))
        d.text((RX / 2, ry + RH / 2), str(r + 1), font=font(S, 11), fill=INK, anchor='mm')
        for c in range(COLS):
            cx = RX + c * CW
            d.rectangle([cx, ry, cx + CW, ry + RH], fill=(255, 255, 255), outline=(225, 225, 228))
            if r < len(DATA) and c < len(DATA[r]):
                v = DATA[r][c]
                txt = str(v)
                if r == 0:
                    d.text((cx + 8, ry + RH / 2), txt, font=font(S, 12), fill=INK, anchor='lm')
                else:
                    d.text((cx + CW - 8, ry + RH / 2), txt, font=font(R, 13), fill=INK, anchor='rm')
    img.save(dst)

if __name__ == '__main__':
    screen(sys.argv[1])
