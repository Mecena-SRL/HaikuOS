"""Anteprima di un documento su schermo 480x272 (solo host, non l'engine Rust).
Uso: python3 render_doc.py <file.docx|file.odt> <out.png>"""
import re, sys, zipfile, xml.etree.ElementTree as ET
from PIL import Image, ImageDraw, ImageFont

W, H, M, LINE = 480, 272, 12, 16
FONT = '/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf'

def paragraphs(path):
    z = zipfile.ZipFile(path)
    name = 'word/document.xml' if path.endswith('.docx') else 'content.xml'
    root = ET.fromstring(z.read(name))
    out = []
    for el in root.iter():
        tag = el.tag.split('}')[-1]
        if tag in ('p',):
            out.append(''.join(t.text or '' for t in el.iter() if t.tag.split('}')[-1] in ('t',) ))
    return [p for p in out]

def wrap(draw, text, font, width):
    lines, cur = [], ''
    for word in re.split(r' +', text):
        cand = (cur + ' ' + word).strip()
        if draw.textlength(cand, font=font) <= width:
            cur = cand
        else:
            lines.append(cur); cur = word
    lines.append(cur)
    return lines

def render(src, dst):
    img = Image.new('RGB', (W, H), (250, 250, 246))
    d = ImageDraw.Draw(img)
    font = ImageFont.truetype(FONT, 11)
    d.rectangle([0, 0, W - 1, 14], fill=(40, 60, 90))
    d.text((6, 2), 'HaikuOS Office - ' + src.split('/')[-1], font=ImageFont.truetype(FONT, 10), fill=(255, 255, 255))
    y = 22
    for para in paragraphs(src):
        for line in wrap(d, para, font, W - 2 * M) or ['']:
            if y + LINE > H - 4:
                break
            d.text((M, y), line, font=font, fill=(30, 30, 30))
            y += LINE
        y += LINE // 2
    img.save(dst)

if __name__ == '__main__':
    render(sys.argv[1], sys.argv[2])
