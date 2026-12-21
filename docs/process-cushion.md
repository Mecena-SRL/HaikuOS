# Cuscinetto del processo: nativo, Linux, VM, Android, Windows, Mac

Stato: fasi 1 e 2 fatte (`cushion/`, personalità Linux nel kernel x86-64). Ipotesi non misurate: **da verificare**.
**Decisione di Ivan (09/12/2026): prima la Linux leggera, poi la VM.**
Estende [architecture.md](architecture.md) §2.5 (microkernel per programma), [app-sandbox.md](app-sandbox.md),
[compat-layer.md](compat-layer.md) (strati 4-6), [cpu-runtime.md](cpu-runtime.md) (ISA nativa o ospite).

## 1. Idea (Ivan, 09/12/2026) e parere

Ogni processo ha un **cuscinetto**: lo strato tra il programma e il monolite. Il programma crede di avere una macchina
sua (la quota: thread, RAM, GPU, VRAM). Il cuscinetto ha una **personalità**, scelta al lancio e fissa per tutta la vita:

| Personalità | Programmi | Come | Costo in più |
|---|---|---|---|
| **Nativa** ("risonanza") | app HaikuOS | messaggio diretto al monolite (`SYS_MSG`), nessuna traduzione | zero: è il percorso di oggi |
| **Linux leggera** (ABI) | ELF Linux statici, poi dinamici con `ld.so` del pacchetto | la trappola `syscall`/`svc` torna al cuscinetto nello stesso processo; il cuscinetto risponde da solo o manda `Call` al monolite | un rimbalzo per syscall (**da misurare**); poche KB |
| **Linux completa** (VM) | tutto Linux: `.deb` con dipendenze, glibc, servizi, Android (§5) | kernel Linux vero come ospite (VT-x/AMD-V con EPT/NPT, ARM EL2 con stage 2); i suoi dispositivi virtio li serve il cuscinetto, che parla coi nostri microkernel tramite il monolite | 128-256 MB per VM e avvio in secondi (**da misurare**); codice privilegiato nuovo (§3) |
| **Windows** (VM) | `.exe` | VM con Windows **dell'utente** (licenza sua, mai distribuita da noi) | come sopra, più pesante; GPU solo di base |

