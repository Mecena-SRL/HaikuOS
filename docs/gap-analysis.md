# Carenze di HaikuOS rispetto a macOS, Windows e Ubuntu

> Fotografia di `main` al 2 dicembre 2026 (dopo la PR #447). Letto il codice, non solo i documenti.
> "Oggi" vale per HaikuOS. La colonna "Stato dell'arte" descrive macOS, Windows e Ubuntu a memoria:
> dove non c'è una fonte è **da verificare**. Le voci chiuse il 2 dicembre 2026 sono segnate ✅.

## 1. In una frase

HaikuOS ha una scrivania ricca e tante app, ma è provato solo in QEMU, usa un solo core e
tiene tutto il codice nel kernel (nessun programma separato). La distanza più grande non è
l'interfaccia: è **sicurezza strutturale** (isolamento dei programmi) e **uso dell'hardware**.

## 2. Kernel

| Area | Oggi | Stato dell'arte | Prossimo passo |
|---|---|---|---|
| Processi separati | No: app e driver vivono nel kernel x86-64, ring 0 | Processi in ring 3 con memoria propria (tutti e tre) | Ring 3 con CR3 per programma (`paging::app_space`) |
| Chiamate di sistema | No | `syscall` con tabella fissa | `syscall`/`sysret` con una porta sola verso il monolite |
| Interrupt | ✅ Timer APIC a 1000 Hz e `hlt` nel ciclo della scrivania: in QEMU CPU dal 100% al 12–15% (PR #461). Input ancora in polling | APIC/MSI-X, CPU ferma quando non c'è lavoro | IOAPIC per tastiera e mouse, MSI-X per i driver |
| Multi-core (SMP) | Un solo core | Tutti i core | Avvio degli AP via ACPI MADT, poi `sched` per CPU |
| Due kernel x86 | `kernel/` (i686) e `x86/kernel` | Uno | Spostare il primo avvio in x86-64, eliminare i686 |
| Microkernel per risorsa | Contratto nel kernel per 6 driver | n/a (scelta nostra) | Collegare i driver nuovi (rete, GPU, audio) al contratto |

## 3. Uso dell'hardware

| Classe | Oggi | Stato dell'arte | Prossimo passo |
|---|---|---|---|
| CPU | 1 core; ✅ riposo con `hlt` | Tutti i core, stati C/P | SMP, poi stati P |
| GPU | Dietro lo stesso contratto ([gpu-driver.md](gpu-driver.md)): virtio-gpu 2D/3D (QEMU), Intel dall'8ª all'11ª generazione, AMD Navi 10-14, NVIDIA Pascal (GTX 10). Calcolo e copia sullo schermo del firmware, lavori divisi fra più schede. Le tre famiglie vere sono provate su schede finte, mai su una scheda vera | Ogni GPU, 3D e video dalla scheda, più schermi, risparmio di energia | Prova sulle macchine di Ivan; poi Adreno 320 e le altre famiglie ([gpu-famiglie.md](gpu-famiglie.md)) |
| Audio | Intel HDA, AC97, USB Audio, MIDI, cuffie Bluetooth, un motore unico a bassa latenza (`docs/audio.md`); solo in emulatore | Intel HDA, USB Audio, Bluetooth | Prova su PC vero, HDMI, DSP dei portatili dal 2020 |
| USB | ✅ xHCI comune (`xhci.rs`): tastiere e mouse HID boot (`usbhid.rs`), rete ECM, NCM e RNDIS, hub. Un controller ha un solo padrone | xHCI, hub, chiavette, telefoni | Archiviazione di massa |
| Dischi | ATA, AHCI, NVMe | Uguale | Prove su SATA/NVMe reali |
| Rete cablata | e1000, virtio-net, DHCP, NAT, WireGuard | Uguale e altro | Driver Realtek/Intel moderni, **da verificare** |
| Wi-Fi, Bluetooth | Wi-Fi: parte comune a ogni scheda pronta e provata con un AP simulato (`wifi/src/mac.rs`: reti trovate, autenticazione, associazione, WPA2 e WPA3 fino alle chiavi; 10/12/2026). Chiavetta USB AR9271: driver nel kernel (`x86/kernel/src/ar9271.rs`: riconoscimento, endpoint, firmware dalla sandbox, avvio HTC), firmware aperto `htc_9271-1.4.0.fw` nella ISO e verificato da `fwbox` (impronta e licenza); chip acceso ed EEPROM letta (MAC, dominio; `wifi/src/ar9271.rs`), reset del chip, PLL, tabelle, sintonia, valori della scheda (`ar9271_reset.rs`) , potenza di trasmissione per velocità (`ar9271_power.rs`, uguale ad ath9k su 285 EEPROM casuali), registri del MAC: code, interruzioni, tempi, DMA (`ar9271_pcu.rs`), calibrazione iniziale: portante, amplificatore, rumore (`ar9271_cal.rs`), ricezione avviata con trame e reti viste (`ar9271_rx.rs`), cambio di canale (`ar9271_chan.rs`), trasmissione con interfaccia e nodi sul firmware (`ar9271_tx.rs`) scansione attiva dei canali 1-13 e collegamento, in secondo piano e da soli all'avvio (22/12/2026), a reti aperte, WPA2 e WPA3 (`ar9271::connect` nel kernel, BSSID e filtro da stazione con `chan::join`; 11/12/2026). Scelta della rete dalle Impostazioni o col comando `wifi`; dati cifrati in CCMP verso la rete unica (`wifi/src/traffic.rs`; 22/12/2026), provati con una chiavetta e tre reti finte. Mancano ANI e 802.11n. Bluetooth: HCI sans-io (`bt/`: avvio, inquiry estesa, annunci LE, nomi) e controller USB nel kernel (`x86/kernel/src/btusb.rs`); ricerca, abbinamento (SMP) e uso di tastiere e mouse LE dalla scrivania (22/12/2026), cuffie e casse (23/12/2026) col loro microfono (27/12/2026), firmware di Intel, Realtek, MediaTek e Qualcomm (27/12/2026), provati contro dispositivi finti | Sì | Prova su chiavetta vera; Bluetooth: tastiere classiche |
| Alimentazione | Spegni e Riavvia dal menu (ACPI S5, `x86/kernel/src/acpi.rs`, prova `test-poweroff.sh` su pc, q35 e UEFI). Sospensione S3 nel kernel (`acpi::suspend`, prova `test-s3.sh` su pc e q35, `docs/power.md`). Batteria e alimentatore da AML (`aml/`, `battery.rs`, prova `test-battery.sh`, percentuale nella barra). Mancano "Sospendi" nella scrivania (servono i driver che si rimettono in piedi dopo S3) | Sospensione, ibernazione, batteria | Ripristino dei dispositivi dopo S3, prova di EC e batteria su portatile vero |
| Più schermi, EDID | Nelle macchine virtuali un secondo schermo per chi guarda (Scena, 22/12/2026); sulle schede vere no | Sì | Le uscite delle schede vere, EDID, la scrivania su più schermi |
| Hardware reale | Mai provato | — | Un PC di prova con avvio da chiavetta |

## 4. Interfaccia

| Area | Oggi | Stato dell'arte | Prossimo passo |
|---|---|---|---|
| Scrivania | Barra, dock, finestre, tiling, scrivanie virtuali, Mission Control, ricerca, notifiche, centro di controllo | Uguale | Sostanzialmente alla pari |
| Accelerazione | Compositore software; sfondo su GPU | Composizione su GPU | Composizione finestre su virtio-gpu |
| Immagini vere | Nessun decodificatore PNG/JPEG: le foto sono generate | Tutti i formati | Lettore PNG (inflate già presente) |
| Accessibilità | Nessuna (lettore schermo, contrasto, ingrandimento) | Completa | Ingrandimento e contrasto alto, poi lettore schermo |
| Lingue | ✅ Italiano e inglese in tutta l'interfaccia (il disegno del testo passa da `lang::tr`, `desk/src/lang.rs`), scelta salvata in `/Library/Language` (10/12/2026) | Decine | Date e frasi con numeri ("8 elementi"); altre lingue = nuova tabella |

## 5. App di base

| App | Oggi | Stato dell'arte | Prossimo passo |
|---|---|---|---|
| File, Terminale, Testo, Impostazioni, Calcolatrice, Foto, Musica, Anteprima, Dizionario, Caratteri, Dischi | Sì, nella scrivania | Sì | Collegarle ai file veri (Kintsugi) dove ancora in memoria |
| Browser | ✅ Nella scrivania (lanciatore, dock, ricerca). Rete solo http verso IPv4 letterale; niente JavaScript | Browser completo | DNS e TLS nel kernel, poi immagini |
| Posta, Calendario, Contatti, Orologio | ✅ Versioni minime sulla scrivania: mese e promemoria, ora/cronometro/timer, rubrica con ricerca, posta con arrivo e in uscita. Tutto in memoria, la posta non invia | Sì | Salvataggio su Kintsugi; account posta (IMAP/SMTP su TLS) |
| Office | Lettura/scrittura DOCX, ODT, XLSX, PPTX, PDF in `office/` | Suite completa | App Documenti sulla scrivania |
| Negozio app / pacchetti | `hdev` e package manager sull'host | App Store, Microsoft Store, apt | Pacchetti firmati installabili dal sistema |

## 6. Desktop, tablet, telefono

| Forma | Oggi | Stato dell'arte | Prossimo passo |
|---|---|---|---|
| Desktop x86-64 | Funziona in QEMU | macOS, Windows, Ubuntu | Hardware reale |
| Desktop ARM64 | Interfaccia semplice via UEFI in QEMU, non la scrivania | macOS (Apple Silicon), Windows ARM | Portare `desk/` su ARM64 |
| Tablet | Profilo schermo 1280×800, multi-tocco, tastiera virtuale: solo logica | iPadOS, Android | Scrivania in modalità tocco su ARM64 virt con input virtio |
| Telefono | App telefono, SIM, radio: solo logica sull'host | iOS, Android | Avvio su un telefono con bootloader sbloccabile, **da verificare** |

## 7. Sicurezza

| Area | Oggi | Stato dell'arte | Prossimo passo |
|---|---|---|---|
| Isolamento delle app | Prima app di prova isolata dietro la sandbox: ring 3 su x86-64, EL0 su ARM64 (`user.rs`, `docs/app-sandbox.md`); fuori dal kernel anche Calcolatrice, Orologio, Dizionario e Calendario (10-11/12/2026), disegnati con comandi resi dalla scrivania; il blocco schermo resta nel monolite (percorso fidato); le altre app della scrivania sono ancora nel kernel | Sandbox per app (macOS, Windows AppContainer, Snap/AppArmor) | Ring 3 con spazio proprio per app |
| Permessi delle app | ✅ Manifest nell'ELF (nota `Haiku`), richiesta all'utente all'apertura, scelta salvata in `/Library/Permissions`, revoca mentre l'app gira (10/12/2026) | Permessi per app con richiesta all'utente | Dopo ring 3: manifest di permessi per programma, controllati dal monolite |
| Accesso | ✅ La schermata di blocco chiede la password (PBKDF2), con attesa crescente dopo gli errori; si imposta in Impostazioni (PR #455). Prima entrava con Invio | Password, biometria | Chiederla al primo avvio della scrivania |
| Aggiornamenti | ✅ Firmati Ed25519 con chiave fissata a compilazione, niente build vecchie (PR #451). Prima solo SHA-256 | Firmati (tutti e tre) | Generare la chiave di rilascio vera fuori dal repo (`devtools pubkey`) |
| Avvio verificato | ✅ ISO: GRUB rifiuta config, loader e kernel senza firma valida (`mkiso.sh`, `test-verified-boot.sh`). ✅ GRUB firmato per Secure Boot con chiave propria (`test-secure-boot.sh`, [secure-boot.md](secure-boot.md)). Disco BIOS senza controllo | Secure Boot, catena firmata | Shim firmato Microsoft (avvio senza registrare la chiave) |
| W^X / NX, ASLR, CFI | ✅ W^X (PR #459). ✅ ASLR delle app (10/12/2026): ELF PIE caricati a base casuale, ~27 bit su x86-64, ~18 su ARM64; il kernel applica le rilocazioni solo nei dati. ✅ CFI su ARM64: BTI sulle pagine di codice e PAC sugli indirizzi di ritorno, se la CPU li ha (QEMU `-cpu max`). x86-64: app compilate con `endbr64` (IBT) | W^X, ASLR, CFI | ASLR del kernel; IBT/shadow stack su x86-64 da accendere e provare su hardware vero (QEMU non ha CET) |
| Cifratura disco | Kintsugi cifrato con Argon2id | FileVault, BitLocker, LUKS | Già pari sulla carta, **da verificare** su hardware |
| Firewall, VPN | NAT con firewall a stato, WireGuard | Sì | Pari sulla carta |
| Multi-utente | Un solo utente admin | Più utenti, permessi file | Utenti e proprietari dei file su Kintsugi |

## 8. Ordine di lavoro

Fatto il 2 dicembre 2026: aggiornamenti firmati (#451), password allo sblocco (#455), W^X/NX (#459), APIC e CPU a riposo (#461), browser nella scrivania.

1. Sicurezza strutturale: ring 3 con spazio proprio per app (fatto per le app di prova), poi permessi per programma, avvio verificato.
2. Hardware: IOAPIC, SMP, Intel HDA, xHCI.
3. App: salvare su disco calendario, contatti e posta; lettore PNG; DNS e TLS per il browser.
5. Forme: scrivania su ARM64, poi tablet in modalità tocco.

Bloccato dall'hardware (12/12/2026): tutto quello che segue va provato su macchine vere prima di costruirci sopra. GPU Intel, AMD e NVIDIA: i driver sono scritti, ma provati solo su schede finte (22/12/2026, [gpu-driver.md](gpu-driver.md)). Chiavetta Wi-Fi AR9271: radio, scansione e collegamento. Bluetooth: controller, tastiere e mouse veri. In generale: avvio da chiavetta USB su un PC di prova (Ivan).
