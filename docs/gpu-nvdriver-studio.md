# Studio di nvdriver per il microkernel GPU

> Stato: studio, nessun codice preso. Fonte principale: README di [QuixiAI/nvdriver](https://github.com/QuixiAI/nvdriver) (letto il 02/12/2026). Le affermazioni del progetto non sono misurate da noi: **da verificare**.

## Cos'è

- Driver kernel Linux in Rust `no_std` per GPU NVIDIA, sostituto di `nvidia.ko`. Mantiene l'interfaccia verso `libcuda`, PyTorch, NCCL.
- Moduli: `gpu`, `mmu`, `fifo` (code di comando), `rmapi` (interfaccia verso lo spazio utente), `uvm` (memoria unificata CPU/GPU).
- Sceglie il percorso per generazione: con GSP (Turing e successive) o senza (Maxwell, Pascal, Volta). Provato su hardware solo su V100.

## Problemi che ci impediscono di copiare codice

- **Non è clean-room.** Secondo [un'analisi](https://wpnews.pro/news/this-rust-nvidia-driver-isn-t-clean-room-it-s-a-diff-against-the-blob) il metodo dichiarato è decompilare funzione per funzione il driver chiuso 580.178.04. Rischio di diritto d'autore.
- **Licenza incerta.** GitHub mostra MIT, ma l'analisi dice che manca il file. **da verificare**.
- **Firmware chiuso.** Usa il firmware GSP preso dal pacchetto NVIDIA installato.
- **Sblocchi.** Toglie limiti di licenza (vGPU, sessioni NVENC) e alza i clock della memoria. Noi non aggiriamo protezioni né licenze: scartato.

## Cosa prendiamo (solo idee, già pubbliche e generiche)

| Idea | Da noi |
|---|---|
| Un driver, più generazioni: tabella per famiglia di chip scelta al boot | Manifest `mk` con `plan`: il driver si sceglie da solo leggendo l'id PCI. Niente parametri manuali |
| Code di comando in memoria condivisa con campanello (GPFIFO, doorbell) | È già il nostro `mk/src/ring.rs` + `mk/src/chan.rs` |
| MMU della GPU separata: ogni contesto vede solo la sua VRAM | Quota VRAM per app dal registro del monolite (PR #477) |
| Firmware del chip (GSP) come processo a parte che parla a messaggi | Firmware nella sandbox: vede solo i suoi buffer, nessuna rete. Vedi il design firmware |
| Pulizia della VRAM prima di riusarla (il loro bug #19: dati vecchi tra contesti) | Regola: VRAM azzerata quando passa da un'app all'altra |

## Cosa scartiamo

- Interfaccia compatibile con `libcuda`/PyTorch: enorme e legata al driver chiuso. Per il calcolo usiamo la nostra lingua GPU (`hgpu/`).
- Qualsiasi sblocco di limiti, overclock, profiling senza permessi.
- Codice o tabelle derivati dal driver chiuso.

## Autoconfigurazione ("come acqua")

1. Al boot ogni bus (PCI, USB, device tree) elenca i dispositivi.
2. `plan` abbina id → manifest, controlla RAM e dipendenze, attiva in ordine.
3. Ogni driver misura ciò che ha (core, VRAM, banda) e lo manda al monolite (`Usage`).
4. Il monolite divide le risorse tra le app. Se un driver manca, ripiego (es. VBE al posto della GPU).

Per le GPU NVIDIA vere la base pubblica è **nouveau/Nova** (driver ufficiale Linux in Rust, firmware GSP firmato e ridistribuibile). **da verificare** quando avremo hardware.
