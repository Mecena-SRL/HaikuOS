# Carta: cosa c'è, cosa manca, cosa non facciamo

Confronto con LibreOffice Writer, Word e Pages (28/12/2026). Codice: `apps/cartacore` (cuore),
`desk/src/apps/documents.rs` (finestra), `carattere.rs`, `elenchi.rs`, `figure.rs`, `tabelle.rs`, `rimandi.rs` (Word e Writer).

## C'è
- Testo: grassetto, corsivo, sottolineato, barrato, colore, tre famiglie di caratteri più quelle installate da Caratteri (anche nel PDF), grandezze 8–72 pt.
- Paragrafi: titoli 1–3, allineamento, interlinea 1 / 1,15 / 1,5 / 2, elenchi puntati e numerati a livelli.
- Pagina: A4 verticale o orizzontale, tre margini, o testo che scorre, interruzioni di pagina e sezione, intestazione, piè, numeri di pagina, zoom.
- Dentro il testo: immagini (scelta, ridimensionamento), tabelle, grafici che seguono la tabella sopra.
- Rimandi: collegamenti (Ctrl K), note a piè di pagina (Ctrl Alt F), sommario dai titoli con le pagine.
- Lavoro: cerca e sostituisci, correttore, commenti, struttura dei titoli, conteggio parole, salvataggio continuo.
- Uscita: stampa, PDF uguale alla pagina, apertura ed esportazione docx e odt.

## Manca (in ordine di utilità)
1. Apice e pedice, evidenziatore.
2. Celle unite e larghezza delle colonne (colonne tutte uguali).

## Limiti di quel che c'è
- Intestazione e piè: una riga, uguale su tutte le pagine.
- Caratteri: un file Word con altri caratteri usa il più simile dei tre. Un carattere installato resta nel documento di Carta e nel PDF, ma esportando in Word o Writer torna quello normale.
- Il grafico si ridisegna quando il cursore esce dalla tabella. In Word e Writer arriva come immagine.
- Note: testo semplice di una riga o più, senza grassetto. Collegamenti: si aprono dal menu.
- Le immagini stanno nella riga, il testo non ci gira intorno. Circa venti foto per documento (4 MB).
- La stampa non è stata provata su una stampante vera; impagina a modo suo, il PDF no.
- Il PDF ha solo le lettere latine e non i commenti.

## Non facciamo (per ora, di proposito)
- Revisioni (registra modifiche): i file si aprono con le modifiche già accettate.
- Colonne, caselle di testo libere, forme: per i fogli impaginati c'è Scena.
- Stampa unione, macro, formule nelle tabelle: per i conti c'è Griglia.
