#!/usr/bin/env python3
"""Caratteri di sistema delle pagine web: copie ridotte e senza istruzioni degli originali.

    pip install fonttools brotli && python3 fonts/riduci.py CARTELLA

CARTELLA contiene gli originali: `LiberationSans-*.ttf` e `LiberationSerif-*.ttf` (pacchetto Debian
`fonts-liberation`), `DejaVuSans.ttf` (`fonts-dejavu-core`), `gelasio-latin-wght-*.woff2` (npm
`@fontsource-variable/gelasio`), `twemoji.woff2` (npm `twemoji-colr-font`),
`wqy-microhei.ttc` (`fonts-wqy-microhei`, Apache 2.0). Le licenze di Liberation
e DejaVu vogliono un altro nome per le copie modificate.
"""
import os
import sys
from fontTools import subset
from fontTools.ttLib import TTFont
from fontTools.varLib import instancer

HERE = os.path.dirname(os.path.abspath(__file__))
LATIN = ('20-7E,A0-17F,18F,192,1A0,1A1,1AF,1B0,1CD-1DC,1E6-1E9,1FA-1FF,218-21B,237,259,2C6,2C7,2C9,2D8-2DD,300-304,306-30C,30F,311,323,'
         '326-328,2010-2015,2018-201E,2020-2022,2026,2030,2032,2033,2039,203A,2044,2070-2079,207F,2080-2089,20AC,20BA,20BD,2113,2116,2122,'
         '2126,212E,215B-215E,2190-2195,2202,2206,220F,2211,2212,2215,221A,221E,222B,2248,2260,2264,2265,25CA,FB01,FB02')
# Anche greco, cirillico e vietnamita.
EUROPE = LATIN + (',384-38A,38C,38E-3A1,3A3-3CE,400-45F,490-493,49A,49B,4A2,4A3,4AE-4B1,4D8,4D9,4E8,4E9,1E80-1E85,1E9E,1EA0-1EF9,'
                  '20A3,20A4,20A7,20AB')
# Tutto il resto: fonetica, ebraico, arabo, simboli, frecce, matematica, cornici, segni.
SIGNS = ('20-6FF,E3F,10A0-10FF,1D00-1DBF,1E00-1FFF,2000-2BFF,2C60-2C7F,2E00-2E7F,A71B-A78C,FB00-FB4F,FE70-FEFF,FFF9-FFFD,1D538-1D56B,1D7D8-1D7E1')
FEATURES = ('ccmp locl kern mark mkmk liga clig calt rlig rvrn tnum pnum lnum onum frac numr dnom sups subs ordn zero case smcp init medi '
            'fina isol').split()
# Cinese, giapponese e coreano: ripiego di tutto il sistema, in WOFF2 (un terzo del TTF).
CJK = ('2E80-303F,3040-30FF,3100-312F,3130-318F,31F0-31FF,3200-33FF,3400-4DBF,4E00-9FFF,AC00-D7A3,F900-FAFF,FE30-FE4F,FF00-FFEF')
DROP = 'DSIG STAT MVAR meta prep fpgm cvt gasp FFTM PfEd VDMX hdmx LTSH post kern'.split()


def cut(font, out, name, chars, axes=None, flavor=None, features=FEATURES):
    o = subset.Options()
    o.hinting, o.notdef_outline, o.legacy_cmap = False, True, False
    o.layout_features, o.name_IDs = features, [1]
    font.recalcTimestamp = False
    s = subset.Subsetter(o)
    s.populate(unicodes=subset.parse_unicodes(chars))
    s.subset(font)
    if axes:
        font = instancer.instantiateVariableFont(font, axes)
    for t in DROP:
        if t in font:
            del font[t]
    font['name'].names = []
    font['name'].setName(name, 1, 3, 1, 0x409)
    font.flavor = flavor
    path = os.path.join(HERE, out)
    os.makedirs(os.path.dirname(path), exist_ok=True)
    font.save(path)
    print(f'{os.path.getsize(path):8} {out}, {font["maxp"].numGlyphs} segni')


def main(src):
    def load(n):
        return TTFont(os.path.join(src, n), lazy=False, recalcBBoxes=False)
    for kind in ('Sans', 'Serif'):
        for face in ('Regular', 'Bold', 'Italic', 'BoldItalic'):
            cut(load(f'Liberation{kind}-{face}.ttf'), f'Liberation/{kind}-{face}.ttf', f'HaikuOS {kind}', EUROPE)
    for face, n in (('Roman', 'normal'), ('Italic', 'italic')):
        cut(load(f'gelasio-latin-wght-{n}.woff2'), f'Gelasio/Gelasio-{face}.ttf', 'Gelasio', '20-FFFF')
    cut(TTFont(os.path.join(HERE, 'Inter/Inter-Variable.ttf'), lazy=False), 'Inter/Inter-Pagine.ttf', 'Inter', LATIN, {'opsz': 14})
    cut(load('DejaVuSans.ttf'), 'DejaVu/Segni.ttf', 'HaikuOS Segni', SIGNS)
    cut(TTFont(os.path.join(src, 'wqy-microhei.ttc'), fontNumber=0, lazy=False), 'CJK/Cjk.woff2', 'HaikuOS CJK', CJK, flavor='woff2', features=[])
    cut(load('twemoji.woff2'), 'Twemoji/Twemoji.ttf', 'Twemoji', '0-10FFFF')


if __name__ == '__main__':
    main(sys.argv[1])
