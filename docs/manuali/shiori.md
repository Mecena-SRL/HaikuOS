# Shiori (栞) — libri e documenti

## Nella scrivania
Si apre con un `.md`, `.pdf` o `.epub` (esempio: `Documenti/Il quaderno.md`); dal dock
mostra lo **scaffale** dei libri trovati nella cartella Inizio.
- Colonna di lettura su carta chiara (scura col tema scuro), a capo sulle parole, titoli
  Markdown (`#`, `##`) in grassetto, pagine sull'altezza della finestra, «n / totale».
- **→, Spazio, PgDn** o clic sulla metà destra: avanti. **←, PgUp** o metà sinistra: indietro.
- **B**: mette o toglie il segnalibro (nastro rosso in alto).

## Per gli agenti (MCP)
| Strumento | Cosa fa |
|---|---|
| `shiori_add {path, title?}` | mette il libro sullo scaffale (titolo dal primo `#`) |
| `shiori_read {path, page?}` | legge una pagina di 30 righe e la ricorda |
| `shiori_mark {path, page?}` | mette/toglie un segnalibro |
| `shiori_show` | lo scaffale con pagine e segnalibri |

## Cosa manca
PDF ed EPUB non si leggono ancora (mostra un avviso). Pagina e segnalibri della finestra
non si salvano tra un'apertura e l'altra; niente ricerca né note.
