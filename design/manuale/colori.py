#!/usr/bin/env python3
"""Token di Carta e luce: colori per luce (cercati col contrasto WCAG), caratteri, spazi, angoli,
aloni, durate e misure. Scrive tokens.json, tokens.css e prova-contrasto.md accanto a sé.
Uso: python3 design/manuale/colori.py"""
import json, os
QUI = os.path.dirname(os.path.abspath(__file__))
def hx(h): h = h.lstrip('#'); return tuple(int(h[i:i+2], 16) for i in (0, 2, 4))
def hs(c): return '#%02X%02X%02X' % c
def mix(a, b, t): return tuple(round(x + (y - x) * t) for x, y in zip(a, b))
def lin(v): v /= 255; return v / 12.92 if v <= 0.04045 else ((v + 0.055) / 1.055) ** 2.4
def lum(c): r, g, b = map(lin, c); return .2126 * r + .7152 * g + .0722 * b
def cr(a, b): la, lb = lum(a), lum(b); return (max(la, lb) + .05) / (min(la, lb) + .05)
def cerca(a, b, fondi, soglia):
    """Il primo tono da a verso b che arriva a `soglia` su tutti i fondi."""
    f = lambda c: min(cr(c, g) for g in fondi)
    if f(mix(a, b, 1)) < soglia: return mix(a, b, 1)
    lo, hi = 0.0, 1.0
    for _ in range(40):
        m = (lo + hi) / 2
        lo, hi = (lo, m) if f(mix(a, b, m)) >= soglia else (m, hi)
    while f(mix(a, b, hi)) < soglia and hi < 1: hi = min(1, hi + .005)
    return mix(a, b, hi)

# carta, inchiostro, sigillo, alone, cielo alto, cielo basso (docs/carta-e-luce.md §2, desk/src/theme.rs)
LUCI = {
    'giorno':    ('Giorno 9–16',   '#FFFDF8', '#102139', '#DE7B63', '#9FC3DA', '#BFDDEE', '#EEF2EA'),
    'alba':      ('Alba 6–9',      '#FFF8F4', '#1E2547', '#DE7B63', '#F6C7A8', '#B8A1D9', '#F6C7A8'),
    'tramonto':  ('Tramonto 16–19','#FFF6EC', '#102139', '#D9654A', '#F29E6B', '#6B4E8C', '#F29E6B'),
    'sera':      ('Sera 19–6',     '#F0E2CE', '#102139', '#D9654A', '#C8906A', '#1B2A4A', '#7A5A6E'),
    'notte':     ('Notte (scuro)', '#1A2D4F', '#F7EFE7', '#E88A6F', '#34507F', '#0B1426', '#1B2A4A'),
    'contrasto': ('Contrasto alto','#FFFFFF', '#0A1628', '#B5402A', '#9FC3DA', '#BFDDEE', '#FFFFFF'),
}
PIGMENTI = {'sabbia': ('#EFCE8C', '#8A6A2E'), 'lago': ('#A9CBE6', '#3F6A92'), 'salvia': ('#B9D6AC', '#4D7A4F'),
            'glicine': ('#CFC0EA', '#685A94'), 'ardesia': ('#CCD3DC', '#56657B')}
ACCENTI = {'lago': ('#1F5F8B', '#8DBEE6'), 'salvia': ('#2F6B4F', '#94CDA9'), 'prugna': ('#6B3F7A', '#CDAEE0'),
           'terracotta': ('#A8442C', '#F0A48C'), 'ocra': ('#7A5A12', '#E8C26E'), 'ardesia': ('#3D4A5C', '#B9C4D2')}
