#!/usr/bin/env python3
"""Schermate vettoriali (SVG) per telefono da 5 pollici, verticale.

Base 1080x1920 (≈441 PPI). Variante 720x1280 (≈294 PPI): stessa dimensione
fisica, è la base scalata di 2/3 (vedi README).
Griglia 8 px, margine laterale 48 px, barra di stato 88 px, barra in basso 200 px.
Uso: python3 gen.py <cartella_output>
"""
import os
import sys

BASE_W, BASE_H = 1080, 1920
VARIANTS = [(1080, 1920), (720, 1280)]
SB = 88           # altezza barra di stato
TABH = 200        # altezza barra in basso
M = 48            # margine laterale

# --- Design tokens (ricavati da desktop e phone-preview, da completare) ---
BG = "#1b1f2a"
PANEL = "#2e3545"
BAR = "#222837"
ACC = "#3a5a8c"
ACC_HI = "#8fb0ef"
PILL = "#2c3d62"
CALL = "#3ddc84"
BADGE = "#ff8c42"
TXT = "#f2f4f8"
SUB = "#aab3c5"
DIV = "#2a3042"
KEYBG = "#232836"
KEY = "#3b4256"
DARK = "#0f1a14"
AVATAR = ["#3a5a8c", "#6b4f9e", "#2f7d6d", "#a0566b", "#8a6a2f", "#2f6f8a"]
APP_COL = {"phone": "#3ddc84", "chat": "#3a8ef0", "person": "#8e6bd8",
           "folder": "#f5a623", "terminal": "#222837", "gear": "#6b7280"}
FONT = "Inter, 'DejaVu Sans', 'Liberation Sans', Arial, sans-serif"

# Icone su griglia 24x24. Elementi pieni ereditano fill; quelli a tratto usano stroke.
ICONS = {
    "phone": '<path d="M6.62 10.79c1.44 2.83 3.76 5.14 6.59 6.59l2.2-2.2c.27-.27.67-.36 1.02-.24 1.12.37 2.33.57 3.57.57.55 0 1 .45 1 1V20c0 .55-.45 1-1 1C10.61 21 3 13.39 3 4c0-.55.45-1 1-1h3.5c.55 0 1 .45 1 1 0 1.25.2 2.45.57 3.57.11.35.03.74-.25 1.02l-2.2 2.2z"/>',
    "chat": '<path d="M20 2H4c-1.1 0-2 .9-2 2v18l4-4h14c1.1 0 2-.9 2-2V4c0-1.1-.9-2-2-2z"/>',
    "person": '<path d="M12 12c2.21 0 4-1.79 4-4s-1.79-4-4-4-4 1.79-4 4 1.79 4 4 4zm0 2c-2.67 0-8 1.34-8 4v2h16v-2c0-2.66-5.33-4-8-4z"/>',
    "folder": '<path d="M10 4H4c-1.1 0-2 .9-2 2v12c0 1.1.9 2 2 2h16c1.1 0 2-.9 2-2V8c0-1.1-.9-2-2-2h-8l-2-2z"/>',
    "terminal": '<rect x="2" y="4" width="20" height="16" rx="3" fill="none" stroke-width="2"/><path d="M6 9l3 3-3 3M12 16h6" fill="none" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/>',
    "gear": '<circle cx="12" cy="12" r="7" fill="none" stroke-width="2"/><circle cx="12" cy="12" r="10" fill="none" stroke-width="3" stroke-dasharray="3 3"/>',
    "wifi": '<path d="M2 9a15 15 0 0120 0M5 12.5a10 10 0 0114 0M8.5 16a5 5 0 017 0" fill="none" stroke-width="2.2" stroke-linecap="round"/><circle cx="12" cy="19.5" r="1.6"/>',
    "sim": '<path d="M6 2h8l5 5v13a2 2 0 01-2 2H6a2 2 0 01-2-2V4a2 2 0 012-2z" fill="none" stroke-width="2"/>',
    "sun": '<circle cx="12" cy="12" r="4" fill="none" stroke-width="2"/><path d="M12 2v2M12 20v2M2 12h2M20 12h2M4.9 4.9l1.4 1.4M17.7 17.7l1.4 1.4M4.9 19.1l1.4-1.4M17.7 6.3l1.4-1.4" fill="none" stroke-width="2" stroke-linecap="round"/>',
    "bell": '<path d="M18 16v-5a6 6 0 00-12 0v5l-2 2h16zM10 21h4" fill="none" stroke-width="2" stroke-linejoin="round" stroke-linecap="round"/>',
    "clock": '<circle cx="12" cy="12" r="9.5" fill="none" stroke-width="2"/><path d="M12 7v5l3 2" fill="none" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/>',
    "info": '<circle cx="12" cy="12" r="9.5" fill="none" stroke-width="2"/><path d="M12 11v6" fill="none" stroke-width="2.4" stroke-linecap="round"/><circle cx="12" cy="7.5" r="1.4"/>',
    "back": '<path d="M15 5l-7 7 7 7" fill="none" stroke-width="2.6" stroke-linecap="round" stroke-linejoin="round"/>',
    "chevron": '<path d="M9 5l7 7-7 7" fill="none" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"/>',
    "search": '<circle cx="11" cy="11" r="7" fill="none" stroke-width="2.2"/><path d="M16.5 16.5L21 21" fill="none" stroke-width="2.2" stroke-linecap="round"/>',
    "plus": '<path d="M12 4v16M4 12h16" fill="none" stroke-width="2.4" stroke-linecap="round"/>',
    "send": '<path d="M2 21L23 12 2 3v7l15 2-15 2z"/>',
    "backspace": '<path d="M22 6H8L2 12l6 6h14z" fill="none" stroke-width="2" stroke-linejoin="round"/><path d="M11 9l6 6M17 9l-6 6" fill="none" stroke-width="2" stroke-linecap="round"/>',
    "check": '<path d="M1 12.5l5 5L16 6.5M8 12.5l5 5L23 6.5" fill="none" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"/>',
}


