# Profilo macchina e adattamento

> Stato: v1 implementata su x86-64 (verificata in QEMU), vedi §7. Tutto ciò che è segnato **da verificare** è un'ipotesi non misurata.
> Legato a [architecture.md](architecture.md) (§2, §4, §5), [resource-microkernels.md](resource-microkernels.md) (contratto e caricamento), [hardware-compatibility.md](hardware-compatibility.md) e [graphics-acceleration.md](graphics-acceleration.md).

## 1. Idea

Il sistema impara piano piano a usare bene la macchina su cui gira. Ai primi avvii scopre l'hardware, misura cosa rende di più e salva il risultato in un **profilo macchina**. Durante l'uso corregge le scelte in base ai tempi reali.

Regola di fondo: **impara chi decide, mai chi controlla.**

| Strato | Impara? | Perché |
|---|---|---|
| Monolite | **No, mai** | Regola §4.2 di architecture.md: niente euristiche. Se imparasse, un attaccante potrebbe "insegnargli" a sbagliare. Conteggi, permessi e quote restano fissi. |
| Microkernel hardware (verticali) | Sì | Ognuno scopre e misura solo il proprio settore. |
| Agente di allocazione | Sì | Usa il profilo per scegliere dove e come far girare i programmi, sempre entro le quote. |
| Programma | No | Dichiara solo l'intento (§5). Non sceglie l'hardware. |

## 2. Tre livelli

1. **Scoperta (primo avvio, deterministica).** Si legge ciò che l'hardware dichiara: CPUID, ACPI, device tree, spazio di configurazione PCI. Risultato: numero e tipo di core, cache, istruzioni SIMD, dispositivi presenti. Nessun rischio.
2. **Calibrazione (primo avvio e dopo ogni cambio di hardware).** Micro-benchmark brevi su varianti già scritte e testate: copia di memoria, numero di thread, dimensione dei blocchi, percorso SIMD o scalare. Vince la più veloce su quella macchina. Esempi reali: Linux sceglie all'avvio l'algoritmo XOR/RAID6 più veloce; FFTW salva la sua "wisdom"; ATLAS si calibra all'installazione.
3. **Adattamento (durante l'uso).** Si osservano i tempi reali e si sposta gradualmente la scelta verso la variante migliore (metodo "multi-armed bandit": un po' di prove, soprattutto la scelta migliore). **Da verificare:** se il costo vale il guadagno sulle macchine piccole.

## 3. Regole

1. **Menu finito.** Il sistema sceglie tra varianti già scritte e testate. Non genera e non modifica codice.
2. **Ripiego sicuro.** Ogni scelta ha una variante di base. Se una variante è più lenta, sbaglia o va in timeout, si torna alla base e la variante si segna come scartata.
3. **Budget fisso.** Calibrazione e adattamento hanno una quota di CPU e memoria concessa dal monolite, come ogni altro agente. Il monolite può revocarla.
4. **Reattività prima di tutto.** Gli esperimenti non usano mai le risorse riservate alla risposta in tempo (architecture.md §5).
5. **Modalità deterministica.** Un interruttore congela il profilo. Serve per i test, il debug e la riproduzione dei bug.
6. **Profilo invalidato dal cambio di hardware.** Il profilo contiene un'impronta dell'hardware (id dei dispositivi, quantità di RAM, modello di CPU). Se cambia, si ricalibra.
7. **Profilo leggibile.** Il profilo è un file di testo che l'utente può leggere e cancellare. Cancellarlo riporta ai valori di base.
8. **Limiti fisici rispettati.** Potenza, temperatura e frequenze massime dichiarate dal firmware sono limiti di sicurezza, non suggerimenti. Il sistema non li supera.

## 4. Intento dichiarato dal programma

Ispirato alle classi QoS di Apple: il programma dice **cosa vuole**, i verticali decidono **come ottenerlo** su quella macchina.

| Intento | Esempio | Scelta tipica |
|---|---|---|
| Interattivo | interfaccia, input | core veloci, bassa latenza |
| Calcolo | compilazione, rendering | più core, throughput |
| Sfondo | indicizzazione, backup | core a basso consumo, quando la macchina è libera |
| Risparmio | portatile a batteria | frequenze basse, meno core attivi |

Il programma non può chiedere un core preciso o una frequenza: dichiara solo l'intento. L'agente decide, il monolite fa rispettare le quote.

## 5. Scala

