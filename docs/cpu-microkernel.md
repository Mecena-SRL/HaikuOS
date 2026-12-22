# Microkernel CPU

> Legato a [microkernel-layers.md](microkernel-layers.md) (i tre livelli), [resource-microkernels.md](resource-microkernels.md) (contratto per risorsa), [monolith-resources.md](monolith-resources.md) (quote), [cpu-linux.md](cpu-linux.md) (da dove vengono i dati del catalogo).

Come per la rete, la CPU è una risorsa con il suo microkernel dietro il canale `mk`. La differenza è che le CPU possono essere più d'una: due o più processori (socket), cluster big.LITTLE, nodi NUMA. Per questo c'è **un microkernel per pacchetto** e sopra, nel monolite, una **federazione** che li vede come una sola CPU con la somma delle risorse.

```
 monolite (ledger: quote)  ◄── Msg::Usage (thread in uso) ──┐
        │                                                    │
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
| `catalog.rs` | Ricerche nel catalogo (produttore, modello, Zen, core ARM, Apple P/E, PVR, PRID, microcode). |
| `ident.rs` | Identità della CPU: x86 (vendor, firma, tipo ibrido della foglia 0x1A), ARM (MIDR), PowerPC, LoongArch, MIPS, RISC-V. Classe del core: prestazioni, efficienza, uniforme; capacità relativa (1024 = il più veloce). |
| `feat.rs` | Istruzioni: x86 dalle foglie CPUID con le dipendenze di Linux e lo stato salvato da XCR0 (livello psABI x86-64-v1…v4); ARM64 dai registri ID (livello armv8.0…8.5, armv9). Impronta per confrontare due pacchetti. |
| `topo.rs` | Topologia: x86 dalle foglie 0x1F/0xB (SMT, core, modulo, die, pacchetto) o dalle classiche; ARM da MPIDR. |
| `dt.rs` | Device tree: `/cpus/cpu@…` (`reg`, `numa-node-id`, `capacity-dmips-mhz`) e `cpu-map` (socket, cluster, core, thread). Per ARM, RISC-V e gli altri senza ACPI. |
| `numa.rs` | NUMA da ACPI: SRAT (CPU e memoria per nodo, anche x2APIC e GICC) e SLIT (distanze). |
| `pkg.rs` | Il microkernel di un pacchetto (`CpuMk`, implementa `mk::chan::Device`): mette i lavori sui core (costo: carico dopo, classe P/E, fratello SMT occupato, gruppo nello stesso cluster, core parcheggiati), governatore a 4 livelli, parcheggio dei core a carico basso (come `core_ctl`), core spenti uno per uno, riposo profondo. |
| `fed.rs` | La federazione: istruzioni compatibili, distanza NUMA, gruppi; a carico leggero raccoglie i lavori su un pacchetto e lascia dormire gli altri, a carico alto li distribuisce; bilancia senza ping-pong (due giri sopra soglia, un lavoro per giro, prima gli "ospiti"); un pacchetto guasto perde i lavori, che ripartono sugli altri o aspettano un posto. |
| `apps.rs` | I core delle app (`AppCores`): il monolite dice quanti thread, la federazione quali core. Ogni thread ha un posto fisso; un core intero per thread, prima i core grandi, poi i piccoli; mai un core di un'altra app. |
| `boot.rs` | Prova d'avvio comune ai due kernel e righe `[cpu]` sulla seriale. |

Messaggi del canale (12 byte di intestazione come ogni microkernel, dati nel buffer): `HELLO`, `PLACE`, `END`, `LOAD`, `GIVE`, `TICK`, `OFFLINE`, `ONLINE`, `SLEEP`, `WAKE`; errori `FULL`, `NO_TASK`, `BAD`, `DEAD`; evento `EVICT` letto con `poll`. Il monolite resta l'unico che decide le quote: la federazione gli dà l'uso in thread (`Federation::usage`) come `proto::Msg::Usage`.

## Nel kernel

- **x86-64** (`x86/kernel/src/cpumk.rs`, dopo `nic::start_core`, prima delle app): ogni core libero esegue CPUID **su se stesso** (ID x2APIC, tipo ibrido, istruzioni dell'hardware); i core con un lavoro fisso (la rete) prendono l'ID APIC dal registro di `smp` e sono spenti per la federazione (`OFFLINE`), così nessun lavoro ci finisce sopra. Topologia dalle foglie CPUID, nodi da SRAT/SLIT, un `Chan<CpuMk>` per pacchetto.
- **ARM64** (`arm64/src/cpumk.rs`, dopo `smp::start`): ogni core legge MIDR, MPIDR e i 13 registri ID; il device tree di QEMU (o del firmware) dà `cpu-map` e `numa-node-id`. Se i core sono tutti piccoli (telefono con soli Cortex-A55) sono uniformi, non "efficienza".
- **App** (`cpumk::app_cores`, `finished`, `release`, su entrambi i kernel): l'app a più thread, le quote elastiche, il passaggio tra core e la misura `[ok] scheduler` prendono i core dalla federazione e li restituiscono alla fine. I core di sistema (`sched::governor::split`) restano al kernel. Se la quota si restringe escono gli ultimi thread; se torna a salire riprendono con lo stesso indice, anche su core diversi. Senza federazione si usano i primi core del dominio pesante, come prima. Riga d'avvio: `[cpu] app 1: core 4 5 2 3, processori 2`.
- La prova d'avvio (`boot::run`) mette metà dei core fisici in lavori pesanti, li fa **calcolare davvero sui core scelti** (`smp::POOL`) e confronta il risultato, manda l'uso al registro del monolite nel formato del protocollo, guasta il pacchetto più carico e controlla che nessun lavoro vada perso.

Correzioni fatte lungo la strada su ARM64: la pila del core di avvio era di 16 KB subito dopo la `.bss` (ora 64 KB, `linker.ld`), e `smp::start` aspettava un numero fisso di giri, troppo pochi sotto emulazione con 8 core (ora fino a 1 s di timer).

## Prove

- Host: `cargo test -p haiku-cpu` (26 prove: identità, istruzioni, topologia, NUMA, device tree, federazione attraverso il vero `Chan`, prova d'avvio, core delle app). Il crate compila anche per `x86_64-unknown-none`, `aarch64-unknown-none`, `i686-unknown-linux-gnu`, `armv7a-none-eabi`.
- QEMU x86-64: `x86/scripts/test-cpu.sh` (dopo `scripts/build.sh`): Xeon Skylake 2 socket con SMT e NUMA da SRAT/SLIT (distanza 21), EPYC Genoa Zen 4 2 socket, Hygon Dhyana 2 socket, Granite Rapids 4 socket, qemu64 (x86-64-v1) 1 socket.
- QEMU ARM64: `arm64/scripts/test-cpu.sh`: Cortex-A72 2 socket con thread e 2 nodi NUMA, Neoverse N2 (Armv9) 4 socket, Fujitsu A64FX 2 socket, Cortex-A55 da solo.

## Limiti (da fare)

- **Massimo 8 CPU logiche** nei kernel (`idt::CPUS`, `smp::MAX_AP`): il crate arriva a 128 CPU e 8 pacchetti; i kernel vanno allargati (pile, IDT e TSS per core) per i server veri.
- QEMU non emula CPU ibride (P+E) né pacchetti con istruzioni diverse: quei casi sono provati solo sull'host. Capacità dei core piccoli: stima 512 finché il device tree o una misura non la danno (**da verificare** per ogni CPU).
- I core si scelgono quando un'app parte o la sua quota cambia. `balance` (spostare un'app già in corso su un altro processore) e `check` (pacchetto guasto mentre un'app gira) non sono ancora chiamati dal kernel a regime.
- La scrivania e le sue app interne girano nel kernel sul core di avvio: la federazione serve le app in ring 3 / EL0 a più thread. Un'app a un solo thread parte ancora sul core di avvio.
- La prova `quote elastiche` può fallire se il computer che esegue QEMU è carico (contatore non atomico, attese di 2 ms): succedeva anche prima della federazione.
- Microcode: il catalogo conosce le firme (per dire "questa CPU ha un aggiornamento"), ma il kernel non carica microcode. I file sono firmware chiuso dei produttori: non sono nel repo.
- PowerPC, LoongArch, MIPS, RISC-V: identità e catalogo pronti, nessun kernel HaikuOS per quelle architetture.
