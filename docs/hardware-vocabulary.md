# Vocabolario hardware

> Stato: visione e piano. La parte su CPU (x86-64 e ARM64) ha codice verificato in QEMU (§6). Tutto ciò che è segnato **da verificare** è un'ipotesi.
> Legato a [machine-profile.md](machine-profile.md), [resource-microkernels.md](resource-microkernels.md), [hardware-compatibility.md](hardware-compatibility.md) e [graphics-acceleration.md](graphics-acceleration.md).

## 1. Idea

I microkernel di HaikuOS devono saper leggere qualsiasi macchina: l'architettura generale, le sue parti, le istruzioni specifiche di ogni componente. Con questo "vocabolario" il sistema compone da solo il modo migliore di lavorare con CPU, GPU, scheda madre, audio, rete e periferiche. È come se i driver si autoassemblassero sul dispositivo.

Questo documento separa ciò che si può fare davvero da ciò che non si può, e fissa l'ordine di lavoro.

## 2. Da dove viene il vocabolario

Tre fonti, in ordine di affidabilità:

1. **Registri di identità e di capacità.** La CPU dichiara cosa sa fare: CPUID su x86-64; MIDR e i registri ID_AA64* su ARM64. Il bus PCI dichiara produttore, classe e finestre di memoria di ogni scheda. Dicono **quali** funzioni esistono, non **come** sono costruite dentro.
2. **Standard di classe.** Un unico driver serve migliaia di dispositivi diversi, se parlano lo stesso standard:
   - firmware: ACPI, device tree, UEFI GOP;
   - bus e controller: PCI (codici di classe), xHCI (USB), AHCI (SATA), NVMe;
   - classi USB: HID (tastiere, mouse), mass storage, audio, CDC (rete);
   - audio: HD Audio;
   - macchine virtuali: virtio.

   Questo è il vero vocabolario comune dell'hardware.
3. **Misura.** Quando due strade sono entrambe corrette, si prova quale è più veloce su quella macchina. Lo fa già il profilo macchina (calibrazione e adattamento).

## 3. CPU: vecchia e nuova

- **Compatibilità.** Un'istruzione x86-64 ha lo stesso significato su un i7 di dieci anni fa e su uno di oggi. Le CPU nuove **aggiungono** istruzioni; non cambiano quelle esistenti. I livelli di compatibilità lo riassumono:

  | Livello | Da circa | Cosa aggiunge |
  |---|---|---|
  | v1 | 2003 | Base x86-64, SSE2 |
  | v2 | 2009 | SSE3/SSSE3/SSE4.1/SSE4.2, POPCNT |
  | v3 | 2013 | AVX, AVX2, FMA, BMI |
  | v4 | — | AVX-512 |

  Un i7 Skylake (2015) è v3. Molti i7 di oggi sono ancora v3, perché Intel ha tolto AVX-512 dalle CPU desktop ibride. Molte AMD recenti (Zen 4 e Zen 5) sono v4. **Da verificare** sui modelli precisi.
- **Stessa istruzione, costo diverso.** Latenza e throughput cambiano a ogni generazione (tabelle pubbliche: Agner Fog, uops.info). Per questo non ci fidiamo di una tabella: misuriamo sulla macchina vera.
- **Come viene eseguita un'istruzione.** La CPU la scompone in micro-operazioni, le esegue fuori ordine e prevede i salti. Tutto questo avviene dentro il chip: il sistema operativo non lo vede e non lo può programmare. Il sistema sceglie quali istruzioni usare e come disporre i dati in memoria.
- **Cache.** Le gestisce l'hardware. Il sistema può:
  - leggerne la struttura (CPUID foglia 4, CLIDR su ARM);
  - allineare i dati alla linea di cache (64 byte);
  - usare scritture non temporali, cioè scrivere senza passare dalla cache (già fatto nella copia verso lo schermo);
  - anticipare letture (prefetch);
  - sui server, riservare parti della L3 (Intel RDT).

  Non può decidere riga per riga cosa resta in cache.
- **Un vecchio processore nel 2026 lavora meglio?** Sì, ma non grazie a istruzioni nascoste:
  - il codice ha più varianti e ogni macchina usa la migliore che ha (come fanno glibc e il nostro profilo);
  - si fa meno lavoro inutile;
  - i dati sono più compatti.

  Un programma per v1 gira ovunque. Le varianti v2/v3/v4 si attivano solo se la CPU le ha e il sistema le ha abilitate.

## 4. GPU: 25 anni di architetture

