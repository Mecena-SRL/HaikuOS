# Compatibilità hardware

> Stato: piano di lavoro. Nessun driver nuovo in questa PR. Tutto ciò che non è stato letto sulla fonte ufficiale è segnato **da verificare**. Nel sandbox non ci sono hardware reali né accesso alle specifiche (proxy): ogni voce "verificabile" qui vuol dire solo "testabile nel simulatore".
> Legato a [resource-microkernels.md](resource-microkernels.md) (contratto e regole di caricamento), a [compatibility.md](compatibility.md) (file system e partizioni) e a [architecture.md](architecture.md).

## 1. Principio

- Ogni classe di hardware è una **risorsa** con il suo microkernel (vedi resource-microkernels.md §4.1).
- Ogni risorsa ha **un driver generico** che usa solo standard (la base che fa girare quasi tutto) e **driver specifici** caricati solo se il rilevamento li trova.
- Il rilevamento usa gli standard di bus e firmware (ACPI, PCI/PCIe, USB, device tree su ARM): niente liste di modelli nel nucleo.
- Istruzioni della CPU, livelli di compatibilità e cosa è realistico per i driver "che si autoassemblano": [hardware-vocabulary.md](hardware-vocabulary.md).
- Se manca un driver specifico, il sistema resta utilizzabile con il generico, oppure dichiara la periferica "non supportata" nel log. Mai un blocco silenzioso.

## 2. Matrice per classe

Priorità: **P1** avvio e uso base; **P2** sistema utilizzabile; **P3** più avanti.

| Classe | Rilevamento | Driver generico (standard) | Driver specifici | Priorità | Verificabile nel sim |
|---|---|---|---|---|---|
| **CPU Intel/AMD (x86-64)** | CPUID, ACPI (MADT) | Avvio UEFI, long mode, timer e interrupt APIC | Microcodice, tabelle per famiglia (solo dove serve) | P1 | No (serve hardware o emulatore) |
| **CPU ARM64** | Device tree / ACPI, registri ID | Avvio UEFI, EL1, GIC, timer generico | Per SoC: solo tabelle, nessun codice | P1 | Parziale (QEMU `virt` e Versal, [avvio da device tree, UEFI e ACPI](arm64-avvio.md)) |
| **CPU ARM7 (GBA)** | Fisso (target noto) | Modo 32 bit, timer, IRQ del GBA | Nessuno | P1 | Sì (già in `gba/`) |
| **Microcontrollori (MCU)** | Target di compilazione | Avvio, timer, UART, GPIO | Per famiglia: ARM Cortex-M, RISC-V (da verificare) | P3 | No |
| **GPU** | PCI (classe 0x03), ACPI | Framebuffer UEFI (GOP) o modo lineare; nessuna accelerazione | NVIDIA, AMD, Intel integrata: DRM-like, a comandi asincroni | P1 generico, P3 specifici | Solo framebuffer |
| **Accelerazione grafica** | Come sopra | Rendering software (sempre) | Vulkan/compute tramite driver specifico | P2 | No |
| **Risoluzione e più schermi** | EDID via DDC, GOP | Scala a risoluzione nativa; fallback 640×480 | Modi multipli, HDMI/DP specifici | P2 | Solo fallback |
| **Audio** | PCI (HDA, 0x0403), USB Audio Class | Intel HDA (quasi universale) + USB Audio Class | Codec specifici (Realtek, ecc.) | P2 | Intel HDA, AC97, USB Audio 1 e 2 in emulatore ([audio.md](audio.md)), mai su un PC vero |
| **Wi-Fi / Bluetooth** | PCI, USB | Solo rete cablata (ethernet) come base | Chip per chip; firmware redistribuibile **da verificare** | P2 | Frame ethernet: sì (`sim/src/net.rs`) |
| **Ethernet** | PCI, USB | Driver per controller standard (e1000-like, virtio-net) | Per scheda | P1 | Frame: sì |
| **SSD / dischi** | PCI classe 0x01: NVMe (0x0108), AHCI (0x0106), USB Mass Storage | NVMe e AHCI (standard, coprono quasi tutto) | Solo se una scheda non segue lo standard | P1 | Blocchi: sì (`storage.rs`) |
| **RAM** | UEFI memory map, ACPI | Mappa memoria dal firmware, pool a blocchi | Nessuno | P1 | Sì (`memory.rs`) |
| **Virtualizzazione** | CPUID (VMX/SVM), ID ARM (EL2) | Nessuna necessità per avviare; rilevamento e stato | KVM-like: solo dopo P2 | P3 | No |
| **Tastiera** | USB HID, PS/2 (i8042), UEFI Simple Text Input | HID boot protocol (standard) | Layout per lingua (tabelle dati, non codice) | P1 | Eventi: sì (`input.rs`) |
| **Mouse / touchpad** | USB HID, PS/2 | HID boot protocol | Precisione touchpad (multi-touch HID) | P1 mouse, P2 touchpad | Eventi: sì |
| **Controller / GBA pulsanti** | Fisso | Registri tasti | Xbox, PlayStation, Switch Pro, Steam, HID via USB ([driver-sources.md](driver-sources.md)) | P1 (GBA), P2 (USB) | Sì |
| **USB (host)** | PCI: xHCI (0x0C03 30) | xHCI, EHCI/OHCI solo se servono | Hub e dispositivi via HID/classi standard | P1 | No |
| **Stampanti** | USB Printer Class, rete (IPP Everywhere) | IPP Everywhere via rete (standard) | Driver PCL/PostScript solo se IPP non basta | P2 | No |
| **Schermi touch** | USB HID, I2C-HID | HID standard | Per controller | P3 | No |

