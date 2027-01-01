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
5. **Lo schermo** (`Desk::frame`). Si dipinge subito nel buffer da mostrare, senza una copia in mezzo: il puntatore si posa per ultimo, e i pixel che
   aveva sotto si rimettono al fotogramma dopo. Tornano le zone cambiate, e solo quelle vanno allo schermo.

| Pezzo | Cosa fa |
|---|---|
| `lista.rs` | L'elenco, le impronte, che cosa ridipingere e chi lo fa. |
| `tela.rs` | Le voci (`Cosa`) e i loro pixel dentro un ritaglio (`Tela::disegna`); gli angoli e le ombre già calcolati (`Angoli`). |
| `riga.rs` | I conti di una riga di pixel: riempire, tingere, posare, stirare. |
| `dove.rs` | `Dove`: lo stesso disegno in un elenco o subito nei pixel (icone, copertine, anteprime, terminale). |
| `film.rs` | `Film`, il fotogramma di un filmato com'esce dal decoder (YUV 4:2:0): misura e colori li fa chi dipinge. |
| `px.rs` | `Bitmap` e `Px`, pixel condivisi con una versione: un'immagine che nessuno cambia non si copia e non si rilegge. |
| `geom.rs`, `raster.rs` | Rettangoli, colori, maschere, curve. |
| `scheda.rs`, `programmi.rs` | Lo stesso elenco dipinto da una scheda video, e i programmi con cui lo fa. |
| `gara.rs` | La gara fra processore e scheda: stessi pixel? chi ci mette meno? |

Una voce nuova dice in `Cosa` quattro cose: dove può toccare (`area`, `tocca`), dove copre (`copre`), che cosa decide i suoi pixel
(`impronta`), e come si dipinge (`Tela::disegna`). Per la scheda video: il suo comando (`Scheda::comando`) e i suoi pixel (`programmi::dipingi`).

## Le righe

- **Una formula sola** per ogni mescolanza: `(sotto·(256 − a) + sopra·a + 128) / 256`, con l'opacità da 0 a 256 (`geom::{parti, verso, over}`). Il
  niente non tocca e il tutto copre senza casi a parte, e il resto si arrotonda al più vicino.
- **I vettori** (`hvideo::V`, SSE2 e NEON) fanno quattro pixel per giro; senza, si va un pixel per volta. I bit sono gli stessi: lo prova
  `riga::tests`. Sono scritti a mano perché il kernel si compila per lo spazio (`opt-level = "s"`), e lì il compilatore non ne mette nemmeno
  in un riempimento.
- **Le forme si calcolano una volta** (`Angoli`): un angolo tondo o un'ombra dipendono solo da raggio e spessore. Le righe fra un angolo e
  l'altro sono tutte uguali, e si danno in un colpo solo.

## L'elenco su una scheda video

`Lista::dipingi_su` al posto di `Lista::dipingi`: le stesse tessere e gli stessi pixel, ma li fa e li tiene la scheda (`Scheda`), con programmi
scritti nella nostra lingua ([gpu-api.md](gpu-api.md)). Va su ogni scheda con un driver dietro `hgpu::hal`, e anche sul processore.

- **A ogni fotogramma** alla scheda vanno solo i comandi che servono alle tessere cambiate, sedici parole una forma e cinque una lettera, e per
  ogni tessera l'elenco di chi la tocca.
