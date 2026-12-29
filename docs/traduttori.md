# Ogni programma su ogni processore

## Il principio (Ivan, 28/12/2026)

Il programma vede la macchina che si aspetta; sotto, il sistema porta le richieste all'hardware vero.
Quindi **si traduce solo il codice proprio del programma**: grafica, suono, disco, rete e librerie di sistema
escono subito verso codice nostro, nativo del processore vero.

```
programma  →  cuscinetto del sistema d'origine (Linux, Windows, Mac, DOS, Android), in sandbox
                 │ codice del programma: diretto, oppure tradotto
                 │ librerie e chiamate: sempre nativo
                 ▼
           monolite (quote)  →  microkernel hardware
```

Il cuscinetto è il «microkernel software». Il traduttore è solo la sua CPU: non conosce né dischi né schede.
Gira dentro il processo dell'app (ring 3 / EL0, pagine W^X). **Nel kernel non entra nulla del traduttore.**

## Quanto costa (misurato)

`apps/a64` (ARM64 → x86-64) del 28/12, su una macchina cloud x86-64. Tre giri di programmi piccoli e sintetici: valgono come ordine di grandezza.

| Lavoro | Nativo | Tradotto | Interpretato (`step`, un giro) |
|---|---|---|---|
| Calcoli interi | 0,39 s | 0,79 s (2×) | 8,7 s (22×) |
| Logica (ordinare, tabelle) | 0,045 s | 0,115 s (2,6×) | 3,2 s (70×) |
| Virgola mobile | 0,060 s | 0,08-0,16 s (1,4-2,6×) | 6,0 s (circa 100×) |
| Copiare memoria | 0,15 s | 0,34 s (2,3×) | non misurato |

Uscire dal codice tradotto verso una funzione nostra costa **7,6 ns** (una chiamata nativa: 1 ns).
Conviene quindi per ogni funzione che lavora più di qualche nanosecondo.
Stima da questi numeri: se un programma passa l'80% del tempo nelle nostre librerie, a 2,5× va in tutto a **1,3×**.

## Cosa serve, caso per caso