Parere: l'idea è giusta ed è la stessa strada presa dai sistemi maggiori, in due tempi:
- traduzione delle syscall in spazio utente: Fuchsia [Starnix](https://fuchsia.dev/docs/concepts/starnix/syscalls)
  (con il "restricted mode", [RFC-0261](https://fuchsia.dev/docs/contribute/governance/rfcs/0261_fast_and_efficient_user_space_kernel_emulation));
- Microsoft è passata dalla traduzione (WSL 1) a un kernel Linux vero in una VM leggera (WSL 2) per avere
  compatibilità completa ([confronto ufficiale](https://learn.microsoft.com/windows/wsl/compare-versions)).

Quindi **tutte e due**: la leggera gira ovunque ci sia una MMU, anche su ARMv7 e x86 a 32 bit; la VM dà la compatibilità
completa dove la CPU ha la virtualizzazione. Il "virtualizzare basi Linux dentro i microkernel" di Ivan è la VM:
il Linux ospite parla col nostro kernel solo tramite dispositivi virtio.

Coerenza con [compat-layer.md](compat-layer.md): resta valido "niente emulazione della CPU". Una VM **non** emula: il codice
ospite gira sulla stessa CPU. Cambia invece una cosa: la VM aggiunge codice privilegiato (§3), che va tenuto minimo.

## 2. Dove sta il cuscinetto

- **Nativa:** niente. La chiamata va al monolite come oggi (`userland::Monolith::call`).
- **Linux leggera, oggi (fase 2):** `syscall` in ring 3 dà #UD (EFER.SCE resta spento, nessun ingresso veloce nuovo).
  Se lo slot ha la personalità Linux e l'istruzione è `0F 05`, la trappola chiama `cushion::translate` (funzione pura,
  senza `unsafe`, senza memoria: non può rovinare il kernel) ed esegue l'azione con gli stessi controlli delle app native
  (`Space::bytes`, `Sandboxes::handle`). Un'app nativa che usa `syscall` resta fermata come prima. Il monolite non cambia.
- **Linux leggera, dopo (fase 3):** quando il cuscinetto avrà stato (file aperti, `mmap`, più processi) si sposta
  **dentro il processo** (ring 3 / EL0), come una libreria: la trappola rimbalza al suo ingresso. Se il programma lo rovina,
  danneggia solo sé stesso: le risorse le concede comunque il monolite (`Call`).
- **VM:** nel kernel solo il minimo hardware (entrare nell'ospite, uscire, consegnare il motivo dell'uscita).
  Il resto (virtio console, disco, rete, schermo) è un programma in ring 3 nel processo della VM, come in KVM + VMM.
  RAM dell'ospite = pagine concesse dal registro (`ledger`); vCPU = thread concessi. La `Revoke` ferma vCPU;
  togliere RAM a un ospite vivo richiede un balloon virtio (**da verificare**).

## 3. Sicurezza

- Il monolite non cambia: Linux, Windows, Android non entrano mai nel codice che decide.
- Rifiuto di base: ogni syscall non elencata risponde `-ENOSYS` (niente `fork`, `execve`, `ptrace`, `mount`, `reboot`, file per ora).
- W^X anche per i programmi Linux: `mprotect` scrivibile + eseguibile → `-EACCES`.
- Scrittura solo su stdout/stderr del processo (fase 1).
- VM: l'hypervisor è superficie d'attacco privilegiata nuova (fuga dall'ospite = guasto grave). Regole: codice minimo
  per architettura, dispositivi emulati solo in ring 3, nessun passthrough di dispositivi all'inizio (VT-d esiste già: `mk/src/vtd.rs`).
- Firmware e immagini ospiti sono dati non fidati come i pacchetti ([compat-layer.md](compat-layer.md) §4).

## 4. Limiti per macchina (macchine di Ivan, [hardware-compatibility.md](hardware-compatibility.md) §7)

| Macchina | Nativa | Linux leggera | VM Linux / Android | Windows (VM) | macOS |
|---|---|---|---|---|---|
| Game Boy Advance | sì | no (niente MMU, 288 KB) | no | no | no |
| Nexus 7 2013 / ARMv7 | sì | sì (armhf statici) | **da verificare** (estensioni di virtualizzazione di Krait; poca RAM: 2 GB) | no | no |
| x86 a 32 bit (PAE+NX) | sì | sì (i386 statici) | solo con VT-x, RAM poca: in pratica no | no | no |
| PC i5 + GTX 1060 | sì | sì | sì (VT-x + EPT) | sì, licenza dell'utente | no |
| MacBook Pro 2019 (Intel) | sì | sì | sì (VT-x) | sì, licenza dell'utente | no (sotto) |
| Mac Apple Silicon | sì | sì (arm64) | sì se HaikuOS parte in EL2 (**da verificare**) | Windows ARM: licenza **da verificare** | no (sotto) |
| Telefoni ARM64 | sì | sì | spesso no: molti produttori tengono EL2 per sé (**da verificare** per modello) | no | no |

**macOS:** la licenza Apple permette VM di macOS solo su un Mac che esegue già macOS
([analisi](https://eclecticlight.co/2022/08/04/virtualisation-on-apple-silicon-macs-8-how-apple-limits-vms/)). Con HaikuOS
come sistema principale non c'è una strada lecita: per le app Mac resta il doppio avvio.

## 5. Android: cosa è realistico

| Pezzo | Cos'è | Realismo |
|---|---|---|
| APK | ZIP firmato con `classes.dex`, risorse, `lib/<abi>/*.so` | Leggerlo: alto (ZIP già in `office/`) |
| DEX + ART | bytecode eseguito dal runtime ART (AOSP, Apache 2.0) | ART è riusabile per licenza, ma vuole bionic e un kernel Linux con binder, memfd, futex, epoll. Strada realistica: **AOSP intero nella VM Linux**, come [Waydroid](https://wiki.archlinux.org/title/Waydroid) (contenitore con binder nel kernel ospite). Riscrivere ART da zero: no |
| Librerie native `.so` | arm64-v8a, armeabi-v7a, x86_64, x86 | Girano solo sulla CPU giusta. Su PC x86 le app **solo ARM** richiedono traduzione della CPU (libhoudini, libndk_translation: chiuse), esclusa da "niente emulazione": non partono |
| Servizi Google Play | proprietari, solo dispositivi certificati | Non disponibili. microG (Apache 2.0) copre una parte; banche e giochi con Play Integrity non partono |
| Schermo, tocco, audio | SurfaceFlinger, HAL dentro l'AOSP ospite | virtio-gpu/input/sound verso i nostri microkernel |

Massima compatibilità Android = AOSP nella VM, su macchine con virtualizzazione: sì per app Java/Kotlin e per app con librerie
della stessa CPU; no per Play Services certificati. Senza virtualizzazione (Nexus 7 se Krait non la ha, molti telefoni) servirebbe
binder e il resto dentro la personalità Linux leggera: lavoro lungo, **da verificare** dopo le fasi 2-4.

## 6. Fase 1 fatta: `cushion/` (misurata)

`cushion::translate(arch, nr, args) -> Act`: syscall Linux x86-64 e AArch64 → azione (`Mono(Call)`, `Out`, `OutV`, `Tls`,
`Brk`, `Protect`, `Ret`). `no_std`, senza `unsafe`, senza allocazione; compila per `x86_64-unknown-none` e `aarch64-unknown-none`.

Misura su `puts("ciao")` (glibc 2.39, Ubuntu, `strace`):

| Binario | Dimensione | Syscall diverse |
|---|---|---|
| senza libc (assembly) | 4,7 KB | 2: `write`, `exit_group` |
| glibc statico | 785 KB | 13 |
| glibc dinamico | 16 KB (+ `libc.so`) | 19 (in più file: `openat`, `mmap`, `pread64`, `read`, `close`...) |

Prova con `strace --inject`: il glibc statico stampa "ciao" ed esce con 0 anche se `set_robust_list`, `rseq`, `prlimit64`,
`readlinkat`, `getrandom`, `fstat` falliscono con `ENOSYS`, `ioctl` con `ENOTTY` e `set_tid_address` risponde 1.
Servono davvero solo `arch_prctl`, `brk`, `write`, `exit_group`; `mprotect` deve riuscire (con `ENOSYS` glibc si ferma:
"cannot apply additional memory protection after relocation"). È la politica di `cushion/`.
Test: `cargo test -p haiku-cushion` (4 test: traccia vera x86-64, AArch64, rifiuti, limiti).

## 7. Fasi

1. **Fatta:** traduttore `cushion/` e politica misurata.
2. **Fatta (x86-64):** personalità per slot (`user::LINUX`), `syscall` tradotta nella trappola #UD (`user::linux_syscall`),
   `write` su seriale e terminale di prova, `exit_group` → `Exit` al monolite. Programma `apps/linux/ciao.s`
   (`apps/bin/linux-ciao-x86_64.elf`, 4,7 KB): lo **stesso file** su Linux e in QEMU stampa "ciao da Linux" e "ENOSYS ok".
   Riga `[ok] programma Linux in ring 3` in `x86/scripts/test-qemu.sh`. Il kernel cresce di 4 KB (programma di prova compreso).
2b. `Tls`, `Brk`, `Protect`, `OutV` (oggi `-ENOSYS`) e il glibc statico, dopo "app più grandi di 4 KB"
   ([app-sandbox.md](app-sandbox.md) §6); ARM64 (`svc` con personalità Linux).
3. File (`openat`, `read`, `close`) su Kintsugi tramite `Read`; poi `mmap` e i binari dinamici con `ld.so`.
4. VM x86-64: VMX + EPT minimi nel kernel, VMM in ring 3 con virtio-console; un Linux minimo (kernel + initramfs) scrive sulla console.
5. VM ARM64 (EL2, stage 2), poi virtio disco/rete/schermo.
6. Android: AOSP x86_64/arm64 nella VM, binder nel kernel ospite.
7. Windows nella VM: solo su richiesta di Ivan.

## 8. Da verificare

- Costo del rimbalzo per syscall (QEMU, poi hardware).
- RAM minima di una VM Linux utile e di AOSP.
- Virtualizzazione su Krait (Nexus 7), su Apple Silicon con HaikuOS in EL2, sui telefoni.
- Quanti `.deb` reali girano con la personalità leggera rispetto alla VM.
