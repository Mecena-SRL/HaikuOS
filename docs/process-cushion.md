# Cuscinetto del processo: nativo, Linux, VM, Android, Windows, Mac

Stato: Linux leggera fatta su x86-64 (`cushion/` + `x86/kernel/src/linux.rs`, §6). Ipotesi non misurate: **da verificare**.
**Decisione di Ivan (09/12/2026): prima la Linux leggera, poi la VM.**
Estende [architecture.md](architecture.md) §2.5 (microkernel per programma), [app-sandbox.md](app-sandbox.md),
[compat-layer.md](compat-layer.md) (strati 4-6), [cpu-runtime.md](cpu-runtime.md) (ISA nativa o ospite).

## 1. Idea (Ivan, 09/12/2026) e parere

Ogni processo ha un **cuscinetto**: lo strato tra il programma e il monolite. Il programma crede di avere una macchina
sua (la quota: thread, RAM, GPU, VRAM). Il cuscinetto ha una **personalità**, scelta al lancio e fissa per tutta la vita:

| Personalità | Programmi | Come | Costo in più |
|---|---|---|---|
| **Nativa** ("risonanza") | app HaikuOS | messaggio diretto al monolite (`SYS_MSG`), nessuna traduzione | zero: è il percorso di oggi |
| **Linux leggera** (ABI) | ELF Linux statici e dinamici, coi file del loro pacchetto | la trappola `syscall` arriva al cuscinetto (`cushion::Session`), che risponde da solo: processi, memoria, file, segnali | una trappola per syscall (**da misurare**); circa 200 KB di kernel |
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
- **Linux leggera:** ogni programma ha uno **spazio di indirizzi tutto suo, senza il kernel dentro**. Del kernel si vede
  solo una finestra di 4 pagine in cima (`0xFFFF_FF00_0000_0000`: ingressi delle trappole, GDT/TSS, IDT, stack), mai
  accessibile dal programma. Così i programmi a indirizzo fisso (il python e il gcc di Ubuntu) trovano libera tutta la
  metà bassa. `syscall` dà #UD (EFER.SCE spento): la trappola torna al kernel, che chiama `Session::step`.
  `cushion/` è senza `unsafe` e senza dipendenze: conosce la macchina solo dal trait `Machine` (mappa pagina, fai girare).
- **VM:** nel kernel solo il minimo hardware (entrare nell'ospite, uscire, consegnare il motivo dell'uscita).
  Il resto (virtio console, disco, rete, schermo) è un programma in ring 3 nel processo della VM, come in KVM + VMM.
  RAM dell'ospite = pagine concesse dal registro (`ledger`); vCPU = thread concessi. La `Revoke` ferma vCPU;
  togliere RAM a un ospite vivo richiede un balloon virtio (**da verificare**).

## 3. Sicurezza

- Il monolite non cambia: Linux, Windows, Android non entrano mai nel codice che decide.
- Rifiuto di base: ogni syscall non elencata risponde `-ENOSYS` (niente `ptrace`, `mount`, `reboot`, moduli).
- W^X anche per i programmi Linux: scrivibile + eseguibile → `-EACCES`. I JIT non partono (Node solo con `--jitless`).
- I file che vede sono solo quelli che gli dà chi lo lancia (trait `Files`): il resto del disco per lui non esiste.
- `fork` crea processi **della sessione**, non del sistema: chiusa la sessione spariscono tutti.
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
come sistema principale non c'è una strada lecita per macOS intero: resta il doppio avvio. I singoli programmi del Mac girano invece nel
layer, con una libreria di sistema scritta da noi ([compat-layer.md](compat-layer.md) §0.4).

## 5. Android: cosa è realistico

**Superato il 28/12/2026:** Android gira dentro il cuscinetto Linux, senza VM ([android.md](android.md)). Sotto resta lo studio.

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

## 6. Linux leggera: cosa fa oggi (21/12/2026)

Una `Session` è un albero di processi Linux: `fork`/`vfork`/`exec`, thread, futex, segnali con gestore, pipe, socket fra
processi (anche con un nome, coi descrittori che passano), rete TCP e DNS (con permesso), porte in ascolto che vede solo l'app stessa, `epoll`, `eventfd`, `timerfd`, timer POSIX, `poll`, terminali (`termios`, e quelli che un programma si apre da sé:
`/dev/ptmx`, `cushion/src/tty.rs`), memoria e semafori di System V (`ipc.rs`), `mmap` di file (caricati a pagine quando servono;
quello condiviso è la stessa memoria per tutti i processi, e torna nel file a `msync` o quando nessuno lo tiene più), `inotify` che non segnala mai niente, memoria
copiata solo alla scrittura, script `#!`, `/dev` e `/proc` essenziali (anche i processi, per `htop`). ELF fissi e PIE, statici e con `ld.so`.

