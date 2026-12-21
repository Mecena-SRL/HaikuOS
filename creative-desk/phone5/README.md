# Telefono 5 pollici, verticale: layout

Schermate vettoriali (SVG) e PNG a 480×800, la risoluzione del codice (`apps/phone/src/layout.rs`, profilo `PHONE_PORTRAIT`). Adattate dal PR #424 (1080×1920 e 720×1280, rapporto 9:16): ora 3:5, base 1080×1800 resa in scala 4/9.

| # | Schermata | File |
|---|---|---|
| 1 | Home (app + dock) | 01-home |
| 2 | Telefono (recenti) | 02-telefono |
| 2b | Tastierino | 02b-tastierino |
| 3 | Messaggi, lista | 03-messaggi-lista |
| 4 | Messaggi, chat + tastiera virtuale | 04-messaggi-tastiera |
| 5 | Rubrica | 05-rubrica |
| 6 | Impostazioni | 06-impostazioni |
| 7 | Chiamata in arrivo | 07-chiamata-in-arrivo |

I file sono in `svg-480x800/` e `png-480x800/`. Anteprima: `overview.png`. Rigenerare: `python3 gen.py .` poi `node render.js svg-480x800 png-480x800 480 800` (serve `playwright`).

## Scala fisica
- 480×800 su 5" (3:5): circa 56 × 94 mm, circa 185 PPI (calcolo, nessuna misura su hardware). Da verificare con lo schermo scelto.

## Scelte
- Riuso delle app esistenti: Telefono, Messaggi, Rubrica (`phone-preview`), Impostazioni, File, Terminale (`check-app-sistema`). Nessuna app nuova.
- Colori dai preview esistenti: sfondo `#1b1f2a`, pannello `#2e3545`, attivo `#3a5a8c`, chiama `#3ddc84`, badge `#ff8c42`.
- Contrasto (calcolato WCAG): testo su pannello 11,1:1. Testo secondario 5,8:1 (sopra 4,5:1, risolve il problema 1,33:1 di FILE nel report). "Chiama" con testo scuro 10,0:1.
- Tab bar a 3 voci, come `layout::tab_bar` (64 px a 480×800 contro 89 px qui: da allineare).

## Da verificare
- Tasti tastiera: circa 41 px ≈ 4,8 mm di larghezza, sotto il minimo di 9 mm per il tocco; i tasti del tastierino numerico sono invece grandi. Servono digitazione a scorrimento o barra predittiva. **Da verificare** su hardware.
- Icone home: segnaposto a lettera, da disegnare.
- Dati di esempio (numeri, nomi, "Ci vediamo alle 18") sono fittizi.
- Nessuna prova su telefono reale né in QEMU.

## Revisione 2: app telefono, messaggi, rubrica
Stile ricavato dalle app esistenti, da completare in un design system vero.
- Titoli grandi (84 px, grassetto), ricerca in pillola, card a 40 px di raggio.
- Tasti del tastierino circolari (168 px), con lettere sotto i numeri. Chiama verde con simbolo scuro.
- Barra in basso con icone geometriche; tab attiva con pillola `#2c3d62`.
- Messaggi: avatar con iniziali, ora, pallino non letto, bolle con orario e spunte.
- Rubrica: avatar a colori per contatto, pulsante "+", ricerca.
- Griglia 8 px, margine laterale 40 px. Home e impostazioni invariati.
- Icone: il simbolo del telefono dipende dal font di sistema. **Da verificare**.

## Revisione 3
- Icone vettoriali (SVG, griglia 24 px) per app, tab, impostazioni e tastiera. Niente più lettere segnaposto.
- Barra di stato 88 px con ora, segnale, Wi-Fi e batteria sulla stessa linea.
- Margine 48 px, titoli 88 px, tab bar 200 px. Proporzioni ricalcolate sul 1080×1800 (480×800).
- Telefono: tastierino circolare 192 px, chiama verde con icona.
- Messaggi: filtri (Tutti, Non letti, Gruppi), ricerca, avatar con iniziali, ora, pallino non letto.
- Rubrica: indice alfabetico laterale, ricerca, pulsante "+".
- Riferimenti: Material 3 Expressive (Google Messages), One UI (Samsung), iOS 26 (Apple). Ricerca solo su 3 fonti, non sui 15 brand. **Da completare**.
- Gli SVG sono la fonte; i PNG sono il render. Il desktop nel progetto è solo PNG (nessun sorgente vettoriale nel repo).

## Revisione 4
- Barra in basso a pillola flottante, cerchio sulla voce attiva (One UI 8.5, iOS 26). Le voci inattive non hanno etichetta: **da verificare** la leggibilità.
- Ricerca dei brand: vedi `RICERCA.md`.

## Revisione 5
- Telefono: preferiti in cima, cronologia unica (in arrivo, in uscita, persi), tastierino a pulsante sotto (`02b-tastierino`).
- Chiamata in arrivo (`07`): slider rispondi/rifiuta, messaggio e promemoria.
- Fonti letterali: Google (preferiti, cronologia, slider) e Apple (cronologia unica). Huawei, Vivo, OnePlus, Fairphone, Sony, HMD: pagine senza dati su telefono, messaggi o rubrica (vedi RICERCA.md).
