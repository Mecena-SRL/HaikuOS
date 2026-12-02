#!/usr/bin/env python3
"""Schermate vettoriali (SVG) per telefono da 5 pollici, verticale.

Base di progetto 1080x1920 (≈441 PPI). Variante 720x1280 (≈294 PPI).
Stessa dimensione fisica: il 720 è la base scalata di 2/3 (vedi README).
Uso: python3 gen.py <cartella_output>
"""
import os
import sys

BASE_W, BASE_H = 1080, 1920
VARIANTS = [(1080, 1920), (720, 1280)]

BG = "#1b1f2a"
PANEL = "#2e3545"
ACC = "#3a5a8c"
CALL = "#3ddc84"
BADGE = "#ff8c42"
TXT = "#f2f4f8"
SUB = "#aab3c5"
KEYBG = "#232836"
KEY = "#3b4256"
DIV = "#262c3a"
DARK = "#0f1a14"
FONT = "Inter, 'DejaVu Sans', 'Liberation Sans', Arial, sans-serif"


def esc(s):
    return s.replace("&", "&amp;").replace("<", "&lt;").replace(">", "&gt;")


class Scene:
    def __init__(self):
        self.parts = []

    def rect(self, x, y, w, h, fill, r=0, stroke=None, sw=4):
        st = f' stroke="{stroke}" stroke-width="{sw}"' if stroke else ""
        self.parts.append(
            f'<rect x="{x}" y="{y}" width="{w}" height="{h}" rx="{r}" fill="{fill}"{st}/>')

    def circle(self, cx, cy, r, fill):
        self.parts.append(f'<circle cx="{cx}" cy="{cy}" r="{r}" fill="{fill}"/>')

    def poly(self, pts, fill):
        self.parts.append(f'<polygon points="{pts}" fill="{fill}"/>')

    def text(self, x, y, s, size, fill=TXT, anchor="start", weight=400):
        self.parts.append(
            f'<text x="{x}" y="{y}" font-size="{size}" fill="{fill}" '
            f'text-anchor="{anchor}" font-weight="{weight}">{esc(s)}</text>')

    def svg(self, w, h):
        body = "\n".join(self.parts)
        return (f'<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}" '
                f'viewBox="0 0 {BASE_W} {BASE_H}" font-family="{FONT}">\n{body}\n</svg>\n')


def status_bar(s, clock="10:40"):
    s.rect(0, 0, BASE_W, 64, BG)
    s.text(48, 44, clock, 32, weight=600)
    for i in range(4):  # segnale
        h = 10 + i * 6
        s.rect(860 + i * 18, 44 - h, 12, h, TXT, r=2)
    s.rect(938, 20, 84, 36, "none", r=8, stroke=TXT, sw=3)  # batteria
    s.rect(948, 28, 56, 20, TXT, r=4)
    s.rect(1024, 30, 6, 16, TXT, r=2)


def header(s, title, back=False, y=64, h=136, fill=BG):
    s.rect(0, y, BASE_W, h, fill)
    x = 48
    if back:
        s.text(48, y + h / 2 + 22, "←", 64, weight=400)
        x = 130
    s.text(x, y + h / 2 + 18, title, 60, weight=600)


def tab_bar(s, active):
    labels = ["Telefono", "Messaggi", "Rubrica"]
    s.rect(0, 1760, BASE_W, 160, PANEL)
    for i, lab in enumerate(labels):
        x = i * 360
        if i == active:
            s.rect(x, 1760, 360, 160, ACC)
        s.text(x + 180, 1856, lab, 46, anchor="middle")
    if active != 1:  # pallino non letti su Messaggi (dato fittizio)
        s.circle(640, 1790, 20, BADGE)
        s.text(640, 1798, "2", 26, fill=DARK, anchor="middle", weight=700)


