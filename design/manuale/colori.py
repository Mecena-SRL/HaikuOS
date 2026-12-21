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

# Carta e luce, più decisa (Ivan 18/12/2026): Carta viva dall'alba al tramonto, Luce di sera e di notte.
# carta, inchiostro, sigillo, alone, cielo alto, cielo basso, sole (docs/carta-e-luce.md §2)
LUCI = {
    'giorno':    ('Giorno 9–16',    '#FFFCF7', '#0D1B2E', '#C03A20', '#2B3F5C', '#4F8FDB', '#E6EDF0', '#FFF6DC'),
    'alba':      ('Alba 6–9',       '#FFFAF6', '#0D1B2E', '#C03A20', '#5A3550', '#A98BE0', '#F7C3A0', '#FFE6CC'),
    'tramonto':  ('Tramonto 16–19', '#FFF9F2', '#0D1B2E', '#C03A20', '#6E3C1E', '#E9805A', '#FCE6D2', '#FFF0D6'),
    'sera':      ('Sera 19–6',      '#12161D', '#EEF2F6', '#FF6A4D', '#000000', '#1D1A33', '#0A0D12', '#FF8848'),
    'notte':     ('Notte (scuro)',  '#0B0E13', '#EEF2F6', '#FF6A4D', '#000000', '#0D1120', '#05070A', '#5B4BC4'),
    'contrasto': ('Contrasto alto', '#FFFFFF', '#000000', '#A8260E', '#000000', '#4F8FDB', '#E6EDF0', '#FFF6DC'),
}
SCURE = ('sera', 'notte')
# Prima di #718: i valori di desk/src/theme.rs (carta, inchiostro, sigillo), per la tavola «prima e dopo».
V1 = {'giorno': ('#FFFDF8', '#102139', '#DE7B63'), 'alba': ('#FFF8F4', '#1E2547', '#DE7B63'), 'tramonto': ('#FFF6EC', '#102139', '#D9654A'),
      'sera': ('#F0E2CE', '#102139', '#D9654A'), 'notte': ('#1A2D4F', '#F7EFE7', '#E88A6F')}
PIGMENTI = {'sabbia': ('#C97C14', '#F5B83D'), 'lago': ('#2B6FD8', '#33C8F5'), 'salvia': ('#208F5A', '#3DDC97'),
            'glicine': ('#7653D6', '#B68CFF'), 'ardesia': ('#5A6A80', '#93A0B2')}
ACCENTI = {'luce': ('#2B59E8', '#33C8F5'), 'mare': ('#0B7A80', '#2DD4BF'), 'viola': ('#6A45D0', '#B68CFF'),
           'ambra': ('#A35F00', '#F5B83D'), 'rosa': ('#C2336F', '#FF7AB6'), 'inchiostro': ('#0D1B2E', '#EEF2F6')}
# I tre comandi del foglio: colori fissi a ogni ora (Ivan 21/12/2026, «Corallo, ambra, luce»).
# Riposo, passaggio, premuto, segno.
COMANDI = {'chiudi': ('#E8482B', '#CF3A20', '#B32F18', '#FFFFFF'), 'riduci': ('#FFC61A', '#F7B400', '#DE9A00', '#0D1B2E'),
           'ingrandisci': ('#2E6CF6', '#1F58DE', '#1947BB', '#FFFFFF')}