| Programma ↓ / computer → | PC 64 bit | PC 32 bit | ARM 64 bit | ARM 32 bit |
|---|---|---|---|---|
| x86 64 bit | diretto | interprete, molto lento | traduttore | interprete |
| x86 32 bit | **diretto** (modo compatibile: fatto per Linux, `cushion/src/compat.rs`; per Windows la base c'è) | diretto | traduttore | interprete |
| x86 16 bit (DOS, Windows 3.1) | interprete | interprete | interprete | interprete |
| ARM 64 bit | traduttore (`apps/a64`) | interprete | diretto | interprete |
| ARM 32 bit | interprete, poi traduttore | interprete | diretto se la CPU ha AArch32, se no interprete | diretto |
| PowerPC (vecchi Mac) | interprete, poi traduttore | interprete | interprete | interprete |

Limiti veri:
- Su PC a 32 bit i programmi a 64 bit hanno meno di 4 GB e vanno decine di volte più piano: quelli pesanti no. Si avvisa prima di avviarli.
- Molte CPU ARM recenti (e tutte quelle Apple) non eseguono più il codice a 32 bit.
- `a64` assume che gli indirizzi del programma siano quelli veri: per un computer a 32 bit servirà una traduzione anche degli indirizzi.
- Oggi `a64` compila solo per x86-64 (assembly anche in `step`): su altri computer va prima reso portabile.

## La forma comune

**Niente forma intermedia.** Con un solo traduttore veloce e una sola uscita (x86-64) sarebbe codice in più.
Si riconsidera al secondo traduttore veloce verso un altro processore (x86 → ARM64), tirando fuori allora le parti davvero uguali.

In comune c'è solo la forma, per ogni processore ospite:
- un crate `no_std` in `apps/` (`a64`, poi `x86cpu`, `a32`, `ppc`);
- `Cpu` (i registri), `step` (un'istruzione: riferimento delle prove), `jit` solo dove le misure lo chiedono;
- due uscite: funzione nostra (nativa) e chiamata di sistema, interrupt o errore. `a64` le ha come puntatori (`call`, `trouble`),
  `x86cpu` torna `Stop::{Int, Halt, Fault}` e passa memoria e porte dal trait `Bus`.

La scelta «nativo o ospite» esiste già: `mk/src/cpu_runtime.rs` (non ancora collegata ai caricatori).

| Traduttore | Chi lo scrive | Lo usano anche |
|---|---|---|
| `apps/a64` | thread Mac | Android |
| `apps/x86cpu` (16/32 bit, su main) | thread DOS | x86 su ARM (`apps/x86lin`) |
| `apps/x64` (x86-64) | questo thread (kernel a 32 bit) | x86 su ARM |
| `apps/a32` | thread del GBA | Android |
| `apps/ppc` | thread del Mac (dal 28/12) | Mac vecchi |

## Ordine

1. x86 a 32 bit diretto sui PC a 64 bit: nessun traduttore, sblocca molti programmi Windows e Linux. Fatto per Linux ([compat-layer.md](compat-layer.md) §0).
2. `a64` e `x86cpu` (thread Mac e DOS).
3. Traduttore veloce x86 → ARM64, per telefoni e Mac Apple Silicon.
4. 64 bit su computer a 32 bit: per ultimo.

## x86 senza un processore x86 (`apps/x86lin`)

La macchina del cuscinetto fatta in software: le istruzioni del programma le eseguono `x86cpu` (i386) e `x64` (x86-64),
le chiamate restano quelle di `cushion`. `no_std`, si compila per ARM64. Sul banco programmi statici veri (C con glibc,
Rust) danno la stessa uscita del processore vero (`cushion/tests/interprete.rs`). È un interprete: lento, decine di volte.

`x64` ha registri interi, SSE2 e l'x87 di `x86cpu`. CPUID dichiara un x86-64 di base: chi vuole SSE4 o AVX a tutti i
costi non parte. La virgola mobile x87 (`long double`) è a 64 bit invece di 80.

Sul kernel ARM64 la usa `apps/x86arm`: un'app isolata (EL0) con dentro cuscinetto e interpreti, che il kernel carica in
blocchi da 2 MB (`arm64/src/x86.rs`, feature `x86`). In QEMU girano quattro programmi Linux x86-64 senza libc, con `fork`,
thread e segnali (`arm64/scripts/test-x86.sh`). È una prova d'avvio: niente disco, finestra o rete, e l'uscita va sul seriale.

Per il traduttore il kernel lascia all'app una finestra di 4 MB: un blocco alla volta passa da scrivibile a eseguibile e
ritorno (`svc` 101), mai insieme; il resto dell'app non cambia permessi.

### Il traduttore (`apps/x64/src/jit.rs`)

Su ARM64 `x86lin` traduce a blocchi il codice x86-64: dati, conti interi, pila e salti diventano istruzioni ARM che lavorano
sui registri in memoria; memoria, flag e scorrimenti passano dalle funzioni dell'interprete, e il resto lo esegue
l'interprete. Si traduce solo da pagine non scrivibili; se cambiano, si butta. Prova: blocchi a caso contro l'interprete
(`apps/x64/tests/jit.rs`, anche con `qemu-aarch64`). In QEMU, contro il solo interprete: `vettori` 4,8 volte più veloce,
`coro` 1,8 (il suo ciclo ha un'istruzione SSE, che per ora lo spezza). Tempi di un processore emulato, da rifare su uno vero.

Da fare per andare più veloce: SSE tradotto, blocchi che si chiamano da soli, registri e memoria senza passare da funzioni.

Mancano: aprire un programma dalla scrivania su ARM, il traduttore per i 32 bit, SSE per i programmi a 32 bit.

## Kernel a 32 bit (`x86/kernel32`, a parte)

| Fatto | Manca |
|---|---|
| Avvio dalla stessa ISO su CPU con PAE, NX e SSE2 (kernel compresso LZ4) | Dischi NVMe e USB |
| Memoria PAE con W^X, heap, eccezioni, timer | USB, Wi-Fi; microfono mai provato |
| Sandbox e app ELF32 in ring 3 (`apps/ciao`) | App isolate dentro la scrivania, più core |
| Installazione dalla chiavetta live su disco IDE o SATA, con la stessa procedura del 64 bit | |
| Rete via cavo (Intel e1000, Realtek, PCnet, igb) e Browser con siti cifrati | |
| Audio Intel HDA e AC97 col motore `haudio`: Musica suona | |
| La scrivania di `desk`, con tastiera e mouse PS/2 e orologio | |
| Accesso con password e casa cifrata, come il 64 bit | |
| Documenti salvati con Kintsugi su dischi IDE e SATA (AHCI), in `/carta` (dalla chiavetta live i dischi non si toccano) | |

Provato con `x86/scripts/test-i686.sh` e `test-i686-install.sh` in QEMU, mai su un PC vero.
Il codice è quello del kernel a 64 bit dove si può (`desk`, `mk`, `e820.rs`, `mouse.rs`, `rtc.rs`, `font.rs`, `ata.rs`, `atadisk.rs`, `carta.rs`, `ahci.rs`, `pci.rs`, `blkbase.rs`, `e1000.rs`, `nicpci.rs`, `netio.rs`, `tlsio.rs`, `snd.rs`, `sndpci.rs`, `sndregs.rs`, `kintsugi`).
