# Fonti dei driver: Linux, Android, Valve, XNU, T2, Asahi, Mesa

> Stato (21/12/2026): mappa e regole **fatte** (crate `hwdb/`, 18 test sull'host). Poi quattro driver, uno per sezione qui sotto: RTL8168, HDA, EHCI, OHCI/UHCI. Tutto ciò che non è provato su macchina vera è **da verificare**.
> Legato a [linux-sources.md](linux-sources.md) (le letture di Linux per Wi-Fi e NVIDIA), [hardware-compatibility.md](hardware-compatibility.md), [gpu-nvidia.md](gpu-nvidia.md), [firmware-sandbox.md](firmware-sandbox.md), [resource-microkernels.md](resource-microkernels.md).

## Richiesta (Ivan, 21/12/2026)

Per CPU, Wi-Fi e il resto: prendere da Linux, Android, Valve, XNU, i kernel per Mac T2 e Apple Silicon e ARM 32/64 tutto ciò che riguarda hardware, moduli, controller; riscriverlo nei nostri microkernel e farlo andare bene col monolite. Per le GPU: microkernel derivati dai driver aperti e, per NVIDIA, AMD e Intel, capire come compilare o integrare i driver in un ambiente controllato, con accelerazione e compatibilità piene.

## Regole (sono le stesse dei due lavori precedenti, ora in codice)

1. **Si leggono i fatti, si riscrive il codice.** Da un driver si prendono ID, registri, ordine delle operazioni, tabelle; il Rust è scritto da zero e la fonte è citata (file e tag). Così è già stato fatto per AR9271 e NVIDIA (`linux-sources.md`).
2. **Copia di testo solo con licenza permissiva** (MIT, ISC, BSD, o doppia con una di queste): con la nota di copyright. Linux è quasi tutto `GPL-2.0`: **non si copia**. Il crate `hwdb` lo fa rispettare con test (`only_permissive_sources_are_copied`, `gpl_and_apple_sources_are_facts_only`).
3. **XNU è APSL 2.0**: non si copia. Si legge solo per capire strutture (device tree di Apple, avvio ARM64). I driver Apple (kext) sono chiusi: per i chip Apple la fonte vera è Asahi.
4. **Firmware chiuso** (Wi-Fi, GPU, microcodice): solo dentro la sandbox firmware, non modificato, con la sua licenza accanto e solo se ridistribuibile (`firmware-sandbox.md`). Il driver sta nel nostro microkernel; il blob non esegue sulla CPU.
5. **Un'etichetta "letto" vale solo se il file è stato letto davvero** (`Source.read`). Il resto è "atteso, non letto".

## Cosa è stato letto oggi, e cosa no

Letti da `raw.githubusercontent.com/torvalds/linux/v6.8/…` (licenza = riga SPDX del file): r8169, e1000e (`ich8lan.c`, `hw.h`), igc, iwlwifi, rtw89, mt76 (mt7921), brcmfmac (`pcie.c`), hci_bcm4377, btusb, hid-apple, hid-steam, applespi, apple-gmux, HDA (`hda_intel.c`, `patch_cs8409.c`), EHCI/OHCI/UHCI/xHCI, i2c-hid, sdhci, `nvme/host/{pci,apple}.c`, `irq-gic-v3.c`, `irq-apple-aic.c`, `apple-dart.c`, `arm_arch_timer.c`, `msm_serial.c`, `adreno/{a3xx_gpu,adreno_device}.c`, `vc4_drv.c`, `intel_pstate.c`, `amd-pstate.c`, `cpufreq-dt.c`, microcodice Intel e AMD, `acpi/battery.c`, nouveau `device/base.c`, `xe_device.c`.
Gli ID nella tabella sono stati controllati su quei file (es. `10ec:8168`, `8086:156f`, `8086:15f3`, `28de:1205` Steam Deck, `0cf3:9271`, `APP000B`, `apple,t8103-dart`).

**Non letti** (percorso atteso, segnato `read: ""`):
- **Android**: dopo aver abilitato `android.googlesource.com` (21/12/2026) ho letto solo l'esistenza e l'intestazione (GPL-2.0) di `kernel/msm`, ramo `android-msm-flo-3.4-lollipop-mr1`, il kernel del Nexus 7 2013 (`drivers/tty/serial/msm_serial_hs.c`). Il resto del ramo (schermo MIPI, eMMC, tocco, Adreno) e `kernel/common` **non sono letti**. Linux mainline ha già il device tree `qcom-apq8064-asus-nexus7-flo`; da Android servono soprattutto i driver Qualcomm che nel mainline mancano.
- **Kernel di Valve** (`gitlab.com/evlaV/linux-integration`): raggiungibile, ma i driver della piattaforma Deck (MFD, ventole, extcon) non sono nei percorsi provati nel tag `3.3.1` e non ci sono nel mainline v6.8. Dal mainline è letto solo `hid-steam.c`. **Da cercare** nel ramo giusto.
- **t2linux**: `apple-bce-drv` e le patch del T2 (`linux-t2-patches` raggiungibile, repo del driver no via API). Il nostro `bce.rs` viene da FreeBSD `apple_bce`.
- **Asahi** (`m1n1`, `docs`, driver AGX): raggiungibili su GitHub raw, non letti.
- **XNU**: `device_tree.h`, `osfmk/arm64/start.s` raggiungibili, non letti oltre l'esistenza.
- **amdgpu e i915** (testo MIT nell'intestazione, non SPDX): letto solo `amdgpu_device.c`.

## La mappa (crate `hwdb/`)

`haiku-hwdb` è una tabella senza I/O: per un dispositivo PCI, USB, nodo device tree, ID ACPI o produttore CPU dà i microkernel candidati, dal più specifico al più generico (`lookup`), con fonti, licenza, firmware e stato. Un test controlla che ogni voce "fatta" o "scritta" abbia davvero il suo file nel repo.

Oggi, su 48 voci: **15 fatte** (provate sull'host o in QEMU, non per forza su macchina vera), **6 scritte** (mai provate su hardware o QEMU adatto), **27 da fare** (`counts()`).

Famiglie e fonti (le voci complete sono in `hwdb/src/table.rs`):

| Famiglia | Fonte principale | Stato nel repo |
|---|---|---|
| CPU x86: p-state e microcodice | Linux `intel_pstate`, `amd-pstate`, `microcode/*` | da fare; oggi solo timer TSC |
| CPU/IRQ ARM64: GICv3, timer, AIC Apple, DART | Linux `irq-gic-v3`, `arm_arch_timer`, `irq-apple-aic`, `apple-dart`; Asahi m1n1 | timer fatto; GICv2 di QEMU; il resto da fare |
| ARM 32 (Nexus 7 2013, APQ8064) | Linux mainline (`msm_serial`, DT `qcom-apq8064`); Android `kernel/msm` ramo flo (intestazione letta) | kernel `armv7/` al passo 1; `haiku_mk::Arch` non ha ancora ARM32 |
| Rete cablata | Linux r8169, e1000e, igc | e1000 e virtio fatti; Realtek RTL8168g/h scritto (sotto); Intel I219/I225/I226 e RTL8125/8126 scritti in `nicdrv/`, da provare su scheda |
| Wi-Fi | Linux ath9k (ISC), iwlwifi, rtw89, mt76, brcmfmac | AR9271, Intel AX200/AX201/AX210/AX211/BE200/BE201 (iwlwifi), Realtek RTL8851BE e RTL8852BE/BTE (rtw89) e MediaTek MT7921/MT7922/MT7920/MT7902/MT7925 (mt76) scritti, sotto; il resto da fare, firmware in sandbox |
| Bluetooth | Linux btusb, `hci_bcm4377` (GPL OR MIT) | USB scritto; Broadcom PCIe da fare |
| Audio | Linux HDA e CS8409; specifica Intel HDA | AC97 fatto; HDA in `haudio`, provato in QEMU |
| USB | Linux EHCI/OHCI/UHCI/xHCI | xHCI fatto; EHCI, OHCI e UHCI fatti in QEMU (spenti di default); hub fatti (SuperSpeed solo su xHCI) |
| Input | Linux i2c-hid, hid-steam, applespi/hid-apple; FreeBSD apple_bce | USB HID fatto; T2 scritto; i2c-hid e controller di gioco scritti (sotto) |
| Dischi | Linux `nvme/host/{pci,apple}.c`, sdhci | AHCI e NVMe fatti; ANS Apple e SD da fare |
| Piattaforma Mac | Linux `apple-gmux` (ACPI `APP000B`), `applesmc` e `macsmc-acpi` di t2linux (`APP0001`), batteria ACPI | scritti (`applehw/`, `x86/kernel/src/mac.rs`): ventole, temperature, luce di tasti e schermo; non si cambia scheda grafica |

## GPU

| GPU | Fonte aperta | Firmware | Come entra nel sistema |
|---|---|---|---|
| **NVIDIA Maxwell/Pascal** (GTX 1060) | nouveau (MIT), Mesa NAK (MIT) | firmware firmato in sandbox | **già scritto** (`gpu-nvidia.md`), mai provato su scheda |
| **NVIDIA Turing e successive** | `open-gpu-kernel-modules` (MIT/GPL), nouveau/Nova | GSP firmato, in sandbox | da fare: serve prima un Turing per provare l'avvio di GSP |
| **AMD** | amdgpu (MIT), Mesa radeonsi/ACO (MIT), ISA pubblici | PSP/SMU/MES in sandbox | da fare |
| **Intel** | i915 e Xe (MIT), Mesa iris/anv (MIT) | GuC e HuC in sandbox | da fare; prima GPU nativa prevista da `graphics-acceleration.md` |
| **Adreno 320** (Nexus 7) | Linux `msm` (GPL: fatti, non copia) | firmware Adreno in sandbox | da fare |
| **Apple AGX** | Asahi (non letto) | firmware del coprocessore | da fare; senza Asahi nessuna fonte |

### Cosa si può e non si può fare con i driver proprietari

- **Il driver proprietario NVIDIA (`nvidia.ko` + blob) non si compila e non si integra**: la parte chiusa è binaria e la licenza vieta reverse engineering e ridistribuzione fuori dalle condizioni di `LICENCE.nvidia`. Non è un problema tecnico che si risolve con più lavoro. Quello che c'è già è la strada ammessa: **firmware firmato** nella sandbox, driver nostro.
- **`open-gpu-kernel-modules`** (Turing e successive) contiene il Resource Manager in C, enorme, con un piccolo strato Linux (`kernel-open/`). Compilarlo "così com'è" in un processo isolato richiederebbe uno strato di compatibilità completo per tutto ciò che il RM chiede al sistema (memoria, PCI, interrupt, tempo). **Non l'ho provato e non lo stimo realizzabile in una sessione**; la strada prudente è usarlo come riferimento del protocollo con il firmware GSP e scrivere in Rust solo ciò che serve (code di comando, memoria, canali). Per **Pascal non serve**: non è supportata da quel progetto.
- **AMD e Intel**: i driver sono già aperti (MIT) ma dipendono da firmware chiusi; la strada è la stessa: nostro driver Rust + firmware in sandbox.
- **Accelerazione e compatibilità piene** (Vulkan, OpenGL, CUDA): richiedono driver 3D e compilatori (NAK per NVIDIA; ACO per AMD; anv per Intel) sopra la lingua GPU `hgpu/`. È il lavoro del passo (d) di `gpu-nvidia.md`, non di questa tappa.
- **In questa sessione non c'è nessuna GPU né macchina vera**: ogni voce GPU non provata resta **da verificare**.

## Come procedere (proposta, in ordine)

1. ~~Realtek RTL8111/8168~~ **scritto il 21/12/2026** (sezione sotto), da provare sul desktop di Ivan.
2. ~~Intel HDA~~ **scritto il 21/12/2026** (sezione sotto); ~~EHCI, OHCI, UHCI~~ **scritti** (sezioni sotto); ~~hub~~ **scritti** il 22/12/2026 (sezione sotto).
3. **Wi-Fi** (iwlwifi scritto per AX200/AX201/AX210/AX211/BE200/BE201, rtw89 per RTL8851BE, RTL8852BE e RTL8852BTE, mt76 per MT7921/MT7922/MT7920/MT7902/MT7925, sezioni sotto; segue brcmfmac).
4. **ARM**: GICv3 e device tree generico, poi AIC/DART per Apple Silicon e la seriale MSM del Nexus 7 (serve prima `Arch::Arm32` in `haiku-mk`).
5. **GPU AMD e Intel** (modi video e blitter), poi Turing con GSP.
6. Collegare `hwdb::lookup` al rilevamento PCI del kernel (`pci::report`): oggi la tabella è solo un crate provato sull'host, non è ancora chiamato dal kernel x86.

## Da verificare

- Tutte le voci `Written` e `Planned`: nessuna prova su macchina vera.
- Percorsi non letti (Android, Valve, T2, Asahi, XNU): vedi sopra.
- Licenza dei blob di microcodice e Wi-Fi in linux-firmware, uno per uno, prima di metterli nel repo.
- Gli ID PCI che non ho potuto confermare sono stati lasciati fuori (es. Van Gogh del Deck non è in `amdgpu_drv.c` v6.8).

## Realtek RTL8168 (21/12/2026)

- **Crate `rtl8169/`** (`haiku-rtl8169`, senza I/O, 16 test): reset, lettura del MAC, accesso indiretto a PHY, ERI, CSI, EPHY e OCP del MAC, tabelle di avvio delle famiglie 8168g_1, g_2 e h_1, anelli di descrittori (RX 64, TX 32, buffer da 2 KB), invio con riempimento a 60 byte, ricezione che scarta errori e frammenti. Fonte: `r8169_main.c` di Linux v6.8 (GPL-2.0-only: solo fatti, codice nostro).
- **Kernel**: `x86/kernel/src/r8169.rs` (BAR, DMA, MMIO) e riga `rtl8168` nel registro delle schede (`nic.rs`, DHCP come le altre). Il kernel x86-64 compila (`cargo build --release`, target `x86_64-unknown-none`).
- **Chip gestiti**: XID 0x4c0 (RTL8168g), 0x509 (8168gu), 0x541 (8168h). Con un altro XID il kernel scrive `[r8169] XID 0x…: revisione non gestita` e non tocca la scheda oltre alla lettura. Le revisioni 8168b-f/ep, 8101 e la 2.5G 8125 hanno altre sequenze: da fare.
- **Non fatto rispetto a Linux**: regolazioni del PHY per revisione e firmware del PHY (`rtl_nic` in linux-firmware, da mettere nella sandbox), ASPM spento, niente interrupt, niente offload né VLAN, MTU 1500.
- **Prova**: il modello software del crate controlla l'ordine e i valori scritti (tra cui `Cfg9346` aperto per i registri di configurazione, `TxConfig`/`RxConfig` dopo l'abilitazione di Tx e Rx), ma **non è la scheda**: QEMU non emula la RTL8168 e qui non c'è la macchina. **Da verificare** sul desktop: la riga `[ok] rtl8168: MAC …`, il link e il DHCP; se il link non sale è probabile che serva la regolazione del PHY.

## Intel HD Audio

Il driver di questa serie (`hda/`) è stato tolto il 22/12/2026: su `main` è arrivato `haudio/`, che fa di più (più prese, formati, ingresso, motore unico con l'AC97). Vedi [audio.md](audio.md) e [audio-famiglie.md](audio-famiglie.md). Le fonti lette (Linux `hda_intel.c`, `patch_cs8409.c`) restano utili per il codec CS8409 dei MacBook T2, ancora da fare.

## USB EHCI (21/12/2026)

Crate `ehci/` (sans-io, 15 test con un controller e dispositivi software) e `x86/kernel/src/ehci.rs`. Registri, qTD e QH da Linux v6.8 (`ehci_def.h`, `ehci.h`, `pci-quirks.c`), riscritti.

Fatto: presa dal BIOS (semaforo OS/BIOS, forzata dopo 1 s come Linux), arresto e reset, `CONFIGFLAG`, alimentazione delle porte, reset di porta e riconoscimento della velocità (linea K = low speed, porta non abilitata dopo il reset = full speed: tutte e due vanno al companion), indirizzo, descrittore di dispositivo e di configurazione, `SET_CONFIGURATION`, trasferimenti di controllo e bulk dalla lista asincrona (accesa solo durante il trasferimento) con toggle e letture corte.

**Spento di default** (feature `ehci` del kernel): prendere l'EHCI toglie al BIOS l'emulazione della tastiera USB e manda le porte low/full speed al companion OHCI/UHCI (feature `usb11`, sezione sotto). Con la feature il kernel elenca i dispositivi high speed all'avvio e tiene aperto il controller; tastiere e mouse HID boot funzionano (`usbbus.rs`, comune a EHCI, OHCI e UHCI); AR9271, uvc e usbnet restano legati all'xHCI.

Gli endpoint interrupt stanno nella lista periodica: 8 slot, uno per frame, ciascuno interrogato ogni 8 ms. Non fatto: interrupt del controller, isocrono, sospensione, trasferimenti sopra 16 KiB, un'astrazione che permetta a tutti i driver di classe di scegliere tra xHCI ed EHCI. **Provato in QEMU** (`usb-ehci`): presa, reset, enumerazione di una chiavetta e di una tastiera high speed, tastiera e mouse high speed che scrivono e si muovono, e le porte full speed passate al companion. Il bulk è provato solo col modello software.

## USB OHCI e UHCI (21/12/2026)

Crate `usb11/` (sans-io, 5 test: le stesse prove su un modello UHCI e uno OHCI) e `x86/kernel/src/usb11.rs`. Fonti Linux v6.8: `uhci-hcd.h`, `uhci-hub.c`, `pci-quirks.c` (GPL-2.0), `ohci.h`, `ohci-hcd.c` (GPL-1.0+): solo fatti, codice nostro.

Fatto: fine dell'emulazione del BIOS (LEGSUP per l'UHCI, richiesta al driver SMM per l'OHCI), reset, porte, enumerazione low e full speed, trasferimenti di controllo e bulk un pacchetto alla volta, 8 slot interrupt sempre in attesa. Il kernel ci attacca tastiere e mouse HID boot: i rapporti entrano in `usbhid::feed`, come quelli del T2. L'EHCI parte prima e lascia ai companion le porte lente.

**Provato in QEMU** con `x86/scripts/test-usb11.sh`, con la porta PS/2 tolta dalla macchina: tastiera e mouse funzionano su UHCI, su OHCI e su UHCI dietro un EHCI; senza controller USB non arriva niente. Su macchina vera **da verificare**.

**Spento di default** (feature `usb11`, che accende anche `ehci`). Il motivo che resta è la prova su macchina vera: molti PC con EHCI non hanno companion ma un hub interno high speed, che ora si gestisce ma che QEMU non sa imitare. Se lì qualcosa non va, una tastiera che oggi funziona grazie al BIOS smette di funzionare.

Non fatto: collegamento a caldo (i dispositivi si cercano solo all'avvio), lista periodica, isocrono, interrupt, dischi e altre classi.

## Hub USB (22/12/2026)

Crate `usbhost/` (sans-io, 5 test): il trait `Bus` comune a UHCI, OHCI ed EHCI, l'enumerazione e la logica degli hub. Dietro l'xHCI gli hub li fa `usb/src/hub.rs` con `usbhid.rs`. Fonti: USB 2.0 cap. 11, Linux v6.8 (`hub.c`, `ch11.h`, `ehci-q.c`, `ehci-sched.c`, GPL-2.0): solo fatti. Descrittori e richieste erano già in `usb/`.

Fatto: accensione delle porte, attesa del contatto fermo (100 ms), reset, velocità, fino a 5 hub in fila; un dispositivo muto si riprova 3 volte e poi la sua porta si spegne, così non disturba gli altri all'indirizzo 0.

- **UHCI, OHCI**: hub full speed; il preambolo per i dispositivi low speed lo mette il controller.
- **EHCI**: hub high speed, con i dispositivi low e full speed raggiunti dal traduttore (TT) dell'hub con transazioni spezzate, anche dalla lista periodica. Dopo un errore il traduttore si svuota (`CLEAR_TT_BUFFER`). È il caso dell'hub interno dei chipset Intel serie 5-9.
- **xHCI** (acceso di default): un altro codice, in [atomic-protocols.md](atomic-protocols.md): anche SuperSpeed e a macchina accesa.

**Provato in QEMU** (`x86/scripts/test-usb11.sh`): tastiera dietro due hub in fila e mouse dietro uno, su UHCI, OHCI e xHCI, senza PS/2. L'hub di QEMU è solo full speed: hub high speed e traduttori sono provati **solo col modello software** su EHCI, e contro hub finti per xHCI (`usb/tests/hub.rs`). Su macchina vera **da verificare**.

Non fatto su EHCI, OHCI e UHCI: collegamento a caldo, un traduttore per porta (si usa quello unico), sovracorrente.

## Wi-Fi Intel AX200, AX201, AX210, AX211, BE200 e BE201 (iwlwifi)

Codice: `iwl/` (sans-io) e `x86/kernel/src/iwlwifi.rs`. Fonti: `drivers/net/wireless/intel/iwlwifi/` di Linux v6.8, e v6.12 per BE200 e BE201 (GPL-2.0 o BSD-3-Clause, a scelta), da cui vengono registri, ordine dell'avvio e forma dei comandi; il codice è nostro. Firmware in `firmware/iwlwifi/`, con origine, impronte e licenza in `SOURCE.md`.

**Come funziona.** La scheda carica da sé il firmware da un elenco di indirizzi in memoria e poi parla a comandi e avvisi su anelli DMA. Il driver fa scansione (2,4 e 5 GHz, solo i canali che le regole del paese nella scheda permettono), associazione, WPA2 e WPA3 (`wifi/`), cambio della chiave di gruppo e dati. La cifratura CCMP la fa la scheda; il driver controlla che ogni trama sia garantita e con un numero mai visto, e non reinstalla mai una chiave già in uso (KRACK). Con WPA3 un addio in chiaro si ignora.

**La AX210 (generazione 3)** parla gli stessi comandi, ma si avvia in un altro modo: copia ed esegue prima un piccolo caricatore preso dal file del firmware, poi carica il resto; quando è viva dice la sua dotazione e aspetta i dati della radio (`.pnvm`) adatti. Cambiano anche gli anelli (almeno 128 voci, indici a 16 bit), un solo pacchetto per buffer, i descrittori di ricezione e il comando di trasmissione. Come Linux, il driver la tratta come un MAC nel chipset anche se è una scheda a sé.

**La AX211** è una AX210 col MAC nel chipset (So, da Alder Lake in poi): stesso avvio, altri tempi del quarzo. Il suo firmware è API 72, con forme vecchie per aprire le code e chiudere i gruppi in ricezione: il driver le sceglie dalle versioni scritte nel file. Lo stesso MAC con la radio HR è una AX201.

**BE200 e BE201** (MAC Gl e Bz, radio FM) hanno gli anelli e le trame della AX210, ma altri bit per accendersi, resettarsi e partire; i buffer liberi si annunciano sul campanello delle code, e i dati della radio vanno in due pezzi dietro una tabella di indirizzi. I comandi vecchi per MAC, legame con la radio, stazione, chiavi e 802.11ax non ci sono più: al loro posto `MAC_CONFIG`, `LINK_CONFIG`, `STA_CONFIG` e `SEC_KEY`. La velocità delle trame di gestione la sceglie il firmware. Il driver le usa come schede Wi-Fi 6: niente Wi-Fi 7 (802.11be), quindi niente 320 MHz, 4096-QAM né più legami insieme.

Le tabelle di potenza ridotta che alcune macchine tengono in UEFI non si leggono.

**Nel kernel.** Una zona DMA da 4 MB, registri dietro la corazza `haiku_nicdrv::cage` (elenco chiuso, anche per i registri interni), nessun interrupt: si interroga. `wifi.rs`, comune alla chiavetta AR9271 e alle schede PCI, tiene la fila dei lavori, la rete scelta e i ricollegamenti da soli; se all'avvio c'è una chiavetta si usa quella. Il driver aspetta girando a vuoto, quindi ogni lavoro sta su una pila sua (`fibra.rs`) e cede il posto ogni millisecondo: la scrivania non si ferma. Collegata, è la scheda "wifi" della rete unica. Se il firmware cade o la rete si perde, il collegamento successivo riparte da un firmware pulito.

**Velocità.** 802.11n, ac e ax (Wi-Fi 6) fino a 80 MHz e due flussi (1201 Mbit/s nominali), se l'AP li offre e il paese permette il canale largo; a 2,4 GHz sempre 20 MHz. `wifi/src/ht.rs` (uguale per ogni scheda) legge gli elementi dell'AP, decide il modo e rimette in ordine le trame a gruppi: il numero di pacchetto si controlla dopo il riordino, per priorità, così una trama ripetuta non passa. In uscita i gruppi li fa il firmware. Più pacchetti nella stessa trama (A-MSDU) si rifiutano: è la strada di FragAttacks e su reti di casa rende poco.

**802.11ax**: `wifi/src/he.rs` legge gli elementi 35, 36 e 38 dell'AP; il firmware riceve code di riempimento, colore della rete e attese per le trasmissioni su invito, e fa da sé il resto (OFDMA, inviti). Si usa se la scheda e le regole del paese lo permettono. Non si dichiara il campo di controllo nelle trame, né orari concordati (TWT).

**Limiti.** Niente 160 MHz, risparmio energetico, 6 GHz; priorità una sola in uscita. Durante una scansione la rete in uso non passa dati. AX411 (due radio insieme), BE211 (radio Wh), 9560 e 7000-9000 non sono gestite. Il firmware arriva dal modulo GRUB `nvfw` (ISO live e disco installato): senza, la scheda resta ferma e il registro lo dice.

**Provato**: 19 test host contro una scheda finta delle tre generazioni con un access point dietro (`iwl/tests/`). **Mai su una scheda vera**: QEMU non la emula, quindi avvio e radio sono **da verificare**.

## Wi-Fi Realtek RTL8851BE, RTL8852BE e RTL8852BTE (rtw89)

Codice: `rtw89/` (sans-io) e `x86/kernel/src/rtw89.rs`; la parte comune alle schede Wi-Fi PCI è `x86/kernel/src/wifi.rs`. Fonti: `drivers/net/wireless/realtek/rtw89/` di Linux 7.4 (GPL-2.0 o BSD-3-Clause, a scelta: qui BSD, avviso in `rtw89/LICENSE-BSD`), da cui vengono registri, tabelle e ordine delle operazioni. Firmware in `firmware/rtw89/`, con origine, impronta e licenza in `SOURCE.md`. ID PCI: 10ec:b852 e 10ec:b85b (RTL8852BE), 10ec:b520 (RTL8852BTE), 10ec:b851 (RTL8851BE), registri nella seconda finestra (BAR 2).

**Come funziona.** Al contrario di Intel, qui il firmware fa poco e il driver molto: accende i circuiti, legge la memoria di fabbrica (MAC, paese, tarature), carica il firmware a pezzi, scrive le tabelle di banda base e radio, tara convertitori, ricevitore, I/Q e potenza a ogni canale, e chiede al firmware di fare la scansione e scegliere la velocità. La cifratura CCMP è in software (`wifi/src/ccmp.rs`, ora anche per le trame di gestione protette di WPA3).

**Predistorsione (DPK).** A ogni collegamento la scheda misura quanto l'amplificatore deforma i segnali forti e li corregge prima di trasmetterli: serve alle velocità alte, che altrimenti arrivano meno lontano (`dpk.rs`). Se il segnale di prova non torna, quel percorso trasmette com'è. Ogni due secondi la correzione segue la temperatura; la RTL8852BTE ne tiene due, per i due ultimi canali. Gli stati finali sono gli stessi di Linux anche quando la prova va storta (nessun segnale, troppo forte, troppo debole).

**RTL8852BTE.** Versione economica della stessa scheda, con un firmware suo. `Model` (`io.rs`) le distingue: dove cambiano solo dei valori, `tbl_bt.rs` ha i passi che prendono il posto di quelli della sorella; convertitori e prova I/Q sono altri (`cal_bt.rs`); la banda base salta il disturbo a 5760 MHz.

**RTL8851BE.** La più piccola della famiglia: un'antenna alla volta e un flusso solo (601 Mbit/s nominali a 80 MHz). `Model::paths` dice al codice comune di saltare il secondo percorso; canale nella banda base, corrente dell'oscillatore, convertitori, prova I/Q e misura della potenza sono suoi (`cal_s.rs`, tabelle in `tbl_s.rs`). Salta i disturbi a 5280 e a 5760 MHz. Sulle schede con due antenne fra cui scegliere si usa sempre la principale: la prova periodica dell'altra non c'è.

**Velocità.** 802.11n, ac e ax fino a 80 MHz e due flussi, come per Intel (1201 Mbit/s nominali): il canale si stringe se il file del firmware non dà un limite di potenza per quello largo nel paese. In ricezione la scheda conferma da sola le trame dei gruppi (due finestre) e il riordino lo fa `wifi/src/ht.rs`. In uscita la finestra la chiede il driver alla prima trama: tre tentativi, poi trame singole. La cifratura è in software, quindi la velocità vera dipende anche dal processore.

**802.11ax**: comandi e registri ricavati facendo collegare il driver di Linux alla scheda finta con un AP Wi-Fi 6, e confrontati uno per uno (prova `wifi_6_come_linux`).

**Limiti.** Niente risparmio energetico, 160 MHz o 6 GHz; priorità una sola in uscita. Bluetooth della stessa scheda: l'arbitro dà tutto alla Wi-Fi. Potenza allineata coi valori di partenza invece che con trame di prova. Dove le regole del paese chiedono di ascoltare prima (canali 12-13 e tutti i 5 GHz) la scansione non trasmette, quindi non trova le reti nascoste. La scansione dura 3-4 secondi e intanto una rete in uso non passa dati. Le schede che accettano solo firmware firmato si riconoscono e restano ferme. RTL8852A, 8852C e 8922 non sono gestite.

**Provato**: il driver di Linux 7.4, compilato in User Mode Linux, ha girato contro una scheda finta che ne registra ogni scrittura; il nostro, contro la stessa scheda, lascia gli stessi 1.700 valori in registri e radio (due versioni del chip; canali 6 e 11; a 5 GHz canali 36, 124, 136 e 157 a 20, 40 e 80 MHz, in 802.11a, n e ac), tolte le parti omesse di proposito, e manda gli stessi comandi. Per la RTL8852BTE i valori sono 2.250, uguali in cinque casi (canali 6, 11 e 13; 36, 124 e 157 a 20, 40 e 80 MHz). Per la RTL8851BE sono 1.750, uguali in sei casi (due versioni del chip; canali 1, 6, 11 e 13; 36, 60, 124 e 157 a 20, 40 e 80 MHz). Il test `stato_come_linux` lo ricontrolla; con gli altri sono 17 test host (WPA2, WPA3, gruppi e riordino, guasti, trame false). Tarature e ricezione dipendono da misure che una scheda finta non può dare: **mai su una scheda vera**, quindi avvio e radio sono **da verificare**.

## Wi-Fi MediaTek MT7921, MT7922, MT7920, MT7902 e MT7925 (mt76, 29/12/2026)

Codice: `mt7921/` (sans-io) e `x86/kernel/src/mt7921.rs`. Fonti: `drivers/net/wireless/mediatek/mt76/` di Linux 7.4 (BSD-3-Clause-Clear, avviso in `mt7921/LICENSE-BSD`). Firmware in `firmware/mt7921/`, con origine, impronta e licenza in `SOURCE.md`. ID PCI: 14c3:7961 e 0608 (MT7921), 14c3:7922 e 0616, 0b48:7922 (MT7922): sono le schede di quasi tutti i portatili AMD, che le chiama RZ608 e RZ616.

**Come funziona.** Il firmware fa quasi tutto: scansione, velocità, ascolto dei beacon, tarature. Il driver sveglia la scheda, le carica correzione e programma, e le parla a comandi. La scheda cifra, decifra e verifica con le chiavi che riceve, e converte da sé fra Ethernet e 802.11: chi trasmette le passa il pacchetto com'è, senza copie in più. Il numero di pacchetto lo ricontrolla il driver, dopo il riordino.

**Velocità.** 802.11n, ac e ax fino a 80 MHz e due flussi (1201 Mbit/s nominali). In uscita la scheda riunisce fino a otto pacchetti per trama e fino a 256 trame per gruppo, se l'AP accetta. In ricezione gruppi da 64 con riordino in `wifi/src/ht.rs`; i pacchetti riuniti dentro un gruppo si rifiutano, come per Intel.

**Potenza.** I limiti di MediaTek per il mondo intero (paese `00`), letti dal file del firmware, più un tetto di 20 dBm; i canali non ammessi restano chiusi.

**MT7920 e MT7902.** Stessi comandi dell'MT7921, visti col driver di Linux sulla scheda finta. L'MT7920 si presenta come MT7921 e cambia solo i file. L'MT7902 prende i comandi sulla coda 15 e manda tutti gli avvisi in un anello solo.

**MT7925** (14c3:7925 e 0717, che AMD chiama RZ717: i portatili Ryzen AI). È della generazione dopo: comandi, descrizione delle trame e finestra dei registri sono altri, e stanno in `cmds3.rs` e `new.rs`; collegamento, riordino, chiavi e gruppi sono gli stessi. È una scheda Wi-Fi 7, ma si collega in Wi-Fi 6: 802.11be è da scrivere.

**Limiti.** Niente 802.11be, 160 MHz, 6 GHz o risparmio energetico; priorità una sola in uscita; MT7927 non gestita.

**Provato**: il driver di Linux 7.4, compilato in User Mode Linux, si è collegato in Wi-Fi 6 a 2,4 e 5 GHz attraverso una scheda finta che registra tutto; il nostro scrive gli stessi registri e manda gli stessi comandi, byte per byte tranne quattro differenze volute e spiegate nel test `come_linux`. Lo stesso per l'MT7925, con una registrazione sua. In tutto 16 test host, quasi tutti su una scheda per generazione (WPA2, WPA3, gruppi, riordino, trame false, guasti del firmware). **Mai su una scheda vera**: avvio e radio sono **da verificare**.

## Dischi SATA e NVMe che non mantengono ciò che dichiarano (29/12/2026)

`blk/src/odd.rs` (SATA) e `nvme::quirks` in `blk/src/nvme.rs`. Fatti da Linux 7.4 (`libata-core.c`, `ahci.c`, `nvme/host/pci.c`, GPL-2.0: solo fatti), solo quelli che toccano ciò che i nostri driver fanno.

- **Un comando alla volta** dove l'NCQ rovina o blocca: Seagate del 2008 col firmware SD15-SD19, Samsung 860 e 870 dietro controller ATI, VIA VT8251, vecchi Marvell, disco dei MacBook 12" (106b:2001). Un controller senza NCQ ora si rispetta.
- **Comandi più corti**: 255 settori sull'ATI SB600, 1024 su qualche LiteOn, Dell e Intel. TRIM da 128 MB sui SanDisk SD7, SD8 e SD9; niente TRIM su SuperSSpeed S238 e M88V29.
- **Zeri dopo il TRIM**: ci si conta solo sui dischi dove Linux li ha visti davvero.
- **Dischi dei Mac** (106b:2001, 2003 e 2005) cercati per numero oltre che per classe.
- **Provato**: test host e QEMU. **Mai su questi dischi.** Manca: risparmio energetico del collegamento SATA, che non si accende.

## Lettori SD ed eMMC: SDHCI (23/12/2026)

Crate `sdhci/` (sans-io, 6 test con un controller e due schede software) e `x86/kernel/src/sdhci.rs`. Registri e comandi dalle specifiche pubbliche della SD Association e JEDEC; stranezze da Linux (`sdhci.c`, `core/sd.c`, `core/mmc.c`, GPL-2.0: solo fatti).

- **Fa**: PCI classe 08.05, anche più posti per lettore; schede SD, SDHC e SDXC a 4 fili e 50 MHz, eMMC a 8 fili e 52 MHz; ADMA2 a 32 bit, o porta a mano dove manca; ogni scrittura aspetta che la scheda abbia programmato; dopo un silenzio il lettore si azzera e si riprova solo se la scheda è la stessa (misura e numero di serie); linguetta e blocco in scrittura rispettati.
- **Una scheda SD vuota non diventa mai da sola il disco dei dati** (`kfs.rs`): potrebbe essere quella della fotocamera. Dall'app Dischi si può scegliere.
- **Provato** in QEMU con `x86/scripts/test-sd.sh`. **Non provato**: hardware vero, eMMC fuori dal modello.
- **Manca**: UHS-I e HS200 (1,8 V e taratura), scheda infilata dopo l'avvio, TRIM, lettori non PCI (ACPI, device tree).

## Touchpad dei portatili: HID su I2C (23/12/2026)

Crate `i2chid/` (controller e protocollo, sans-io), `touch/src/pad.rs` (gesti), `aml/` (ricerca) e `x86/kernel/src/i2chid.rs`. Fatti da Linux 7.4 (`drivers/hid/i2c-hid/`, `drivers/i2c/busses/i2c-designware-*`, `drivers/mfd/intel-lpss*`, `drivers/acpi/acpi_apd.c`, `pinctrl-amd.h`; GPL-2.0: solo fatti) e dalla specifica Microsoft HID over I2C 1.0.

- **Ricerca**: `aml` trova i dispositivi con `_CID` PNP0C50, esegue gli `_INI` dalla radice in giù (molti portatili decidono lì nome e indirizzo), legge `_DSM` e `_CRS`, accende `_PR0` e `_PS0`. `CondRefOf(\_OSI)` ora risponde di sì: prima le tabelle credevano di stare su un Windows del 2000.
- **Controller**: DesignWare di Intel (190 ID PCI, da Skylake in poi, e i nomi ACPI da Haswell) e di AMD (AMDI0010, AMD0010, HYGO0010), con i tempi del firmware se li dà. Dietro la corazza dei registri: niente DMA.
- **Senza interrupt**: si chiede ogni 7 ms con dita sopra, ogni 20 a riposo; su AMD si legge il livello del piedino e si chiede solo quando c'è qualcosa. Un trasferimento parte e si raccoglie al giro dopo; accensione e reset (circa 0,3 s) non rallentano l'avvio.
- **Gesti**: puntatore con accelerazione in millimetri veri, scorrimento a due dita, tocco con uno, due e tre dita (sinistro, destro, centrale), tocco e trascina, superficie che si schiaccia, palmo e tocchi mentre si scrive ignorati. Schermi a tocco: gli stessi gesti di quelli USB, fatti dalla scrivania (`desk/src/desk/dita.rs`). Un touchpad senza modo di precisione funziona da mouse; anche mouse e tastiere su I2C.
- **Rotella**: prima quella USB funzionava solo se c'era anche un mouse PS/2 con rotella. Ora sempre, e i pacchetti di dispositivi diversi non si mescolano (`input.rs`).
- **Provato**: 10 test contro un controller e un chip finti che controllano l'ordine di ogni registro, 9 sui gesti, 4 sull'AML; in QEMU solo la ricerca (`x86/scripts/test-touchpad.sh`), che non emula il controller. **Mai su un portatile vero.**
- **Manca**: tocchi nelle app a schermo intero e con lo schermo ruotato, `AMDI0019` (bus condiviso col processore di sicurezza), Bay Trail e Cherry Trail, risveglio dal touchpad, regolazioni nelle Impostazioni.

## Controller di gioco (28 e 29/12/2026)

Crate `gamepad/` (protocolli, sans-io), `x86/kernel/src/usbpad.rs` e, via Bluetooth, `bt/src/{classic,host}.rs` e `btusb.rs`. Fatti da Linux 7.4 (`drivers/input/joystick/xpad.c`, `drivers/hid/hid-playstation.c`, `hid-nintendo.c`, `hid-steam.c`), tutti GPL-2.0: letti, non copiati.

- **Quali**: Xbox 360 col filo e col ricevitore (quattro), Xbox One e Series, DualShock 4, DualSense, Switch Pro, controller della Steam Deck, Steam Controller, e qualunque HID che si dichiari «Joystick» o «Game Pad».
- **Uno stato solo** (`Pad`): pulsanti per posizione, due leve, due grilletti, due superfici a tocco. Vibrazione a due motori su tutti, tranne lo Steam Controller e gli HID comuni, dove il formato non è uguale per tutti.
- **Via Bluetooth**: DualShock 4, DualSense, Switch Pro, Xbox One e Series, classici o LE, e qualunque gamepad HID. Chi è lo dicono il servizio PnP (0x1200) o la caratteristica 0x2A50; si ricorda con l'abbinamento. Le Sony passano da sole ai rapporti completi, con CRC-32, dopo la lettura di un feature; la Xbox vibra col rapporto 3, in centesimi. Chi non si sa leggere resta una tastiera.
- **Scrivania, installazione e giochi nostri**: `nav.rs` ne fa tastiera e mouse. Croce e leva sinistra sono le frecce, `A` Invio, `B` Esc, `X` Spazio, `Y` il tasto Menu, i dorsali Tab, il centrale il tasto Super, la leva destra il puntatore, i grilletti i suoi pulsanti.
- **Programmi Linux e Windows** (`cushion/src/input.rs`): `/dev/input/eventN` con le richieste di evdev, XInput, `joyGetPosEx`. Li ha solo il programma davanti; finché li tiene non fanno da tastiera, tranne il centrale, che apre sempre l'Indice.
- **Provato**: 16 test contro controller finti e rapporti a caso, altri 2 dall'abbinamento Bluetooth alla vibrazione, un gioco Linux e due Windows di prova, e in QEMU tre controller finti (`x86/scripts/test-controller.sh`). **Mai con un controller vero.**
- **Manca**: giroscopio, audio dei controller, DirectInput, i Joy-Con, i programmi Mac, la tastiera a schermo per scrivere col controller.

## Interrupt ARM64: GICv3 (23/12/2026)

`arm64/src/gic.rs` prende versione, indirizzi e passo dei redistributori dal device tree (`haiku_mk::fdt::board`, attraverso i `ranges` dei bus) e guida GICv2, v3 e v4: redistributore cercato per affinità, interfaccia CPU a registri di sistema, interrupt condivisi al core di avvio. Partendo da EL2 si concedono a EL1 i registri del GIC e le chiavi PAC: senza, un core ARMv8.3 si fermava. Prova: `arm64/scripts/test-gic.sh` (v2, v3, v3 e v4 da EL2). Mancano ITS e LPI (MSI del PCIe).

## La mappa all'avvio (23/12/2026)

Ogni riga `[pci]` del registro di avvio dice identificativo e driver secondo `hwdb/`: `storage-sdhci`, `…, mai provato su hardware vero`, `manca il driver …` o `nessun driver nella mappa`. Così il registro di una macchina vera elenca da sé che cosa le manca.

## Frequenza della CPU (23/12/2026)

`cpu/src/pstate.rs` (4 test) e `x86/kernel/src/pstate.rs`: la scelta la fa la CPU, il sistema dice solo quanto spingere. Intel dal Skylake con HWP (MSR 0x770-0x774), AMD Zen con CPPC (MSR 0xc00102b0-b3), da Sandy Bridge a Broadwell rapporto fisso al massimo del turbo. Su ogni core all'avvio, dopo il risveglio da S3 e quando cambia l'alimentazione: a corrente si favorisce la prontezza, a batteria il consumo. Numeri dei registri dai manuali Intel e AMD, stranezze da `intel_pstate.c` e `amd-pstate.c` (GPL-2.0: solo fatti). **Mai su una CPU vera**: QEMU non ha questi registri, il driver lì resta spento. Mancano i portatili AMD senza MSR (CPPC via ACPI) e gli ARM.