## 3. Ordine di lavoro

1. **P1 generico**: CPU (x86-64, ARM64), RAM dal firmware, storage (NVMe, AHCI), tastiera e mouse HID, framebuffer GOP, xHCI. È il minimo per avviare un programma.
2. **P2**: audio HDA e USB Audio, ethernet, tastiera PS/2, stampanti via IPP, accelerazione software, risoluzioni multiple.
3. **P3**: GPU specifiche, Wi-Fi/Bluetooth per chip, MCU, virtualizzazione, touch I2C.

Ogni passo parte dalla **lettura** della specifica ufficiale (UEFI, ACPI, PCI, NVMe, AHCI, USB HID, HDA, IPP) prima del codice. Finché la fonte non è letta, la voce resta **da verificare**.

## 4. Cosa si può verificare senza hardware

- Frame, blocchi, coda input, memoria: sì, nel simulatore (`sim/`) e nei test già presenti.
- Rilevamento PCI/USB: sì, su tabelle di dati scritte nel test (es. ID di classe), non su hardware.
- Avvio e framebuffer: solo in QEMU (x86-64 e ARM64 `virt`).
- Driver reali (GPU, Wi-Fi, audio, stampanti): **no**. Serve una macchina reale o una VM con dispositivo passato.

## 5. Regole

1. Niente liste di modelli nel nucleo: solo classi e ID di bus.
2. Ogni driver specifico dichiara `archs` e `bytes` nel manifest (contratto in resource-microkernels.md §3).
3. Un driver mancante non blocca l'avvio: se è `required` il rilevamento si ferma con un messaggio chiaro; altrimenti si registra e si prosegue.
4. Firmware proprietari: caricati solo se redistribuibili; altrimenti la scheda resta col generico. **Da verificare** per ogni chip.

## 6. Da verificare

- Testi ufficiali di UEFI, ACPI, PCI, NVMe, AHCI, USB HID, HDA, IPP: non letti (sandbox senza accesso).
- Quanta RAM serve per il driver GPU generico su ARM64 e x86-64.
- Licenze dei firmware Wi-Fi e GPU.
- Se IOMMU è sempre presente per il DMA; senza, il driver storage resta in user space solo logico.

## 7. Le macchine di Ivan (controllo del 2/12/2026)

Provato solo in QEMU: su hardware vero tutto è **da verificare**.

