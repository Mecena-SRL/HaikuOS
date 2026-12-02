# Logo di HaikuOS

![Tavola del logo](logo-tavola.png)

**Idea.** Un haiku sono tre versi di cinque, sette e cinque sillabe. Il logo li mostra come
tre righe allineate a sinistra, lunghe 5-7-5, come su un foglio. Il cerchio rosso è il sole
e insieme il sigillo dell'autore (il timbro che chiude una poesia giapponese).

**Perché cambiarlo.** Il logo precedente (`logo-precedente.svg`: girandola su doppio cerchio)
era ricco di dettagli che sotto i 32 px diventavano una macchia, e non raccontava il nome.
Il nuovo è fatto di quattro forme piene: si legge a 16 px nella barra dei menu e a 512 px
nella schermata di avvio, e si disegna a vettori senza file (`desk/src/icons.rs`, `draw_logo`).

**Colori** (palette storica del progetto, invariata):

| Ruolo | Colore |
|---|---|
| Fondo, alto | `#1B2A4A` |
| Fondo, basso | `#34507F` |
| Primi due versi | `#F4EFE6` |
| Terzo verso | `#F2CC8F` |
| Sigillo | `#E07A5F` |

**File.** `logo.svg` (a colori), `logo-mono.svg` (una tinta, `currentColor`),
`logo-tavola.png` (generata da `cargo run --release --example logo -- docs/brand/logo-tavola.png` in `desk/`).

**Da verificare:** leggibilità a 16 px su schermi reali; confronto con altri marchi registrati
prima di un uso pubblico.
