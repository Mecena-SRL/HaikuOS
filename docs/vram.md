# Gestore della memoria video (`vram/`)

> Stato: crate `haiku-vram` (no_std, senza heap), test sull'host. Non ancora usato dal kernel. Ogni valore non misurato è **da verificare**.
> Legato a [fusion-memory.md](fusion-memory.md) (livelli VRAM e RAM) e al compositore ([gui-system.md](gui-system.md), `gui/src/compose.rs`).

## 1. A cosa serve

Il compositore legge le superfici (sfondo, una per finestra) con comandi `Copy`/`Blend` su memoria lineare. Questo crate decide **dove** stanno e cosa fare quando lo spazio finisce.

## 2. Regole

- Due livelli, come i livelli veloci della memoria unificata: **VRAM** e **RAM**, nello stesso spazio di indirizzi.
- Ogni superficie è contigua (righe consecutive) e inizia allineata a 256 byte.
- Allocazione in VRAM, primo spazio che basta. Se lo spazio libero totale c'è ma è frammentato, si **compatta**: le superfici scorrono verso l'inizio e ogni spostamento diventa un `Move` (una copia, eseguibile dalla GPU come `Cmd::Copy`). Gli spostamenti vanno eseguiti in ordine prima di toccare qualsiasi superficie.
- Se manca spazio, si **sfratta** la superficie *rigenerabile* usata meno di recente (es. finestra ridotta a icona), mai una usata nel fotogramma in corso. L'handle scade: il chiamante ridisegna.
- **Modo unificato:** se la VRAM non basta, la superficie va in RAM (la GPU la legge pagando il bus, come in `fusion.rs`). `rebalance(budget)` la riporta in VRAM quando c'è posto, senza sfrattare.
- **Modo separato:** niente RAM: l'allocazione fallisce e il chiamante disegna direttamente sullo schermo.
- Handle con generazione: un handle vecchio (liberato o sfrattato) non vale più.

## 3. API

| Funzione | Fa |
|---|---|
| `set_pool(tier, base, size)` | assegna la memoria di un livello |
| `alloc(w, h, bpp, purgeable)` | nuova superficie, `Handle` |
| `get(h)` | indirizzo, livello, misura; `None` se sfrattata |
| `touch(h)`, `next_frame()` | uso nel fotogramma (per lo sfratto) |
| `set_purgeable(h, p)` | rigenerabile sì/no |
| `rebalance(budget)` | promozione RAM → VRAM |
| `moves()`, `clear_moves()`, `apply` | spostamenti da eseguire |
| `stats` | allocazioni, sfratti, compattazioni, ripieghi, promozioni, byte spostati |

## 4. Test

`cd vram && cargo test`: 8 test, tra cui uno stress di 4000 operazioni casuali su memoria vera che controlla, dopo ogni passo, che il contenuto di ogni superficie viva sia intatto (con compattazioni, sfratti, ripieghi in RAM e promozioni).

## 5. Da fare

- Kernel x86: riservare la memoria (oggi il buffer di lavoro a 0x0400_0000 non è escluso dall'allocatore di pagine) e comporre le finestre con `gui::compose` sulle superfici di questo crate.
- Misurare su hardware il costo del bus per le superfici in RAM.
