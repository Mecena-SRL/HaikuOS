# Microkernel CPU

> Legato a [microkernel-layers.md](microkernel-layers.md) (i tre livelli), [resource-microkernels.md](resource-microkernels.md) (contratto per risorsa), [monolith-resources.md](monolith-resources.md) (quote), [cpu-linux.md](cpu-linux.md) (da dove vengono i dati del catalogo).

Come per la rete, la CPU è una risorsa con il suo microkernel dietro il canale `mk`. La differenza è che le CPU possono essere più d'una: due o più processori (socket), cluster big.LITTLE, nodi NUMA. Per questo c'è **un microkernel per pacchetto** e sopra, nel monolite, una **federazione** che li vede come una sola CPU con la somma delle risorse.

```
 monolite (ledger: quote)  ◄── Msg::Usage (thread in uso) ──┐
        │                                                    │
   organizzatore (cpu/src/run.rs): sposta, ferma e riprende i thread mentre girano
        │
   federazione (cpu/src/fed.rs): dove va un lavoro, bilanciamento, guasti
        │ Chan<CpuMk>        │ Chan<CpuMk>        …  (canale mk: buffer, supervisore, guasti)
   CpuMk pacchetto 0     CpuMk pacchetto 1          (cpu/src/pkg.rs)
   core, SMT, P/E,       core, SMT, P/E,
   governatore, riposo   governatore, riposo
        │                    │
   core reali (smp::POOL su x86-64 e ARM64)
```

## Il crate `cpu/` (`haiku-cpu`, `no_std`, senza I/O)

| File | Cosa fa |
|---|---|
| `catalog_gen.rs` | Fatti presi da Linux v7.4 e XNU (generato da `tools/linux-cpu-catalog.py`, non a mano): 442 funzioni x86 su 22 parole CPUID, 45 difetti, 10 produttori x86, 104 modelli Intel, 18 intervalli Zen, 14 produttori e 119 core ARM, 90 hwcap ARM64 su 13 registri ID, 107 PVR PowerPC, 6 PRID LoongArch, 136 MIPS, 5 produttori e 103 estensioni RISC-V, 36 famiglie e 49 parti Apple, 32 driver cpufreq/cpuidle, firme dei microcode Intel (150) e AMD (60). |
| `ucode.rs` | Aggiornamento del microcodice giusto per la CPU, dai file dei produttori. |
| `catalog.rs` | Ricerche nel catalogo (produttore, modello, Zen, core ARM, Apple P/E, PVR, PRID, microcode). |
| `ident.rs` | Identità della CPU: x86 (vendor, firma, tipo ibrido della foglia 0x1A), ARM (MIDR), PowerPC, LoongArch, MIPS, RISC-V. Classe del core: prestazioni, efficienza, uniforme; capacità relativa (1024 = il più veloce). |
| `feat.rs` | Istruzioni: x86 dalle foglie CPUID con le dipendenze di Linux e lo stato salvato da XCR0 (livello psABI x86-64-v1…v4); ARM64 dai registri ID (livello armv8.0…8.5, armv9). Impronta per confrontare due pacchetti. |
| `topo.rs` | Topologia: x86 dalle foglie 0x1F/0xB (SMT, core, modulo, die, pacchetto) o dalle classiche; ARM da MPIDR. |
| `dt.rs` | Device tree: `/cpus/cpu@…` (`reg`, `numa-node-id`, `capacity-dmips-mhz`) e `cpu-map` (socket, cluster, core, thread). Per ARM, RISC-V e gli altri senza ACPI. |
| `numa.rs` | NUMA da ACPI: SRAT (CPU e memoria per nodo, anche x2APIC e GICC) e SLIT (distanze). |
| `pkg.rs` | Il microkernel di un pacchetto (`CpuMk`, implementa `mk::chan::Device`): mette i lavori sui core (costo: carico dopo, classe P/E, fratello SMT occupato, gruppo nello stesso cluster, core parcheggiati), governatore a 4 livelli, parcheggio dei core a carico basso (come `core_ctl`), core spenti uno per uno, riposo profondo. |
| `fed.rs` | La federazione: istruzioni compatibili, distanza NUMA, gruppi; a carico leggero raccoglie i lavori su un pacchetto e lascia dormire gli altri, a carico alto li distribuisce; bilancia senza ping-pong (due giri sopra soglia, un lavoro per giro, solo se lo squilibrio cala, prima gli "ospiti"); un pacchetto guasto perde i lavori, che ripartono sugli altri o aspettano un posto. |
| `apps.rs` | I core delle app (`AppCores`): il monolite dice quanti thread, la federazione quali core. Ogni thread ha un posto fisso; un core intero per thread, prima i core grandi, poi i piccoli; mai un core di un'altra app. |
| `run.rs` | L'organizzatore (`Organizer`): a ogni battito confronta dove i thread sono con dove dovrebbero stare e corregge. Vedi sotto. |
| `boot.rs` | Prova d'avvio comune ai due kernel e righe `[cpu]` sulla seriale. |

