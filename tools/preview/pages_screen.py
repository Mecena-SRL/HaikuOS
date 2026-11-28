"""Schermata Pages su 800x480 (anteprima host, non l'engine Rust).
Uso: python3 pages_screen.py <file.docx|file.odt> <out.png>"""
import sys
from PIL import Image, ImageDraw, ImageFont
from render_doc import paragraphs, wrap

W, H = 800, 480
F = '/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf'
FB = '/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf'

def screen(src, dst):
    img = Image.new('RGB', (W, H), (226, 226, 222))
    d = ImageDraw.Draw(img)
    small, body, bold = ImageFont.truetype(F, 11), ImageFont.truetype(F, 14), ImageFont.truetype(FB, 12)
    # barra del titolo
    d.rectangle([0, 0, W, 30], fill=(60, 64, 72))
    d.text((W // 2 - 60, 8), 'Pages - ' + src.split('/')[-1], font=bold, fill=(235, 235, 235))
    # barra degli strumenti
    d.rectangle([0, 30, W, 70], fill=(244, 244, 242))
    for i, lab in enumerate(['Nuovo', 'Apri', 'Salva', 'Grassetto', 'Corsivo', 'Allinea', 'Inserisci']):
        x = 14 + i * 96
        d.rounded_rectangle([x, 38, x + 84, 62], radius=5, fill=(255, 255, 255), outline=(190, 190, 190))
        d.text((x + 8, 44), lab, font=small, fill=(40, 40, 40))
    # pagina A4 proporzionata
    px, py, pw, ph = 230, 90, 340, 380
    d.rectangle([px + 4, py + 4, px + pw + 4, py + ph + 4], fill=(180, 180, 176))
    d.rectangle([px, py, px + pw, py + ph], fill=(255, 255, 255))
    y = py + 24
    for para in paragraphs(src):
        for line in wrap(d, para, body, pw - 48) or ['']:
            if y + 20 > py + ph - 16:
                break
            d.text((px + 24, y), line, font=body, fill=(25, 25, 25))
            y += 20
        y += 10
    # barra di stato
    d.rectangle([0, H - 22, W, H], fill=(60, 64, 72))
    d.text((12, H - 17), 'Pagina 1 di 1' , font=small, fill=(220, 220, 220))
    img.save(dst)

if __name__ == '__main__':
    screen(sys.argv[1], sys.argv[2])
