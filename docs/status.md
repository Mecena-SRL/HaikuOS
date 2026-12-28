# Stato del progetto

> Analisi aggiornata delle carenze rispetto a macOS, Windows e Ubuntu: [gap-analysis.md](gap-analysis.md) (2 dicembre 2026).

> Fotografia di `main` (PR #262). Tutto ciò che non è stato provato su hardware è **da verificare**. Dettagli nei documenti linkati: questa pagina non li ripete.

## Funziona (verificato in simulatore o test host)

- **Scrivania configurata (`desk/`):** l'ambiente scelto con il configuratore (104 risposte) gira nel kernel x86 in QEMU con 512 MB: barra dei menu, dock fluttuante, finestre con semafori, tiling, scrivanie virtuali, Mission Control, Spotlight, Cmd+Tab, Centro di controllo, notifiche; app File, Foto, Musica, Anteprima, Terminale, Testo, Calcolatrice, Impostazioni. Compositore software, nessuna GPU (vedi [desk.md](desk.md)).

- **Avvio x86-64 in QEMU:** controllo CPU, schermo a 800×600×24 e 1280×800×32 (vedi [architecture.md](architecture.md) §12).
- **ARM64 in QEMU virt:** avvio UEFI, GOP, desktop con 9 icone, launcher, app CALC, file system FAT, rete minima con HTTP GET (vedi [architecture.md](architecture.md) §12).
- **App di sistema native x86 (QEMU):** file manager, terminale e impostazioni con salvataggio su disco ATA; menu dell'app, ridimensionamento finestre. Screenshot con `x86/scripts/shots-apps.py` (QEMU senza KVM: verificato il comportamento, non i tempi) (vedi [gui-system.md](gui-system.md)).
- **App di sistema, logica:** registri, connessioni, dischi, monitor, meteo, audio, video, timer, scacchi, distruggi file. Test sull'host (vedi [apps-system.md](apps-system.md), [apps-connected.md](apps-connected.md), [apps-media.md](apps-media.md)).
- **Gestore password, core cifrato:** archivio Ascon con sblocco, modifica e salvataggio. Test in `gba/host/test_vault.rs` (vedi [memory-security.md](memory-security.md)).
- **Icone e sfondi:** 60 icone SVG (`icons/`), 5 sfondi HD (`design/wallpapers/`), mockup HD (`design/hd/`).
- **API di rendering:** `rect_rounded`, `line`, `icon_vec`, `menu` nel trait `Canvas` con test (vedi [vector-render-api.md](vector-render-api.md)).
- **Giochi, solo logica:** citybuilder (core e vista grafica), pinball (fisica e punteggio), platformer (test in `games/platformer/tests/logic.rs`).
- **Carte napoletane:** Scopa, Scopone, Briscola, Asso piglia tutto con IA a livelli, gioco a turni, rete host/client e vista vettoriale; test host e schermate; nel kernel x86 con F5, provato in QEMU (vedi [napoletane.md](napoletane.md)).
- **Haiku Studio (`studio/`):** editor di giochi (mondo, mappe con autotile, livelli e blocchi, database, bibbia, storia, eventi, suoni, preset), programmazione in italiano e procedure guidate, motore con dialoghi, negozio, battaglie a turni/ATB, creature da catturare, corse di kart in Mode 7 e strategia/città in isometrico, 8 stili d'epoca, 10 mascotte originali, musica chiptune, server MCP con playtest. Quattro demo si finiscono dall'inizio alla fine (test automatici). Nel kernel x86 con F6 e audio AC97, provato in QEMU (vedi [game-editor-architecture.md](game-editor-architecture.md)).
- **Scacchi (`games/chess`):** regole complete con perft verificato, motore a 8 livelli, SAN/PGN/FEN, orologio, interfaccia vettoriale. Test sull'host; aperto dalla scrivania x86 e provato in QEMU (vedi [chess.md](chess.md)).

- **File system Kintsugi:** copy-on-write con albero di Merkle (BLAKE3), snapshot, cloni, reflink, deduplica, compressione, cifratura, mirror e RAID Reed-Solomon (parità 1-3) auto-riparanti su dischi di taglie diverse, tiering SSD/HDD, TRIM, rimozione e ridimensionamento dei dischi a caldo, Argon2id, lavoro parallelo, invio incrementale; test di crash e a modello sull'host, avvio nel kernel x86-64 in QEMU (vedi [kintsugi.md](kintsugi.md)).
- **Memoria unificata nel kernel x86-64 (`unimem/`):** le app in ring 3 usano tutta la RAM del PC, RAM compressa, VRAM libera e un disco di scambio dedicato, cifrato; il sistema impara quali parti di un programma tenere in RAM. Provata in QEMU; CPU e schede usano le stesse pagine (vedi [fusion-memory.md](fusion-memory.md) §7 e §8).
- **Modelli linguistici (`llm/`) e app Assistente:** modelli GGUF che girano sul computer, sulla memoria unificata, con processore e scheda; stessi risultati di llama.cpp sui modelli del catalogo. Nel kernel x86-64, provato in QEMU, mai su hardware vero (vedi [modelli-linguistici.md](modelli-linguistici.md)).
- **App Dischi (`apps/disks`):** partizioni GPT, formattazione (Kintsugi, Kintsugi cifrato, FAT32), ridimensionamento a caldo di Kintsugi, primo soccorso, operazioni in coda con anteprima; GPT verificata con sgdisk e parted, FAT32 con fsck.fat; schermate da 480×272 a 1920×1080; nel kernel con F7 sui dischi veri, pool di sistema protetto (vedi [disks-app.md](disks-app.md)).
- **Motore web:** pagine vive con JavaScript, stili, animazioni, film e web app offline, a confronto con Chromium (vedi [browser-roadmap.md](browser-roadmap.md)).

## Solo mockup o piano

- Mockup HD di desktop, app e icone: superati dalla scrivania configurata (`desk/`).
- Compatibilità hardware per classe: piano, senza driver nuovi ([hardware-compatibility.md](hardware-compatibility.md)).
- Desktop options e bibbia grafica: decisioni, non implementazione ([desktop-options.md](desktop-options.md), [graphic-bible.md](graphic-bible.md)).
- Ricompilatore C→Rust: design e prototipo ([recompiler.md](recompiler.md)).
- Layer di compatibilità: programmi Linux e Windows da terminale fatti, Mach-O proposta ([compat-layer.md](compat-layer.md)).
- Office, file system e risorse: piani e prototipi ([office-suite.md](office-suite.md), [filesystem-roadmap.md](filesystem-roadmap.md), [resource-microkernels.md](resource-microkernels.md)).
- Kart: non presente nel repo.

## Serve hardware reale

- **Game Boy Advance:** tutto il codice gira solo in emulatore (mGBA). Nessuna misura su ARM7TDMI reale (vedi [feasibility-gba.md](feasibility-gba.md)).
- **Salvataggio su disco x86:** manca il driver disco. Il ramo AHCI è in corso e va provato su disco SATA reale.
- **Firmware UEFI reale e GPU:** il 16 bit e il GOP reale non sono verificati.
- **Tempi di risposta e memoria reale:** tutte le misure di [architecture.md](architecture.md) §5–6 sono da verificare.

## Prossimi tre passi

1. **Tastiera e mouse USB:** sui PC con solo USB (MacBook, molti desktop in UEFI) oggi manca l'input; il kernel è x86-64 da tempo.
2. **Salvataggio su disco:** collegare la configurazione e lo store al file system reale.
3. **Desktop collegato:** file manager, terminale e impostazioni fatti; restano browser, editor e lettore sul file system della scrivania e il salvataggio dei file.

Graphify non è accessibile da questo ambiente: le voci da riportarci sono in [graphify-pending.md](graphify-pending.md).