def esc(s):
    return s.replace("&", "&amp;").replace("<", "&lt;").replace(">", "&gt;")


class Scene:
    def __init__(self):
        self.parts = []

    def raw(self, s):
        self.parts.append(s)

    def rect(self, x, y, w, h, fill, r=0, op=None):
        o = f' fill-opacity="{op}"' if op is not None else ""
        self.parts.append(
            f'<rect x="{x}" y="{y}" width="{w}" height="{h}" rx="{r}" fill="{fill}"{o}/>')

    def circle(self, cx, cy, r, fill):
        self.parts.append(f'<circle cx="{cx}" cy="{cy}" r="{r}" fill="{fill}"/>')

    def path(self, d, fill="none"):
        self.parts.append(f'<path d="{d}" fill="{fill}"/>')

    def text(self, x, y, s, size, fill=TXT, anchor="start", weight=400):
        self.parts.append(
            f'<text x="{x}" y="{y}" font-size="{size}" fill="{fill}" '
            f'text-anchor="{anchor}" font-weight="{weight}">{esc(s)}</text>')

    def icon(self, name, cx, cy, size, color):
        self.parts.append(
            f'<g transform="translate({cx - size / 2},{cy - size / 2}) scale({size / 24})" '
            f'fill="{color}" stroke="{color}">{ICONS[name]}</g>')

    def svg(self, w, h):
        body = "\n".join(self.parts)
        return (f'<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}" '
                f'viewBox="0 0 {BASE_W} {BASE_H}" font-family="{FONT}">\n{body}\n</svg>\n')


# --- Componenti ---

def status_bar(s, clock="10:40", transparent=False):
    if not transparent:
        s.rect(0, 0, BASE_W, SB, BG)
    cy = 50
    s.text(64, cy + 12, clock, 36, weight=600)
    for i in range(4):  # segnale, base allineata a cy+12
        h = 10 + i * 6
        s.rect(790 + i * 16, cy + 12 - h, 10, h, TXT, r=2)
    s.icon("wifi", 896, cy, 36, TXT)
    s.parts.append(f'<rect x="948" y="{cy - 15}" width="60" height="30" rx="9" fill="none" '
                   f'stroke="{TXT}" stroke-width="3"/>')
    s.rect(955, cy - 8, 46, 16, TXT, r=4)
    s.rect(1012, cy - 6, 5, 12, TXT, r=2)


def large_title(s, title, trailing=None):
    s.text(M, 214, title, 88, weight=700)
    if trailing == "plus":
        s.circle(1000, 176, 36, ACC)
        s.icon("plus", 1000, 176, 36, TXT)


def search_bar(s, y=252, label="Cerca"):
    s.rect(M, y, BASE_W - 2 * M, 100, PANEL, r=50)
    s.icon("search", M + 56, y + 50, 40, SUB)
    s.text(M + 104, y + 62, label, 40, fill=SUB)


def chips(s, y, items):
    x = M
    for label, on in items:
        w = len(label) * 24 + 64
        s.rect(x, y, w, 60, ACC if on else PANEL, r=30)
        s.text(x + w / 2, y + 41, label, 32, anchor="middle", weight=600 if on else 400)
        x += w + 16