USO = {
 'carta': "Fondo dei fogli (finestre), dei menu e dei biglietti. Ci si scrive con `inchiostro`, `inchiostro-2`, `inchiostro-3`.",
 'carta-incavo': "Fondo incavato: barra laterale, barra degli strumenti, riga in fondo, campi a riposo sul telefono. Regge gli stessi inchiostri della carta.",
 'carta-viva': "Campi di testo e controlli (di giorno bianco pieno, di notte un tono sopra la carta). Sempre con il bordo `linea-forte`.",
 'inchiostro': "Testo principale, titoli, segni e tratti delle icone, accento di base, anello del fuoco. Su `carta`, `carta-incavo`, `carta-viva`.",
 'inchiostro-2': "Testo secondario (sottotitoli, metadati, voci spente da spiegare). Almeno 6:1 su tutte e tre le carte.",
 'inchiostro-3': "Note e suggerimenti (segnaposto, tasti nella riga in fondo, didascalie). Almeno 4,6:1 su tutte e tre le carte: è il tono più chiaro ammesso per il testo.",
 'inchiostro-spento': "Solo controlli spenti (esenti da WCAG 1.4.3): un verbo spento dice sempre perché nel cartellino.",
 'linea': "Filetti di separazione decorativi tra righe e zone. Mai come unico bordo di un controllo.",
 'linea-forte': "Bordo di campi, caselle, interruttori e pulsanti secondari: almeno 3:1 su `carta` e `carta-incavo` (WCAG 1.4.11).",
 'sigillo': "Terracotta: solo ciò che chiede attenzione (allarme, microfono o fotocamera accesi, penna dell'assistente, app che non risponde). Forme e segni, mai testo. Almeno 3:1 sulle carte.",
 'sigillo-testo': "Parole d'attenzione ed errori sulla carta (almeno 4,6:1). Sempre con un segno accanto, mai solo colore.",
 'distintivo': "Fondo pieno del distintivo d'attenzione (cifra o punto); ci si scrive con `su-distintivo`.",
 'su-distintivo': "Cifra sul `distintivo`.",
 'sabbia': "Evidenziatore del testo, cartelle, terzo verso del logo. Ci si scrive con `su-sabbia`.",
 'su-sabbia': "Testo sulla `sabbia`.",
 'bene': "Forma di esito riuscito (spunta, barra piena di un'attività finita). Vira verso il blu ed è più scuro del sigillo: si distingue anche per chi non vede il rosso e il verde.",
 'bene-testo': "Parole di esito riuscito sulla carta, sempre con la spunta.",
 'avviso': "Forma di avvertenza (triangolo, batteria bassa). Di giorno solo con un bordo o un segno d'inchiostro sopra.",
 'avviso-testo': "Parole d'avvertenza sulla carta, sempre col triangolo.",
 'cielo-alto': "Cielo del tavolo in alto: segue l'ora. Solo sfondo, mai sotto il testo.",
 'cielo-basso': "Cielo del tavolo in basso, verso le colline.",
 'alone': "Colore dell'alone al posto dell'ombra: foglio davanti, menu, biglietti.",
}
for k in PIGMENTI: USO['pigmento-' + k] = "Seconda tinta delle tessere (icone delle app) e degli angoli dei fogli: famiglia «%s». Mai per testo o controlli." % k
for k in ACCENTI:
    USO['accento-' + k] = "Accento sceglibile «%s» (Impostazioni › Aspetto): selezione piena, pulsante principale, interruttore acceso. Almeno 4,5:1 sulla carta." % k
    USO['su-accento-' + k] = "Testo e segni sopra `accento-%s`." % k

