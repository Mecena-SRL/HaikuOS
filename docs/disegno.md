# Disegno: il motore 2D

Tutto ciò che si vede, scrivania e app, passa da `hdraw/`: un crate puro (`no_std` + alloc), solo interi, gli stessi pixel su ogni processore.

## Come funziona

1. **L'elenco.** Chi disegna (`desk::paint::Painter`) non tocca i pixel: ogni primitiva diventa una voce (`Cosa`) di una `Lista`. Le app
   non dichiarano che cosa è cambiato, disegnano sempre tutto da capo.
2. **Le impronte.** Lo schermo è diviso in tessere da 64 pixel. Ogni voce lascia un numero in quelle che tocca; chi ne copre una per intero la
   fa ricominciare, perché ciò che sta sotto non conta più. Una tessera col numero di prima ha i pixel di prima.
3. **I pixel** (`Lista::dipingi`). Le tessere diverse si dipingono a fasce di 64 righe, che i processori si dividono (`hvideo::Team`); ognuna
   comincia dall'ultima voce che la copre.
4. **Il vetro** guarda ciò che ha sotto. Se è uguale a prima si riusa la sfocatura; se no si dipinge fin lì, si sfoca e si va avanti.

| Pezzo | Cosa fa |
|---|---|
| `lista.rs` | L'elenco, le impronte, che cosa ridipingere e chi lo fa. |
| `tela.rs` | Le voci (`Cosa`) e i loro pixel dentro un ritaglio (`Tela::disegna`). |
| `dove.rs` | `Dove`: lo stesso disegno in un elenco o subito nei pixel (icone, copertine, anteprime, terminale). |
| `px.rs` | `Bitmap` e `Px`, pixel condivisi con una versione: un'immagine che nessuno cambia non si copia e non si rilegge. |
| `geom.rs`, `raster.rs` | Rettangoli, colori, maschere, curve. |

Una voce nuova dice in `Cosa` quattro cose: dove può toccare (`area`, `tocca`), dove copre (`copre`), che cosa decide i suoi pixel
(`impronta`), e come si dipinge (`Tela::disegna`).

## Regole per chi disegna

- Si disegna solo con `Painter`. Chi ha bisogno di ciò che c'è già sotto usa `frost` e `sfoca` (vetro), `luce` (quanto è chiaro), `prendi` e
  `rendi` (angoli tondi di un foglio): i pixel non si possono leggere, quando si scrive l'elenco non ci sono ancora.
- Prima di un ciclo sui pixel di una `Bitmap`: `let px = &mut b.px[..];`. Scrivere `b.px[i]` nel ciclo controlla a ogni pixel se qualcun altro li tiene.
- Due impronte non si combinano mai con uno XOR: due voci uguali si annullano, e la tessera resta vecchia. Si usa `trita`, che conta l'ordine.
- Il pittore disegna un foglio dopo l'altro: un'app può cambiare il proprio stato mentre si disegna, e la scrivania la riguarda al giro dopo.
- `Desk::frame` vuole lo stesso buffer dell'altra volta: per un altro, o se ci ha disegnato qualcun altro, prima `Desk::invalidate`.

## Quanto costa

Millisecondi per fotogramma (mediana) su un Xeon a 2,1 GHz. «Prima» è il disegno in due passate della #1160.

| | 1280×800 prima | 1 processore | 4 | 2560×1600 prima | 1 processore | 4 |
|---|---|---|---|---|---|---|
| Finestra trascinata | 2,5 | 1,6 | | | | |
| Una lettera in Cerca | 0,7 | 0,4 | 0,4 | 1,4 | 0,7 | 0,8 |
| Aprire una finestra | 5,4 | 4,3 | 2,9 | 16,6 | 13,2 | 7,1 |
| Indice che si apre | 8,6 | 5,3 | 3,7 | 31,1 | 18,6 | 10,3 |
| Passare ai Tavoli | 3,0 | 0,7 | 0,8 | 11,6 | 1,4 | 1,2 |

Nel kernel in QEMU, processore fissato a 250 milioni di istruzioni al secondo (circa una PSP):

| | 1280×800 prima | adesso | 480×272 prima | adesso |
|---|---|---|---|---|
| Finestra trascinata | 38 | 36 | a schermo intero | |
| Puntatore che accende un controllo | 6 | 5 | 2 | 2 |
| Una lettera in Cerca | 18 | 11 | 12 | 5 |

Con quattro processori emulati, trascinare passa da circa 29 a 11 ms. Tutto provato in QEMU, **mai ancora su un PC vero**.

## Come si prova

```sh
cd hdraw && cargo test                      # fotogrammi a caso: dall'elenco e da capo, gli stessi pixel
SEMI=1200 cargo test --release              # molti di più: per chi tocca lista.rs
cd ../desk && cargo test --release          # tests/scena.rs: lo stesso con la scrivania vera
```

## Prossimi passi

- Meno conti per pixel nelle righe (ombre e lettere sono la metà di un trascinamento).
- Aprire e chiudere una finestra spostando la sua fotografia, senza ridisegnarla a ogni passo.
- L'elenco dipinto dalla scheda video: un programma `hgpu` che per ogni tessera esegue le stesse voci, con gli stessi pixel.
