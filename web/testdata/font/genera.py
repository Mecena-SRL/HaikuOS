#!/usr/bin/env python3
"""Caratteri finti per `web/tests/fonts.rs`, con i valori attesi presi da HarfBuzz.

    pip install fonttools uharfbuzz && python3 web/testdata/font/genera.py
"""
import os
import uharfbuzz as hb
from fontTools.feaLib.builder import addOpenTypeFeaturesFromString
from fontTools.fontBuilder import FontBuilder
from fontTools.misc.psCharStrings import T2CharString
from fontTools.pens.cu2quPen import Cu2QuPen
from fontTools.pens.t2CharStringPen import T2CharStringPen
from fontTools.pens.ttGlyphPen import TTGlyphPen
from fontTools.ttLib.tables._g_l_y_f import GlyphCoordinates
from fontTools.ttLib.tables.TupleVariation import TupleVariation

HERE = os.path.dirname(os.path.abspath(__file__))
CHARS = {'A': 'A', 'V': 'V', 'f': 'f', 'i': 'i', 'a': 'a', 'space': ' ', 'hyphen': '-', 'greater': '>', 'acute': '\u0301', 'Aacute': 'Á', 'dollar': '$', 'smile': '😀', 'sun': '☀'}
GLYPHS = ['.notdef', *CHARS, 'f_i', 'arrow', 'a.sc', 'dollar.bold', 'face', 'eyes']
WIDTHS = {'A': 600, 'V': 580, 'f': 300, 'i': 200, 'a': 500, 'space': 250, 'hyphen': 400, 'greater': 400, 'acute': 0, 'Aacute': 600, 'dollar': 500, 'smile': 1000, 'sun': 1000, 'f_i': 450, 'arrow': 800, 'a.sc': 450, 'dollar.bold': 520, 'face': 1000, 'eyes': 1000}
FEA = """
languagesystem DFLT dflt; languagesystem latn dflt;
feature liga { sub f i by f_i; } liga;
feature calt { sub hyphen' greater by arrow; sub arrow greater' by space; } calt;
feature smcp { sub a by a.sc; } smcp;
feature kern { pos A V %s; pos V space -20; } kern;
markClass acute <anchor -100 500> @TOP;
feature mark { pos base [A a] <anchor 300 700> mark @TOP; } mark;
"""


def draw(pen, name):
    """Una forma per segno: un rettangolo largo quanto il segno, la `a` ha una curva."""
    w = WIDTHS.get(name, 500)
    if name in ('space',):
        return
    if name == 'a':
        pen.moveTo((50, 0)); pen.curveTo((50, 300), (150, 500), (250, 500)); pen.curveTo((350, 500), (450, 300), (450, 0)); pen.closePath()
        return
    x0, x1 = (-150, -50) if name == 'acute' else (50, max(w - 50, 100))
    y0, y1 = (550, 700) if name == 'acute' else (0, 700)
    pen.moveTo((x0, y0)); pen.lineTo((x0, y1)); pen.lineTo((x1, y1)); pen.lineTo((x1, y0)); pen.closePath()


def base(ttf, var):
    fb = FontBuilder(1000, isTTF=ttf)
    fb.setupGlyphOrder(GLYPHS)
    fb.setupCharacterMap({ord(c): n for n, c in CHARS.items()})
    fb.setupHorizontalMetrics({n: (WIDTHS.get(n, 500), {'space': 0, 'smile': 0, 'acute': -150}.get(n, 50)) for n in GLYPHS})
    fb.setupHorizontalHeader(ascent=800, descent=-200)
    fb.setupNameTable({'familyName': 'Finto', 'styleName': 'Regular'})
    fb.setupOS2(sTypoAscender=750, sTypoDescender=-250, sTypoLineGap=100, usWinAscent=800, usWinDescent=200)
    fb.setupPost()
    if var:
        fb.setupFvar([('wght', 400, 400, 900, 'Peso')], [])
        fb.setupAvar([_axis()])
    return fb


def _axis():
    from fontTools.designspaceLib import AxisDescriptor
    a = AxisDescriptor()
    # A metà strada (650) l'asse è già all'80%.
    a.tag, a.name, a.minimum, a.default, a.maximum, a.map = 'wght', 'Peso', 400, 400, 900, [(400, 400), (650, 800), (900, 900)]
    return a