def icon(s, x, y, size, glyph):
    s.rect(x, y, size, size, PANEL, r=int(size * 0.23))
    s.text(x + size / 2, y + size / 2 + size * 0.18, glyph, int(size * 0.44),
           anchor="middle", weight=600)


def screen_home():
    s = Scene()
    s.rect(0, 0, BASE_W, BASE_H, BG)
    status_bar(s)
    s.text(BASE_W / 2, 270, "10:40", 150, anchor="middle", weight=300)
    s.text(BASE_W / 2, 340, "mercoledì 2 dicembre", 44, fill=SUB, anchor="middle")
    apps = [("T", "Telefono"), ("M", "Messaggi"), ("R", "Rubrica"), ("S", "Impostazioni"),
            ("F", "File"), (">_", "Terminale")]
    cols = [135, 405, 675, 945]
    rows = [560, 820]
    for i, (g, name) in enumerate(apps):
        cx = cols[i % 4]
        top = rows[i // 4]
        icon(s, cx - 86, top, 172, g)
        s.text(cx, top + 172 + 56, name, 40, anchor="middle")
    # dock: Telefono, Messaggi, Rubrica, Impostazioni
    s.rect(40, 1600, 1000, 240, PANEL, r=56)
    for i, (g, _) in enumerate(apps[:4]):
        icon(s, 165 + i * 250 - 75, 1640, 150, g)
    return s


def screen_dialer():
    s = Scene()
    s.rect(0, 0, BASE_W, BASE_H, BG)
    status_bar(s)
    s.rect(0, 64, BASE_W, 200, PANEL)
    s.text(48, 150, "Pronto", 40, fill=SUB)
    s.text(48, 236, "+3912", 84)
    s.rect(792, 164, 240, 120, CALL, r=20)
    s.text(912, 240, "Chiama", 44, fill=DARK, anchor="middle", weight=600)
    keys = [["1", "2", "3"], ["4", "5", "6"], ["7", "8", "9"], ["*", "0", "#"]]
    kw, kh, gap = 318, 343, 15
    for r, row in enumerate(keys):
        for c, k in enumerate(row):
            x = 48 + c * (kw + gap)
            y = 300 + r * (kh + gap)
            s.rect(x, y, kw, kh, PANEL, r=24)
            s.text(x + kw / 2, y + kh / 2 + 36, k, 110, anchor="middle")
    tab_bar(s, 0)
    return s


def screen_messages_list():
    s = Scene()
    s.rect(0, 0, BASE_W, BASE_H, BG)
    status_bar(s)
    header(s, "Conversazioni")
    rows = [("+39555666777", "Ci vediamo alle 18", "2"), ("+39111222333", "Ok, grazie", None)]
    y = 200
    for num, prev, badge in rows:
        s.rect(0, y, BASE_W, 168, PANEL)
        s.rect(0, y + 168, BASE_W, 4, DIV)
        s.text(48, y + 74, num, 52)
        s.text(48, y + 130, prev, 38, fill=SUB)
        if badge:
            s.circle(1000, y + 84, 28, BADGE)
            s.text(1000, y + 96, badge, 34, fill=DARK, anchor="middle", weight=700)
        y += 172
    tab_bar(s, 1)
    return s


def key(s, x, y, w, h, label, fill=KEY, size=52):
    s.rect(x, y, w, h, fill, r=14)
    s.text(x + w / 2, y + h / 2 + size * 0.36, label, size, anchor="middle")


def screen_messages_keyboard():
    s = Scene()
    s.rect(0, 0, BASE_W, BASE_H, BG)
    status_bar(s)
    header(s, "+39555666777", back=True, fill=PANEL)
    # bolle messaggi
    s.rect(48, 260, 560, 120, PANEL, r=32)
    s.text(80, 334, "Ciao, ci vediamo?", 44)
    s.rect(472, 420, 560, 120, ACC, r=32)
    s.text(504, 494, "Sì, alle 18", 44)
    # barra di input
    s.rect(24, 1020, 880, 110, PANEL, r=55)
    s.text(70, 1090, "Scrivi un messaggio", 40, fill=SUB)
    s.circle(980, 1075, 55, ACC)
    s.poly("958,1043 1010,1075 958,1107", TXT)
    # tastiera QWERTY italiana, 10 unità per riga
    s.rect(0, 1160, BASE_W, 760, KEYBG)
    gap = 12
    unit = (BASE_W - 24 - 9 * gap) / 10  # larghezza unità (≈94.8 px)
    p = unit + gap
    rows = [
        (1190, 0, [(1, "Q"), (1, "W"), (1, "E"), (1, "R"), (1, "T"), (1, "Y"), (1, "U"), (1, "I"), (1, "O"), (1, "P")]),
        (1356, 0.5, [(1, c) for c in "ASDFGHJKL"]),
        (1522, 0, [(1.5, "Maiusc")] + [(1, c) for c in "ZXCVBNM"] + [(1.5, "Canc")]),
        (1688, 0, [(1.5, "?123"), (1, ","), (4.5, "spazio"), (1, "."), (2, "Invio")]),
    ]
    for y, offset, keys in rows:
        x = 12 + offset * p
        for units, label in keys:
            w = units * p - gap
            fill = ACC if label == "Invio" else (KEY if len(label) == 1 else "#333a4d")
            size = 52 if len(label) == 1 else 34
            key(s, x, y, w, 150, label, fill=fill, size=size)
            x += units * p
    return s


def screen_contacts():
    s = Scene()
    s.rect(0, 0, BASE_W, BASE_H, BG)
    status_bar(s)
    header(s, "Rubrica")
    y = 200
    for letter, name, initials in [("A", "Anna Bianchi", "AB"), ("M", "Mario Rossi", "MR")]:
        s.text(48, y + 56, letter, 40, fill=SUB, weight=600)
        y += 80
        s.rect(0, y, BASE_W, 160, PANEL)
        s.rect(0, y + 160, BASE_W, 4, DIV)
        s.circle(130, y + 80, 60, ACC)
        s.text(130, y + 92, initials, 40, anchor="middle", weight=600)
        s.text(230, y + 96, name, 52)
        y += 164
    tab_bar(s, 2)
    return s


def screen_settings():
    s = Scene()
    s.rect(0, 0, BASE_W, BASE_H, BG)
    status_bar(s)
    header(s, "Impostazioni", back=True)
    items = [
        ("Rete", "Wi-Fi e dati mobili"),
        ("SIM", "Operatore e PIN"),
        ("Schermo", "Luminosità 70%"),
        ("Suoni", "Suoneria e vibrazione"),
        ("Data e ora", "Europe/Rome"),
        ("Sistema", "HaikuOS"),
    ]
    y = 200
    for title, value in items:
        s.rect(0, y, BASE_W, 166, PANEL)
        s.rect(0, y + 166, BASE_W, 4, DIV)
        s.text(48, y + 74, title, 50)
        s.text(48, y + 130, value, 38, fill=SUB)
        s.text(1032, y + 98, "›", 60, fill=SUB, anchor="end")
        y += 170
    return s


SCREENS = {
    "01-home": screen_home,
    "02-telefono": screen_dialer,
    "03-messaggi-lista": screen_messages_list,
    "04-messaggi-tastiera": screen_messages_keyboard,
    "05-rubrica": screen_contacts,
    "06-impostazioni": screen_settings,
}


def main():
    out = sys.argv[1] if len(sys.argv) > 1 else "out"
    for w, h in VARIANTS:
        d = os.path.join(out, f"svg-{w}x{h}")
        os.makedirs(d, exist_ok=True)
        for name, fn in SCREENS.items():
            with open(os.path.join(d, name + ".svg"), "w", encoding="utf-8") as f:
                f.write(fn().svg(w, h))
    print("ok:", ", ".join(SCREENS))


if __name__ == "__main__":
    main()
