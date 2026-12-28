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
- **Validità:** il file porta l'impronta del codice di disegno (`art.rs` e, in `hdraw/`, `geom.rs`, `px.rs`, `riga.rs`, `tela.rs`; la calcola `desk/build.rs`). Se il codice cambia, il file vecchio viene ignorato e i disegni si rigenerano. Una miniatura vale solo se il suo file genera ancora la stessa immagine.
- Le istantanee dello schermo non vanno nella cache: non si possono rigenerare. Nemmeno le miniature ridotte da un'altra: si rifanno in un attimo.
- Le foto vere hanno il loro file di miniature, nella casa cifrata dell'utente: `docs/foto.md` §7.
- **Quante:** in memoria restano quelle sullo schermo; le altre, oltre 32 MB, se ne vanno dalla più vecchia (`Thumbs` in `desk/src/app.rs`).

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

Le app disegnano sempre tutto da capo; il motore dipinge solo le tessere diverse da prima, su tutti i processori. Come funziona, le regole per chi
disegna e i tempi stanno in `docs/disegno.md`. Le prove: `hdraw/tests/elenco.rs` (fotogrammi a caso) e `desk/tests/scena.rs` (la scrivania vera).

Prima della #1160 si ridisegnava tutto anche per una lettera: a 1280×800, con la CPU fissata a 250 milioni di istruzioni al secondo, trascinare una finestra
costava 202 ms a fotogramma e una lettera 234. Adesso 36 e 11.

## 5. Cosa resta da fare

- **PSP vera.** Il profilo è una simulazione su x86: stessa risoluzione, CPU limitata per numero di istruzioni. La PSP è MIPS: servono un port, il suo spazio di memoria (32 o 64 MB; la scrivania qui usa 1 MB di heap) e la sua GPU (GE). **Da verificare.**
- La risoluzione minima della scrivania era già la PSP (480×272, `docs/desk.md`): le proporzioni si adattano da sole.

## 6. Come provarlo

```
cd desk && cargo test rcache && cargo test --test desk render_cache && cargo test --test scena
cd x86 && ./scripts/build.sh && ./scripts/test-cache-psp.sh
```