def truetype():
    fb = base(True, True)
    glyphs = {}
    for n in GLYPHS:
        pen = TTGlyphPen(glyphs)
        if n == 'Aacute':
            pen.addComponent('A', (1, 0, 0, 1, 0, 0)); pen.addComponent('acute', (1, 0, 0, 1, 400, 200))
        elif n not in ('smile',):
            draw(Cu2QuPen(pen, 0.5) if n == 'a' else pen, n)
        glyphs[n] = pen.glyph()
    fb.setupGlyf(glyphs)
    # Peso massimo: ogni segno si allarga di 100 a destra. Del rettangolo si danno due soli punti:
    # gli altri si ricavano (IUP).
    var = {}
    for n in GLYPHS:
        g = fb.font['glyf'][n]
        k = len(g.components) if g.isComposite() else len(getattr(g, 'coordinates', []))
        d = [None] * k
        if k == 4 and not g.isComposite():
            d[0], d[2] = (0, 0), (100, 0)
        elif g.isComposite():
            d = [(0, 0), (50, 0)]
        elif k:
            d = [(100 if x > 250 else 0, 0) for x, _ in g.coordinates]
        var[n] = [TupleVariation({'wght': (0.0, 1.0, 1.0)}, d + [(0, 0), (0 if n == 'acute' else 100, 0), (0, 0), (0, 0)])]
    fb.setupGvar(var)
    add_features(fb, '(wght=400:-80 wght=900:-160)')
    fb.setupCOLR({'smile': [('face', 0), ('eyes', 0xFFFF)]})
    fb.setupCPAL([[(1.0, 0.8, 0.0, 1.0)]])
    fb.save(os.path.join(HERE, 'asse.ttf'))


def add_features(fb, kern):
    from fontTools.varLib.featureVars import addFeatureVariations
    addOpenTypeFeaturesFromString(fb.font, FEA % kern)
    if 'fvar' in fb.font:
        # Dal peso normalizzato 0,9 in su il dollaro è un altro segno.
        addFeatureVariations(fb.font, [([{'wght': (0.9, 1.0)}], {'dollar': 'dollar.bold'})])


def postscript():
    fb = base(False, False)
    chars = {}
    for n in GLYPHS:
        pen = T2CharStringPen(WIDTHS.get(n, 500), None)
        draw(pen, n)
        chars[n] = pen.getCharString()
    # Le stesse forme scritte con gli operatori brevi e una subroutine.
    chars['V'] = T2CharString(program=[580, 50, 'hmoveto', -107, 'callsubr', 'endchar'])
    chars['f'] = T2CharString(program=[300, 50, 0, 'rmoveto', 700, 200, -700, 'vlineto', 'endchar'])
    chars['i'] = T2CharString(program=[200, 0, 700, 'hstemhm', 50, 100, 'hintmask', b'\xc0', 50, 'hmoveto', 100, 700, -100, 'hlineto', 'endchar'])
    fb.setupCFF('Finto', {'FullName': 'Finto'}, chars, {})
    top = fb.font['CFF '].cff.topDictIndex[0]
    from fontTools.cffLib import SubrsIndex
    top.Private.Subrs = SubrsIndex()
    top.Private.Subrs.append(T2CharString(program=[700, 480, -700, 'vlineto', 'return'], private=top.Private, globalSubrs=top.GlobalSubrs))
    add_features(fb, '-80')
    fb.save(os.path.join(HERE, 'post.otf'))


def postscript_var():
    fb = base(False, True)
    chars = {}
    for n in GLYPHS:
        w = max(WIDTHS.get(n, 500) - 100, 50)
        # `blend`: valore normale, poi quanto cresce al peso massimo.
        chars[n] = T2CharString(program=[] if n == 'space' else [50, 0, 'rmoveto', 700, w, -700, 0, 100, 0, 3, 'blend', 'vlineto'])
    fb.setupCFF2(chars, [{}], [{'wght': (0.0, 1.0, 1.0)}])
    fb.save(os.path.join(HERE, 'postvar.otf'))


def tell(name, text, wght=None, **features):
    blob = hb.Blob.from_file_path(os.path.join(HERE, name))
    font = hb.Font(hb.Face(blob))
    if wght:
        font.set_variations({'wght': wght})
    buf = hb.Buffer()
    buf.add_str(text)
    buf.guess_segment_properties()
    hb.shape(font, buf, features)
    names = [font.get_glyph_name(i.codepoint) for i in buf.glyph_infos]
    ext = [font.get_glyph_extents(i.codepoint) for i in buf.glyph_infos]
    print(f'{name:12} {text!r:14} {wght or "":4} {features or ""}', [(n, i.codepoint, p.x_advance, p.x_offset, p.y_offset, e and (e.x_bearing, e.y_bearing, e.width, e.height)) for n, i, p, e in zip(names, buf.glyph_infos, buf.glyph_positions, ext)])


if __name__ == '__main__':
    truetype()
    postscript()
    postscript_var()
    for w in (400, 650, 900):
        tell('asse.ttf', 'AVÁa$', w)
    tell('asse.ttf', 'fi->', 400)
    tell('asse.ttf', 'fi->', 400, liga=False, calt=False)
    tell('asse.ttf', 'V A', 400)
    tell('asse.ttf', 'a\u0301', 400)
    tell('asse.ttf', 'a', 400, smcp=True)
    tell('post.otf', 'AVfia')
    for w in (400, 650, 900):
        tell('postvar.otf', 'Ai', w)
