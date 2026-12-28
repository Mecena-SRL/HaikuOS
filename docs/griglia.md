# Griglia: confronto con Calc ed Excel (28/12/2026)

## C'è
- Fogli multipli, annulla, copia/incolla, trova e sostituisci, serie con la maniglia, righe e colonne bloccate, commenti.
- Circa 100 funzioni (nomi italiani e inglesi): somme e conteggi anche con più condizioni, ricerche (CERCA.VERT, CERCA.X, INDICE, CONFRONTA), testo, date e ore, giorni lavorativi, SUBTOTALE.
- Caratteri installati nelle celle (menu Carattere); il nome resta in xlsx e ods.
- Formati numero, grassetto e colori, somma automatica, ordinamento.
- Filtro sulle colonne (Ctrl+Maiusc+L), con ordinamento dal titolo.
- Unisci celle; evidenziazioni pronte (negativi, sopra/sotto la media, doppioni, scala di colori, barre).
- Grafici a colonne, barre, linee e torta (`apps/grafici`, riusabile da Carta e Scena).
- Stampa del foglio aperto per primo (Ctrl+P), A4 a pezzi di colonne, righe filtrate escluse.
- File xlsx (formule, formati, commenti, filtri, unioni, evidenziazioni, grafici), ods e csv. Aperto e controllato con LibreOffice 24.2, non ancora con Excel vero.

## Manca (si farà se serve)
- ods non scrive grafici, filtri, unioni ed evidenziazioni: il foglio si salva in xlsx.
- Stampa: scelta di area, foglio, orientamento e scala; intestazioni ripetute.
- Regole di evidenziazione scritte a mano, menu a tendina nelle celle (convalida dati), nomi alle aree.
- Più di 40 valori nel menu di un filtro (gli altri restano spuntati).
- Il totale progressivo `=SOMMA(D$1:Dn)` su migliaia di righe è lento (quadratico).

## Scelto di non fare
- Tabelle pivot: tanto codice per un uso raro; bastano filtri, SOMMA.PIÙ.SE e grafici.
- Macro e script.
- CASUALE, SCARTO, INDIRETTO: ricalcolano tutto a ogni tocco, pesanti su macchine lente.
