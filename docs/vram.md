# Gestore della memoria video (`vram/`)

> Stato: crate `haiku-vram` (no_std, senza heap), test sull'host; usato dal compositore del kernel x86 (`x86/kernel/src/comp.rs`). Ogni valore non misurato su hardware è **da verificare**.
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

## 5. Kernel x86 (`x86/kernel/src/comp.rs`)

- Con VBE non c'è una GPU da programmare: la "VRAM" è RAM riservata, modo separato. I comandi del compositore si eseguono sulla CPU (`compose::run`).
- Memoria: la zona sopra 128 MB (`mem::surface_pool`), che con poca RAM non serve all'heap grande della scrivania `desk/`: la misura più grande fra 128 e 32 MB coperta dalla RAM, se basta per uno schermo e mezzo. Con l'heap grande parte la scrivania `desk/` e questo compositore non si usa.
- Superfici: sfondo (barra e icone), riga d'ombra, una per finestra visibile; le finestre ridotte a icona diventano rigenerabili.
- Piano di ogni fotogramma da `gui/src/damage.rs`:
  - puntatore che si muove, finestra trascinata, apertura animata: si **ricompone** solo la zona, senza ridisegnare, e si copia sulla scheda solo quella (`Fb::flush_rect`);
  - tasto che cambia solo il contenuto della finestra attiva (firma `layout_sig` uguale prima e dopo): si ridisegna **solo quella superficie**;
  - tutto il resto (clic, menu, tema, orologio, finestre aperte o chiuse): ridisegno completo.
- Memoria insufficiente (es. 128 MB a 3840×2160): disegno diretto come prima.

Misure in QEMU senza KVM, 3840×2160, 256 MB (`x86/scripts/drag-qemu.py`, confronto con `128M`, dove la memoria non basta e si disegna diretto):

| Fotogramma | Disegno diretto | Compositore |
|---|---|---|
| Puntatore e trascinamento di FILE | 202 ms | 19 ms in media (209 fotogrammi) |
| Tasto nella finestra attiva | ~200 ms | ~54 ms (media dei parziali in `shots-apps.py`) |
| Ridisegno completo | ~200 ms | ~360 ms (in più: composizione e copia) |

I tempi assoluti sono quelli dell'emulazione software, non dell'hardware: conta il rapporto.

## 6. Da fare

- Scarico vero sulla GPU (`sim/src/offload.rs` decide CPU o GPU per i lavori `Copy` e `Blend` dalle `Stats` del compositore) quando ci sarà un driver.
- Ridurre il costo del ridisegno completo: oggi ridisegna anche lo sfondo quando cambia solo la barra (orologio).
- Misurare su hardware il costo del bus per le superfici in RAM (modo unificato).