def tab_bar(s, active, unread=2):
    """Barra flottante a pillola (iOS 26 / One UI 8.5): icone, etichetta sotto la voce attiva."""
    y = BASE_H - 188
    s.rect(M, y, BASE_W - 2 * M, 124, BAR, r=62)
    labels = ["Telefono", "Messaggi", "Rubrica"]
    icons = ["phone", "chat", "person"]
    for i, lab in enumerate(labels):
        cx = 180 + i * 360
        on = i == active
        col = ACC_HI if on else SUB
        if on:
            s.circle(cx, y + 62, 46, PILL)
        s.icon(icons[i], cx, y + 62, 40, col)
        if on:
            s.text(cx, BASE_H - 26, lab, 28, fill=ACC_HI, anchor="middle", weight=600)
        if i == 1 and not on and unread:
            s.circle(cx + 36, y + 24, 16, BADGE)
            s.text(cx + 36, y + 31, str(unread), 20, fill=DARK, anchor="middle", weight=700)


def avatar(s, cx, cy, r, initials, color):
    s.circle(cx, cy, r, color)
    s.text(cx, cy + r * 0.36, initials, int(r * 0.7), anchor="middle", weight=600)


def app_icon(s, x, y, size, name, color):
    s.rect(x, y, size, size, color, r=int(size * 0.24))
    s.icon(name, x + size / 2, y + size / 2, size * 0.56, TXT)


# --- Schermate ---