| Macchina | Avvio | Schermo | Tastiera e mouse | Rete | Disco | Manca |
|---|---|---|---|---|---|---|
| VM (QEMU, VirtualBox) | ISO BIOS e UEFI | VBE/GOP, virtio-gpu | PS/2, USB, virtio | virtio-net, e1000, USB | ATA, AHCI, NVMe | niente di essenziale |
| Desktop i5, GTX 1060, 32 GB | ISO UEFI o BIOS | GOP; la GTX 1060 ha il driver coi firmware nella ISO ([gpu-nvidia.md](gpu-nvidia.md), **da verificare**) | PS/2 e USB (xHCI) | Intel e1000 sì; Realtek no | AHCI, NVMe | rete Realtek, audio HDA, hub USB |
| MacBook Pro 16" 2019 | ISO UEFI, Secure Boot spento (chip T2) | GOP; la GPU AMD, a cui è attaccato lo schermo, ha il driver coi firmware nella ISO ([gpu-amd.md](gpu-amd.md), **da verificare**); anche la Intel, che il firmware del Mac nasconde se all'avvio non gli si chiede di lasciarla accesa: ora GRUB lo chiede ([gpu-intel.md](gpu-intel.md) §4, **da verificare**) | USB esterni (porte Thunderbolt); interni via T2 con `bce.rs`: tastiera HID boot, trackpad solo se ha un'interfaccia mouse boot (**da verificare**) | adattatore USB CDC-ECM | NVMe Apple T2 con le correzioni note (**da verificare**) | gesti del trackpad, Touch Bar, Wi-Fi |
| Nexus 7 2013 | kernel ARMv7 con `fastboot boot`, solo in RAM (**da verificare**) | quello lasciato dal bootloader; la GPU Adreno 320 ha il driver ([nexus7.md](nexus7.md), **da verificare**) | da fare | da fare | da fare | la prima prova sul tablet, poi tocco e memoria interna |
| Android vecchi (ARMv7) | come Nexus 7 | da fare | da fare | da fare | da fare | per SoC: seriale, timer, schermo |

Prestazioni: kernel con LTO, scrivania con ridisegno parziale (solo la zona cambiata), schermo in write-combining,
quote del monolite con riserva 5-10%. In QEMU senza KVM la scrivania è pronta in circa 5 s; su hardware **da verificare**.

Tastiera interna del Mac (`x86/kernel/src/bce.rs`, dal driver FreeBSD apple_bce): BCE del T2 (106b:1801) in polling,
senza MSI. Righe del log: `[bce] ...` dice il passo fermo e lo stato; `[bce] VHCI: porte ..., collegate [...]`, poi una
riga per porta; `[ok] Apple T2: tastiera interna` se è andata. Se si ferma sulla prima attesa, provare con MSI attivo.

**MacBook Pro 15" e 16" con due schede grafiche** (e gli iMac con gmux): la luce dello schermo la dà il controller gmux, coi suoi tre modi (porte fino al 2011, indice coi Retina, memoria coi T2), sugli stessi tasti F1/F2 e col coperchio. Non si passa da una scheda all'altra: resta quella scelta dal firmware. **Da verificare** su un Mac.

### MacBook Pro 13" del 2013 (10,2 inizio anno, 11,1 fine anno)

Scritto, **mai provato su un Mac vero**. Avvio: ISO UEFI su chiavetta, tasto Opzione all'accensione.

| Parte | Stato |
|---|---|
| SSD | driver AHCI (SATA sul 10,2, PCIe Samsung o SanDisk sull'11,1); in QEMU trovato anche dietro un ponte PCIe |
| Tastiera e trackpad interni | USB: porte passate dall'EHCI all'xHCI (`xhci.rs`), trackpad coi dati delle dita e gli stessi gesti di ogni touchpad (`touch/src/apple.rs`, prova `x86/scripts/test-trackpad.sh`) |
| Comportamento come macOS | sui Mac ⌘ fa da Ctrl (⌘C ⌘V ⌘S ⌘W ⌘Q ⌘Tab ⌘Spazio ⌘frecce ⇧⌘3/4/5), ⌥frecce saltano le parole, ⌃↑ e ⌃←/→ (o tre dita) mostrano le finestre e cambiano tavolo, nel Terminale ⌃C interrompe e ⌘C copia (`desk/src/desk/mac.rs`); provato solo nei test |
| Trackpad | puntatore accelerato; scorrimento a due dita con inerzia, anche di lato (Griglia e programmi Windows); un motore di gesti solo per tutti i touchpad (`touch/src/pad.rs`); si preme e si trascina anche con un secondo dito; tocco e poi dito giù trascina; provato solo nei test |
| Impostazioni › Trackpad | compare solo se il kernel trova un touchpad che conta le dita (USB, T2 o I2C): velocità, tocco, clic destro, scorrimento naturale, inerzia, zoom, tre dita |
| Luminosità, luce dei tasti | F1/F2 e F5/F6 (`x86/kernel/src/mac.rs`); con un modificatore restano tasti F |
| Schermo Retina | quello del firmware UEFI, scala intera |
| Scheda grafica | HD 4000 (10,2) e Iris 5100 (11,1): il driver calcola e copia sullo schermo ([gpu-intel.md](gpu-intel.md)), provato solo su schede finte |
| Audio, Bluetooth | codec Cirrus (altoparlanti, cuffie, ottica, microfoni) e Broadcom USB: [audio-mac.md](audio-mac.md) |
| Processore | Ivy Bridge e Haswell: in QEMU partono coi 4 core; microcodice Intel nella ISO |
| Ventole e temperature | le ventole le regola l'SMC da sé; giri di ognuna e gradi di processore, grafica, memoria e batteria si leggono in Informazioni (`applehw/`; l'SMC di QEMU in `x86/scripts/test-mac.sh`) |
| Coperchio | chiuso spegne schermo e luce dei tasti, senza sospendere |
| Batteria | interprete AML, da provare |
| Rete | Wi-Fi Broadcom (BCM4331 / BCM4360) senza driver: usare un adattatore Ethernet USB CDC (ECM/NCM) o la chiavetta AR9271 |
| Sospensione | il driver Intel riaccende anche lo schermo, provato su un pannello finto dei due modelli; il resto si risveglia in QEMU. La scrivania non la offre ancora ([power.md](power.md)) |
| Webcam | 10,2: USB UVC, c'è il driver, da provare; 11,1: Broadcom PCIe (14e4:1570), nessun driver |
| Thunderbolt | dischi e schede attaccati all'accensione ([thunderbolt.md](thunderbolt.md)), mai provato; non a macchina accesa |
| Wi-Fi interno | BCM4331 (10,2): driver nostro in corso, per ora legge solo l'indirizzo; BCM4360 (11,1): nessun driver |

