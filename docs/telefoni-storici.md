# Home e menu dei telefoni storici

Ivan (17/12/2026): mostrare schermata di inizio e menu dei telefoni pre-iPhone e di poco dopo (Motorola
RAZR, Nokia, Siemens, Alcatel, BlackBerry...) per decidere come fare la home e il menu del
[telefono a tasti](tastierino.md).

**Nota:** le immagini sono ricostruzioni stilizzate fatte a mano dalla memoria (proporzioni, struttura,
colori tipici), non schermate ufficiali e senza loghi. Servono a confrontare le *strutture*.

| | |
| --- | --- |
| [Nokia 3310, S40, S60](../design/screens/telefoni-storici/1-nokia.png) | ![Nokia](../design/screens/telefoni-storici/1-nokia.png) |
| [Siemens, Motorola, Alcatel, Sony Ericsson](../design/screens/telefoni-storici/2-siemens-motorola-alcatel-sony-ericsson.png) | ![Europa](../design/screens/telefoni-storici/2-siemens-motorola-alcatel-sony-ericsson.png) |
| [BlackBerry, Palm, Windows Mobile](../design/screens/telefoni-storici/3-blackberry-palm-windows-mobile.png) | ![Smartphone](../design/screens/telefoni-storici/3-blackberry-palm-windows-mobile.png) |
| [iPhone OS 1, Android 1.0, Windows Phone 7, webOS](../design/screens/telefoni-storici/4-dopo-iphone.png) | ![Dopo l'iPhone](../design/screens/telefoni-storici/4-dopo-iphone.png) |

## Quattro tipi di home

1. **Standby** (Nokia, Siemens, Motorola, Alcatel, SE): sfondo, ora grande, nome dell'operatore, due tasti
   funzione. Un solo scopo: guardare l'ora e partire con due tocchi. È la nostra home di adesso.
2. **Standby attivo** (Nokia S60, poi Android): come lo standby ma con una **riga di scorciatoie** e
   avvisi (non letti, prossimo appuntamento) sotto l'ora.
3. **Icone sullo sfondo** (BlackBerry, iPhone, Palm): la home è già il menu; il tasto Menu apre una lista
   di comandi.
4. **Oggi** (Windows Mobile, Windows Phone): un elenco di tessere vive (messaggi, calendario, attività).

## Cinque tipi di menu

1. **Elenco numerato** (3310): una colonna, cifre = scorciatoie.
2. **Griglia 3×4 con nome in alto** (Nokia S40/S60, Alcatel): 12 voci in una schermata, la scelta è una cornice.
3. **Griglia 3×3 grande con alone e nome sotto** (Motorola, Siemens): 9 voci, icone grandi, pochi errori.
4. **Elenco con icone** (Windows Mobile Start, Windows Phone): lungo, preciso, adatto alla scrittura veloce.
5. **Pagine di icone con cassetto** (Palm, iPhone, Android, webOS): serve scorrere con il dito.

## Cosa prendere per HaikuOS

- Da **Nokia S40/S60**: la griglia 3×4 con nome e la riga di scorciatoie nello standby (è già il
  nostro menu a icone, a 12 voci).
- Da **Motorola e Siemens**: icone più grandi e un alone sulla voce scelta quando le voci sono 9 o meno.
- Dal **3310**: le cifre aprono la voce (già fatto), l'elenco numerato (già fatto).
- Dal **BlackBerry**: il tasto Menu apre una lista dei comandi dell'oggetto, su qualunque schermata
  (da noi: tasto funzione sinistro nelle app).
- Da **Windows Mobile/Phone**: avvisi e prossimo appuntamento visibili nello standby, senza aprire app.
- Non prendiamo: pagine di icone da scorrere col dito, cassetti nascosti, sfondi con icone sopra
  (coprono la carta e la luce).

## Proposta per la home

Tre stili a scelta, come per il menu, di base **Standby attivo**: ora grande, riga con fino a 4
scorciatoie (Messaggi, Telefono, Rubrica, un'app scelta), sotto una riga di stato («2 messaggi · Prossimo:
Anna 18:00»), tasti funzione Menu e Rubrica. Altri due: **Standby** (solo ora) e **Oggi** (elenco di
tessere). Da fare nel codice (`paint_tinizio`, `Config::home_tasti`).