USO = {
 'carta': "Fondo dei fogli (finestre), dei menu e dei biglietti: carta calda di giorno, quasi nero di sera. Ci si scrive con `inchiostro`, `inchiostro-2`, `inchiostro-3`.",
 'carta-incavo': "Fondo incavato: barra laterale, barre, riga in fondo, fumetti ricevuti. Di giorno una carta più calda, di sera un tono sopra la carta. Regge gli stessi inchiostri.",
 'carta-viva': "Campi di testo e controlli (di giorno bianco pieno, di sera un tono sopra la carta). Sempre con il bordo `linea-forte`.",
 'inchiostro': "Testo principale, titoli, segni e tratti delle icone. Su `carta`, `carta-incavo`, `carta-viva`, e sul cielo solo per l'ora grande e la data.",
 'inchiostro-2': "Testo secondario (sottotitoli, metadati, voci spente da spiegare). Almeno 6:1 su tutte e tre le carte.",
 'inchiostro-3': "Note e suggerimenti (segnaposto, tasti nella riga in fondo, didascalie). Almeno 4,6:1 su tutte e tre le carte: è il tono più chiaro ammesso per il testo.",
 'inchiostro-spento': "Solo controlli spenti (esenti da WCAG 1.4.3): un verbo spento dice sempre perché nel cartellino.",
 'linea': "Filetti di separazione decorativi tra righe e zone. Mai come unico bordo di un controllo.",
 'linea-forte': "Bordo di campi, caselle, interruttori e pulsanti secondari: almeno 3:1 su `carta` e `carta-incavo` (WCAG 1.4.11).",
 'sigillo': "Corallo: solo ciò che chiede attenzione (allarme, microfono o fotocamera accesi, app che non risponde, la × al passaggio). Forme e segni, mai testo. Almeno 3:1 sulle carte.",
 'sigillo-testo': "Parole d'attenzione ed errori sulla carta (almeno 4,6:1). Sempre con un segno accanto, mai solo colore.",
 'distintivo': "Fondo pieno del distintivo d'attenzione (cifra o punto); ci si scrive con `su-distintivo`.",
 'su-distintivo': "Cifra sul `distintivo`.",
 'sabbia': "Evidenziatore del testo, cartelle, terzo verso del logo. Ci si scrive con `su-sabbia`.",
 'su-sabbia': "Testo sulla `sabbia`.",
 'bene': "Forma di esito riuscito (spunta, barra piena di un'attività finita). Vira verso il blu: senza rosso e verde il sigillo diventa bruno e il bene grigio-azzurro; di sera è più chiaro del sigillo.",
 'bene-testo': "Parole di esito riuscito sulla carta, sempre con la spunta.",
 'avviso': "Forma di avvertenza (triangolo, batteria bassa). Di giorno solo con un bordo o un segno d'inchiostro sopra.",
 'avviso-testo': "Parole d'avvertenza sulla carta, sempre col triangolo.",
 'cielo-alto': "Cielo del tavolo in alto: segue l'ora (viola all'alba, blu di giorno, arancio al tramonto, quasi nero di sera). Ci si scrivono solo l'ora grande e la data, d'inchiostro.",
 'cielo-basso': "Cielo del tavolo in basso, verso le colline.",
 'cielo-sole': "Bagliore del cielo in alto: il sole di giorno, l'ultima luce di sera, la luna di notte. Solo sfondo.",
 'alone': "Colore dell'alone sotto fogli, menu e biglietti: l'ombra presa dall'ora di giorno, nera di sera.",
 'accento-testo': "Testo color luce: occhielli, orari, collegamenti, linguetta scelta. Almeno 5,5:1 sulle carte di giorno, 4,5:1 di sera.",
 'accento-inverso': "Il verbo color luce sul biglietto rovesciato («Annulla» sull'inchiostro).",
 'su-pigmento': "Segno sopra le tessere piene: bianco di giorno, quasi nero di sera.",
}
for k in PIGMENTI: USO['pigmento-' + k] = "Fondo pieno delle tessere (icone delle app), piega e segno dei file: famiglia «%s». Mai per testo o controlli." % k
for k in ACCENTI:
    USO['accento-' + k] = "Accento sceglibile «%s»%s (Impostazioni › Aspetto): pulsante principale, selezione, interruttore acceso, fuoco. Almeno 4,5:1 sulla carta." % (k, ', quello di base' if k == 'luce' else '')
    USO['su-accento-' + k] = "Testo e segni sopra `accento-%s`." % k