Messaggi del canale (12 byte di intestazione come ogni microkernel, dati nel buffer): `HELLO`, `PLACE`, `END`, `LOAD`, `IMPROVE`, `TICK`, `OFFLINE`, `ONLINE`, `SLEEP`, `WAKE`; errori `FULL`, `NO_TASK`, `BAD`, `DEAD`; evento `EVICT` letto con `poll`. Il monolite resta l'unico che decide le quote: la federazione gli dà l'uso in thread (`Federation::usage`) come `proto::Msg::Usage`.

## Nel kernel

- **x86-64** (`x86/kernel/src/cpumk.rs`, dopo `nic::start_core`, prima delle app): ogni core libero esegue CPUID **su se stesso** (ID x2APIC, tipo ibrido, istruzioni dell'hardware); i core con un lavoro fisso (la rete) prendono l'ID APIC dal registro di `smp` e sono spenti per la federazione (`OFFLINE`), così nessun lavoro ci finisce sopra. Topologia dalle foglie CPUID, nodi da SRAT/SLIT, un `Chan<CpuMk>` per pacchetto.
- **ARM64** (`arm64/src/cpumk.rs`, dopo `smp::start`): ogni core legge MIDR, MPIDR e i 13 registri ID; il device tree di QEMU (o del firmware) dà `cpu-map` e `numa-node-id`. Se i core sono tutti piccoli (telefono con soli Cortex-A55) sono uniformi, non "efficienza".
- **App** (`cpumk::app_cores`, `finished`, `release`, su entrambi i kernel): l'app a più thread, le quote elastiche, il passaggio tra core e la misura `[ok] scheduler` prendono i core dalla federazione e li restituiscono alla fine. I core di sistema (`sched::governor::split`) restano al kernel. Se la quota si restringe escono gli ultimi thread; se torna a salire riprendono con lo stesso indice, anche su core diversi. Senza federazione si usano i primi core del dominio pesante, come prima. Riga d'avvio: `[cpu] app 1: core 4 5 2 3, processori 2`.
- **Organizzatore** (`cpumk::launch`, `organize`, su entrambi i kernel): vedi la sezione qui sotto.
- La prova d'avvio (`boot::run`) mette metà dei core fisici in lavori pesanti, li fa **calcolare davvero sui core scelti** (`smp::POOL`) e confronta il risultato, manda l'uso al registro del monolite nel formato del protocollo, guasta il pacchetto più carico e controlla che nessun lavoro vada perso.

## Thread che si spostano mentre girano

Il monolite chiama `cpumk::organize` dai cicli del kernel, al massimo una volta per ms. Il kernel dà solo tre azioni sui core (`run::Hw`: fai partire, chiedi indietro, è finito?); le decisioni stanno nel crate, uguali su x86-64 e ARM64. Ogni passo riparte da com'è la macchina in quel momento, quindi un thread che finisce o un guasto a metà di uno spostamento non lasciano nulla in sospeso.

| Situazione | Cosa succede |
|---|---|
| Il microkernel di un processore si guasta | I suoi thread si fermano, col contesto salvato, e riprendono sugli altri processori. Dopo 250 ms il microkernel riparte (al massimo 3 volte) e il carico torna a dividersi. |
| Un processore è carico e un altro no | Un thread alla volta passa di là, ogni 20 ms al massimo, solo se lo squilibrio cala. |
| Si libera un core intero | Ci passa un thread che divideva il core fisico (SMT) o stava su un core piccolo. |
| Più thread che core | A turni di 20 ms: entra chi aspetta da più tempo, esce un thread dell'app che occupa più core. |
| La quota cambia | `Monolith::cpu_threads` a ogni passo: la quota dei thread finiti torna subito libera, quella che manca arriva appena c'è. Se l'app si dice ferma (`Idle`) la quota non risale da sola. Un'app in sottofondo senza permesso si ferma. |
| Un thread non ha nulla da fare (`Idle`) | Lascia il core entro 1 ms e non fa turni. Torna pronto con `cpumk::wake`: un tasto, la risposta a un file, il fotogramma dopo. Una sveglia arrivata mentre si ferma non va persa, e il primo `Idle` dopo una ripartenza non vale: l'app può essere ripartita dopo aver guardato e prima di fermarsi. Se dopo `Idle` riceve un tasto o muove un suono ha di nuovo da fare, e non si ferma. |
| Un core non restituisce il thread entro 2 s | Il core non riceve più lavori finché non si fa vivo. |
| Sospensione S3 (x86-64) | `cpumk::hold`: tutti i thread lasciano i core prima di spegnerli e riprendono al risveglio. |

Su x86-64 un core secondario lascia il thread entro 1 ms, su ARM64 entro 2 ms (`smp::preempt`, nuovo su ARM64). Con troppo pochi core per riservarne uno alle app, i thread fanno turni sul core 0.

La prova d'avvio (`boot::flow`) fa girare un'app vera in ring 3 / EL0 con 4 thread che contano senza fine **in un registro**, guasta il microkernel del processore che ne ha di più, aspetta che i thread vadano avanti sugli altri, poi che il carico torni a dividersi (se ce n'è abbastanza). Se un contesto andasse perso il conto ripartirebbe da zero e la prova fallirebbe. Riga: `[cpu] ok: organizzatore, 4 thread in corso; processore 1 guasto, liberato in 2 ms e thread ripresi sugli altri; ripartito, carico diviso di nuovo (13 spostamenti, 11 turni)`.

Correzioni fatte lungo la strada su ARM64: la pila del core di avvio era di 16 KB subito dopo la `.bss` (ora 64 KB, `linker.ld`), e `smp::start` aspettava un numero fisso di giri, troppo pochi sotto emulazione con 8 core (ora si aspetta finché ne arrivano, e si smette dopo 3 s senza nessuno di nuovo).

**Oltre 8 core su ARM64** serve il GICv3 (il GICv2 si ferma a 8): `arm64/src/gic.rs` gestisce entrambi. Le CPU da accendere vengono dal device tree e il numero logico del core sta in `TPIDR_EL1`, perché Aff0 si ripete da un cluster all'altro. Partendo da EL2 ora si aprono a EL1 anche i registri del GICv3 e le chiavi PAC: prima un Neoverse N2 si bloccava lì. Con un core solo l'avvio non finiva mai (una prova aspettava il core 1): corretto.

## Fino a 64 CPU logiche (x86-64)

Il limite è uno solo, `haiku_sched::cores::MASK_BITS`: gli insiemi di core sono maschere a 64 bit (`Mask`) nello scheduler, nella federazione e nei kernel, e `idt::CPUS` lo segue. Ogni core ha pila, IDT, GDT, TSS, pila dei guasti e pagine della finestra (Meltdown) sue: circa 61 KB, 3,5 MB in più in tutto rispetto a 8 core. L'immagine del kernel arriva a 33 MB su 44 possibili (`paging::NPT`).

- **Quanti sono**: `smp::start` conta le CPU accese nella MADT (`numa::madt_cpus`) e smette di aspettare appena ci sono tutte. Poi chiude la porta: chi arriva in ritardo, o è di troppo (oltre 64), resta spento e il sistema va avanti con gli altri.
- **Core di sistema**: un quarto fino a 16 core, poi sempre 4 (`governor::SYSTEM_MAX`). Con 64 CPU le app ne hanno 60.
- **Dopo il guasto di un processore** i thread tornano a dividersi solo se conviene: quattro thread su un processore da 16 core restano insieme e l'altro può riposare (`Federation::even`, la stessa scelta di `balance`).

Due difetti che c'erano già da 8 core in su, trovati qui:

- Il timer svegliava il core della rete col suo ID APIC al posto del numero logico: se i due non coincidono (sui PC veri con SMT, o quando i core arrivano in altro ordine) si svegliava un altro core e la rete restava ferma (`nic::kick_core`).
- Dopo S3 il core della rete ripartiva senza il suo lavoro e la rete non girava più. Ora lo lascia prima di dormire e lo riprende al risveglio (`nic::sleep`, `nic::start_core`); la sospensione aspetta anche i lavori brevi già cominciati (`smp::settle`).

## Le app isolate della scrivania (x86-64)

Calcolatrice, Orologio, Foto, Musica, Posta, le app dei pacchetti `.hpk` e le altre app isolate non girano più a turno sul core di avvio: `user::iso_frame` le carica, affida il thread all'organizzatore (`cpumk::launch`) e a ogni fotogramma si limita a leggere la finestra, servire i file e svegliare l'app.

- **Più app, più core**: ognuna ha il suo, scelto dalla federazione; con meno core che app fanno a turno. Un calcolo lungo in un'app non rallenta più la scrivania né le altre app (prima teneva il core di avvio fino a 5 ms per fotogramma, e non ne aveva di più).
- **Ferma, non consuma**: dopo `Idle` il core è libero; di solito l'app riparte a ogni fotogramma, per meno di un millisecondo o due. Può ripartire su un core o un processore diverso.
- **Tasti subito**: la scrivania li consegna appena arrivano, non al fotogramma dopo.
- **Stesse regole di prima**: permessi tolti mentre gira, sottofondo senza permesso (ferma), guasto o chiusura (l'app lascia il core entro 1 ms, poi memoria e quote tornano). Se la scrivania non chiede fotogrammi per 1 s (foglio chiuso che si può ancora annullare, programma a schermo intero) l'app resta ferma dov'è.
- **Con un core solo** l'app gira a turni brevi sul core 0, come prima, ma anche nel tempo libero tra un fotogramma e l'altro.

La prova d'avvio `user::iso_selftest` apre un'app vera (`apps/punto`) dalla stessa strada della scrivania: disegna, lascia il core, risponde a un tasto, si guasta il processore dove girava, risponde da un altro, si chiude. Riga: `[cpu] ok: app isolata della scrivania sul core 5, ferma lascia il core; processore 0 guasto, riprende sul core 2`. All'apertura di ogni app: `[iso] Foto: core 3, processore 1`.

### Più thread per app

Un'app isolata può chiedere altri thread (`SYS_THREAD_START`, `int 0x80` con `rax` = 2 e l'indirizzo in `rdi`): fino a 4 in tutto, meno se lo dice il suo pacchetto (`quota.threads`). L'organizzatore li mette sui core come gli altri; se il sistema è occupato ne girano meno e fanno a turno.

- L'indirizzo deve stare nel codice dell'app; un thread di troppo è rifiutato e l'app va avanti con quelli che ha. Chi finisce libera il suo numero.
- Chiusura, guasto e permessi valgono per l'app intera: nessun thread le sopravvive.
- Nelle app si usa `apps/thread.rs`: `thread::insieme(n, &|i| …)` divide `n` parti fra i thread che arrivano e torna quando sono finite tutte. Se non ne arrivano (ARM64, un core, quota da 1) fa tutto il thread che chiama. Chi usa `alloc` accende la funzione `heap-thread`.
- Serve solo per calcoli da qualche millisecondo in su. Le app di oggi non ne hanno: Foto e Anteprima mandano comandi, i pixel li fa il sistema.

Prova d'avvio `user::fili_selftest` con `apps/fili`: stesso risultato da sola e insieme, thread che finiscono e ripartono, richieste sbagliate rifiutate, tre thread senza fine che avanzano tutti e si fermano alla chiusura. Riga: `[cpu] ok: thread chiesti da un'app: 4 hanno lavorato, 6 ms invece di 11, chiusi con lei` (tempi in QEMU: non dicono quanto si guadagna su un PC).

## Prove

- Host: `cargo test -p haiku-cpu` (45 prove: identità, istruzioni, topologia, NUMA, device tree, federazione attraverso il vero `Chan`, prova d'avvio, core delle app, organizzatore su core simulati). Il crate compila anche per `x86_64-unknown-none`, `aarch64-unknown-none`, `i686-unknown-linux-gnu`, `armv7a-none-eabi`.
- QEMU x86-64: `x86/scripts/test-cpu.sh` (dopo `scripts/build.sh`): Xeon Skylake 2 socket con SMT e NUMA da SRAT/SLIT (distanza 21), EPYC Genoa Zen 4 2 socket, Hygon Dhyana 2 socket, Granite Rapids 4 socket, qemu64 (x86-64-v1) 1 socket, la stessa con un core solo, EPYC Genoa con 64 CPU logiche su 2 socket, e 96 CPU con Meltdown, di cui il kernel ne usa 64 (nessun `ERRORE` all'avvio negli ultimi tre).
- Scrivania: `x86/scripts/test-app-core.sh`, tre app isolate aperte insieme su due processori (nessuna sul core 0) e su un core solo; rispondono ai tasti e si chiudono.
- Sospensione: `x86/scripts/test-s3.sh`, due thread in corso prima di S3 riprendono al risveglio dal punto in cui erano, e la rete riprende il suo core (pc e q35 con 4 core, q35 con 12).
- Avvisi tra core (NMI): `x86/scripts/test-nmi.sh`, anche con 24 e 64 core.
- QEMU ARM64: `arm64/scripts/test-cpu.sh`: Cortex-A72 2 socket con thread e 2 nodi NUMA, Neoverse N2 (Armv9) 4 socket, Fujitsu A64FX 2 socket, Cortex-A55 da solo; col GICv3 Neoverse N2 24 core partito da EL2, Neoverse N1 con 64 e 96 core.

## Limiti (da fare)

- **Massimo 64 CPU logiche** su x86-64 (vedi sopra) e su ARM64 (`arm64/src/smp.rs`): il crate arriva a 128 CPU e 8 pacchetti.
- Su x86-64 l'APIC si usa a 8 bit: i core con numero da 255 in su restano spenti (serve l'x2APIC).
- Oltre 8 core è provato solo in QEMU, mai su un server o una workstation veri.
- QEMU non emula CPU ibride (P+E) né pacchetti con istruzioni diverse: quei casi sono provati solo sull'host. Capacità dei core piccoli: stima 512 finché il device tree o una misura non la danno (**da verificare** per ogni CPU).
- Al massimo 4 thread per app isolata, e solo su x86-64; nessuna app di sistema li usa ancora. Le app interne girano ancora nel kernel, sul core di avvio.
- La finestra di un'app si aggiorna al fotogramma della scrivania (16 ms) e l'ora che l'app legge (`Time`) avanza con quello, non più spesso.
- Su ARM64 l'organizzatore c'è ma le app isolate della scrivania no: si provano solo i thread di prova.
- Il guasto trattato è quello del **microkernel** di un processore, con i core che ancora rispondono. Se un core si blocca davvero, il contesto del thread che ci stava sopra è perso: il core viene escluso, quel thread non viene recuperato.
- Lo spostamento non misura l'uso vero (cicli, cache): un thread conta come un core pieno.
- Microcode: lo sceglie `ucode.rs` e lo carica il kernel ([microcode.md](microcode.md)). Su una CPU vera è da provare.
- PowerPC, LoongArch, MIPS, RISC-V: identità e catalogo pronti, nessun kernel HaikuOS per quelle architetture.