Provata su un PC con `ptrace` al posto del kernel (`cushion/tests/host`): i programmi sono quelli **veri di Ubuntu**, non
ricompilati. Funzionano: una quarantina di comandi, `bash` con script e pipe, `python3`, `perl`, `git`, `xz`, `gcc` e
`make`, `rustc` e `cargo run`, programmi Go e Rust con thread, Node 22, Java, Chromium 158.

**Codice generato al volo (JIT).** Una pagina non è mai scrivibile ed eseguibile insieme, nemmeno per chi lo chiede: resta com'era finché
qualcuno non la usa nell'altro modo, e allora cambia stato (`mem.rs`). Due viste dello stesso file si comportano come una sola pagina.

**App fatte di più programmi.** Ogni app ha il suo D-Bus (`dbus.rs`), che non esce dalla sandbox: fa partire i servizi che l'app si porta dentro.
Un descrittore spedito in un socket arriva col byte con cui è partito. Una risposta da scrivere in una pagina ancora nel file si scrive
alla fine della chiamata (`Mem::late`): prima si rifaceva la chiamata, e i byte già letti andavano persi.

| Manca | Effetto |
|---|---|
| Porte in ascolto visibili da fuori, UDP oltre al DNS | niente server, niente `ping` |
| `signalfd` | errore pulito, quasi tutti ripiegano |
| Programmi a 32 bit | niente Steam |
| Scheda video | finestre e 3D li disegna il processore ([compat-layer.md](compat-layer.md) §0.3) |
| ARM64 | la parte comune c'è, manca il `Machine` di quel kernel |

**Dal Terminale:** `./programma` (anche in catena, con `>`, `<`, `&&`, `$(...)`). La finestra fa da xterm (`desk/src/vt.rs`:
colori, `vi`, `less`), la riga di comando riprende quando il programma ha finito. Il programma vede **solo** la cartella in cui si
è e i file scritti nella riga, al loro percorso vero (`desk/src/linux.rs`: `Root`); il resto è una radice finta in memoria.
Chiudere la finestra ferma tutti i suoi processi. Dentro `$(...)`, script e `xargs` ha due secondi.

**Memoria:** al massimo tre quarti delle pagine libere all'avvio; sotto 8 MB liberi il programma si ferma, non il sistema. Le pagine
vengono dalla riserva sotto 1 GB e, finita quella, in prestito dalla memoria unificata (`unimem::lend`,
[fusion-memory.md](fusion-memory.md) §7), che le riprende appena il programma le lascia. Anche i file creati in memoria sono fatti
di queste pagine, con lo stesso tetto, e `mmap` di un file usa le sue senza copiarle.

**Velocità:** `vfork` presta la memoria del padre invece di copiarla; chi scrive in fila riceve 16 pagine per volta; l'ora si legge
senza entrare nel sistema (`apps/linux/vdso.s`, una pagina uguale per tutti, sui cicli della CPU).

Test: `cd cushion && cargo test --release` (usa i programmi del PC); `cargo test --release --test linux` in `desk/`. Nel kernel: riga `[ok] programma Linux in ring 3` di
`x86/scripts/test-qemu.sh` (`apps/linux/ciao.s`, `apps/linux/muro.s`: processi, copia alla scrittura, kernel fuori dalle tabelle).

Memoria, file, thread e terminale servono uguali ai programmi Windows (`win.rs`, [compat-layer.md](compat-layer.md) §0.1): un processo
con `Proc::win` ha le funzioni di Windows al posto delle chiamate di Linux.

## 7. Fasi

1. **Fatta:** traduttore e politica misurata.
2. **Fatta (x86-64):** `Session`, spazio di indirizzi separato, pagine a 4 KB (`mem::FRAMES`, poi la memoria unificata).
3. **Fatta:** programmi Linux dal Terminale.
4. **Fatta:** app `.hlw` ([compat-layer.md](compat-layer.md) §0).
5. VM x86-64: VMX + EPT minimi nel kernel, VMM in ring 3 con virtio-console; un Linux minimo (kernel + initramfs) scrive sulla console.
6. VM ARM64 (EL2, stage 2), poi virtio disco/rete/schermo.
7. Android: senza VM, piano in [android.md](android.md) (binder fatto).
8. Windows: layer nativo, non VM (decisione di Ivan, 21/12/2026).

## 8. Da verificare

- Costo di una syscall Linux (QEMU, poi hardware).
- RAM minima di una VM Linux utile e di AOSP.
- Virtualizzazione su Krait (Nexus 7), su Apple Silicon con HaikuOS in EL2, sui telefoni.
- Quanti `.deb` reali girano con la personalità leggera rispetto alla VM.
