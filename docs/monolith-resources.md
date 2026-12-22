# Monolite: stato, quote e messaggi con i microkernel

> Audit del 2 dicembre 2026 su `main`. Provato in QEMU x86-64 (`x86/scripts/test-qemu.sh`) e ARM64 virt (`arm64/scripts/test-qemu.sh`): tutti i controlli verdi. Hardware vero: **da verificare**.
> Legato a [microkernel-layers.md](microkernel-layers.md) (livelli), [resource-microkernels.md](resource-microkernels.md) (contratto driver), [kernel-audit.md](kernel-audit.md).

## 1. Audit in breve

| Cosa | x86-64 | ARM64 | Nota |
|---|---|---|---|
| Avvio fino al desktop / seriale | sì (QEMU) | sì (QEMU, ramfb) | |
| Eccezioni gestite (IDT / vettori EL1) | sì | sì | |
| W^X | sì (`paging.rs`) | no (blocchi 1 GB RWX) | ARM64 da fare |
| Driver attivati con il contratto `mk` (`plan`/`activate`) | sì, 6 attivi | no | ARM64 chiama i driver diretti |
| Canale `mk` (code, campanello, guasti, watchdog) | sì | sì | polling, non interrupt |
| **Registro quote del monolite** (`mk/src/ledger.rs`) | sì, prova all'avvio | sì, prova all'avvio | nuovo, PR #475 e seguente |
| Scheduler a quote (`sched/`) collegato al kernel | **no** | **no** | crate solo host |
| Più core (SMP) | sì, INIT-SIPI (`smp.rs`), 4 core in QEMU | sì, PSCI (`smp.rs`), 4 core in QEMU | i core secondari eseguono lavoro (`sched/src/cores.rs`) |
| App in ring 3 / EL0 | **no** | **no** | le quote oggi sono contabilità, non isolamento |
| RAM vera letta all'avvio | sì (E820) | **no** (128 MB fissi) | ARM64: leggere il DTB |
| VRAM vera | misurata (64 MB in QEMU), limite per app | 0 (ramfb) | |

Cosa è vecchio:
- `sim/src/lib.rs` `Monolith` usa `Vec` e solo byte di RAM. Il registro nuovo è `no_std`, quattro risorse, e gira nei kernel veri. Il simulatore resta come banco di prova, non come riferimento.
- `docs/microkernel-layers.md` §4 cita `quota/`, che non esiste: le quote ora sono in `mk/src/ledger.rs`.

## 2. Quote (`mk/src/ledger.rs`)

Unità: CPU in thread hardware, GPU in percento dei core, RAM e VRAM in KB.

1. **Riserva fissa 5-10%** di ogni risorsa. Non viene mai concessa a nessuna app. Eccezione: con un solo thread di CPU non se ne tiene da parte nessuno, il timer lo divide fra sistema e app. OS e altre app restano reattivi anche se un'app chiede tutto.
2. **Quota OS** fissa, separata dalla riserva.
3. **Avvio (`admit`)**: l'app riceve solo il minimo. Tutto o niente.
4. **Crescita (`request`)**: l'app chiede la quota totale che vuole. Il monolite concede quanto entra, anche in parte. Esempio: da 1 thread a 4 thread, 30% GPU, 200 MB RAM, 40 MB VRAM.
5. **Quota fissa (`pin`)**: resta pronta per l'app anche se vuota. Non scende mai sotto.
6. **Restringimento**: `idle` torna subito al minimo. `tick` con l'uso misurato restringe a uso + 25% dopo 4 tick sotto metà quota, e il monolite manda `Revoke`.
7. **Invariante** (testata): quota OS + riserva + somma delle app ≤ totale, per ogni risorsa.

Il layer di sandbox delle app usa il trait `Quota` (`admit`, `request`, `idle`, `release`).

## 3. Messaggi (`mk/src/proto.rs`)

Primo byte = tag, poi campi little-endian, al massimo 17 byte su 64.

| Tag | Messaggio | Da → a |
|---|---|---|
| 0x01 | `Request { req, app, want }` | app/driver → monolite |
| 0x02 | `Grant { req, app, got }` | monolite → richiedente |
| 0x03 | `Revoke { app, to }` | monolite → app/driver |
| 0x04 | `Usage { app, used }` | driver/scheduler → monolite |
| 0x05 | `Release { app }` | app → monolite |
| 0x06 | `Deny { req, app, reason }` | monolite → richiedente |
| 0xFF | `Fault { ep, reason, restarts }` | supervisore → monolite |

`Ledger::handle` applica i messaggi ricevuti sull'endpoint 0 e restituisce la risposta.

## 4. Cosa manca, in ordine

1. ~~SMP e lavoro sui core~~ fatto. Catena: l'app chiede 4 thread → il registro ne concede 3 (riserva 10%) → lo scheduler prende i core del dominio pesante (2 e 3, `governor::HEAVY`) → il lavoro si divide. Misura in QEMU (4 CPU, TCG, prova `mix_work` da 16 milioni):

   | Kernel | 1 core | 2 core pesanti |
   |---|---|---|
   | x86-64 | 34-47 ms | 20 ms |
   | ARM64 | 47-293 ms | 21-127 ms |

   Due giri per kernel. QEMU senza KVM è rumoroso (traduzione del codice, carico della macchina): guadagno tra 1,7× e 2,3× con 2 core. **da verificare** su hardware vero.
2. ~~App isolate sui core, prelazione, quote elastiche~~ fatto su x86-64 (#494, #495, #496, #498, #500 e seguente):
   - ogni core ha GDT, TSS e IDT propri; heap e pagine fisiche hanno un lock tra i core (ARM64: heap 1 MB con lock, `arm64/src/heap.rs`);
   - i thread di un'app in ring 3 vanno sui core pesanti concessi dal registro;
   - prelazione: core 0 a turni (5 ms); core secondari dedicati all'app finché il monolite non li rivuole (`smp::preempt`); un thread fermato riprende anche su un altro core;
   - quote elastiche (`x86/kernel/src/elastic.rs`): app su 3 core → il registro la restringe a 1 mentre gira (2 thread fermati, core liberi) → riallargata a 3 (thread ripresi da dove erano).
   - il monolite decide da solo (`elastic::auto_selftest`): l'app riceve 3 core, 2 thread finiscono, l'uso misurato va a `ledger::report`, dopo 4 tick `ledger::tick` restringe la quota a 1 (4 ms in QEMU).
   Manca: ARM64 (thread sandbox), clock per dominio su hardware.
3. ~~Ring 3 / EL0~~ fatto (thread sandbox, x86-64 e ARM64).
4. ~~RAM dal DTB su ARM64, VRAM misurata~~ fatto (#507). VRAM come limite vero: `haiku_vram` ha un limite per app (`set_limit`, `alloc_as`, errore `Quota`; in modo unificato l'eccesso va in RAM); la Revoke del registro sfratta o sposta in RAM le superfici (`comp::quota_selftest`, x86-64). GPU %: ancora solo contabilità, nessuna app manda lavoro alla GPU.
5. **Contratto `mk` su ARM64** (`plan`/`activate`) come su x86-64.
6. Driver che mandano `Usage` e rispettano `Revoke` (lavoro del thread microkernel di risorsa).

## 5. Da verificare

- Soglie di restringimento (uso + 25%, 4 tick) su carichi veri.
- Riserva 10% sufficiente sulla GBA (288 KB RAM): forse serve un minimo assoluto oltre alla percentuale.
- Percento GPU come unità: con più GPU serve una quota per dispositivo.