def wallpaper(s):
    """Sfondo come il desktop: cielo azzurro, colline verdi."""
    s.raw('<defs><linearGradient id="sky" x1="0" y1="0" x2="0" y2="1">'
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
    status_bar(s, transparent=True)
    s.text(BASE_W / 2, 380, "10:40", 176, anchor="middle", weight=500)
    s.text(BASE_W / 2, 450, "mercoledì 2 dicembre", 46, anchor="middle", weight=500)
    apps = [("phone", "Telefono"), ("chat", "Messaggi"), ("person", "Rubrica"), ("gear", "Impostazioni"),
            ("folder", "File"), ("terminal", "Terminale")]
    cols = [180, 420, 660, 900]
    rows = [640, 900]
    for i, (name, label) in enumerate(apps):
        cx = cols[i % 4]
        top = rows[i // 4]
        app_icon(s, cx - 88, top, 176, name, APP_COL[name])
        s.text(cx, top + 176 + 56, label, 36, anchor="middle")
    s.rect(M, 1640, BASE_W - 2 * M, 200, BG, r=56, op=0.55)
    for i, name in enumerate(["phone", "chat", "person", "gear"]):
        app_icon(s, cols[i] - 78, 1671, 156, name, APP_COL[name])
    return s


def screen_dialer():
    s = Scene()
    s.rect(0, 0, BASE_W, BASE_H, BG)
    status_bar(s)
    s.text(BASE_W / 2, 256, "Nuovo numero", 36, fill=SUB, anchor="middle")
    s.text(BASE_W / 2, 352, "+39 12", 100, anchor="middle")
    letters = ["", "ABC", "DEF", "GHI", "JKL", "MNO", "PQRS", "TUV", "WXYZ", "", "+", ""]
    digits = ["1", "2", "3", "4", "5", "6", "7", "8", "9", "*", "0", "#"]
    xs = [232, 540, 848]
    ys = [560, 760, 960, 1160]
    for idx, d in enumerate(digits):
        cx, cy = xs[idx % 3], ys[idx // 3]
        s.circle(cx, cy, 96, PANEL)
        s.text(cx, cy + 26, d, 72, anchor="middle", weight=500)
        if letters[idx]:
            s.text(cx, cy + 62, letters[idx], 22, fill=SUB, anchor="middle", weight=600)
    s.circle(540, 1390, 112, CALL)
    s.icon("phone", 540, 1390, 64, DARK)
    s.icon("backspace", 848, 1390, 56, SUB)
    tab_bar(s, 0)
    return s


def screen_messages_list():
    s = Scene()
    s.rect(0, 0, BASE_W, BASE_H, BG)
    status_bar(s)
    large_title(s, "Messaggi")
    search_bar(s)
    chips(s, 384, [("Tutti", True), ("Non letti", False), ("Gruppi", False)])
    rows = [
        ("Anna Bianchi", "AB", "Ci vediamo alle 18", "10:32", 2),
        ("Mario Rossi", "MR", "Ok, grazie", "ieri", 0),
        ("+39 111 222 333", "333", "Codice: 4821", "lun", 0),
        ("+39 555 666 777", "777", "Sì, va bene", "28/11", 0),
    ]
    y = 480
    for i, (who, ini, prev, when, unread) in enumerate(rows):
        avatar(s, M + 64, y + 92, 64, ini, AVATAR[i])
        s.text(M + 160, y + 80, who, 44, weight=600)
        s.text(M + 160, y + 130, prev, 36, fill=SUB)
        s.text(BASE_W - M, y + 74, when, 30, fill=ACC_HI if unread else SUB,
               anchor="end", weight=600 if unread else 400)
        if unread:
            s.circle(BASE_W - M - 14, y + 126, 14, BADGE)
        s.rect(M + 160, y + 176, BASE_W - 2 * M - 160, 2, DIV)
        y += 184
    tab_bar(s, 1)
    return s


def key(s, x, y, w, h, label, fill=KEY, size=52):
    s.rect(x, y, w, h, fill, r=16)
    s.text(x + w / 2, y + h / 2 + size * 0.36, label, size, anchor="middle")


def screen_messages_keyboard():
    s = Scene()
    s.rect(0, 0, BASE_W, BASE_H, BG)
    status_bar(s)
    s.rect(0, SB, BASE_W, 128, BAR)
    s.icon("back", 60, 152, 56, TXT)
    avatar(s, 150, 152, 40, "AB", AVATAR[0])
    s.text(212, 164, "Anna Bianchi", 40, weight=600)
    s.icon("phone", 980, 152, 44, ACC_HI)
    # bolle
    s.rect(M, 280, 600, 120, PANEL, r=40)
    s.text(M + 40, 354, "Ciao, ci vediamo?", 44)
    s.text(M + 40, 420, "10:30", 28, fill=SUB)
    s.rect(BASE_W - M - 580, 468, 580, 120, ACC, r=40)
    s.text(BASE_W - M - 540, 542, "Sì, alle 18", 44)
    s.icon("check", BASE_W - M - 28, 616, 28, SUB)
    s.text(BASE_W - M - 56, 624, "10:32", 28, fill=SUB, anchor="end")
    # input
    s.circle(M + 40, 1076, 40, PANEL)
    s.icon("plus", M + 40, 1076, 36, TXT)
    s.rect(M + 100, 1020, 780, 110, PANEL, r=55)
    s.text(M + 140, 1090, "Messaggio", 40, fill=SUB)
    s.circle(BASE_W - M - 40, 1076, 40, ACC)
    s.icon("send", BASE_W - M - 40, 1076, 36, TXT)
    # tastiera QWERTY italiana: 10 unità per riga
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
    letters = "ABCDEFGHIJKLMNOPQRSTUVWXYZ"
    for i, ch in enumerate(letters):
        s.text(BASE_W - 26, 440 + i * 40, ch, 24, fill=SUB if ch in "AM" else DIV,
               anchor="middle", weight=600)
    items = [("A", "Anna Bianchi", "AB"), ("M", "Mario Rossi", "MR")]
    y = 390
    for n, (letter, name, ini) in enumerate(items):
        s.text(M, y + 40, letter, 34, fill=ACC_HI, weight=700)
        y += 64
        avatar(s, M + 60, y + 80, 60, ini, AVATAR[n + 2])
        s.text(M + 152, y + 74, name, 48, weight=500)
        s.text(M + 152, y + 122, "Mobile", 34, fill=SUB)
        s.rect(M + 152, y + 160, BASE_W - M - 152 - 80, 2, DIV)
        y += 176
    tab_bar(s, 2)
    return s


def screen_settings():
    s = Scene()
    s.rect(0, 0, BASE_W, BASE_H, BG)
    status_bar(s)
    s.rect(0, SB, BASE_W, 128, BG)
    s.icon("back", 60, 152, 56, ACC_HI)
    s.text(120, 166, "Impostazioni", 60, weight=700)
    items = [
        ("wifi", "#3a8ef0", "Rete", "Wi-Fi e dati mobili"),
        ("sim", "#3ddc84", "SIM", "Operatore e PIN"),
        ("sun", "#f5a623", "Schermo", "Luminosità 70%"),
        ("bell", "#e5484d", "Suoni", "Suoneria e vibrazione"),
        ("clock", "#8e6bd8", "Data e ora", "Europe/Rome"),
        ("info", "#6b7280", "Sistema", "HaikuOS"),
    ]
    y = 240
    for name, col, title, value in items:
        s.rect(M, y, BASE_W - 2 * M, 136, PANEL, r=36)
        s.rect(M + 24, y + 24, 88, 88, col, r=22)
        s.icon(name, M + 68, y + 68, 52, TXT)
        s.text(M + 140, y + 66, title, 44, weight=500)
        s.text(M + 140, y + 108, value, 34, fill=SUB)
        s.icon("chevron", BASE_W - M - 40, y + 68, 36, SUB)
        y += 152
    return s


def screen_dialer_home():
    """Telefono: preferiti in cima, cronologia unica sotto, tastierino a FAB."""
    s = Scene()
    s.rect(0, 0, BASE_W, BASE_H, BG)
    status_bar(s)
    large_title(s, "Telefono")
    favs = [("AB", "Anna", AVATAR[0]), ("MR", "Mario", AVATAR[1]), ("333", "Sara", AVATAR[2]), ("777", "Luca", AVATAR[3])]
    for i, (ini, label, col) in enumerate(favs):
        cx = M + 88 + i * 232
        avatar(s, cx, 350, 80, ini, col)
        s.text(cx, 470, label, 30, anchor="middle", weight=500)
    s.text(M, 548, "Recenti", 30, fill=SUB, weight=600)
    calls = [
        ("Anna Bianchi", "phone", BADGE, "In arrivo, perso", "10:32"),
        ("Mario Rossi", "phone", ACC_HI, "In uscita", "ieri"),
        ("+39 111 222 333", "phone", SUB, "In arrivo", "lun"),
        ("+39 555 666 777", "phone", SUB, "In uscita", "28/11"),
    ]
    y = 590
    for name, ic, col, sub, when in calls:
        s.icon(ic, M + 24, y + 62, 36, col)
        s.text(M + 80, y + 66, name, 42, weight=500, fill=BADGE if col == BADGE else TXT)
        s.text(M + 80, y + 110, sub, 30, fill=SUB)
        s.text(BASE_W - M, y + 66, when, 30, fill=SUB, anchor="end")
        s.rect(M + 80, y + 140, BASE_W - 2 * M - 80, 2, DIV)
        y += 150
    s.circle(540, 1608, 64, CALL)
    s.icon("phone", 540, 1608, 52, DARK)
    tab_bar(s, 0)
    return s


def screen_keypad():
    s = screen_dialer()
    return s


def screen_incoming():
    """Chiamata in arrivo: slider rispondi/rifiuta."""
    s = Scene()
    s.raw('<defs><linearGradient id="bgc" x1="0" y1="0" x2="0" y2="1">'
          '<stop offset="0" stop-color="#2a3a5e"/><stop offset="1" stop-color="#1b1f2a"/>'
          '</linearGradient></defs>')
    s.rect(0, 0, BASE_W, BASE_H, "url(#bgc)")
    status_bar(s, transparent=True)
    avatar(s, 540, 560, 150, "AB", AVATAR[0])
    s.text(540, 840, "Anna Bianchi", 72, anchor="middle", weight=600)
    s.text(540, 904, "Chiamata in arrivo · cellulare", 36, fill=SUB, anchor="middle")
    s.rect(M, 1380, BASE_W - 2 * M, 150, PANEL, r=75)
    s.circle(M + 75, 1455, 66, CALL)
    s.icon("phone", M + 75, 1455, 56, DARK)
    s.circle(BASE_W - M - 75, 1455, 66, "#e5484d")
    s.raw(f'<g transform="translate({BASE_W - M - 75},1455) rotate(135) scale(1.8) translate(-12,-12)" '
          f'fill="{TXT}" stroke="{TXT}">{ICONS["phone"]}</g>')
    s.text(540, 1346, "Scorri per rispondere", 36, fill=SUB, anchor="middle")
    s.text(M + 75, 1610, "Rispondi", 32, fill=TXT, anchor="middle", weight=600)
    s.text(BASE_W - M - 75, 1610, "Rifiuta", 32, fill=TXT, anchor="middle", weight=600)
    s.rect(M, 1680, 460, 100, PANEL, r=50)
    s.text(M + 230, 1743, "Messaggio", 34, anchor="middle")
    s.rect(BASE_W - M - 460, 1680, 460, 100, PANEL, r=50)
    s.text(BASE_W - M - 230, 1743, "Promemoria", 34, anchor="middle")
    return s


SCREENS = {
    "01-home": screen_home,
    "02-telefono": screen_dialer_home,
    "02b-tastierino": screen_keypad,
    "07-chiamata-in-arrivo": screen_incoming,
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