- **GBA:** hardware unico e fisso. Niente da imparare e niente spazio per farlo: profilo precalcolato, compilato nella ROM.
- **ARM64 e x86-64:** le macchine sono tutte diverse. Qui scoperta e calibrazione rendono di più. L'adattamento continuo è opzionale.

## 6. GPU e "capacità nascoste"

### 6.1 Cosa si può leggere senza driver

Senza driver specifico il sistema legge solo ciò che il bus dichiara:

- spazio di configurazione PCI: produttore, modello, classe;
- dimensione delle BAR, cioè le finestre di memoria esposte alla CPU (con Resizable BAR può coprire tutta la VRAM, ma non sempre);
- velocità e larghezza del collegamento PCIe;
- framebuffer UEFI (GOP) per lo schermo.

La quantità reale di VRAM, le frequenze e le unità attive si leggono dai registri della GPU o dal suo firmware: serve un driver specifico. **Da verificare** per ogni famiglia.

### 6.2 Cosa è vero e cosa è leggenda sulle NVIDIA

- **Limiti software veri:** in passato alcune funzioni erano bloccate dal driver, non dall'hardware. Esempi: il limite di sessioni NVENC sulle schede consumer, il limitatore di mining (LHR), la virtualizzazione GPU (vGPU) sulle schede consumer. La comunità le ha sbloccate modificando il driver.
- **Unità disattivate in fabbrica:** sulle GPU moderne core e memoria in eccesso sono disattivati con fusibili fisici (e-fuse) o tagliati. Non si riattivano via software. Su schede molto vecchie a volte era possibile; oggi no. **Da verificare** caso per caso.
- **VRAM "nascosta":** il caso famoso (GTX 970) era 4 GB con 0,5 GB più lenti, non memoria nascosta. Un sistema operativo non trova VRAM in più di quella montata.
- **Firmware firmato:** dalle generazioni Maxwell in poi alcune operazioni (per esempio cambiare frequenza) richiedono firmware firmato da NVIDIA. Per questo il driver libero nouveau restava lento. Da Turing in poi la GPU ha un processore interno (GSP) con firmware proprio. NVIDIA ha pubblicato moduli kernel aperti (2022) e firmware GSP ridistribuibile; in Linux è in corso un nuovo driver in Rust (Nova). **Da verificare** lo stato attuale prima di partire.

Conclusione: il guadagno vero non è "sbloccare" la scheda, ma **usarla bene**: scegliere code di lavoro, formati e dimensioni giuste per quella GPU. Questo è proprio il lavoro di calibrazione del §2.

### 6.3 Ray tracing

Per usare le unità di ray tracing serve tutto lo stack: gestione della memoria della GPU, invio dei comandi, firmware e un compilatore di shader per l'ISA della GPU. È il lavoro più grande di tutto il progetto grafico. Riferimento possibile: Mesa (NVK per NVIDIA, RADV per AMD). **Da verificare** lo stato del ray tracing in quei driver e la licenza dei pezzi riusabili.

Ordine resta quello di graphics-acceleration.md: GOP, CPU con SIMD, virtio-gpu, poi una famiglia nativa. Il ray tracing in hardware viene dopo; prima si può fare su CPU (engine-big-company.md).

### 6.4 Cosa HaikuOS non fa

- Non riscrive firmware o BIOS della scheda.
- Non aggira fusibili, firme o blocchi di sicurezza dell'hardware.
- Non supera limiti di potenza, temperatura o frequenza del produttore.
- Usa firmware proprietario solo se la licenza permette di ridistribuirlo.

Motivo: rischio di danneggiare l'hardware, perdere la garanzia o violare licenze. Coerente con la priorità "sicurezza prima" (architecture.md §8).

## 7. Implementazione (v1)