## 8. Stato GTX 1060 e gesti Mac (2/12/2026)

- **GTX 1060 (GP106, Pascal):** decisione presa il 3/12/2026: firmware NVIDIA firmato ammesso dentro la sandbox firmware. Frequenze ferme a quelle di avvio (firmware PMU mai pubblicato). Driver scritto il 22/12/2026, provato solo su una scheda finta: [gpu-nvidia.md](gpu-nvidia.md).
- **Gesti Mac:** il trackpad dei Mac col T2 (2018-2020) si mette nel modo coi dati di tutte le dita, e i gesti sono quelli di ogni altro touchpad (`touch/src/apple.rs`, formati da t2linux). Se rifiuta resta un mouse, e il log lo dice: `[bce] trackpad …: niente dati delle dita`. **Da verificare** su un Mac vero.
- **Altri trackpad Apple:** MacBook dal 2009 al 2015 e Magic Trackpad 2 col cavo. I MacBook del 2008 (0223-0225, 0230-0232) hanno il pulsante su un endpoint a parte: restano mouse a un dito.

## 9. Obiettivi del 9/12/2026: macchine e mappa dei driver

Ivan vuole: Intel e AMD a 32 e 64 bit, MacBook Intel, MacBook Apple Silicon, Nexus 7 2013, e i driver
principali di ogni famiglia. Stato del codice su `main` (provato solo in QEMU, salvo dove detto).

