#!/usr/bin/env python3
"""Schermate vettoriali (SVG) per telefono da 5 pollici, verticale.

Base di progetto 1080x1920 (≈441 PPI). Variante 720x1280 (≈294 PPI),
stessa dimensione fisica: il 720 è la base scalata di 2/3 (vedi README).
Uso: python3 gen.py <cartella_output>
"""
import os
import sys

BASE_W, BASE_H = 1080, 1920
VARIANTS = [(1080, 1920), (720, 1280)]

# --- Design tokens (ricavati dalle app esistenti: phone-preview, check-app-sistema) ---
BG = "#1b1f2a"        # sfondo
PANEL = "#2e3545"     # superfici (card, tasti, input)
BAR = "#222837"       # barra di navigazione
ACC = "#3a5a8c"       # accento primario
ACC_HI = "#8fb0ef"    # accento su sfondo scuro (icona/testo attivo)
PILL = "#2c3d62"      # indicatore tab attiva
CALL = "#3ddc84"      # chiama
BADGE = "#ff8c42"     # notifiche
TXT = "#f2f4f8"
SUB = "#aab3c5"
DIV = "#2a3042"
KEYBG = "#232836"
KEY = "#3b4256"
DARK = "#0f1a14"
AVATAR = ["#3a5a8c", "#6b4f9e", "#2f7d6d", "#a0566b", "#8a6a2f"]
RADIUS_CARD = 40
RADIUS_KEY = 22
MARGIN = 40           # margine laterale, griglia 8 px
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

    def line(self, x1, y1, x2, y2, stroke, sw=6):
        self.parts.append(
            f'<line x1="{x1}" y1="{y1}" x2="{x2}" y2="{y2}" stroke="{stroke}" '
            f'stroke-width="{sw}" stroke-linecap="round"/>')

    def path(self, d, fill="none", stroke=None, sw=6):
        st = f' stroke="{stroke}" stroke-width="{sw}" stroke-linecap="round" stroke-linejoin="round"' if stroke else ""
        self.parts.append(f'<path d="{d}" fill="{fill}"{st}/>')

    def text(self, x, y, s, size, fill=TXT, anchor="start", weight=400):
        self.parts.append(
            f'<text x="{x}" y="{y}" font-size="{size}" fill="{fill}" '
            f'text-anchor="{anchor}" font-weight="{weight}">{esc(s)}</text>')

    def svg(self, w, h):
        body = "\n".join(self.parts)
        return (f'<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}" '
                f'viewBox="0 0 {BASE_W} {BASE_H}" font-family="{FONT}">\n{body}\n</svg>\n')


# --- Componenti ---

def status_bar(s, clock="10:40", bg=BG):
    if bg:
        s.rect(0, 0, BASE_W, 64, bg)
    s.text(MARGIN + 8, 44, clock, 32, weight=600)
    for i in range(4):
        h = 10 + i * 6
        s.rect(860 + i * 18, 44 - h, 12, h, TXT, r=2)
    s.rect(938, 20, 84, 36, "none", r=8, stroke=TXT, sw=3)
    s.rect(948, 28, 56, 20, TXT, r=4)
    s.rect(1024, 30, 6, 16, TXT, r=2)


def large_title(s, title, y=170, trailing=None):
    s.text(MARGIN, y, title, 84, weight=700)
    if trailing == "plus":  # pulsante "+" circolare
        s.circle(1000, y - 40, 40, ACC)
        s.rect(980, y - 42, 40, 4, TXT, r=2)
        s.rect(998, y - 60, 4, 40, TXT, r=2)


def search_bar(s, y=210, label="Cerca"):
    s.rect(MARGIN, y, BASE_W - 2 * MARGIN, 100, PANEL, r=50)
    s.circle(MARGIN + 60, y + 50, 16, "none")
    s.parts[-1] = f'<circle cx="{MARGIN + 60}" cy="{y + 46}" r="16" fill="none" stroke="{SUB}" stroke-width="4"/>'
    s.line(MARGIN + 72, y + 60, MARGIN + 84, y + 72, SUB, 4)
    s.text(MARGIN + 112, y + 62, label, 40, fill=SUB)