- **Una volta sola** le maschere delle lettere, gli angoli (ognuno si ricorda dov'è sulla scheda: `Casella`) e le immagini, che si riconoscono dalla
  versione di `Px`. Quando la memoria delle immagini è piena esce quella che non serve da più tempo.
- **Sulla scheda** un blocco di 64 fili fa 8×8 pixel. Prima i fili si dividono le voci e segnano quelle che toccano il blocco, quelle che lo
  riempiono tutto e l'ultima che lo copre. Poi ogni filo comincia dal colore di quella e passa in ordine, sul suo pixel, solo le altre.
- **Una tessera coperta da una voce sola** (lo sfondo, il foglio di una finestra) la fa un programma a parte, di poche righe.
- **Un filmato** (`Cosa::Film`) sale alla scheda com'è, un byte e mezzo per pixel suo: ingrandirlo, rimpicciolirlo e farne i colori tocca a
  `programmi::film`, con gli stessi pesi e gli stessi conti del processore (`hvideo::color::Pieghe`), quindi gli stessi bit. Le tessere tutte
  sue le fa un programma a parte. I pesi si rifanno solo quando la finestra cambia misura.
- **Il vetro** si sfoca lì, da ciò che ha appena dipinto. `Scheda::consegna`, da chiamare prima del prossimo elenco, ne riporta le celle in RAM: un
  vetro che non cambia non si rifà, e il processore può subentrare in ogni momento.
- **Gli stessi bit** perché i conti sono interi. La distanza da un segmento (`Asta`) è in virgola mobile, ma solo con somme e prodotti, uguali su
  ogni scheda: niente divisioni, radici o `fmad`.
- **Si danno il cambio** a ogni fotogramma. La scheda copia nel buffer del processore le zone cambiate; le tessere che dipinge lui le mancano, e la
  volta dopo le rifà insieme alle cambiate. Nessuno dei due ricomincia da capo.
- **Se non va** (memoria finita, scheda persa) `dipingi_su` dà un errore e l'elenco resta: lo dipinge il processore, tutto da capo.

All'avvio (`hdraw::Pittore`: le schede gliele dà il sistema col tratto `Schede`, nel kernel `x86/kernel/src/desk.rs`) ogni scheda fa una **gara** col
processore: lo stesso foglio di prova, con un po' di tutto, prima quattro tessere e poi tutte. Se sbaglia anche un pixel solo non dipinge mai; se no
resta la più svelta, e si sa da quante tessere in su conviene lei. Poi a ogni fotogramma dipinge chi ci mette meno: di solito il processore per una lettera, la scheda per una finestra che si muove.

## Regole per chi disegna

- Si disegna solo con `Painter`. Chi ha bisogno di ciò che c'è già sotto usa `frost` e `sfoca` (vetro), `luce` (quanto è chiaro), `prendi` e
  `rendi` (angoli tondi di un foglio): i pixel non si possono leggere, quando si scrive l'elenco non ci sono ancora.
- Prima di un ciclo sui pixel di una `Bitmap`: `let px = &mut b.px[..];`. Scrivere `b.px[i]` nel ciclo controlla a ogni pixel se qualcun altro li tiene.
- Due impronte non si combinano mai con uno XOR: due voci uguali si annullano, e la tessera resta vecchia. Si usa `trita`, che conta l'ordine.
- Il pittore disegna un foglio dopo l'altro: un'app può cambiare il proprio stato mentre si disegna, e la scrivania la riguarda al giro dopo.
- `Desk::frame` vuole lo stesso buffer dell'altra volta, che non si veda mentre si dipinge, o uno nuovo a zero. Per un altro ancora, o se ci ha
  disegnato qualcun altro, prima `Desk::invalidate`.
- Per mostrare un pezzo di un'immagine non si copia: `Painter::finestra` la posa dove si vuole e ne fa vedere la parte che cade nel rettangolo.
- Le immagini dei file si chiedono a `Thumbs` (`cx.thumbs`), nella misura in cui si vedono. Il file si legge una volta: le misure piccole, e tutte
  quelle per cui passa un foglio che si apre, si ricavano da una già letta.

## Un foglio che si muove si ridisegna, non si fotografa

Aprendo, chiudendo, nell'Indice e nei Tavoli un foglio si ridisegna intero a ogni misura. Provata anche la strada solita, fotografarlo una volta
e stirare la foto, il 22/12/2026: costa di più, perché stirare tocca ogni pixel mentre l'elenco riempie d'un colpo le parti a tinta unita, e le
parole vengono sfocate. Milioni di istruzioni per fotogramma a 1280×800, dal vivo e con la foto: Calendario 9,9 e 12,2; Posta 9,6 e 10,4;
Griglia 7,3 e 10,2. Una scheda video stira gratis: quando l'elenco lo dipingerà lei si potrà rifare il conto.

## Quanto costa

Milioni di istruzioni per fotogramma a 1280×800, sfondo escluso (`valgrind --tool=callgrind`), prima e dopo le righe a vettori (Foto e Musica:
prima e dopo che le miniature si leggono una volta sola):

| | Prima | Adesso |
|---|---|---|
| Finestra trascinata | 10,4 | 4,9 |
| Aprire una finestra | 17,1 | 10,0 |
| Aprire Foto, undici foto in vista | 84,1 | 22,7 |
| Aprire Musica | 29,9 | 11,6 |
| Indice che si apre | 44,4 | 13,4 |
| Tavoli, il primo | 116,5 | 30,8 |

Millisecondi per fotogramma (mediana) su un Xeon a 2,1 GHz, con 1 processore e con 4:

| | 1280×800, prima | adesso | con 4 | 2560×1600, prima | adesso | con 4 |
|---|---|---|---|---|---|---|
| Finestra trascinata | 1,2 | 0,5 | 0,5 | 2,8 | 1,1 | 1,0 |
| Una lettera nell'Editor | 0,2 | 0,2 | 0,2 | 0,4 | 0,3 | 0,3 |
| Aprire una finestra | 2,4 | 1,2 | 0,8 | 7,2 | 3,0 | 1,4 |
| Indice che si apre | 2,8 | 1,0 | 1,0 | 8,5 | 4,0 | 2,5 |
| Il fotogramma più lento dei Tavoli | 22 | 5 | 3 | 72 | 16 | 9 |

Nel kernel in QEMU, processore fissato a 250 milioni di istruzioni al secondo (circa una PSP), in millisecondi:

| | 1280×800, prima | adesso | 480×272, prima | adesso |
|---|---|---|---|---|
| Finestra trascinata | 36 | 18 | a schermo intero | |
| Puntatore che accende un controllo | 6 | 5 | 2 | 1 |
| Una lettera in Cerca | 12 | 7 | 7 | 4 |

Su una scheda video, operazioni per pixel dipinto a 1280×800, contando anche i fili che aspettano gli altri quindici della loro onda, e fra
parentesi quante leggono o scrivono la memoria. Prima e dopo che ciò che è uguale per tutto un blocco si guarda una volta sola:

| | Prima | Adesso |
|---|---|---|
| Scrivania vuota | 238 (27) | 38 (7) |
| Aprire una finestra | 278 (31) | 90 (13) |
| Finestra trascinata | 334 (37) | 144 (21) |
| Finestra trascinata, con altre due | 433 (46) | 200 (28) |
| Indice | 244 (27) | 72 (10) |

Un fotogramma di un filmato, dai campioni allo schermo, con **un** processore a 2,3 GHz, in millisecondi. Prima l'app faceva i pixel e la
scrivania li stendeva; adesso si fa tutto in una volta, da chi conviene:

| | Prima | Adesso, processore | Scheda, operazioni per pixel |
|---|---|---|---|
| 1920×1080 a grandezza naturale | 3,8 | 2,4 | 202 |
| 1920×1080 in 1280×720 | 3,4 | 3,0 | |
| 1280×720 in 1920×1080 | 4,4 | 4,0 | 607 (ingrandito di un terzo) |

Quando le righe crescono si allarga prima ogni riga del filmato, una volta sola, e poi se ne mescolano due per ogni riga dello schermo
(`Pieghe::lungo`): facendo il contrario ingrandire costava più di prima.

Tutto provato in QEMU, **mai ancora su un PC vero**. A 2,1 GHz con quattro processori ogni fotogramma misurato sta
in 16 ms; a 250 milioni di istruzioni al secondo trascinare a 1280×800 ci sta quasi.

## Come si prova

```sh
cd hdraw && cargo test                      # fotogrammi a caso, dall'elenco e da capo: stessi pixel. Righe con e senza vettori: stessi bit
SEMI=1200 cargo test --release              # molti di più: per chi tocca lista.rs, scheda.rs o programmi.rs (un minuto)
cargo test --release --test conti -- --nocapture   # quanto costa un pixel su una scheda, con un tetto; TRACCIA=1 dice dove
cd ../gpudrv && cargo test scrivania        # le schede finte di ogni driver dipingono un foglio nella loro lingua: stessi pixel
cd ../desk && cargo test --release          # tests/scena.rs: lo stesso con la scrivania vera
```

## Prossimi passi

- **Schede con un calcolatore a parte per ciò che è uguale in tutta l'onda** (AMD, Intel): il ciclo sulle voci potrebbe farlo lui. Manca ai
  traduttori il modo di sapere che è uguale anche dopo che un filo ha lasciato una voce (`hgpu/src/shape.rs`).
- **La gara su una scheda vera.** Il pittore è provato sulla scheda di riferimento (`hgpu::soft`), sul renderer vero delle macchine virtuali
  (virglrenderer con llvmpipe) e nel kernel in QEMU, dove la scheda è imitata dal processore: i pixel sono giusti, il guadagno è da misurare.