- **Pipeline fisse (fine anni '90).** Le prime GeForce calcolavano la geometria e l'illuminazione in hardware fisso: niente programmi generali.
- **Shader unificati (circa 2006).** Le GPU diventano processori programmabili: sono i core CUDA di NVIDIA.
- **PhysX** non è un tipo di core. Era una scheda dedicata (Ageia PPU); dal 2008 è una libreria che gira sui core CUDA normali.
- **Unità specializzate più recenti:** Tensor core (calcolo matriciale, dal 2017), RT core (ray tracing, dal 2018), codificatori e decodificatori video (NVENC/NVDEC), motori di copia (DMA).
- **Le istruzioni delle GPU:**
  - **NVIDIA:** il linguaggio macchina (SASS) cambia a ogni generazione e **non è documentato**. Il linguaggio stabile è PTX, che il driver traduce. Per NVIDIA non possiamo conoscere ogni istruzione: la strada realistica passa dal firmware GSP, con Nova e NVK come riferimento (machine-profile.md §6).
  - **AMD:** pubblica i manuali dell'ISA (RDNA e CDNA).
  - **Intel:** pubblica la documentazione delle sue GPU.

  Il primo driver GPU nativo resta Intel (graphics-acceleration.md).

## 5. "Driver che si autogenerano": cosa è realistico

- **Non si può** generare un driver per un chip senza sapere cosa significano i suoi registri. Nessun registro dice da solo "sono il volume dell'audio". Senza documentazione bisognerebbe fare reverse engineering, chip per chip.
- **Si può**, ed è ciò che facciamo:
  1. **Driver di classe** per gli standard (§2.2): coprono la maggior parte di tastiere, mouse, dischi, USB, audio HDA e rete virtuale.
  2. **Driver specifici come tabelle di dati**, quando la famiglia è nota: lo stesso codice con parametri diversi per modello.
  3. **Composizione automatica:** rilevamento → manifest → piano (`haiku-mk`, già nel kernel) → autotest → calibrazione → adattamento. Questo è l'"autoassemblaggio" realistico.
- **Confronto:**
  - **Linux:** driver nel kernel per dispositivo, con molti driver di classe (usbhid, nvme, snd-hda-intel).
  - **macOS:** le kext erano estensioni del kernel con lo stesso ruolo. DriverKit sposta i driver in spazio utente, come il nostro modello a microkernel.

## 6. Cosa esiste già

- **Crate `profile/`, modulo `isa`:** estensioni x86-64 (28 voci), livello v1..v4, famiglia e modello della CPU. Su ARM64: estensioni (NEON, SVE, LSE, AES, SHA2, CRC32, dotprod) e core da MIDR. 32 test sull'host.
- **Kernel x86-64:**
  - abilita SSE e, se la CPU lo permette, AVX (CR0, CR4, XCR0);
  - stampa livello ed estensioni;
  - prima di misurare, un autotest scarta le varianti che sbagliano;
  - le varianti SSE2 e AVX di copia e riempimento si attivano solo se disponibili.
- **Kernel ARM64:** legge MIDR, ID_AA64ISAR0 e ID_AA64PFR0 e stampa core ed estensioni.
- **USB e seriali a protocolli atomici** ([atomic-protocols.md](atomic-protocols.md)): crate `usb/` (scoperta in sola lettura, catalogo di atomi, compositore fail closed, HID, mass storage, CDC-ACM, hub, registro) e `serial/` (interfaccia `Serial`, UART 16550). Nel kernel x86-64 provati solo in QEMU.
- **Verificato in QEMU:**
  - CPU vecchia (qemu64): v1, AVX assente, 4 varianti per manopola;
  - CPU moderna (`-cpu max`): v3, AVX abilitato, 5 varianti;
  - ARM64: Cortex-A72 (NEON, AES, SHA2, CRC32) e `-cpu max` (anche SVE, LSE, dotprod).

### Stesso codice su ogni architettura

Regola: protocolli e atomi sono crate puri `no_std`. Cambia solo il livello sottile della piattaforma (MMIO, DMA, interrupt). Così una periferica che funziona su x86 a 32 bit funziona anche su ARM64.

`tools/check-archs.sh` compila ogni crate puro per quattro architetture: `x86_64-unknown-none`, `i686-unknown-linux-gnu`, `aarch64-unknown-none` e `thumbv7em-none-eabi` (ARM a 32 bit). Oggi passano tutti i 22 crate. Eccezioni:

- `tls` è solo per l'host, perché usa `ring` e `getrandom`;
- `sim` si compila senza `std`, cioè solo con i suoi moduli puri;
- sul target x86_64 senza SSE, `sha2` usa l'implementazione software.

Un crate nuovo entra nel controllo da solo, se dichiara `no_std`.

## 7. Prossimi passi, in ordine

1. **SMP:** tabella MADT di ACPI, avvio degli altri core (INIT-SIPI su x86, PSCI su ARM64), tipo di ogni core (veloce o a basso consumo), salvataggio dello stato vettoriale per task (XSAVE). Serve per lo scheduler multicore e per l'intento.
2. **Cache su ARM64** (CLIDR e CCSIDR) e varianti NEON nel kernel ARM64.
3. **Driver di classe:** xHCI con USB HID e mass storage (i crate `xhci` e `hid` esistono già), HD Audio, virtio-net e virtio-blk.
4. **GPU:** virtio-gpu, poi Intel. NVIDIA tramite GSP: **da verificare** (licenze, stato di Nova).
5. **Hardware reale:** profilo e autotest su almeno un PC x86-64 e una macchina ARM64.