| Macchina | Oggi | Cosa serve |
|---|---|---|
| PC Intel/AMD a 64 bit | ISO BIOS e UEFI; prove QEMU tutte verdi | i driver mancanti qui sotto, prova su hardware vero |
| PC Intel/AMD a 32 bit | stessa ISO, il loader avvia `x86/kernel32` su CPU con PAE, NX e SSE2: scrivania con tastiera e mouse PS/2, app in sandbox, installazione e documenti salvati su disco IDE o SATA (AHCI), rete via cavo e Browser, audio HDA e AC97, accesso con password e casa cifrata (prova `x86/scripts/test-i686.sh`, QEMU Core Duo). Senza NX: `CPU NON SUPPORTATA` | dischi NVMe/USB, Wi-Fi, audio USB, audio, USB, più core |
| MacBook Intel | 2016-2020 con T2: ISO UEFI (§7). 2006-2008 con UEFI a 32 bit: ISO creata con `grub-efi-ia32-bin` installato (quella pubblicata non ce l'ha); provata in QEMU con firmware a 32 bit, su un Mac vero **da verificare** | Wi-Fi Broadcom, gesti, Touch Bar; audio scritto, da provare ([audio-t2.md](audio-t2.md)) |
| MacBook Apple Silicon | sul Mac non parte. In UTM sul Mac il kernel ARM64 ora usa il timer virtuale e parte anche da EL2 (**da verificare in UTM**) | AIC e FIQ, seriale Apple, avvio con m1n1 (Asahi); oppure U-Boot di Asahi (UEFI) per `arm64/uefi` |
| Nexus 7 2013 | kernel ARMv7 da fastboot: prove scritte sullo schermo e un disegno fatto dalla GPU ([nexus7.md](nexus7.md)); provato solo su un tablet finto | eMMC, tocco, gli altri tre core, Wi-Fi, suono |

| Famiglia | C'è | Manca, dal più diffuso |
|---|---|---|
| Scheda madre e chipset | PCI con bridge, APIC e fino a 64 CPU logiche (oltre 8 provate solo in QEMU), IOMMU VT-d e AMD-Vi (prova), MMIO in tutti i primi 4 GB e BAR a 64 bit ovunque stiano | ACPI completo (spegnimento, batteria, ventole, coperchio), IOAPIC e MSI-X, x2APIC nativo, AMD-Vi, più di 64 CPU logiche |
| Rete cablata | Intel 8254x (`e1000.rs`), 82574 (`nicdrv/`, e1000e), 82576, RTL8139, PCnet, virtio-net, USB (ECM, NCM, RNDIS); scritti ma da verificare su hardware: Realtek RTL8111/8168, Intel I217/I218/I219, I210/I211/I350, Realtek RTL8125/8126, Intel I225/I226 | Realtek RTL8127, Marvell/Aquantia AQC |
| Wi-Fi e Bluetooth | chiavetta AR9271 (reti aperte, WPA2 e WPA3, coi dati) e avvio dei controller Bluetooth USB, provati solo con dispositivi finti; Intel AX200/AX201/AX210/AX211/BE200/BE201 (`iwl/`, le BE come Wi-Fi 6), Realtek RTL8851BE e RTL8852BE/BTE (`rtw89/`) e MediaTek MT7921/MT7922/MT7920/MT7902/MT7925 (`mt7921/`), solo contro un modello software: su scheda **da verificare** | Wi-Fi: Intel BE211 e successive, Wi-Fi 7, le altre Realtek e MediaTek, Broadcom (Mac), tutti con firmware chiuso, nella sandbox firmware. Bluetooth: quello di Intel, Realtek, MediaTek e Qualcomm c'è (27/12/2026), e i Broadcom dei Mac non ne vogliono ([audio-mac.md](audio-mac.md) §3) |
| GPU | riconosciute tutte all'avvio ([gpu-famiglie.md](gpu-famiglie.md): 85 famiglie); driver: GOP/VBE, virtio-gpu (con virgl), Intel dai Core del 2012 ai Core Ultra del 2024, e le schede Arc A ([gpu-intel.md](gpu-intel.md)), AMD Radeon HD 7000, R7, R9 e Fury, RX da 400 a 6000, Steam Deck e la grafica degli A8 e A10 dal 2014 e dei Ryzen dal 2000 al 9000 ([gpu-amd.md](gpu-amd.md)) e NVIDIA Maxwell 2, Pascal, Turing e Ampere, da GTX 950 a RTX 3090 Ti ([gpu-nvidia.md](gpu-nvidia.md)), tutte e tre per calcolo e copia sullo schermo, mai su una scheda vera; più schede e il processore lavorano come una sola ([fusion-gpu.md](fusion-gpu.md), solo QEMU) | Intel: modi video, riposo profondo, Arc B e Core Ultra 200V e 300; AMD: frequenza ed energia, modi video, le famiglie prima delle Vega e dopo RDNA 2; NVIDIA prima del 2014 e dalle RTX 40 in poi |
| Audio | Intel HDA (quasi tutti i PC dal 2004), AC97, USB Audio 1 e 2, provati solo in emulatore, Mac col T2 solo contro un T2 finto ([audio.md](audio.md)) | telefoni |
| USB | xHCI, hub, tastiera e mouse HID; EHCI/OHCI/UHCI provati in QEMU, spenti di default (hub USB 2, solo all'avvio) | chiavette e dischi USB, webcam |
| Input | PS/2, USB HID, tastiera del T2, touchpad I2C-HID coi gesti e schermi a tocco I2C-HID e controller di gioco USB e Bluetooth (mai provati su hardware vero) | Touch Bar |
| Dischi | IDE, AHCI, NVMe (anche T2) | SD/eMMC, lettori di schede |
| ARM | ARM64 su QEMU virt (PL011, GICv2 e GICv3, ramfb, virtio) e da firmware UEFI con ACPI, schermo, PCI Express, mouse e tastiera USB; `rpi/` per Raspberry Pi; ARMv7 su QEMU | dischi, rete e chiavette USB delle macchine vere ([arm64-avvio.md](arm64-avvio.md)) |