def tab_bar(s, active):
    """Barra in basso: Telefono, Messaggi, Rubrica. Icone geometriche."""
    s.rect(0, 1720, BASE_W, 200, BAR)
    labels = ["Telefono", "Messaggi", "Rubrica"]
    for i, lab in enumerate(labels):
        cx = 180 + i * 360
        on = i == active
        col = ACC_HI if on else SUB
        if on:
            s.rect(cx - 70, 1738, 140, 64, PILL, r=32)
        ix, iy = cx, 1770
        if i == 0:  # tastierino: 3x3 punti
            for r in range(3):
                for c in range(3):
                    s.circle(ix - 16 + c * 16, iy - 16 + r * 16, 4.5, col)
        elif i == 1:  # bolla messaggio
            s.rect(ix - 22, iy - 18, 44, 30, col, r=12)
            s.parts.append(f'<polygon points="{ix - 14},{iy + 12} {ix - 14},{iy + 24} {ix + 2},{iy + 12}" fill="{col}"/>')
        else:  # persona
            s.circle(ix, iy - 8, 10, col)
            s.path(f"M {ix - 22} {iy + 20} Q {ix - 22} {iy + 2} {ix} {iy + 2} Q {ix + 22} {iy + 2} {ix + 22} {iy + 20}", stroke=col, sw=6)
        s.text(cx, 1876, lab, 32, fill=ACC_HI if on else SUB, anchor="middle", weight=600 if on else 400)
    if active != 1:  # pallino non letti su Messaggi (dato fittizio)
        s.circle(540 + 60, 1750, 16, BADGE)
        s.text(540 + 60, 1756, "2", 20, fill=DARK, anchor="middle", weight=700)


def avatar(s, cx, cy, r, initials, color):
    s.circle(cx, cy, r, color)
    s.text(cx, cy + r * 0.36, initials, int(r * 0.8), anchor="middle", weight=600)


def back_arrow(s, x, y):
    s.path(f"M {x + 26} {y - 24} L {x} {y} L {x + 26} {y + 24}", stroke=TXT, sw=6)


# --- Schermate ---

def wallpaper(s):
    """Sfondo del desktop (stesse tinte: cielo azzurro, colline verdi)."""
    s.parts.append(
        '<defs><linearGradient id="sky" x1="0" y1="0" x2="0" y2="1">'
        '<stop offset="0" stop-color="#418ddf"/><stop offset="0.55" stop-color="#b9d6ea"/>'
        '<stop offset="0.62" stop-color="#85a8a9"/></linearGradient>'
        '<linearGradient id="hill" x1="0" y1="0" x2="0" y2="1">'
        '<stop offset="0" stop-color="#5d7c77"/><stop offset="1" stop-color="#2a4238"/>'
        '</linearGradient></defs>')
    s.rect(0, 0, BASE_W, BASE_H, "url(#sky)")
    s.path("M0 1150 Q 300 1000 600 1100 T 1080 1080 L1080 1920 L0 1920 Z", fill="url(#hill)")
    s.path("M0 1400 Q 400 1260 700 1380 T 1080 1350 L1080 1920 L0 1920 Z", fill="#2f5a46")


