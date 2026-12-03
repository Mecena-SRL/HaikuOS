# Grafo del progetto (Graphify)

Mappa viva di moduli e dipendenze. Va aggiornata ad ogni PR.

## Moduli

| Modulo | Tipo | Dipende da | Ruolo |
|---|---|---|---|
| `mk/src/bus.rs` | host, no_std | `mk` | Canale tra microkernel e monolite: regole fisse, messaggi 64 byte, coda per endpoint, stop; test in `mk/tests/bus.rs`, `docs/microkernel-layers.md` |
| `mk/src/ledger.rs` | host + x86-64 + ARM64, no_std | `mk` | Registro quote del monolite: CPU/GPU/RAM/VRAM per app, riserva 5-10%, quota fissa, revoca; prova all'avvio nei due kernel; test `mk/tests/ledger.rs`, `docs/monolith-resources.md` |
| `sched/src/cores.rs` | host + x86-64 + ARM64, no_std | `sched` | Una casella di lavoro per core senza lock; `pick` sceglie i core dal dominio di clock e dalla quota del monolite; usato da `smp::run` nei due kernel |
| `mk/src/proto.rs` | host + kernel, no_std | `mk` | Messaggi fissi monolite <-> driver/app: Request, Grant, Revoke, Usage, Release, Deny, Fault |
| `mk/src/ring.rs` | host, no_std | `mk` | Coda SPSC in memoria condivisa (`Ring`, `Link`), campanello; usata dal canale nei kernel |
| `mk/src/chan.rs` | host, no_std | `mk` | Canale verso un driver: pool di buffer con proprietario, `Device`, guasti; concessioni `call_rw`/`call_ro`; usato da `nic.rs`, `vgpu.rs`, `blkdev.rs` (`MkBlock`), `ac97.rs` (`MkAudio`) |
| `mk/src/fdt.rs` | host, no_std | `mk` | Device tree minimo: RAM totale; usato da `arm64/src/main.rs` (`dtb_ram_kb`) |
| `arm64/src/mkdev.rs` | ARM64 | `arm64` | Schermo, suono e tocco come `chan::Device`; usati da `main.rs` |
| `mk/src/vtd.rs` | host, no_std | `mk` | Formati VT-d: radice, contesto, tabelle di secondo livello, guasti |
| `x86/kernel/src/iommu.rs` | x86-64 | `x86/kernel` | IOMMU VT-d: DMAR da ACPI, dominio di base, `isolate`, `take_fault`; feature `iommu`; prova `scripts/test-iommu.sh` |
| `x86/kernel/src/mkbell.rs` | x86-64 | `x86/kernel` | Campanello tra core: misura polling/IPI/adattivo all'avvio, riga `[ok] campanello tra core` |
| `docs/gpu-nvdriver-studio.md` | doc | - | Studio di nvdriver: cosa prendiamo (idee) e cosa scartiamo (codice, sblocchi) |
| `docs/firmware-sandbox.md` | doc | - | Design: firmware del produttore confinato (tipo A, sul dispositivo) o in gabbia (tipo B, sulla CPU); elenco chiuso, IOMMU |
| `mk/src/supervisor.rs` | host, no_std | `mk` | Guasti dei driver: watchdog, riavvio con limite, stop, `Fault::encode` |
| `mk/src/selftest.rs` | x86-64, ARM64 | `mk` | Prova del canale all'avvio; righe `[ok] canale mk` nei test QEMU |
| `mk/src/sandbox.rs` | host, no_std | `mk` | Layer di sandbox delle app: permessi (`haiku-caps`), revoca, tetto, quota dinamica via `ledger::Quota`, messaggi neutri 12 byte; test in `mk/tests/sandbox.rs`, `docs/app-sandbox.md` |
| `sched/src/governor.rs` | host, no_std | - | Politica multicore: core meno carico sotto il 90%, clock a livelli alzato solo con coda lunga, occupazione = tempo occupato/finestra; domini di clock Sistema (circa 1/4 dei core, tetto 1200 MHz) e Pesante (il resto, base 2000 MHz), `split(n)`; test inline |
| `mk/src/sandbox.rs` (contenuto) | host, no_std | `mk` | Chiamate di contenuto dell'app: disegno, lettura file, rete, audio; permesso prima, limiti fissi poi; test in `mk/tests/app_calls.rs`, dati in `mk/tests/app_data.rs` |
| `caps/` | host, no_std | - | promesse per processo a bit, solo restringibili (kernel-study riga 15), test inline |
| `sched/` | host, no_std | - | quote fisse per CPU, round robin, interi (kernel-study riga 16), test inline |
| `setup/` | OS, `no_std` | - | logica primo avvio |
| `sysapps/` | OS, `no_std` | - | browser ed editor di script |
| `sim/` | host | - | simulatore monolite, agente, filtro messaggi |
| `sim/src/simcard.rs` | host, no_std | `mk` | SIM (UICC): APDU ISO 7816, lettura file, PIN, ICCID/IMSI, test in `sim/tests/telefono.rs`, `docs/telefono-radio-sim.md` |
| `sim/src/baseband.rs` | host, no_std | `sim/radio` | Driver astratto del modem: frame da un `Link` a byte verso `Baseband`, nessun AT; test `sim/tests/telefono_modem.rs` |
| `sim/src/sim7600.rs` | host, no_std | `sim/baseband` | Livello AT confinato del SIM7600G-H: `Link` verso `baseband.rs`, CFUN/CREG/CPIN, chiamate (ATD, ATA, CHUP, CLIP), SMS (CMGS, CMT), dati (CGDCONT, ATD*99# verso PPP); eventi tipizzati `Voce`, `Modem` dell'app in `apps/phonecore/src/telephony.rs` (`AtModem` in `apps/phone/src/at.rs`). Test `telefono_sim7600.rs`, `telefono_voce.rs` |
| `net/src/ppp.rs` | host, no_std | `net` (Nic) | Client PPP per i dati del modem (dopo `ATD*99#`): HDLC/FCS, LCP, PAP, IPCP con DNS; `PppNic` collega smoltcp. Test `net/tests/ppp.rs`, interop reale con slirp in `net/tests/ppp_slirp.rs` |
| `sim/src/gnss.rs` | host, no_std | — | Posizione: NMEA RMC/GGA e `+CGPSINFO` del SIM7600, solo interi; doc `docs/sensori-radio.md` |
| `sim/src/imu.rs` | host, no_std | `sim/i2c` | ICM-20948 + bussola AK09916: accelerazione, rotazione, campo magnetico, verso dello schermo, scossa |
| `sim/src/radio_fm.rs` | host, no_std | `sim/i2c` | Si4732/Si4735: FM con RDS, onde medie/lunghe/corte, ricerca e scansione; test `sim/tests/sensori.rs` |
| `sim/src/bsc.rs` | host, no_std | `sim/i2c` | Controller I2C del Raspberry Pi (BSC) dietro `Mmio`; test `sim/tests/bsc.rs` |
| `rpi/` | Raspberry Pi 3/4, no_std | `sim7600`, `radio`, `bsc`, `imu`, `radio_fm` | Kernel del telefono vero: console mini UART, modem su PL011, I2C1, schermo 480×800 (mailbox) con `apps/strumenti`, rotazione; `rpi/scripts/test-rpi.sh` (QEMU raspi3b + modem finto); doc `docs/raspberry-pi.md` |
| `apps/strumenti/` | host, no_std | `haiku-gui` (Canvas) | Schermate posizione/mappa (traccia GPS), radio (scansione, RDS), bussola con inclinazione e giroscopio (atan2 intero), rete dati (`Rete`: APN, IP, DNS); test `apps/strumenti/tests/schermate.rs` |
| `apps/phonecore/` | host, no_std + alloc | - | Logica di Telefono, Messaggi, Rubrica: `Phone`, `Modem`, `SimModem`, `Book`; usata da `apps/phone`, `sim` e `desk`; test nei moduli |
| `sim/src/dati.rs` | host, std | `sim7600`, `net/ppp`, `apps/strumenti` | Dati mobili: APN sul modem, poi PPP, stato in `Rete`; test `sim/tests/dati_ppp.rs` (modem finto). Manca il collegamento nel kernel `rpi` |
| `desk/src/apps/{phone,tools}.rs` | host + kernel, no_std + alloc | `phonecore`, `apps/strumenti` | Telefono/SMS e Strumenti (mappa, radio, bussola, giroscopio, rete) sulla scrivania; Contatti su `Book` |
| `sim/src/radio.rs` | host, no_std | `mk` | Radio telefono: macchina a stati di attach dietro `Baseband` (modem filtrato, nessun AT), test in `sim/tests/telefono.rs` |
| `sim/src/call_audio.rs` | host, no_std | `audio` | Audio chiamata: voce su canale proprio, musica a zero in chiamata, test in `sim/tests/telefono_audio.rs` |
| `sim/src/display.rs` | host, no_std | `mk` | Schermo telefono: profilo 480x800, memoria framebuffer, rotazione, bersagli touch (48 px, da verificare), test in `sim/tests/telefono_schermo.rs` |
| `sim/src/touch.rs` | host, no_std | - | Tocco telefono: contatti grezzi in tocco, pressione lunga, scorrimento; soglie da verificare, test in `sim/tests/telefono_tocco.rs` |
| `sim/src/phone_power.rs` | host, no_std | - | Alimentazione telefono: schermo spento, sospensione, sveglia, blocco per chiamata; tempi da verificare, test in `sim/tests/telefono_alimentazione.rs` |
| `sim/src/display.rs` (tablet) | host, no_std | `mk` | Profilo tablet 1280x800 orizzontale, stesse regole del telefono; test in `sim/tests/tablet_schermo.rs` |
| `sim/src/multitouch.rs` | host, no_std | - | Multi-tocco fino a 10 dita: pizzico, rotazione, scorrimento a più dita, tocco e pressione lunga; atan e radice approssimate; test in `sim/tests/multitocco.rs` |
| `sim/src/virtio_input.rs` | host, no_std | `multitouch`, `touch` | Input virtio (QEMU ARM64 virt): decodifica eventi Linux in contatti di tocco, protocollo MT-B e tocco singolo; test in `sim/tests/virtio_input.rs` |
| `arm64/src/vinput.rs` | OS, ARM64 | `sim/virtio_input`, `sim/multitouch` | Tablet virtio-input su QEMU virt (virtio-mmio v2, polling): stampa i contatti di tocco; test `arm64/scripts/test-virtio-input.sh` (QMP) |
| `arm64/src/fb.rs` | OS, ARM64 | - | Schermo su QEMU virt: framebuffer XRGB8888 consegnato con `ramfb` (fw_cfg DMA); tocco disegnato a schermo; test `arm64/scripts/test-display.sh` (screendump QMP) |
| `arm64/src/vsound.rs` | OS, ARM64 | - | Audio su QEMU virt: virtio-sound (uscita PCM S16 48 kHz stereo, onda quadra); test `arm64/scripts/test-audio.sh` (backend wav) |
| `arm64/src/fb.rs` (tablet) | OS, ARM64 | `sim/display` | Profilo tablet su QEMU virt (feature `tablet`): schermo 1280x800 orizzontale, tempi tablet 120 s / 300 s; test `arm64/scripts/test-tablet.sh` (screendump QMP) |
| `arm64/src/main.rs` (alimentazione) | OS, ARM64 | `sim/phone_power` | Alimentazione su QEMU virt: schermo spento e sospensione dopo inattività, sveglia col tocco; test `arm64/scripts/test-alimentazione.sh` (feature `prova-alim`, screendump QMP) |
| `sim/src/phone_power.rs` (tablet) | host, no_std | - | Tempi di alimentazione per dispositivo (`with_timeouts`), tablet 120 s e 300 s da verificare; test in `sim/tests/tablet_integrazione.rs` |
| `ps2/` | `no_std` lib, test host | - | decoder PS/2 puro, `ByteSource` + `pump`, replay host |
| `trace/` | `no_std` lib | - | buffer circolare fisso per tracce |
| `discovery/` | `no_std` lib | - | FDT compatible e RSDP ACPI, senza I/O |
| `gba/` | OS, Game Boy Advance | - | ROM GBA |
| `games/kart/` | `no_std` lib + host | - | kart 3D: fisica, giri, IA, render a prospettiva (`render.rs`), `docs/kart-3d.md` |
| `x86/` | OS, x86-64 | - | loader Multiboot2 (CPUID, framebuffer 15/16/24/32 bit), kernel `no_std`, test QEMU |
| `arm64/uefi/` | OS, ARM64 UEFI | - | app UEFI (`BOOTAA64.EFI`), GOP, stampa su ConOut, test QEMU_EFI + ramfb |
| `arm64/` | OS, ARM64 | - | kernel `no_std` su QEMU virt: EL1, seriale PL011, timer generico (polling), MMU identità (2 GB, blocchi da 1 GB) |
| `gui/` | host | - | desktop e window manager |
| `memcore/` | host, no_std | - | buddy su bitmap, pool a slot fissi, W^X (kernel-study righe 12-14), test inline |
| `office/src/ods.rs` | host, no_std | formats | ODS in sola lettura, test inline |
| `sim/` (formati) | - | - | rimossi: duplicavano `office/` |
| `office/src/snappy.rs` | host, no_std | - | Snappy a blocchi, test inline |
| `office/src/pages.rs` | host, no_std | snappy, zip | testo Pages da IWA, **da verificare** |
| `devtools/` | host, std | - | manifest, ordine di build, build runner, package manager, installazione da sorgente (`install.rs`), nucleo IDE, progetto, SHA-256, CLI `hdev` |
| `packages/hermes/` | host, pacchetto | `devtools` | Hermes Agent pinnato (NousResearch/hermes-agent), venv in `<prefix>/lib/hermes` |
| `shell/` | `no_std` lib | - | shell minima: comandi `help`, `version`, `echo`; `hdev`/`hermes` rispondono non disponibili. Test host. Il kernel la chiama dopo il primo avvio |
| `elfload/` | `no_std` lib | - | caricatore ELF32 i386 (ET_EXEC): valida intestazione e PT_LOAD, copia in memoria. Test host. Il salto all'entry è nel kernel (da fare) |
| `memiso/` | `no_std` lib | - | isolamento per programma (i686, 2 livelli): mappe utente per pagina, nessuna sovrapposizione, niente spazio kernel. Test host. Non ancora attivo (CR3) |
| `updfetch/` | `no_std` lib | `web`, `sha2`, `ed25519-compact` | aggiornamenti: manifest firmato Ed25519 (chiave fissata a compilazione, `HAIKU_RELEASE_PUBKEY`), niente build vecchie, SHA-256 dell'immagine; firma con `devtools sign` |
| `desk/src/lock.rs` | `no_std` | `haiku-setup` (PBKDF2) | password della schermata di blocco: hash, attesa crescente dopo 3 errori (fino a 5 min); pannello "Password e sicurezza" in Impostazioni; il kernel salva l'hash in `/sistema/password` su Kintsugi |
| `desk/src/apps/web.rs` | `no_std` | `haiku-browser`, `web` | Browser nella scrivania: schede, indirizzi, pagine interne; rete dal kernel con `set_net` (`netio::desk_connect`, solo http e IPv4 letterale finché mancano DNS e TLS nel kernel) |
| `desk/src/apps/{calendar,clock,contacts,mail,mini}.rs` | `no_std` | `desk` | App minime: Calendario, Orologio, Contatti, Posta (dati in memoria); `mini.rs` = pezzi comuni (pulsanti, righe, campi) |
| `tls/` | host, no_std | RustCrypto `hkdf`, `sha2` | TLS 1.3 passo 1: HKDF, HkdfLabel, Derive-Secret; test RFC 5869. Handshake e RFC 8448 da fare |
| `tools/recompiler/` | host, std | serde_json | ricompilatore C -> Rust via LLM, verifica con `cargo test`; vedi `docs/recompiler.md` |
| `games/napoletane/` | host, no_std | `haiku-gui` (feature `view`) | carte napoletane: Scopa, Scopone, Briscola, Asso piglia tutto; IA a livelli, gioco a turni, rete host/client, vista vettoriale. Vedi `docs/napoletane.md` |
| `games/gwent/` | `no_std` core + host std | gui | Gwent a console: regole, mazzi, IA, render 1920×1080 e 800×480, test inline |
| `studio/` | `no_std` + alloc, host std (CLI, MCP) | `haiku-engine` (raster), `haiku-gui` (vfont) | Haiku Studio: editor di giochi stile RPG Maker, formato `.hgame`, motore (eventi, battaglie turni/ATB/mostri, kart Mode 7, strategia iso), arte vettoriale con autotile, stili d'epoca, mascotte, synth chiptune, italiano naturale e procedure guidate, server MCP, giocatore automatico; demo in `games/` (faro, mostri, kart, citta). Vedi `docs/game-editor-architecture.md` |
| `engine/src/raster.rs` | `no_std` | - | rasterizzatore vettoriale AA (spostato da `games/chess`, che lo riesporta) |
| `x86/kernel/src/paging.rs` | OS | linker (`__text_end`, `__rodata_end`) | W^X e NX: tabelle di pagina del kernel rifatte (4 KB per l'immagine, 2 MB per il resto), EFER.NXE, CR0.WP; prova con feature `prova-wx`; `app_space`: CR3 per app (copia del kernel + PML4[1] utente) |
| `x86/kernel/src/user.rs` | OS x86-64 | `mk::userland`, `paging::app_space`, `idt` (gate 0x80, RSP0 per core), `smp::POOL` | App in ring 3 dietro la sandbox: `int 0x80` con messaggi da 12 byte, guasti isolati; thread di app sui core pesanti (`run_thread`); prova all'avvio con 4 app + 1 app a più thread |
| `arm64/src/user.rs` | OS ARM64 | `mk::userland`, `mmu::app_space`/`switch`, vettori EL0 in `main.rs`, `smp::POOL` | App in EL0 dietro la sandbox: `svc #0`, TTBR0 per app, thread sui core pesanti; prova all'avvio con 4 app + 1 app a più thread |
| `mk/src/userland.rs` | host, no_std | `mk::sandbox`, `mk::ledger` | Parte comune delle app isolate: `Space` (puntatori controllati), `Monolith` (chiamata, guasto), app di prova; 2 test |
| `x86/kernel/src/apic.rs` | OS | `idt` (`set_irq`), `timer` | APIC locale: PIC mascherato, timer periodico 1000 Hz calibrato sul TSC, `idle()` con `hlt` nel ciclo della scrivania |
| `x86/kernel/src/ac97.rs` | OS | PCI | Driver audio AC97: 48 kHz stereo, anello DMA senza interrupt |
| `x86/kernel/src/studiomode.rs` | OS | `studio` | Haiku Studio a schermo intero (F6 o app della scrivania via `desk.rs`), 4 demo (Ctrl+O), salva su `kfs.rs` in `/documenti`, audio via `ac97.rs` (`x86/scripts/shots-studio.py`, `shots-desk-studio.py`) |

## Stato

- `x86/`: CPU (long mode, SSE2) e framebuffer generico (#204 unita). 16 bit non verificato in QEMU.
- `arm64/`: avvio EL1, seriale PL011 (#205 unita). Timer generico (polling), MMU identità (#206 unita). GICv2 e interrupt UART per la tastiera (#207 unita). `arm64/uefi/`: app UEFI verificata in QEMU: questa PR. Timer con interrupt (PPI 30) (#209 unita). GOP (#210 unita). `arm64/uefi/src/gfx.rs`: formato pixel generico (RGB8, BGR8, maschere 16/24/32 bit), desktop con etichette (font da `gba/src/font.rs`, #212 unita). `input.rs`: tastiera UEFI, launcher (#213 unita). `calc.rs`: calcolatrice (#214 unita). `term.rs`: terminale a riga (#215 unita). `rtc.rs`: orologio PL031 (#216 unita). Temi e app SET (#217 unita). `docs.rs` e `editor.rs`: testi incorporati, editor; FILE, READ, DOC, EDIT, WEB: questa PR. `fs.rs`: file system UEFI (FAT sulla ESP), FILE/READ/EDIT con salvataggio: questa PR. `net.rs`: scheda di rete SNP del firmware (MAC, collegamento), WEB mostra lo stato: questa PR. `tcp.rs`: stack minimo ARP, IPv4, TCP client, HTTP/1.0 GET; WEB con `G`: questa PR. Non ancora: DNS, HTTPS, hardware reale.
- `devtools/`: manifest, ordine di build, verifica SHA-256 (#158 unita).
- Build runner: `build.rs` + `hdev` (#162 unita).
- Package manager: `pm.rs` (indice, risoluzione, installazione atomica; questa PR).
- IDE: nucleo `ide.rs` (buffer con annulla) e `project.rs` (file e load/save; questa PR). GUI da fare: la finestra la fornisce il desktop.

## Suite office (`office/`, `no_std`, solo `core`)

| Modulo | Dipende da | Ruolo |
|---|---|---|
| `text.rs` | - | testo a dimensione fissa, formato `.txt` |
| `inflate.rs` | - | DEFLATE senza allocazioni |
| `zip.rs` | `inflate` | ZIP in lettura (stored, DEFLATE) e scrittura (stored) |
| `formats.rs` | `zip` | testo di docx e odt, scrittura docx e odt |
| `pdf.rs` | `inflate` | PDF in sola lettura (font semplici e Identity-H) |
| `sheet.rs` | `zip`, `formats` | fogli: CSV, xlsx, formule |
| `slides.rs` | `zip`, `formats` | presentazioni: formato nativo, lettura e scrittura pptx |

Stato: tappe 1-3 unite (#121, #171, #174). Scrittura pptx minima verificata con LibreOffice. Rinviato: `.pages`.