toni, prove = {}, []
for n, (nome, carta, ink, seal, halo, c1, c2) in LUCI.items():
    carta, ink, seal = hx(carta), hx(ink), hx(seal)
    scuro, alto = n == 'notte', n == 'contrasto'
    t = {'carta': carta, 'carta-incavo': mix(carta, ink, .06 if scuro else .05),
         'carta-viva': mix(carta, ink, .09) if scuro else (255, 255, 255), 'inchiostro': ink}
    G = [t['carta'], t['carta-incavo'], t['carta-viva']]
    t['inchiostro-2'] = cerca(carta, ink, G, 7.0 if alto else 6.0)
    t['inchiostro-3'] = cerca(carta, ink, G, 7.0 if alto else 4.6)
    t['inchiostro-spento'] = cerca(carta, ink, [carta], 3.0 if alto else 2.3)
    t['linea'] = mix(carta, ink, .3 if alto else .13)
    t['linea-forte'] = cerca(carta, ink, G[:2], 4.5 if alto else 3.0)
    verso = (255, 236, 228) if scuro else (60, 14, 8)
    t['sigillo'] = seal if min(cr(seal, g) for g in G[:2]) >= 3 else cerca(seal, verso, G[:2], 3.05)
    t['sigillo-testo'] = cerca(seal, verso, G, 7.0 if alto else 4.6)
    t['distintivo'] = t['sigillo'] if scuro else t['sigillo-testo']
    t['su-distintivo'] = max([ink, carta, (255, 255, 255)], key=lambda c: cr(c, t['distintivo']))
    t['sabbia'] = hx('#B8955A' if scuro else '#EFCE8C'); t['su-sabbia'] = hx('#102139')
    if scuro:
        t['bene'] = hx('#7CC4A8'); t['bene-testo'] = cerca(hx('#7CC4A8'), (216, 243, 232), G, 4.6)
        t['avviso'] = hx('#E6B85C'); t['avviso-testo'] = cerca(hx('#E6B85C'), (255, 241, 204), G, 4.6)
    else:
        t['bene'] = cerca(hx('#3E8F75'), hx('#0E3A2E'), G[:2], 4.6)
        t['bene-testo'] = cerca(hx('#3E8F75'), hx('#0E3A2E'), G, 7.0 if alto else 4.6)
        t['avviso'] = hx('#D9A441'); t['avviso-testo'] = cerca(hx('#D9A441'), hx('#3D2A00'), G, 7.0 if alto else 4.6)
    for k, (chiaro, profondo) in PIGMENTI.items(): t['pigmento-' + k] = hx(profondo if scuro else chiaro)
    for k, (chiaro, profondo) in ACCENTI.items():
        a = hx(profondo if scuro else chiaro)
        if not scuro and cr(a, carta) < 4.5: a = cerca(a, ink, [carta], 4.5)
        t['accento-' + k] = a
        t['su-accento-' + k] = max([ink, carta, (255, 255, 255)], key=lambda c: cr(c, a))
    t['cielo-alto'], t['cielo-basso'], t['alone'] = hx(c1), hx(c2), hx(halo)
    toni[n] = t
    def prova(fg, bg, soglia, cosa):
        r = cr(t[fg], t[bg]); prove.append((n, fg, bg, r, soglia, cosa))
    testo = 7.0 if alto else 4.5
    for fg in ('inchiostro', 'inchiostro-2', 'inchiostro-3'):
        for bg in ('carta', 'carta-incavo', 'carta-viva'): prova(fg, bg, testo, 'testo')
    for bg in ('carta', 'carta-incavo'):
        prova('linea-forte', bg, 3, 'bordo dei controlli'); prova('sigillo', bg, 3, "forma d'attenzione")
        prova('sigillo-testo', bg, testo, "testo d'attenzione"); prova('bene-testo', bg, testo, 'testo')
        prova('avviso-testo', bg, testo, 'testo')
    prova('bene', 'carta', 3, 'forma'); prova('su-distintivo', 'distintivo', 4.5, 'cifra sul distintivo')
    prova('su-sabbia', 'sabbia', 4.5, 'testo sulla sabbia')
    for k in ACCENTI:
        prova('accento-' + k, 'carta', 3, 'controllo'); prova('su-accento-' + k, 'accento-' + k, 4.5, "testo sull'accento")

# Terminale: 16 colori ANSI per la luce del giorno e per la notte (ognuno ≥ 4,5:1 sul fondo, tranne 0, 7, 8, 15)
def ansi(n):
    t = toni[n]; fondo = t['carta']; scuro = n == 'notte'
    tinte = ['#C24F35', '#2E7A63', '#9A7114', '#1F5F8B', '#7A4A8A', '#1F6F78']
    out = [t['inchiostro'] if not scuro else hx('#0B1426')]
    for h in tinte:
        c = hx(h)
        out.append(cerca(c, (255, 255, 255) if scuro else hx('#102139'), [fondo], 4.6) if cr(c, fondo) < 4.6 else c)
    out.append(t['carta-incavo'] if not scuro else t['inchiostro'])
    out.append(t['inchiostro-3'])
    for c in out[1:7]: out.append(mix(c, (255, 255, 255) if scuro else hx('#000000'), .18))
    out.append(t['carta'] if not scuro else (255, 255, 255))
    return [hs(c) for c in out]