for k, cosa in (('chiudi', 'chiude, con la × bianca'), ('riduci', "riduce, con la riga d'inchiostro (giallo = gira ma non lo vedi); sulla carta chiara regge per la riga (10:1) e il cartellino"), ('ingrandisci', 'ingrandisce, con due angoli bianchi')):
    USO['comando-' + k] = "Cerchio pieno da 20 dell'intestazione: %s. Uguale a ogni ora; al passaggio più profondo, sui fogli dietro grigio." % cosa
    USO["comando-%s-passa" % k] = "`comando-%s` al passaggio del puntatore (150 ms)." % k
    USO['comando-%s-premuto' % k] = "`comando-%s` premuto." % k
    USO['su-comando-' + k] = "Segno sopra `comando-%s`." % k
USO['comando-dietro'] = "I tre cerchi sui fogli dietro: grigi, col segno color carta (`su-comando-dietro`)."
USO['su-comando-dietro'] = "Segno sopra `comando-dietro`."
USO['puntatore'] = "Il puntatore, ogni forma: inchiostro del giorno a ogni ora, anche di sera (Ivan 21/12/2026, «Inchiostro a ogni ora»). I tondi accanto alla freccia (attesa, copia, collegamento) sono la luce del giorno col segno bianco."
USO['puntatore-filo'] = "Il filo di 1,4 punti attorno al puntatore: bianco a ogni ora, lo stacca dalla carta della sera e dalle foto scure."

toni, prove = {}, []
for n, (nome, carta, ink, seal, halo, c1, c2, sole) in LUCI.items():
    carta, ink, seal = hx(carta), hx(ink), hx(seal)
    scuro, alto = n in SCURE, n == 'contrasto'
    t = {'carta': carta, 'carta-incavo': mix(carta, ink, .06) if scuro else mix(carta, hx('#7A5A3A'), .1),
         'carta-viva': mix(carta, ink, .1) if scuro else (255, 255, 255), 'inchiostro': ink}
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
        t['bene'] = hx('#3DDC97'); t['bene-testo'] = cerca(hx('#3DDC97'), (216, 243, 232), G, 4.6)
        t['avviso'] = hx('#F5B83D'); t['avviso-testo'] = cerca(hx('#F5B83D'), (255, 241, 204), G, 4.6)
    else:
        t['bene'] = cerca(hx('#0F7A6A'), hx('#0E3A2E'), G[:2], 4.6)
        t['bene-testo'] = cerca(hx('#0F7A6A'), hx('#0E3A2E'), G, 7.0 if alto else 4.6)
        t['avviso'] = hx('#D9A441'); t['avviso-testo'] = cerca(hx('#D9A441'), hx('#3D2A00'), G, 7.0 if alto else 4.6)
    for k, (chiaro, profondo) in PIGMENTI.items(): t['pigmento-' + k] = hx(profondo if scuro else chiaro)
    t['su-pigmento'] = (10, 13, 18) if scuro else (255, 255, 255)
    for k, (chiaro, profondo) in ACCENTI.items():
        a = hx(profondo if scuro else chiaro)
        if not scuro and cr(a, carta) < (7 if alto else 4.5): a = cerca(a, ink, [carta], 7 if alto else 4.5)
        t['accento-' + k] = a
        t['su-accento-' + k] = max([ink, carta, (255, 255, 255)], key=lambda c: cr(c, a))
    acc, soglia = t['accento-luce'], 7.0 if alto else 4.6 if scuro else 5.5
    t['accento-testo'] = acc if min(cr(acc, g) for g in G) >= soglia else cerca(acc, (255, 255, 255) if scuro else ink, G, soglia)
    t['accento-inverso'] = cerca(acc, (0, 0, 0) if scuro else (255, 255, 255), [ink], 7.0)
    t['cielo-alto'], t['cielo-basso'], t['cielo-sole'], t['alone'] = hx(c1), hx(c2), hx(sole), hx(halo)
    for k, (c, h, g, su) in COMANDI.items():
        t['comando-' + k], t['comando-%s-passa' % k], t['comando-%s-premuto' % k], t['su-comando-' + k] = hx(c), hx(h), hx(g), hx(su)
    t['comando-dietro'], t['su-comando-dietro'] = mix(t['carta-incavo'], ink, .62 if scuro else .46), carta
    t['puntatore'], t['puntatore-filo'] = hx('#0D1B2E'), (255, 255, 255)  # uguale a ogni ora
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
    prova('accento-luce', 'carta-incavo', 3, 'anello del fuoco')
    for bg in ('carta', 'carta-incavo', 'carta-viva'): prova('accento-testo', bg, testo, 'testo color luce')
    prova('accento-inverso', 'inchiostro', 4.5, 'verbo sul biglietto rovesciato')
    for k in PIGMENTI: prova('su-pigmento', 'pigmento-' + k, 3, 'segno sulla tessera')
    for bg in ('cielo-alto', 'cielo-basso'): prova('inchiostro', bg, 4.5, "ora grande sul cielo")
    for k in COMANDI: prova('su-comando-' + k, 'comando-' + k, 3, 'segno sul cerchio')
    prova('su-comando-dietro', 'comando-dietro', 3, 'segno sul cerchio dietro')
    for k in ('chiudi', 'ingrandisci'): prova('comando-' + k, 'carta', 3, 'cerchio sulla carta')