def screen_home():
    s = Scene()
    wallpaper(s)
    status_bar(s, bg=None)
    s.text(BASE_W / 2, 270, "10:40", 150, anchor="middle", weight=500)
    s.text(BASE_W / 2, 340, "mercoledì 2 dicembre", 44, fill=TXT, anchor="middle")
    apps = [("T", "Telefono"), ("M", "Messaggi"), ("R", "Rubrica"), ("S", "Impostazioni"),
            ("F", "File"), (">_", "Terminale")]
    cols = [135, 405, 675, 945]
    rows = [560, 820]
    for i, (g, name) in enumerate(apps):
        cx = cols[i % 4]
        top = rows[i // 4]
        s.rect(cx - 86, top, 172, 172, PANEL, r=40)
        s.text(cx, top + 172 / 2 + 80, g, 76, anchor="middle", weight=600)
        s.text(cx, top + 172 + 56, name, 40, anchor="middle")
    s.rect(40, 1600, 1000, 240, PANEL, r=56)
    for i, (g, _) in enumerate(apps[:4]):
        cx = 165 + i * 250
        s.rect(cx - 75, 1645, 150, 150, BG, r=34)
        s.text(cx, 1645 + 75 + 32, g, 60, anchor="middle", weight=600)
    return s


def screen_dialer():
    s = Scene()
    s.rect(0, 0, BASE_W, BASE_H, BG)
    status_bar(s)
    s.text(BASE_W / 2, 250, "Nuovo numero", 36, fill=SUB, anchor="middle")
    s.text(BASE_W / 2, 350, "+39 12", 96, anchor="middle", weight=400)
    letters = ["", "ABC", "DEF", "GHI", "JKL", "MNO", "PQRS", "TUV", "WXYZ", "", "+", ""]
    digits = ["1", "2", "3", "4", "5", "6", "7", "8", "9", "*", "0", "#"]
    xs = [240, 540, 840]
    ys = [520, 710, 900, 1090]
    for idx, d in enumerate(digits):
        cx, cy = xs[idx % 3], ys[idx // 3]
        s.circle(cx, cy, 84, PANEL)
        s.text(cx, cy + 22, d, 68, anchor="middle", weight=500)
        if letters[idx]:
            s.text(cx, cy + 50, letters[idx], 20, fill=SUB, anchor="middle", weight=600)
    # chiama (verde, testo scuro per contrasto)
    s.circle(540, 1300, 100, CALL)
    s.text(540, 1332, "✆", 96, fill=DARK, anchor="middle")
    # cancella
    s.text(840, 1312, "⌫", 60, fill=SUB, anchor="middle")
    tab_bar(s, 0)
    return s


def screen_messages_list():
    s = Scene()
    s.rect(0, 0, BASE_W, BASE_H, BG)
    status_bar(s)
    large_title(s, "Messaggi")
    search_bar(s)
    rows = [
        ("+39 555 666 777", "Ci vediamo alle 18", "10:32", True),
        ("+39 111 222 333", "Ok, grazie", "ieri", False),
    ]
    y = 350
    for i, (who, prev, when, unread) in enumerate(rows):
        s.circle(MARGIN + 64, y + 88, 64, AVATAR[i])
        s.text(MARGIN + 64, y + 88 + 16, who[-3:], 36, anchor="middle", weight=600)
        s.text(MARGIN + 160, y + 78, who, 46, weight=600)
        s.text(MARGIN + 160, y + 130, prev, 38, fill=SUB)
        s.text(BASE_W - MARGIN, y + 74, when, 30, fill=ACC_HI if unread else SUB, anchor="end",
               weight=600 if unread else 400)
        if unread:
            s.circle(BASE_W - MARGIN - 8, y + 128, 12, BADGE)
        s.rect(MARGIN + 160, y + 168, BASE_W - MARGIN - 160 - MARGIN, 2, DIV)
        y += 176
    tab_bar(s, 1)
    return s


def key(s, x, y, w, h, label, fill=KEY, size=52):
    s.rect(x, y, w, h, fill, r=14)
    s.text(x + w / 2, y + h / 2 + size * 0.36, label, size, anchor="middle")


def screen_messages_keyboard():
    s = Scene()
    s.rect(0, 0, BASE_W, BASE_H, BG)
    status_bar(s)
    s.rect(0, 64, BASE_W, 136, BAR)
    back_arrow(s, 60, 132)
    avatar(s, 170, 132, 46, "555", AVATAR[0])
    s.text(240, 146, "+39 555 666 777", 44, weight=600)
    # bolle
    s.rect(MARGIN, 260, 600, 120, PANEL, r=40)
    s.text(MARGIN + 36, 334, "Ciao, ci vediamo?", 44)
    s.text(MARGIN + 36, 404, "10:30", 28, fill=SUB)
    s.rect(BASE_W - MARGIN - 560, 440, 560, 120, ACC, r=40)
    s.text(BASE_W - MARGIN - 524, 514, "Sì, alle 18", 44)
    s.text(BASE_W - MARGIN - 36, 584, "10:32 ✓✓", 28, fill=SUB, anchor="end")
    # input
    s.rect(MARGIN, 1020, 880, 110, PANEL, r=55)
    s.text(MARGIN + 40, 1090, "Messaggio", 40, fill=SUB)
    s.circle(980, 1075, 55, ACC)
    s.parts.append('<polygon points="958,1043 1010,1075 958,1107" fill="' + TXT + '"/>')
    # tastiera QWERTY italiana, 10 unità per riga
    s.rect(0, 1160, BASE_W, 760, KEYBG)
    gap = 12
    unit = (BASE_W - 24 - 9 * gap) / 10
    p = unit + gap
    rows = [
        (1190, 0, [(1, c) for c in "QWERTYUIOP"]),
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
    large_title(s, "Rubrica", trailing="plus")
    search_bar(s)
    contacts = [("A", "Anna Bianchi", "AB"), ("M", "Mario Rossi", "MR")]
    y = 350
    for n, (letter, name, ini) in enumerate(contacts):
        s.text(MARGIN, y + 30, letter, 34, fill=ACC_HI, weight=700)
        y += 56
        s.circle(MARGIN + 60, y + 80, 60, AVATAR[n + 2])
        s.text(MARGIN + 60, y + 80 + 14, ini, 40, anchor="middle", weight=600)
        s.text(MARGIN + 160, y + 74, name, 48, weight=500)
        s.text(MARGIN + 160, y + 124, "Mobile", 34, fill=SUB)
        s.rect(MARGIN + 160, y + 152, BASE_W - 2 * MARGIN - 160, 2, DIV)
        y += 176
    tab_bar(s, 2)
    return s


def screen_settings():
    s = Scene()
    s.rect(0, 0, BASE_W, BASE_H, BG)
    status_bar(s)
    s.rect(0, 64, BASE_W, 136, BG)
    back_arrow(s, 60, 132)
    s.text(130, 150, "Impostazioni", 60, weight=600)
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