ANSI = {n: ansi(n) for n in ('giorno', 'notte')}
def vecchi():
    out = {}
    for n in ('giorno', 'alba', 'tramonto', 'sera', 'notte'):
        _, carta, ink, seal, *_ = LUCI[n]; carta, ink, seal = hx(carta), hx(ink), hx(seal)
        tono = lambda t: tuple((a * (255 - t) + b * t) // 255 for a, b in zip(carta, ink))
        rgy = ('#E07A63', '#E6B85C', '#7DB383') if n == 'notte' else ('#C8553D', '#D9A441', '#5E9B62')
        out[n] = {'text2': round(cr(tono(165), carta), 2), 'text3': round(cr(tono(105), carta), 2), 'seal': round(cr(seal, carta), 2),
                  'red': round(cr(hx(rgy[0]), carta), 2), 'yellow': round(cr(hx(rgy[1]), carta), 2), 'green': round(cr(hx(rgy[2]), carta), 2)}
    return out
VECCHI = vecchi()
gba = lambda c: '0x%04X' % ((c[2] >> 3) << 10 | (c[1] >> 3) << 5 | c[0] >> 3)

temi = [{'id': n, 'name': LUCI[n][0]} for n in LUCI]
colori = [{'name': k, 'value': {n: hs(toni[n][k]) for n in LUCI}, 'usage': USO[k]} for k in toni['giorno']]
colori.append({'name': 'accento', 'value': '{inchiostro}', 'usage': "Accento di base: l'inchiostro dell'ora. Cambia solo se la persona sceglie un accento."})
colori.append({'name': 'su-accento', 'value': '{carta}', 'usage': "Testo sopra `accento` (pulsante principale, selezione piena)."})
colori.append({'name': 'fuoco', 'value': '{inchiostro}', 'usage': "Anello del fuoco da tastiera e pad: 2 punti pieni, staccato 2 punti dal controllo; almeno 3:1 su ogni carta."})
colori.append({'name': 'velo', 'value': {n: 'rgba(%d,%d,%d,%s)' % (*toni[n]['inchiostro'], '.06' if n != 'notte' else '.10') for n in LUCI}, 'usage': "Passaggio del puntatore su righe e pulsanti quieti."})
colori.append({'name': 'velo-scelta', 'value': {n: 'rgba(%d,%d,%d,%s)' % (*toni[n]['inchiostro'], '.14' if n != 'notte' else '.22') for n in LUCI}, 'usage': "Selezione non a fuoco (riga scelta in un elenco che non ha il fuoco)."})
colori.append({'name': 'velo-sotto', 'value': {n: 'rgba(%d,%d,%d,%s)' % ((11, 20, 38, '.55') if n == 'notte' else (*toni[n]['inchiostro'], '.28')) for n in LUCI}, 'usage': "Sotto un foglio che sale e chiede tutta l'attenzione (☰ e domande sul telefono). Mai sulla scrivania."})

F = lambda f, s, lh, w=400, **k: dict(name=f, fontSize='%dpx' % s, lineHeight='%dpx' % lh, fontWeight=w, **k)
tipo = {
 'fonts': [{'family': 'Source Serif 4', 'file': 'fonts/SourceSerif4-Regular.ttf', 'weight': '400'},
           {'family': 'Atkinson Hyperlegible', 'file': 'fonts/AtkinsonHyperlegible-Regular.ttf', 'weight': '400'},
           {'family': 'JetBrains Mono', 'file': 'fonts/JetBrainsMono-Regular.ttf', 'weight': '400'}],
 'families': {'titoli': '"Source Serif 4", "Noto Serif", Georgia, serif',
              'testo': '"Atkinson Hyperlegible", "Noto Sans", system-ui, sans-serif',
              'codice': '"JetBrains Mono", "Noto Sans Mono", ui-monospace, monospace'},
 'groups': [
  {'name': 'Scrivania', 'family': 'testo', 'styles': [
    F('scr-display', 40, 44, family='titoli', usage="Ora e data del Foglio del giorno, numeri grandi.", sample='17:30'),
    F('scr-titolo-1', 28, 34, family='titoli', usage="Titolo di una pagina (pannello delle Impostazioni, primo avvio).", sample='Aspetto'),
    F('scr-titolo-2', 21, 28, family='titoli', usage="Titolo di sezione dentro un foglio.", sample='Luce e colore'),
    F('scr-titolo-3', 16, 22, family='titoli', usage="Titolo del foglio nell'intestazione, titoli dei biglietti.", sample='Leggimi.txt'),
    F('scr-testo', 13, 20, usage="Testo dell'interfaccia: voci, etichette, elenchi.", sample='Sposta nel Cestino'),
    F('scr-testo-forte', 13, 20, 700, usage="Una sola cosa per gruppo: «Apri» in cima al menu, il nome scelto.", sample='Apri'),
    F('scr-nota', 11, 16, usage="Metadati, tasti, didascalie, riga in fondo.", sample='Ctrl C · Modifica'),
    F('scr-occhiello', 11, 16, 700, letterSpacing='0.06em', usage="Etichetta in maiuscolo sopra un ritaglio o un gruppo del Foglio del giorno.", sample='OGGI'),
    F('scr-codice', 13, 20, family='codice', usage="Terminale, Testo per il codice, percorsi.", sample='~/Documenti/Leggimi.txt')]},
  {'name': 'Telefono e tablet', 'family': 'testo', 'styles': [
    F('tel-display', 56, 60, family='titoli', usage="Data o ora grande dell'Inizio del telefono.", sample='Giovedì'),
    F('tel-titolo-1', 32, 38, family='titoli', usage="Titolo grande dell'app in cima al foglio.", sample='Contatti'),
    F('tel-titolo-2', 22, 28, family='titoli', usage="Titolo di sezione e dei ritagli.", sample='Anna, 18:00'),
    F('tel-testo', 16, 24, usage="Testo delle righe e dei pulsanti.", sample='Chiama'),
    F('tel-nota', 13, 18, usage="Seconda riga, metadati.", sample='339 123 4567'),
    F('tel-occhiello', 12, 16, 700, letterSpacing='0.06em', usage="Etichetta dei ritagli.", sample='MUSICA')]},
  {'name': 'Tastierino', 'family': 'testo', 'styles': [
    F('tas-ora', 44, 44, family='titoli', usage="Ora dello standby a 240×320.", sample='10:30'),
    F('tas-titolo', 15, 18, family='titoli', usage="Titolo della schermata.", sample='Messaggi'),
    F('tas-testo', 13, 16, usage="Righe e tasti funzione.", sample='Indietro'),
    F('tas-nota', 11, 14, usage="Seconda riga e barra di stato.", sample='Anna · 18:00')]},
  {'name': 'TV e console', 'family': 'testo', 'styles': [
    F('tv-titolo-1', 36, 44, family='titoli', usage="Titolo a tre metri (base 960×540).", sample='Giochi'),
    F('tv-titolo-2', 28, 34, family='titoli', usage="Sezione.", sample='Recenti'),
    F('tv-testo', 20, 28, usage="Voci col fuoco.", sample='Riprendi'),
    F('tv-nota', 16, 22, usage="Riga dei tasti del pad.", sample='A Scegli · B Indietro')]},
 ]}
def lista(pref, d, uso): return [{'name': pref + k, 'value': v, 'usage': uso[k] if isinstance(uso, dict) else uso} for k, v in d.items()]
tokens = {
 'name': 'HaikuOS · Carta e luce', 'version': 1,
 'color': {'themes': temi, 'tokens': colori}, 'type': tipo,
 'spacing': {'tokens': [
   {'name': 'spazio-2', 'value': '2px', 'usage': "Tra segno e distintivo; scarto dell'anello del fuoco."},
   {'name': 'spazio-4', 'value': '4px', 'usage': 'Tra segno e parola in un pulsante stretto; dentro le etichette.'},
   {'name': 'spazio-8', 'value': '8px', 'usage': "L'unità (u): tra segno e parola, tra righe di un gruppo, margine del tastierino ×1."},
   {'name': 'spazio-12', 'value': '12px', 'usage': 'Margine interno dei pulsanti e dei campi; margine laterale delle righe.'},
   {'name': 'spazio-16', 'value': '16px', 'usage': 'Margine del foglio sulla scrivania e del telefono; tra gruppi.'},
   {'name': 'spazio-24', 'value': '24px', 'usage': 'Margine del tablet; tra sezioni di un foglio.'},
   {'name': 'spazio-32', 'value': '32px', 'usage': 'Respiro sopra i titoli di pagina.'},
   {'name': 'spazio-48', 'value': '48px', 'usage': 'Margine della TV (5% di 960).'},
   {'name': 'spazio-64', 'value': '64px', 'usage': 'Margini delle tavole e delle pagine larghe.'}]},
 'radius': {'tokens': [
   {'name': 'angolo-0', 'value': '0px', 'usage': 'Terminale (celle) e linguette che toccano un bordo.'},
   {'name': 'angolo-3', 'value': '3px', 'usage': 'Tastierino, etichette, tasti disegnati, celle scelte.'},
   {'name': 'angolo-6', 'value': '6px', 'usage': 'Il foglio: finestre, menu, campi, pulsanti, biglietti. Angolo canonico di Carta e luce.'},
   {'name': 'angolo-10', 'value': '10px', 'usage': 'Ritagli e fogli che salgono dal basso, solo nelle forme a tocco.'},
   {'name': 'angolo-tessera', 'value': '22%', 'usage': 'Tessera delle app: lo stesso angolo del logo.'},
   {'name': 'angolo-pillola', 'value': '999px', 'usage': 'Solo Cerca, interruttori ed etichette.'},
   {'name': 'angolo-tondo', 'value': '50%', 'usage': 'Solo il sigillo, gli avatar e i punti.'}]},
 'shadow': {'tokens': [
   {'name': 'alone-foglio', 'value': {n: '0 10px 28px -6px rgba(%d,%d,%d,%s)' % (*toni[n]['alone'], '.55' if n != 'notte' else '.8') for n in LUCI}, 'usage': "Il foglio davanti: alone dell'ora, mai un'ombra nera."},
   {'name': 'alone-menu', 'value': {n: '0 6px 16px -4px rgba(%d,%d,%d,%s)' % (*toni[n]['alone'], '.6' if n != 'notte' else '.85') for n in LUCI}, 'usage': 'Menu, cartellini, biglietti e Cerca.'},
   {'name': 'alone-tessera', 'value': {n: '0 2px 6px -2px rgba(%d,%d,%d,%s)' % (*toni[n]['alone'], '.7' if n != 'notte' else '.9') for n in LUCI}, 'usage': 'Tessere delle app e ritagli posati sul tavolo.'}]},
 'durata': {'note': "Il movimento è quasi fermo: niente rimbalzi; con «Riduci il movimento» tutto vale 0.", 'tokens': [
   {'name': 'durata-passaggio', 'value': '80ms', 'usage': 'Velo al passaggio del puntatore.'},
   {'name': 'durata-posa', 'value': '120ms', 'usage': 'Il foglio si posa (apertura, chiusura, riduzione).'},
   {'name': 'durata-foglio', 'value': '200ms', 'usage': "Fogli che salgono: Indice, menu del telefono, biglietti."},
   {'name': 'durata-luce', 'value': '180s', 'usage': "Dissolvenza tra due luci dell'ora."},
   {'name': 'durata-eco', 'value': '3s', 'usage': "Eco del verbo nella riga in fondo."},
   {'name': 'durata-annulla', 'value': '8s', 'usage': "Biglietto «Annulla» dopo chiusura o cestino."},
   {'name': 'durata-biglietto', 'value': '6s', 'usage': "Un biglietto che non chiede niente passa nel Diario."},
   {'name': 'durata-tenere', 'value': '400ms', 'usage': "Tenere premuto: sigillo, Conferma, tocco lungo."}]},
 'misura': {'note': 'Misure dei pezzi per forma, in punti.', 'tokens': [
   {'name': 'misura-riga', 'value': '26px', 'usage': 'Riga di elenco e voce di menu sulla scrivania.'},
   {'name': 'misura-riga-tocco', 'value': '44px', 'usage': 'Riga e bersaglio minimo col dito (WCAG 2.5.5).'},
   {'name': 'misura-riga-tasti', 'value': '22px', 'usage': 'Riga del tastierino 240×320.'},
   {'name': 'misura-riga-tv', 'value': '48px', 'usage': 'Riga col fuoco sulla TV.'},
   {'name': 'misura-intestazione', 'value': '32px', 'usage': 'Intestazione del foglio sulla scrivania.'},
   {'name': 'misura-barra', 'value': '26px', 'usage': 'Barra del sistema in alto e riga in fondo.'},
   {'name': 'misura-orizzonte', 'value': '38px', 'usage': "Orizzonte sulla scrivania (48 col tocco, 26 sotto 400 punti)."},
   {'name': 'misura-bersaglio', 'value': '24px', 'usage': 'Bersaglio minimo col puntatore (WCAG 2.5.8).'},
   {'name': 'misura-segno', 'value': '16px', 'usage': 'Segno nelle righe e nei menu della scrivania (24 al tocco).'},
   {'name': 'misura-tessera', 'value': '48px', 'usage': "Tessera nell'Indice della scrivania (64 sul telefono, 32 sul tastierino)."},
   {'name': 'misura-cella', 'value': '8px', 'usage': 'Larghezza della cella del terminale (alta 16).'}]},
}
json.dump(tokens, open(os.path.join(QUI, 'tokens.json'), 'w'), ensure_ascii=False, indent=1)

# tokens.css: variabili per luce (data-theme) per le tavole del manuale e le anteprime
righe = ['/* HaikuOS · Carta e luce — generated from tokens.json */']
for i, n in enumerate(LUCI):
    sel = ':root, [data-theme="%s"]' % n if i == 0 else '[data-theme="%s"]' % n
    v = []
    for c in colori:
        val = c['value'] if isinstance(c['value'], str) else c['value'].get(n, c['value']['giorno'])
        v.append('  --%s: %s;' % (c['name'], 'var(--%s)' % val[1:-1] if val.startswith('{') else val))
    for s in tokens['shadow']['tokens']: v.append('  --%s: %s;' % (s['name'], s['value'][n]))
    righe += [sel + ' {'] + v + ['}']
righe.append(':root {')
for fam in ('spacing', 'radius', 'durata', 'misura'):
    for s in tokens[fam]['tokens']: righe.append('  --%s: %s;' % (s['name'], s['value']))
for k, v in tipo['families'].items(): righe.append('  --font-%s: %s;' % (k, v))
righe.append('}')
for g in tipo['groups']:
    for s in g['styles']:
        fam = s.get('family', g['family'])
        righe.append('.%s { font-family: var(--font-%s); font-size: %s; line-height: %s; font-weight: %s;%s }' % (
            s['name'], fam, s['fontSize'], s['lineHeight'], s['fontWeight'],
            ' letter-spacing: %s; text-transform: uppercase;' % s['letterSpacing'] if 'letterSpacing' in s else ''))
for f in tipo['fonts']:
    righe.append("@font-face { font-family: '%s'; src: url('../../fonts/%s/%s'); font-weight: %s; }" % (
        f['family'], f['file'].split('/')[1].split('-')[0], f['file'].split('/')[1], f['weight']))
open(os.path.join(QUI, 'tokens.css'), 'w').write('\n'.join(righe) + '\n')

# prova-contrasto.md
md = ['# Prova del contrasto', '', 'Generata da `colori.py`: ogni coppia usata dal manuale, in ogni luce. Testo almeno 4,5:1 '
      '(7:1 in Contrasto alto), bordi, forme e segni almeno 3:1.', '',
      '| Luce | Colore | Fondo | Rapporto | Soglia | Esito | Uso |', '|---|---|---|---|---|---|---|']
for n, fg, bg, r, s, cosa in prove:
    md.append('| %s | `%s` | `%s` | %.2f | %.1f | %s | %s |' % (n, fg, bg, r, s, 'sì' if r >= s else '**NO**', cosa))
md += ['', '## Terminale (ANSI 0-15)', '', '| Luce | ' + ' | '.join(str(i) for i in range(16)) + ' |', '|---' * 17 + '|']
for n, cs in ANSI.items(): md.append('| %s | ' % n + ' | '.join('`%s`' % c for c in cs) + ' |')
md += ['', '## GBA (BGR555)', '', '| Token | Giorno | Notte |', '|---|---|---|']
for k in ('carta', 'carta-incavo', 'inchiostro', 'inchiostro-3', 'linea-forte', 'sigillo', 'sabbia', 'cielo-alto'):
    md.append('| `%s` | %s | %s |' % (k, gba(toni['giorno'][k]), gba(toni['notte'][k])))
open(os.path.join(QUI, 'prova-contrasto.md'), 'w').write('\n'.join(md) + '\n')
open(os.path.join(QUI, 'dati.js'), 'w').write('// Generato da colori.py: token, prove del contrasto e colori del terminale per le tavole.\n'
    'const TOKENS = ' + json.dumps(tokens, ensure_ascii=False) + ';\nconst PROVE = ' + json.dumps([[n, a, b, round(r, 2), s, c] for n, a, b, r, s, c in prove], ensure_ascii=False) +
    ';\nconst ANSI = ' + json.dumps(ANSI) + ';\nconst VECCHI = ' + json.dumps(VECCHI) + ';\n')
falliti = [p for p in prove if p[3] < p[4]]
print('prove', len(prove), 'fallite', len(falliti))
for p in falliti: print(p)