**Crate puro `profile/`** (`haiku-profile`, Rust `no_std`, solo interi, 26 test sull'host: `cd profile && cargo test`):

- `hw.rs`: descrizione dell'hardware, decodifica di CPUID (SIMD, CPU logiche, CPU ibrida, cache dalla foglia 4) e PCI (dimensione delle BAR, collegamento PCIe), impronta FNV-1a. Profilo precalcolato `Hw::gba()`.
- `tune.rs`: manopole con al massimo 4 varianti. `calibrate` (budget, scarto delle varianti che sbagliano), `pick`/`report` (esplorazione a giro una volta ogni N, media mobile intera, margine del 3%, 4 misure minime), gettoni `grant`/`revoke`, `freeze`, ritorno alla base dopo un guasto.
- `text.rs`: formato `haiku-profilo 1` del §3, impronta, `congela=1`, valori non validi ignorati.
- `intent.rs`: `place(intento, hw, batteria)` → tipo di core e thread.

**Kernel x86-64** (`x86/kernel/src/profile.rs`):

- Scoperta all'avvio: CPUID (foglia 4 su Intel, 0x8000_001D su AMD), RAM, GPU sul bus PCI 0 con misura delle BAR (decodifica spenta durante la prova, poi ripristinata) e capability PCIe.
- Manopola `blit` (copia di ogni quadro sulla scheda video): `copy_nonoverlapping`, `rep movsd`, `rep movsq`. Calibrata copiando lo schermo reale e verificando tre righe; poi adattata in uso a ogni quadro.
- Manopola `fill` (riempimenti nel buffer di lavoro): `slice::fill`, `rep stosd`, `rep stosq`. Calibrata su 64 KB con verifica completa.
- Ogni variante si misura 3 volte (si tiene la migliore); oltre 8 volte la base è scartata. Budget di calibrazione: 250 ms di CPU per manopola.
- Gettoni di esplorazione: il 2% di un secondo, rinnovati ogni 600 quadri. Il profilo si salva su disco (LBA 8064, dopo i salvataggi) dopo la calibrazione e quando l'adattamento cambia scelta.

**v2 (vocabolario delle istruzioni, vedi [hardware-vocabulary.md](hardware-vocabulary.md)):**

- Modulo `isa` nel crate (32 test in totale): estensioni x86-64, livelli v1..v4, firma della CPU, estensioni e core ARM64.
- Il kernel x86-64 abilita SSE e, se possibile, AVX. Le manopole hanno 5 varianti: in più SSE2 e AVX (copia con scritture non temporali). Una variante non eseguibile è segnata non disponibile e non si misura (`Tuner::unavailable`).
- **Autotest:** prima di misurare, ogni variante copia e riempie tratti di lunghezza 0..=40 e 1003 con 8 allineamenti diversi; se sbaglia o scrive fuori dal tratto, si scarta.
- La calibrazione di `blit` misura una striscia di 64 righe: così tutte le varianti entrano nel budget anche sotto emulazione.
- Lo stato vettoriale non si salva tra un task e l'altro: oggi c'è un solo flusso di esecuzione. Con il multitasking servirà XSAVE per task.
- Il kernel ARM64 legge MIDR, ID_AA64ISAR0 e ID_AA64PFR0 e stampa core ed estensioni.

**Verifica in QEMU:** `x86/scripts/test-profile.sh` fa quattro avvii: disco nuovo → autotest, calibra e salva; stesso hardware → carica e salta la calibrazione; RAM diversa → ricalibra; CPU moderna (`-cpu max`) → livello v3, AVX abilitato, 5 varianti. `arm64/scripts/test-qemu.sh` controlla la riga del core ARM64. `test-qemu.sh` controlla anche le righe `[profilo]`. Esempio (QEMU, TCG):

```text
[profilo] cpu AuthenticAMD, 1 core logici, simd sse2, L1d 0 KB L2 0 KB L3 0 KB, RAM 127 MB
[profilo] gpu QEMU/Bochs 1234:1111, BAR 64 MB, PCI (non PCIe) (BAR = finestra per la CPU, non VRAM reale)
[profilo] isa x86-64-v1 (famiglia 15 modello 107 rev 1): sse2 sse3 cx16 lahf
[ok] SSE abilitato, AVX assente o non abilitabile
[profilo] autotest blit: 4 su 4 varianti corrette
[profilo] calibrazione blit: 4 varianti provate, scelta 3 (sse2 nt), scartate 0
[profilo] calibrazione fill: 4 varianti provate, scelta 3 (sse2), scartate 0
```

Limiti noti della v1:

- La CPU di QEMU non espone le cache: risultano 0 KB. Su hardware reale **da verificare**.
- Un solo core (niente SMP): su CPU ibride si conosce solo il tipo del core di avvio. L'intento è calcolato ma non ancora usato da uno scheduler multicore.
- ARM64 e GBA: solo il crate puro (`Hw::gba()`); nessuna integrazione nel kernel.

## 8. Da verificare

1. Formato e posizione del profilo sul file system.
2. Quali micro-benchmark al primo avvio e quanto tempo possono durare (obiettivo: pochi secondi).
3. Se l'adattamento continuo vale il suo costo, misurato su almeno una macchina ARM64 e una x86-64.
4. Stato attuale di Nova, NVK e firmware GSP prima di qualsiasi lavoro su NVIDIA.
