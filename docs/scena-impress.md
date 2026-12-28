# Scena e Impress: l'elenco (28/12/2026)

Riferimento: LibreOffice Impress, con uno sguardo a Keynote e PowerPoint. Codice `desk/src/apps/scena.rs`, `desk/src/oggetti.rs`, `office/src/{slides,odp}.rs`.

## C'è

- Diapositive: miniature, nuova, duplica, elimina, sposta (anche trascinando), ordine a griglia, taglia, copia e incolla, annulla, salvataggio continuo in `.pptx`.
- Copertina e «titolo più punti», scritti sul posto; tre modelli oltre al foglio vuoto; colore della presentazione.
- Immagini, rettangoli, angoli tondi, ellissi, linee, frecce, caselle di testo: sposta, ridimensiona, davanti e dietro, colore, tastiera.
- Stile del testo: grassetto, corsivo e sottolineato per parola; grandezza, allineamento e carattere installato per casella. Restano nel `.pptx`.
- Tabelle: celle scritte sul posto, righe e colonne da aggiungere o togliere; vere anche in PowerPoint, lette anche da `.odp`.
- Grafici a colonne, barre, linee, torta (modulo comune `haiku-grafici`), veri anche in PowerPoint e LibreOffice.
- Presentazione a tutto schermo, da qui o dall'inizio, nero e bianco, salto col numero; passaggi dissolvenza, spinta, tendina.
- Note di chi parla, vista con prossima diapositiva e tempo (secondo schermo o prova), commenti a margine.
- File: apre `.pptx` (anche altrui: caselle, forme coi colori del tema, immagini, tabelle, grafici) e `.odp`; l'originale altrui non si tocca.
- PDF come si vede, anche con le note.

## Manca

L'elenco è chiuso (28/12/2026, provato nel sistema avviato): queste restano fuori finché non servono davvero.

| Cosa | Perché ancora no |
|---|---|
| Scegliere e allineare più oggetti insieme | oggi le guide al centro coprono il caso comune |
| Trascinare un'immagine da File sulla diapositiva | c'è «Immagine…» |
| Sfondo diverso dalla carta, numeri di diapositiva | scelta d'aspetto: la carta è fissa (Carta e luce) |
| Nei grafici: più serie | una serie basta per l'uso comune; dai file altrui si legge la prima |

## Scelto di no

- Animazioni dei singoli oggetti, transizioni 3D, effetti (WordArt, ombre, sfumature): pesano su macchine lente e servono di rado.
- Audio e video nelle diapositive, registrazione della presentazione: spetta a Moviola.
- Diapositive maestre e temi da modificare, macro: complessità da programma d'ufficio grande.
- Scrivere `.odp`: LibreOffice apre il `.pptx`.
- Collaborazione in diretta e telecomando dal telefono: aspettano il sistema di rete comune.