# Terminale: 16 colori ANSI per la luce del giorno e per la notte (ognuno ≥ 4,5:1 sul fondo, tranne 0, 7, 8, 15)
def ansi(n):
    t = toni[n]; fondo = t['carta']; scuro = n == 'notte'
    tinte = (['#FF6A4D', '#3DDC97', '#F5B83D', '#33C8F5', '#B68CFF', '#2DD4BF'] if scuro else
             ['#C03A20', '#0F7A6A', '#A35F00', '#2B59E8', '#6A45D0', '#0B7A80'])  # sigillo, bene, avviso, luce, viola, mare
    out = [t['inchiostro'] if not scuro else hx('#05070A')]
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
        carta, ink, seal = map(hx, V1[n])
        tono = lambda t: tuple((a * (255 - t) + b * t) // 255 for a, b in zip(carta, ink))
        rgy = ('#E07A63', '#E6B85C', '#7DB383') if n == 'notte' else ('#C8553D', '#D9A441', '#5E9B62')
        out[n] = {'text2': round(cr(tono(165), carta), 2), 'text3': round(cr(tono(105), carta), 2), 'seal': round(cr(seal, carta), 2),
                  'red': round(cr(hx(rgy[0]), carta), 2), 'yellow': round(cr(hx(rgy[1]), carta), 2), 'green': round(cr(hx(rgy[2]), carta), 2)}
    return out
VECCHI = vecchi()
gba = lambda c: '0x%04X' % ((c[2] >> 3) << 10 | (c[1] >> 3) << 5 | c[0] >> 3)

temi = [{'id': n, 'name': LUCI[n][0]} for n in LUCI]
colori = [{'name': k, 'value': {n: hs(toni[n][k]) for n in LUCI}, 'usage': USO[k]} for k in toni['giorno']]
colori.append({'name': 'accento', 'value': '{accento-luce}', 'usage': "Accento di base, la luce: cobalto di giorno, ciano di sera. Cambia se la persona sceglie un altro accento."})
colori.append({'name': 'su-accento', 'value': '{su-accento-luce}', 'usage': "Testo sopra `accento` (pulsante principale, selezione piena)."})
colori.append({'name': 'fuoco', 'value': '{accento}', 'usage': "Anello del fuoco da tastiera e pad: 2 punti pieni color luce, staccato 2 punti dal controllo; almeno 3:1 su ogni carta."})
colori.append({'name': 'accento-velo', 'value': {n: 'rgba(%d,%d,%d,%s)' % (*toni[n]['accento-luce'], '.16' if n in SCURE else '.12') for n in LUCI}, 'usage': "Fondo morbido della cosa scelta: luogo aperto, linguetta attiva, foglio davanti nelle isole, file scelto, scelta rapida spenta al passaggio."})
colori.append({'name': 'velo', 'value': {n: 'rgba(%d,%d,%d,%s)' % (*toni[n]['inchiostro'], '.10' if n in SCURE else '.06') for n in LUCI}, 'usage': "Passaggio del puntatore su righe e pulsanti quieti."})
colori.append({'name': 'velo-scelta', 'value': {n: 'rgba(%d,%d,%d,%s)' % (*toni[n]['inchiostro'], '.22' if n in SCURE else '.14') for n in LUCI}, 'usage': "Selezione non a fuoco (riga scelta in un elenco che non ha il fuoco)."})
colori.append({'name': 'selezione', 'value': {n: 'rgba(%d,%d,%d,%s)' % (*toni[n]['accento-luce'], '.32' if n in SCURE else '.25') for n in LUCI}, 'usage': "Testo scelto, sotto le parole che restano d'inchiostro: campi, documenti, Terminale, pagine web. Senza fuoco diventa `velo-scelta`."})
colori.append({'name': 'trovato', 'value': {n: 'rgba(%d,%d,%d,%s)' % (*toni[n]['avviso'], '.43') for n in LUCI}, 'usage': "Ogni occorrenza trovata da Cerca; quella dove sei è `avviso` pieno con l'inchiostro sopra."})
# Il vetro dell'Indice aperto: il velo basta anche sullo sfondo peggiore, tutto nero di giorno e tutto bianco di sera.
VELO_VETRO = {n: 1 if n == 'contrasto' else .65 if n in SCURE else .55 for n in LUCI}
colori.append({'name': 'velo-vetro', 'value': {n: 'rgba(%d,%d,%d,%s)' % (*toni[n]['carta'], VELO_VETRO[n]) for n in LUCI}, 'usage': "Il velo di carta sullo sfondo sfocato, quando l'Indice aperto si apre dalle isole trasparenti; ci si scrive solo con `inchiostro`. Col contrasto alto è carta piena."})
for n in LUCI:
    prove.append((n, 'inchiostro', 'velo-vetro', cr(toni[n]['inchiostro'], mix((255, 255, 255) if n in SCURE else (0, 0, 0), toni[n]['carta'], VELO_VETRO[n])), 7.0 if n == 'contrasto' else 4.5, 'testo sul vetro, sullo sfondo peggiore'))
colori.append({'name': 'velo-sotto', 'value': {n: 'rgba(%d,%d,%d,%s)' % ((0, 0, 0, '.6') if n in SCURE else (*toni[n]['inchiostro'], '.28')) for n in LUCI}, 'usage': "Sotto un foglio che sale e chiede tutta l'attenzione (☰ e domande sul telefono). Mai sulla scrivania."})

F = lambda f, s, lh, w=400, **k: dict(name=f, fontSize='%dpx' % s, lineHeight='%dpx' % lh, fontWeight=w, **k)
D = dict(family='titoli', letterSpacing='-0.04em')            # numeri grandi: Inter sottile, stretto
O = dict(letterSpacing='0.12em', textTransform='uppercase')   # occhiello: maiuscolo spaziato, color luce, con la riga
tipo = {
 'fonts': [{'family': 'Inter', 'file': 'fonts/Inter-Variable.ttf', 'weight': '100 900'},
           {'family': 'JetBrains Mono', 'file': 'fonts/JetBrainsMono-Regular.ttf', 'weight': '400'},
           {'family': 'Source Serif 4', 'file': 'fonts/SourceSerif4-Regular.ttf', 'weight': '400'}],
 'families': {'titoli': '"Inter", "Noto Sans", system-ui, sans-serif',
              'testo': '"Inter", "Noto Sans", system-ui, sans-serif',
              'codice': '"JetBrains Mono", "Noto Sans Mono", ui-monospace, monospace',
              'lettura': '"Source Serif 4", "Noto Serif", Georgia, serif'},
 'groups': [
  {'name': 'Scrivania', 'family': 'testo', 'styles': [
    F('scr-display', 44, 44, 200, **D, usage="Ora e numeri grandi: ritaglio dell'ora, Foglio del giorno, batteria.", sample='17:16'),
    F('scr-titolo-1', 26, 32, 600, family='titoli', usage="Titolo di una pagina (pannello delle Impostazioni, primo avvio).", sample='Aspetto'),
    F('scr-titolo-2', 19, 26, 600, family='titoli', usage="Titolo di sezione dentro un foglio.", sample='Luce e colore'),
    F('scr-titolo-3', 15, 20, 600, family='titoli', usage="Titolo di un gruppo dentro il contenuto, titoli dei biglietti. Il nome del foglio nell'intestazione è testo forte (13/600).", sample='Luce e colore'),
    F('scr-testo', 13, 20, usage="Testo dell'interfaccia: voci, etichette, elenchi.", sample='Sposta nel Cestino'),
    F('scr-testo-forte', 13, 20, 600, usage="Una sola cosa per gruppo: «Apri» in cima al menu, il nome scelto.", sample='Apri'),
    F('scr-nota', 11, 16, usage="Metadati, tasti, didascalie, riga in fondo.", sample='Ctrl C · Modifica'),
    F('scr-occhiello', 11, 16, 600, **O, usage="Occhiello sopra un gruppo, un ritaglio o una barra laterale: color luce, con la riga sotto.", sample='Oggi'),
    F('scr-codice', 13, 20, family='codice', usage="Terminale, Testo per il codice, percorsi.", sample='~/Documenti/Leggimi.txt')]},
  {'name': 'Telefono e tablet', 'family': 'testo', 'styles': [
    F('tel-display', 104, 100, 200, **D, usage="L'ora grande dell'Inizio, sul cielo.", sample='17:16'),
    F('tel-titolo-1', 30, 36, 600, family='titoli', usage="Titolo grande dell'app in cima al foglio.", sample='Contatti'),
    F('tel-titolo-2', 20, 26, 600, family='titoli', usage="Titolo di sezione e dei ritagli.", sample='Anna Bianchi'),
    F('tel-testo', 16, 22, usage="Testo delle righe, dei fumetti e dei pulsanti.", sample='Chiama'),
    F('tel-nota', 13, 18, usage="Seconda riga, metadati.", sample='339 123 4567'),
    F('tel-occhiello', 11, 16, 600, **O, usage="Occhiello dei ritagli e dei gruppi.", sample='Musica')]},
  {'name': 'Tastierino', 'family': 'testo', 'styles': [
    F('tas-ora', 48, 48, 300, **D, usage="Ora dello standby a 240×320 (300: più sottile non regge i pixel).", sample='10:30'),
    F('tas-titolo', 15, 18, 600, family='titoli', usage="Titolo della schermata.", sample='Messaggi'),
    F('tas-testo', 13, 16, usage="Righe e tasti funzione.", sample='Indietro'),
    F('tas-nota', 11, 14, usage="Seconda riga e barra di stato.", sample='Anna · 18:00')]},
  {'name': 'TV e console', 'family': 'testo', 'styles': [
    F('tv-display', 96, 96, 200, **D, usage="Ora e numeri a tre metri.", sample='21:30'),
    F('tv-titolo-1', 36, 44, 600, family='titoli', usage="Titolo a tre metri (base 960×540).", sample='Giochi'),
    F('tv-titolo-2', 28, 34, 600, family='titoli', usage="Sezione.", sample='Recenti'),
    F('tv-testo', 20, 28, usage="Voci col fuoco.", sample='Riprendi'),
    F('tv-nota', 16, 22, usage="Riga dei tasti del pad.", sample='A Scegli · B Indietro')]},
  {'name': 'Lettura', 'family': 'lettura', 'styles': [
    F('let-testo', 17, 28, usage="Solo dentro i documenti (Documenti, Anteprima, Dizionario): le grazie per leggere a lungo, mai nell'interfaccia.", sample='Vecchio stagno, una rana salta dentro')]},
 ]}
def lista(pref, d, uso): return [{'name': pref + k, 'value': v, 'usage': uso[k] if isinstance(uso, dict) else uso} for k, v in d.items()]
tokens = {
 'name': 'HaikuOS · Carta e luce', 'version': 2,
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
   {'name': 'angolo-3', 'value': '3px', 'usage': 'Tastierino, tasti disegnati, caselle da spuntare, celle scelte.'},
   {'name': 'angolo-6', 'value': '6px', 'usage': "L'angolo del fumetto verso chi parla. I controlli non lo usano più: sono capsule (Ivan, 21/12/2026)."},
   {'name': 'angolo-8', 'value': '8px', 'usage': "Riquadri dentro un'isola o nel contenuto (14 meno 6): file scelti nella griglia, anteprime, campi su più righe, righe a due righe scelte."},
   {'name': 'angolo-10', 'value': '10px', 'usage': 'Vecchio angolo di menu, domande e Indice, ora 14: resta solo per le vecchie tavole delle app.'},
   {'name': 'angolo-14', 'value': '14px', 'usage': 'Contenitori dentro o sopra il foglio (20 meno 6): isole della barra laterale e dell\'ispettore, menu, domande, Indice, biglietti, ritagli, carte del telefono e fogli che salgono dal basso.'},
   {'name': 'angolo-18', 'value': '18px', 'usage': "Fumetti dei messaggi (l'angolo verso chi parla resta 6)."},
   {'name': 'angolo-20', 'value': '20px', 'usage': "Il foglio sulla scrivania e sul tablet: concentrico al primo dei tre cerchi (centro a 20 dall'angolo, 10 di carta intorno)."},
   {'name': 'angolo-34', 'value': '34px', 'usage': 'Le Regolazioni: 12 di margine più 22 dei cerchi da 44, concentrico.'},
   {'name': 'angolo-tessera', 'value': '26%', 'usage': 'Tessera delle app.'},
   {'name': 'angolo-pillola', 'value': '999px', 'usage': 'Tutto ciò che sta su una riga (Ivan, 21/12/2026): pulsanti, campi a una riga, Cerca, segmenti (dentro una capsula concentrica), voci di menu e righe scelte, cartellini, etichette, interruttori, isole della barra in alto e in basso.'},
   {'name': 'angolo-tondo', 'value': '50%', 'usage': "I tre comandi del foglio, i tasti tondi dell'intestazione, Invia, avatar e punti."}]},
 'shadow': {'tokens': [
   {'name': 'alone-foglio', 'value': {n: '0 24px 48px -24px rgba(0,0,0,.9)' if n in SCURE else '0 18px 40px -18px rgba(%d,%d,%d,.42)' % toni[n]['alone'] for n in LUCI}, 'usage': "Il foglio, la domanda e l'Indice: ombra presa dall'ora di giorno, nera di sera."},
   {'name': 'alone-menu', 'value': {n: '0 12px 28px -10px rgba(0,0,0,.85)' if n in SCURE else '0 10px 24px -8px rgba(%d,%d,%d,.32)' % toni[n]['alone'] for n in LUCI}, 'usage': 'Menu, cartellini, biglietti e Cerca.'},
   {'name': 'alone-tessera', 'value': {n: '0 2px 6px -2px rgba(0,0,0,.6)' if n in SCURE else '0 2px 6px -2px rgba(%d,%d,%d,.3)' % toni[n]['alone'] for n in LUCI}, 'usage': 'Tessere delle app e ritagli posati sul tavolo.'},
   {'name': 'bagliore', 'value': {n: '0 0 0 2px #%02X%02X%02X' % toni[n]['accento-luce'] if n == 'contrasto' else ('0 0 0 1px #%02X%02X%02X, 0 0 16px rgba(%d,%d,%d,.45)' if n in SCURE else '0 0 0 1px rgba(%d,%d,%d,.55), 0 0 0 4px rgba(%d,%d,%d,.14)') % (toni[n]['accento-luce'] * 2) for n in LUCI}, 'usage': "Il foglio davanti: un filo color luce, che di sera si accende in un bagliore. Uno solo per schermo."}]},
 'durata': {'note': "Il movimento è quasi fermo: niente rimbalzi; con «Riduci il movimento» tutto vale 0.", 'tokens': [
   {'name': 'durata-passaggio', 'value': '80ms', 'usage': 'Velo al passaggio del puntatore.'},
   {'name': 'durata-posa', 'value': '120ms', 'usage': 'Il foglio si posa (apertura, chiusura, riduzione).'},
   {'name': 'durata-foglio', 'value': '200ms', 'usage': "Fogli che salgono: Indice, menu del telefono, biglietti; l'isola dell'app che si allunga; le Regolazioni che scendono."},
   {'name': 'durata-pagina', 'value': '420ms', 'usage': "L'Indice aperto: le tre isole crescono e si saldano in una pagina; per chiudersi 300 ms."},
   {'name': 'durata-comandi', 'value': '150ms', 'usage': "I tre cerchi al passaggio: il colore si fa più profondo e il segno si muove, avanti e indietro."},
   {'name': 'durata-luce', 'value': '180s', 'usage': "Dissolvenza tra due luci dell'ora."},
   {'name': 'durata-eco', 'value': '3s', 'usage': "Eco del verbo nella riga in fondo."},
   {'name': 'durata-annulla', 'value': '8s', 'usage': "Biglietto «Annulla» dopo chiusura o cestino."},
   {'name': 'durata-biglietto', 'value': '6s', 'usage': "Un biglietto che non chiede niente passa nel Diario."},
   {'name': 'durata-tenere', 'value': '400ms', 'usage': "Tenere premuto: sigillo, Conferma, tocco lungo."}]},
 'misura': {'note': 'Misure dei pezzi per forma, in punti.', 'tokens': [
   {'name': 'misura-riga', 'value': '32px', 'usage': 'Riga di elenco e voce di menu sulla scrivania (`stile::riga`: 30 più 2 tra le righe).'},
   {'name': 'misura-riga-tocco', 'value': '44px', 'usage': 'Riga e bersaglio minimo col dito (WCAG 2.5.5).'},
   {'name': 'misura-riga-tasti', 'value': '22px', 'usage': 'Riga del tastierino 240×320.'},
   {'name': 'misura-riga-tv', 'value': '48px', 'usage': 'Riga col fuoco sulla TV.'},
   {'name': 'misura-intestazione', 'value': '40px', 'usage': "Intestazione del foglio sulla scrivania: i tre cerchi da 20 ne sono la metà (44 col tocco)."},
   {'name': 'misura-comando', 'value': '20px', 'usage': "I tre cerchi del foglio, a passo 25; il primo ha il centro a 20 punti dall'angolo."},
   {'name': 'misura-barra', 'value': '30px', 'usage': 'Barra del sistema in alto (isole alte 26, a 2 punti dal bordo) e riga in fondo.'},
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
            (' letter-spacing: %s;' % s['letterSpacing'] if 'letterSpacing' in s else '') + (' text-transform: uppercase;' if 'textTransform' in s else '')))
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
