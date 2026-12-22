# Cache dei disegni su disco e profilo PSP

> Richiesta di Ivan (02/12/2026): il primo disegno è vettoriale; poi gli elementi generati restano come file piccoli e si richiamano subito, anche dopo un riavvio. Niente icone o immagini a più risoluzioni: solo calcoli, fatti una volta. Misurare il primo avvio contro il riavvio con la cache, anche su un profilo PSP. I numeri vengono da QEMU: valgono per il confronto, non sono valori assoluti. Ciò che non è misurato è **da verificare**.

## 1. Cosa si genera e cosa costa

Profilo della scrivania sull'host (CPU vera, 1280×800):

| Disegno | Primo | Secondo (in memoria) |
|---|---|---|
| Scrivania | 141,6 ms | 5,1 ms |
| Foto (miniature generate) | 35,3 ms | 13,5 ms |
| Altre app | 7–13 ms | uguale |

Il primo disegno della scrivania è quasi tutto **sfondo** (procedurale, per pixel). La prima apertura di Foto genera le miniature. Glifi e icone costano poco: si ricalcolano senza problemi.

## 2. Come funziona

- **In memoria**, come prima: sfondo, miniature, glifi e icone si generano una volta e restano in cache.
- **Su disco**, nuovo (`desk/src/rcache.rs`): sfondo e miniature generate diventano il file `/sistema/cache-disegni` su Kintsugi. All'avvio il kernel lo ricarica; quando si genera qualcosa di nuovo lo riscrive (al massimo ogni 5 s).
- **Compressione senza perdite:** righe RLE, con o senza differenza dalla riga sopra (si sceglie la più corta). Sfondo 1280×800: 4 MB grezzi, circa 200 KB nel file. Pixel identici, provato dai test.
- **Validità:** il file porta l'impronta del codice di disegno (`art.rs`, `geom.rs`, `paint.rs`, calcolata da `build.rs`). Se il codice cambia, il file vecchio viene ignorato e i disegni si rigenerano. Una miniatura vale solo se il suo file genera ancora la stessa immagine.
- Le istantanee dello schermo non vanno nella cache: non si possono rigenerare.

## 3. Misure in QEMU

Script `x86/scripts/test-cache-psp.sh`. Per ogni profilo, due avvii sullo stesso disco nuovo: il primo genera e salva, il secondo ricarica. In ogni avvio: sblocco, poi giro delle app (F12). Il giro apre ogni app, aspetta la fine dell'animazione e misura il disegno con la finestra completa. Lo fa due volte: apertura, poi riapertura.

**PC:** 1280×800, solo CPU (TCG, senza KVM).

| | Primo avvio | Riavvio con cache |
|---|---|---|
| Cache letta dal disco | — | 465 KB in 198 ms (27 disegni) |
| Sfondo | generato in 706 ms | dalla cache |
| Primo fotogramma | 954 ms | 252 ms |
| Scrivania pronta dall'accensione | 2,18 s | 2,03 s |
| Giro delle 9 app, apertura | 916 ms | 784 ms |
| Giro delle 9 app, riapertura | 757 ms | 932 ms |

**PSP:** 480×272, CPU fissata a 250 milioni di istruzioni al secondo (`-icount shift=2`), circa una CPU da 333 MHz.

| | Primo avvio | Riavvio con cache |
|---|---|---|
| Cache letta dal disco | — | 95 KB in 55 ms (8 disegni) |
| Sfondo | generato in 643 ms | dalla cache |
| Primo fotogramma | 893 ms | 251 ms |
| Scrivania pronta dall'accensione | 1,14 s | 0,60 s |
| Giro delle 9 app, apertura | 1 383 ms (Foto 240 ms) | 1 307 ms (Foto 157 ms) |
| Giro delle 9 app, riapertura | 1 134 ms (circa 125 ms per app) | 1 145 ms |
| Puntatore in movimento | 4 ms per fotogramma | 4 ms |
| Memoria usata dalla scrivania | 1 MB | 1 MB |

Schermate PSP: `/mnt/project-files/render-cache/psp-1-scrivania.png`, `psp-1-foto.png`.

## 4. Solo ciò che cambia

Prima la scrivania si ridisegnava tutta a ogni fotogramma, anche per una lettera. Ora si dipinge due volte, e la prima non tocca i pixel (22/12/2026):

1. **Impronte** (`desk/src/impronte.rs`). Il disegno parte come sempre, ma ogni primitiva di `Painter` lascia solo un numero nelle tessere da 64 pixel che coprirebbe. Una tessera col numero di prima ha i pixel di prima.
2. **Pixel** (`Desk::ridisegna`). Si dipingono davvero solo le zone cambiate, al massimo quattro. Il vetro guarda ciò che ha sotto: se ne cambia un pezzo si rifà intero.

Le app non dichiarano niente e disegnano sempre tutto da capo. Regole per chi tocca `Painter`:

- una primitiva nuova chiama `nota` con tutto ciò che cambia i suoi pixel, e se risponde vero non disegna;
- chi legge i pixel già disegnati chiama prima `guarda`;
- `Desk::frame` vuole lo stesso buffer dell'altra volta: per un altro, o se ci ha disegnato qualcun altro, prima `invalidate`.

Il foglio davanti copre ciò che ha dietro: lì non si dipinge (`Desk::coperto`). Il puntatore si disegna una volta per forma e poi si posa.

Misure nel kernel in QEMU, CPU fissata a 250 milioni di istruzioni al secondo, millisecondi per fotogramma:

| | 1280×800 prima | adesso | 480×272 prima | adesso |
|---|---|---|---|---|
| Finestra trascinata | 202 | 38 | a schermo intero | |
| Puntatore che accende un controllo | 213 | 6 | 62 | 2 |
| Una lettera in Cerca | 234 | 6-14 | 60 | 3-8 |
| Riaprire un'app (media di 9) | 208 | 39 | 57 | 13 |

Sull'host (un core): trascinare costa 1,4 ms a 1280×800 e 4,3 a 2560×1600 (prima 12 e 48), una lettera 0,5 e 0,7; se non è cambiato niente 0,2 ms.

La prova è `desk/tests/scena.rs`: eventi a caso su computer, tablet, tastierino e terminale, e dopo ogni fotogramma lo schermo deve essere uguale a quello ridisegnato tutto da capo.

Ogni finestra in un suo strato qui non serve più: il contenuto è il 10-15% del costo di un trascinamento. Tornerà utile quando gli strati li comporrà la scheda video.

## 5. Cosa resta da fare

- **PSP vera.** Il profilo è una simulazione su x86: stessa risoluzione, CPU limitata per numero di istruzioni. La PSP è MIPS: servono un port, il suo spazio di memoria (32 o 64 MB; la scrivania qui usa 1 MB di heap) e la sua GPU (GE). **Da verificare.**
- La risoluzione minima della scrivania era già la PSP (480×272, `docs/desk.md`): le proporzioni si adattano da sole.

## 6. Come provarlo

```
cd desk && cargo test rcache && cargo test --test desk render_cache && cargo test --test scena
cd x86 && ./scripts/build.sh && ./scripts/test-cache-psp.sh
```
