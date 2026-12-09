# Analisi di boot, kernel e microkernel (novembre 2026)

> Fotografia di `main` dopo la PR #359. Letto il codice di `x86/boot`, `x86/kernel`, `kernel/` (i686), `arm64/`, `memiso/`, `memcore/`, `caps/`, `sched/` e dei microkernel in `sim/src`. Nessuna prova su hardware reale né in QEMU (non disponibile in questo ambiente): ciò che riguarda l'esecuzione è **da verificare**.

## 1. Sintesi

| Livello | Stato | Rischio principale |
|---|---|---|
| Boot x86 (BIOS, stage1/2) | funziona in QEMU | kernel caricato senza verifica di integrità; mappa 1 GB tutta scrivibile ed eseguibile |
| Kernel x86-64 | desktop, disco, input in polling | **nessuna IDT**: ogni eccezione (#PF, #GP, #DF) è un triplo fault e un riavvio muto |
| Kernel i686 (Multiboot2) | primo avvio e shell su seriale | nessuna IDT; secondo kernel x86 da mantenere in parallelo |
| Kernel ARM64 | IRQ di timer e UART con GIC | eccezioni sincrone e SError finiscono in `b .` (blocco muto) |
| Microkernel per risorsa | solo nel simulatore | **non collegati ai kernel reali**: i kernel chiamano i driver direttamente |

Il punto strutturale: l'architettura (docs/architecture.md) prevede microkernel per risorsa sotto un monolite che conta, autorizza e smista. Oggi il contratto esiste e viene testato (`sim/src/resource.rs`), ma i kernel reali sono cicli monolitici che chiamano ATA, AHCI, PS/2 e framebuffer senza passare dal contratto. Il passo che conta di più è collegarli (sezione 5).

## 2. Boot

### x86 BIOS (`x86/boot/stage1.asm`, `stage2.asm`)
- **A20** solo con la porta 0x92 (fast A20), senza verificare che sia attivo. Su alcune macchine non basta: serve il controllo con l'alias 0x100000/0x000000 e il ripiego su BIOS int 15h/2401 o sul controller della tastiera.
- **int 13h AH=42h** usato senza chiedere prima AH=41h (estensioni presenti). Su firmware vecchi la lettura fallisce senza un messaggio chiaro.
- **Kernel senza verifica**: la dimensione viene dal settore 33 e il binario si copia così com'è. Manca almeno un checksum (CRC-32C, già scritto in `sim/src/storage.rs`), e per l'avvio verificato una firma.
- **Paginazione**: identità 0-1 GB e 3-4 GB con pagine da 2 MB, tutte presenti e scrivibili, NX non attivo (EFER.NXE spento). Il kernel può scrivere sul proprio codice ed eseguire i dati: niente W^X.
- **E820**: al massimo 16 voci a indirizzo fisso 0x0A00; l'allocatore fisico guarda solo i primi 256 MB.

### i686 Multiboot2 (`kernel/`)
- Non controlla `eax == 0x36d76289` né legge la struttura di boot in `ebx`: la mappa di memoria di GRUB è ignorata.
- La prova di paginazione accende CR0.PG in modo permanente con soli 8 MB mappati: dopo, ogni accesso oltre 8 MB è un fault senza gestore.
- `memcpy`/`memset` byte per byte con accessi volatili: corrette, ma molto lente.

### ARM64 (`arm64/`)
- MMU con blocchi da 1 GB: la RAM è scrivibile ed eseguibile insieme (niente W^X), mappati solo 2 GB.
- Il resto (UEFI, GOP, GIC, timer) è in ordine per un primo passo.

## 3. Kernel

| Problema | Dove | Effetto | Priorità |
|---|---|---|---|
| ~~Nessuna IDT, nessun gestore di eccezioni~~ | x86-64 | **corretto** (sezione 7); i686 ancora da fare | — |
| ~~Eccezioni sincrone in `b .`~~ | arm64 `vectors` | **corretto** (sezione 7) | — |
| ~~Panic senza messaggio né posizione~~ | x86-64, arm64 | **corretto**; i686 ancora da fare | — |
| ~~Allocatore fisico dava pagine in uso~~ | x86-64 `mem.rs` | **corretto in questa PR** (sezione 6) | — |
| Nessun interrupt (timer e input in polling) | x86-64 | CPU sempre al 100%, latenza input legata al ciclo | P2 |
| ~~Nessuna TSS/IST~~ | x86-64 | **corretto**: double fault e machine check su stack IST | — |
| Due kernel x86 (i686 e x86-64) | `kernel/`, `x86/kernel` | lavoro doppio, divergenza | P2 |
| Heap globale senza lock | x86-64 `mem.rs` | va bene su un core, non con SMP | P3 |

## 4. Microkernel per risorsa: cosa è cambiato in questa PR

Ogni modulo in `sim/src` è stato letto e portato a un livello superiore. I difetti trovati sono veri bug, ognuno con un test che li riproduce.

| Microkernel | Difetti trovati | Potenziamenti |
|---|---|---|
| **Contratto** (`resource.rs`) | ordine di attivazione fisso nel manifest; nomi duplicati accettati; somma dei byte poteva andare in overflow | `deps` nel manifest, `plan` calcola l'ordine topologico e rifiuta dipendenze mancanti e cicli; `Stats` comuni nel trait; `Queue` con `peek`, `is_full` |
| **CPU** (`cpu.rs`) | `release_task` decrementava un contatore alla cieca (uscita doppia invisibile) | tabella dei task con `TaskId` a generazione; SMP: assegnazione al core meno carico; `with_caps` per le capacità rilevate |
| **Memoria** (`memory.rs`) | **use-after-free**: dopo la revoca l'handle vecchio restava valido sullo slot riusato; panic con proprietario sconosciuto; quota unica RAM+VRAM (il documento le vuole separate); allocava a ogni `alloc` | handle con generazione; `UnknownOwner`; quote per pool; tutta la memoria allocata in `new`; `revoke_owner` azzera tutto un programma; `view` senza copia |
| **Storage** (`storage.rs`) | FNV-1a: debole sui burst di errori; una scrittura nel blocco sbagliato non si vedeva | CRC-32C (vettore RFC 3720) legato al numero di blocco; `scrub` del disco; contatore di letture alterate |
| **Rete** (`net.rs`) | accettava MAC sorgente multicast; nessun contatore | rifiuto della sorgente non valida; gruppi multicast (IPv6, mDNS); `LinkCounters` |
| **GPU** (`gpu.rs`) | un comando fuori VRAM entrava in coda e fermava il lotto a metà; la GPU esterna si dichiarava `gpu-generic`; nessuno stop | validazione all'invio; `Copy` con semantica memmove; fence per sapere quando un lavoro è finito; `halt`; manifest per istanza |
| **Input** (`input.rs`) | rimbalzi e rilasci spuri arrivavano ai programmi; dopo uno scarto un tasto poteva restare "incollato" | stato dei tasti, filtro, `held()` per risincronizzarsi; `halt` |
| **Alimentazione** (`power.rs`) | oscillazione Sleep/Active sulla soglia; avvio permesso a batteria critica | isteresi; tempo per stato; transizioni contate; `advise()` per il monolite |
| **Crittografia** (`crypto.rs`) | chiave mai cancellata dalla RAM; nessun limite di messaggi per chiave | azzeramento volatile in `Drop` e `wipe`; `rekey` con epoca nel nonce; `NonceExhausted` |
| **Swap** (`swap.rs`) | **un blocco cifrato copiato in un altro posto si apriva** (stessi slot e AAD per tutte le pagine); replay di versioni vecchie accettato; doppia liberazione e blocchi fuori intervallo non rilevati | numero di blocco e generazione dentro il testo autenticato; mappa dei blocchi in uso; `BadBlock`, `Mismatch` |
| **Audio** (`audio.rs`) | `mix` allocava a ogni chiamata; un canale vuoto e inattivo contava come underrun | `mix_into` senza allocazioni; underrun solo per chi stava suonando, per canale; volume master; `flush`; `halt` |

Test: `cd sim && cargo test` (tutte le suite passano), `cargo build --no-default-features` (controllo `no_std`).

## 5. Prossimi passi, in ordine

1. **IDT x86-64 con gestori per tutte le eccezioni**, stampa di vettore, codice d'errore, RIP e CR2 su seriale e schermo; TSS con stack IST per il double fault. Stessa cosa su ARM64: ESR_EL1, ELR_EL1, FAR_EL1.
2. **Panic con messaggio e posizione** (`PanicInfo::location`, `message`).
3. **Collegare il contratto ai kernel reali**: `resource` è già `no_std`. Primo candidato: input PS/2 (`ps2/`) e disco (`ata.rs`, `ahci.rs`) come `Microkernel`, attivati con `plan` all'avvio.
4. **Portare memoria, storage, GPU, swap e audio a `no_std`** (array a capacità fissa al posto di `Vec`), così girano anche su GBA.
5. ~~**W^X e NX**~~: **fatto** (`x86/kernel/src/paging.rs`, 2 dicembre 2026): testo RX, rodata R, dati/bss/stack RW+NX, resto RW+NX; CR0.WP attivo. Provato in QEMU: con la feature `prova-wx` la scrittura sul codice dà `#PF violazione di protezione, scrittura`; avvio normale fino alla scrivania.
6. **Checksum del kernel nel boot** (CRC-32C nello stage 2), poi firma.
7. **Interrupt**: **in parte fatto** (`x86/kernel/src/apic.rs`, 2 dicembre 2026): timer dell'APIC locale a 1000 Hz e `hlt` nel ciclo della scrivania; in QEMU la CPU dell'host scende dal 100% al 12% a scrivania ferma. Restano IOAPIC per tastiera e mouse (oggi letti a ogni tick) e MSI-X per i driver.
8. **Unificare i due kernel x86**: tenere x86-64 e spostare la shell e il primo avvio di `kernel/` lì.

## 6. Correzione nel kernel x86-64

`x86/kernel/src/mem.rs`: `init_phys` rilasciava all'allocatore di pagine tutta la RAM che E820 dichiara utilizzabile, compresi 0-1 MB (tabelle di pagina attive a 0x1000, mappa E820, stack dello stage 2) e l'immagine del kernel da 1 MB in su (con l'heap da 2 MB). Oggi nessuno chiama `alloc_pages`, quindi il difetto era latente; il primo uso avrebbe potuto restituire la PML4. Ora tutto sotto `__stack_top` (fine dell'immagine, dal linker) resta fuori. Compila; **da verificare in QEMU** (`x86/scripts/test-qemu.sh`): il numero di pagine stampato all'avvio sarà un po' più basso.

## 7. Avanzamento (1 dicembre 2026)

Verificato in QEMU (`x86/scripts/test-qemu.sh`, `arm64/scripts/test-qemu.sh`), ora installabile nell'ambiente:

- **x86-64, eccezioni** (`x86/kernel/src/idt.rs`): GDT del kernel con TSS; IDT con i 32 vettori; double fault e machine check su uno stack dedicato (IST 1). Ogni eccezione stampa nome, codice d'errore, RIP, CS, RFLAGS, RSP, CR2 (con tipo di errore di pagina) e registri. All'avvio un `int3` di prova passa dal gestore e il kernel riprende. Con la feature `prova-eccezione` un errore di pagina voluto produce il messaggio atteso.
- **ARM64, eccezioni**: eccezioni sincrone e SError con ESR_EL1 decodificato, ELR, FAR e registri; `brk` di prova all'avvio, ripreso. Vettori installati subito, non solo con gli interrupt. Con `prova-eccezione` un abort dati voluto viene descritto ("abort dati da EL1, lettura").
- **Panic** con messaggio e posizione su x86-64 e ARM64.
- **Contratto nel kernel reale**: il contratto è ora il crate `no_std` `haiku-mk` (il simulatore lo riesporta come `resource`). Il kernel x86-64 dichiara 6 microkernel hardware (`x86/kernel/src/drivers.rs`): CPU/TSC, memoria buddy, framebuffer VBE, disco ATA, AHCI via PCI, PS/2. `plan` decide l'ordine dalle dipendenze; un driver obbligatorio che fallisce ferma l'avvio con un messaggio, uno opzionale viene fermato e il sistema continua.
- **Allocatore fisico**: la correzione della sezione 6 è verificata (pagine libere coerenti con l'immagine esclusa).
- Script di test: `grep -F` (il pattern `[ok]` era letto come classe di caratteri).

Prossimi passi rimasti dalla sezione 5: punti 4-8 (memoria e GPU `no_std` per il GBA, W^X/NX, checksum del kernel, interrupt APIC, unificazione dei kernel x86), più le eccezioni sul kernel i686. Poi i microkernel di livello superiore che parlano con i programmi (monolite, code di messaggi, quote).

## 8. Verifica hardware del microkernel (9 dicembre 2026)

Letto il codice di avvio, MMU, interrupt, core multipli, ingresso delle app e canale di `x86/`, `arm64/`,
`mk/`, `gba/`. Provato in QEMU (x86-64 `-smp 4`, anche `-cpu max`; ARM64 a EL1 e a EL2 con
`virtualization=on`), `cargo test` di `mk/` (69 test) e ROM GBA in mGBA (`host/desktop_check`).
Su hardware vero tutto resta **da verificare**.

| Problema trovato | Dove | Gravità | Stato |
|---|---|---|---|
| Intestazione senza logo Nintendo né complemento: la console vera rifiuta la cartuccia | `gba/src/main.rs` | critica | corretto |
| Core secondari lasciati in x2APIC dal firmware: SVR spento, nessun IPI, il primo lavoro sui core blocca l'avvio | `x86/kernel/src/smp.rs` | alta | corretto (come il core 0) |
| `map` ripartiva sempre dalla prima tabella libera: due zone MMIO in GB diversi (schermo, BAR del T2 o della GPU) finivano una sopra l'altra | `x86/kernel/src/paging.rs` | alta | corretto |
| BAR tra 1 e 3 GB o sopra 4 GB irraggiungibili: rete, USB e dischi non partono su PC con molta RAM o "Above 4G decoding" | `paging.rs`, `blkdev.rs` | alta | corretto: 0..4 GB in identità (1..3 GB a cache spenta), `blkdev::reach` fino a 512 GB |
| ARM64 partiva solo da EL1: si fermava sui firmware veri che entrano a EL2 (U-Boot, TF-A, m1n1) | `arm64/src/main.rs`, `smp.rs` | alta | corretto: discesa a EL1 anche sui core secondari, PSCI con `smc` |
| ARM64 con timer fisico: sotto hypervisor (UTM/HVF, KVM) è emulato o assente | `arm64/src/timer.rs` | media | corretto: timer virtuale (PPI 27) |
| RAM del kernel ARM64 scrivibile ed eseguibile | `arm64/src/mmu.rs` | media | corretto: W^X come su x86-64 (scrittura sul testo = abort di permesso, provato) |
| SMEP, SMAP, UMIP spenti | `paging.rs` | media | corretto se la CPU li ha (copiati sui core secondari, letti in QEMU) |
| Stack GBA oltre i 32 KB di IWRAM; ROM a 4/2 attese senza prefetch; START che "scivola" nella scrivania | `gba/` | media | corretto: stack in EWRAM con controllo del linker, WAITCNT 0x4317 (ridisegno 1,7 volte più veloce), START atteso al rilascio |
| Latenti nel canale: VT-d arrotondava i bordi di una zona protetta, `tail` falso nella coda, codici sconosciuti che perdevano buffer, somma del device tree senza controllo, `Windows::draw` con misure sbagliate | `mk/src/` | bassa | corretto, con test |

Restano, in ordine:

1. **Sicurezza, alta:** niente KPTI né mitigazioni Meltdown/MDS. Su Intel prima del 2019 un'app può leggere la memoria del kernel. Piano: KPTI solo sulle CPU vulnerabili (MSR `ARCH_CAPABILITIES`), `verw` all'uscita verso il ring 3.
2. **Compatibilità, alta:** x86 a 32 bit al passo 1: `x86/kernel32` parte dalla stessa ISO su CPU con PAE e NX (decisione di Ivan del 9/12/2026, `docs/architecture.md` §8), con paging PAE e W^X, seriale e schermo. Mancano IDT, mappa memoria, `mk`/`sched`/`caps` e i driver.
3. **Compatibilità, alta:** ARM64 legato a QEMU virt (indirizzi fissi di GIC, UART e RAM, solo GICv2, MPIDR Aff0 come indice dei core). Serve leggere il device tree: poi Raspberry Pi 4/5, telefoni e Apple Silicon (che vuole anche AIC, FIQ e m1n1).
4. **Compatibilità, media:** firmware con x2APIC bloccato (Intel recenti): la discesa a xAPIC dà #GP. Serve l'x2APIC nativo (MSR).
5. **Sicurezza, media:** la zona delle app x86 (PML4[1]) coincide con l'MMIO del kernel sopra 512 GB: per questo `reach` si ferma a 512 GB. Spostarla libera quel limite. ARM64 senza PAN; SMAP x86 senza `clac` all'ingresso (un'app che alza AC lo spegne per la sua trappola).
6. **Prestazioni, media:** ogni cambio di app svuota il TLB (niente PCID/ASID); IOAPIC e MSI-X mancano (tastiera, mouse e rete in polling).
7. **Bassa:** `Ledger::handle` accetta `Usage` da chiunque (oggi solo nella prova); concessioni oltre 64 KB riportano 65535 byte; isolamento GBA solo cooperativo (niente MMU).
