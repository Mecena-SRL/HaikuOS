# Driver di rete da Linux: inventario e strategia

> Stato: inventario fatto su Linux **v7.4** (tag ufficiale, `github.com/torvalds/linux`) e sui kernel derivati (Android, SteamOS, OpenHarmony, Asahi, sezione 8); primi tre driver nuovi provati in QEMU. Fusione di più schede: [rete-fusione.md](rete-fusione.md). Tutto ciò che non è provato su hardware vero è **da verificare**.
> Legato a [rete-architettura.md](rete-architettura.md), [firmware-sandbox.md](firmware-sandbox.md), [microkernel-layers.md](microkernel-layers.md), [linux-sources.md](linux-sources.md), [modem-sim7600.md](modem-sim7600.md).

## 1. Cosa abbiamo letto

- Sorgenti: `drivers/net` (3.644 file C), `drivers/bus/mhi` (modem PCIe), `drivers/usb/class/cdc-acm.c`, `drivers/usb/serial/{option,qcserial,sierra}.c` (modem USB), `include/linux/pci_ids.h`, intestazioni USB. I driver di rete in Linux sono gli stessi per tutte le architetture: cambia solo quali compaiono (le schede dei SoC ARM/RISC-V stanno in `drivers/net/ethernet` con i loro `compatible` del device tree).
- Lo script `tools/linux-net-catalog.py` estrae solo **fatti**: ID PCI e USB delle tabelle dei driver, classi USB, licenza SPDX, se il driver chiede un firmware. Niente codice. Rigenera `nicdrv/src/catalog_gen.rs` e `docs/rete-driver-linux.tsv` (una riga per famiglia):

```bash
LINUX_TAG="Linux v7.4, Android android17-6.18, SteamOS 7.3.9-valve2, OpenHarmony kernel_linux_5.10, Asahi 7.3" \
  python3 -I tools/linux-net-catalog.py . linux=<albero> android=<albero> steamos=<albero> openharmony=<albero> asahi=<albero>
```

Scrive anche `docs/rete-kernel-derivati.tsv`: per ogni famiglia, cosa aggiunge ciascun kernel derivato rispetto a Linux.

| Tipo | Famiglie | ID PCI | ID USB | Licenza permissiva | Firmware chiuso |
|---|---|---|---|---|---|
| Tipo | Famiglie | ID PCI | ID USB |
|---|---|---|---|
| Ethernet | 106 | 1.156 | 0 |
| Wi-Fi (compresi i driver `staging` e quelli rimasti solo in OpenHarmony) | 44 | 335 | 1.334 |
| Ethernet USB | 25 | 0 | 243 |
| Modem cellulare (QMI, MBIM, MHI) | 8 | 41 | 51 |
| Modem AT (CDC-ACM, option, qcserial, sierra) | 4 | 0 | 1.341 |
| Bluetooth (btusb, btintel_pcie, hci_bcm4377, ath3k...) | 7 | 10 | 454 |
| **Totale con i kernel derivati** | **194** | **1.542** | **3.423** |

Solo Linux v7.4, prima dei derivati e del Bluetooth (licenze e firmware per tipo):

| Tipo | Famiglie | ID PCI | ID USB | Licenza permissiva | Firmware chiuso |
|---|---|---|---|---|---|
| Ethernet | 104 | 1.144 | 0 | 13 | 23 |
| Wi-Fi | 31 | 298 | 1.202 | 14 | 26 (2 aperti: ath9k_htc, carl9170) |
| Ethernet USB | 25 | 0 | 242 | 1 | 2 |
| Modem cellulare (QMI, MBIM, MHI) | 8 | 41 | 51 | 0 | 1 |
| Modem AT (CDC-ACM, option, qcserial, sierra) | 4 | 0 | 1.341 | 0 | 0 |
| **Totale** | **172** | **1.483** | **2.836** | | |

Più 16 classi USB (CDC-ECM, NCM, MBIM, RNDIS, ACM...): un dispositivo che dichiara la classe funziona senza ID.

## 2. La regola sulle licenze (importante)

HaikuOS è MIT/Apache 2.0. Quasi tutto `drivers/net` è **solo GPL-2.0** (91 famiglie Ethernet su 104): quel codice **non si può copiare né tradurre riga per riga** in Rust nel nostro repo, sarebbe un'opera derivata GPL.

| Licenza del driver Linux | Cosa facciamo | Esempi |
|---|---|---|
| ISC, BSD, MIT, doppia GPL/BSD | **Portiamo in Rust** citando la fonte (come già per ath9k, `linux-sources.md`) | iwlwifi, mt76, rtw88, rtw89, ath9k/10k/11k/12k, brcmfmac, amd-xgbe, enetc |
| Solo GPL | **Riscriviamo dal datasheet** del produttore. Da Linux solo i fatti: ID, nomi e indirizzi dei registri, quale driver serve quale scheda | r8169, e1000e, igb, igc, stmmac, r8152, cdc_ether, qmi_wwan |
| Driver binario chiuso (Broadcom `wl`, driver Windows NDIS, softmodem HSF/HCF) | **Non lo eseguiamo.** Un driver chiuso sulla nostra CPU avrebbe pieno accesso alla macchina; un traduttore NDIS è un secondo sistema operativo da mantenere. Per quei chip si usa il driver aperto (brcmfmac/b43) o si sceglie altro hardware | Broadcom BCM43xx con `wl`, modem "Winmodem" |
| Firmware chiuso caricato dal driver | **Sì, nella corazza** (`firmware-sandbox.md`): impronta approvata, l'utente lo scarica dal produttore se non è ridistribuibile, DMA limitato dall'IOMMU | iwlwifi, rtw88/89, mt76, ath10k+, brcmfmac, r8169 (patch PHY opzionali) |

I tre driver nuovi di questo passo (RTL8139, PCnet, igb) sono scritti dai datasheet di Realtek, AMD e Intel: GPL in Linux, ma nessuna riga presa da lì.

## 3. Come gira un driver: microkernel nella corazza

```
 stack (smoltcp, NAT, VPN)          <- monolite
        |  canale mk: TX/RX per concessione, nessuna copia (nic.rs, MkPort)
 [driver sans-io]  rtl8139 | pcnet | igb ...  (nicdrv/)
        |  solo Hw: registri, zona DMA, orologio
 [corazza]  elenco chiuso di registri e valori (nicdrv/src/cage.rs)
        |
   scheda (+ IOMMU: vede solo la zona DMA del driver, iommu.rs)
```

- **`Hw`**: il driver non ha puntatori, solo `read/write` di registri e `dma_read/dma_write` dentro la sua zona. Lo stesso codice gira nel kernel e nei test sull'host contro modelli della scheda.
- **Corazza** (`cage.rs`): per ogni registro un accesso ammesso: sola lettura, libero, solo certi valori (comandi), solo certi bit, indirizzo DMA dentro la zona. Fuori elenco: l'accesso non arriva alla scheda, si conta un guasto e la corazza si chiude (scheda muta, il registro scrive `[rete] corazza chiusa`). Esempi:
  - RTL8139: vietato 9346CR (programmazione EEPROM) e CONFIG; RBSTART/TSAD solo dentro la zona.
  - igb: vietati EECD/flash (non si può riscrivere il MAC o il firmware della scheda), vietato il reset della PHY; della PHY è ammesso un solo comando (riavvio dell'autonegoziazione).
  - Limite: indirizzi scritti nei descrittori in memoria e registri indiretti (CSR del PCnet) la corazza non li vede. Lì serve l'IOMMU (feature `iommu`, `test-iommu.sh`): legarla a ogni scheda di rete è il prossimo passo, **da fare**.
- **Catalogo** (`catalog.rs`): ogni scheda PCI di rete o modem senza driver viene riconosciuta all'avvio:

```
[rete] Ethernet 15ad:07b0: famiglia Linux vmxnet3/vmxnet3_drv, da fare: driver Linux solo GPL, si riscrive dal datasheet
```

## 4. Stato dei driver di HaikuOS

| Driver | Schede | Dove | Prova |
|---|---|---|---|
| virtio-net | QEMU, KVM, cloud | `x86/kernel/src/vnet.rs` | QEMU (`test-virtio-net.sh`) |
| e1000 | 82540EM, 82545EM (VirtualBox, QEMU) | `x86/kernel/src/e1000.rs` | QEMU |
| **usb-net** | telefoni in tethering (RNDIS, NCM) e ogni scheda USB standard (ECM, NCM) | `usb/src/eth.rs`, `x86/kernel/src/usbnet.rs` | 4 test host; QEMU (`test-usb-rete.sh`): RNDIS ed ECM della `usb-net`, NCM con un telefono finto; telefoni veri **da verificare** |
| **usb-lan** | adattatori e dock col chip riconosciuto (Realtek RTL8152/8153/8156, ASIX) **che offrono anche una configurazione standard** | come sopra | QEMU con un RTL8156 (NCM) e un RTL8153 (ECM) finti, a cui si stacca il cavo; adattatori veri **da verificare** |
| **rtl8139** | RTL8139/8139C/C+ e 20 cloni | `nicdrv/src/rtl8139.rs` | QEMU (`test-nic-compat.sh`), 7 test host |
| **pcnet** | Am79C970A/Am79C973 (VirtualBox "PCnet-FAST III", QEMU) | `nicdrv/src/pcnet.rs` | QEMU, 6 test host; VirtualBox **da verificare** |
| **igb** | 82576 (QEMU), I350, I210, I211 | `nicdrv/src/igb.rs` | QEMU 82576, 5 test host; I210/I211/I350 **da verificare** |
| **e1000e** | 82571-82574, 82583, 80003; chipset ICH8-10, 82577/82578/82579, I217, I218, I219 | `nicdrv/src/e1000e.rs` | QEMU 82574L (`test-nic-compat.sh`), 7 test host; tutti gli altri modelli **da verificare** |
| **igc** | I225, I226, I220-V, I221-V (2,5 GbE) | `nicdrv/src/igb.rs` (`init_igc`) | code condivise con igb (QEMU), avvio solo nei test host (2): hardware **da verificare** |
| **r8125** | RTL8125, RTL8126, Killer E3000/E5000; non RTL8127 | `nicdrv/src/r8169.rs` (`multi`) | solo test host contro il modello: hardware **da verificare** |
| **r8169** | RTL8169/8110, RTL8168/8111 (b-h), RTL810x | `nicdrv/src/r8169.rs` | solo test host contro il modello (QEMU non la emula): hardware **da verificare** |
| ar9271 | Atheros AR9271 USB (firmware aperto) | `wifi/`, `x86/kernel/src/ar9271.rs` | QEMU con una chiavetta finta (`test-usb-radio.sh`): firmware, scansione, reti aperte, WPA2 e WPA3 coi dati nella rete unica, chiavi rinnovate, ritorno da soli se la rete cade o si riavvia, senza fermare la scrivania. Solo 802.11b/g (al più 54 Mbit/s): niente 802.11n, ANI né risparmio energetico; chiavetta vera **da verificare** |
| **iwlwifi** | Intel AX200, AX201, AX210, AX211, BE200 e BE201 (firmware chiuso nella sandbox) | `iwl/`, `x86/kernel/src/iwlwifi.rs` | solo test host contro il modello (QEMU non la emula): hardware **da verificare**. Dettagli in [driver-sources.md](driver-sources.md) |
| **rtw89** | Realtek RTL8851BE, RTL8852BE e RTL8852BTE (firmware chiuso nella sandbox) | `rtw89/`, `x86/kernel/src/rtw89.rs` | 802.11n/ac/ax fino a 80 MHz; stesse scritture di Linux 7.4 su una scheda finta, 18 test host: hardware **da verificare**. Dettagli in [driver-sources.md](driver-sources.md) |
| **mt7921** | MediaTek MT7921, MT7922 (anche come AMD RZ608 e RZ616), MT7920, MT7902 e MT7925 (firmware chiuso nella sandbox) | `mt7921/`, `x86/kernel/src/mt7921.rs` | 802.11n/ac/ax fino a 80 MHz; stessi comandi di Linux 7.4 su una scheda finta, 16 test host: hardware **da verificare**. Dettagli in [driver-sources.md](driver-sources.md) |

Le schede USB stanno sui controller di `usbhid.rs` insieme a tastiera, mouse, webcam e audio, e si attaccano e staccano a macchina accesa. Il posto nella rete unica resta: chi riattacca la stessa la ritrova, le connessioni di prima si chiudono subito. Un adattatore col chip riconosciuto conta come **cavo** nelle preferenze per app; il resto (telefoni compresi) come USB, che «No modem» evita.

## 5. Priorità (dalla diffusione, non dal numero di ID)

Ordine proposto per i prossimi passi. "QEMU" = si può provare senza hardware.

| # | Famiglia Linux | Perché | Licenza | Firmware | Come si prova |
|---|---|---|---|---|---|
| 1 | `ethernet/realtek/r8169`: **scritto** (RTL8168g/gu/h con l'avvio completo in `rtl8169/`, le altre revisioni e RTL8125/8126 in `nicdrv/`), da provare; resta RTL8127 (10 GbE) | la scheda madre più comune su PC desktop e portatili | GPL → datasheet | patch PHY opzionali | hardware vero |
| 2 | `ethernet/intel/e1000e`: **scritto**, I217/I218/I219 da provare | portatili e desktop Intel 2013-oggi | GPL → datasheet (Intel pubblica i datasheet) | no | QEMU 82574L già, I219 hardware |
| 3 | `ethernet/intel/igc` (I225/I226 2,5 GbE): **scritto**, da provare | schede madri 2019-oggi | GPL → datasheet | no | hardware |
| 4 | `usb/r8152` (RTL8152/8153/8156): **coperti dalla configurazione standard** (ECM o NCM, la seconda), da provare su quelli veri; cavo staccato e riattaccato con gli avvisi CDC (01/01/2027). Il protocollo privato (più frame per trasferimento, risparmio energetico) resta | quasi tutti gli adattatori USB-C Ethernet e i dock | GPL → datasheet | patch opzionali | hardware |
| 5 | `usb/cdc_ncm`, `usb/rndis_host`: **scritti**; resta `ipheth` (iPhone, protocollo di Apple) | tethering Android e iPhone (ipheth), dock | GPL → specifica USB-IF (pubblica) | no | QEMU `usb-net` (RNDIS) |
| 6 | `wireless/intel/iwlwifi` (AX200, AX201, AX210, AX211, BE200 e BE201 scritte; restano BE211 e 7000-9000) | Wi-Fi della maggior parte dei portatili x86 | **BSD** → si porta | chiuso, nella corazza | hardware |
| 7 | `wireless/mediatek/mt76` (MT7921, MT7922, MT7920, MT7902 e MT7925 scritte; restano MT7927 e le USB) | Wi-Fi 6/6E di AMD e molti portatili, chiavette USB | **BSD-3-Clause-Clear** → si porta | chiuso, nella corazza | hardware |
| 8 | `wireless/realtek/rtw88`, `rtw89` (RTL8851BE, RTL8852BE e BTE scritte; restano le altre) | portatili economici, chiavette USB | **GPL/BSD** → si porta | chiuso, nella corazza | hardware |
| 9 | `ethernet/stmicro/stmmac` (DesignWare GMAC) | quasi tutti i SoC ARM e RISC-V (Allwinner, Rockchip, Amlogic, StarFive) | GPL → manuale Synopsys/SoC | no | QEMU no; schede |
| 10 | `ethernet/broadcom/genet`, `ethernet/cadence/macb` | Raspberry Pi 4 e 5 (RP1) | GPL → datasheet Broadcom/RP1 | no | Raspberry Pi |
| 11 | `wireless/broadcom/brcm80211` (brcmfmac) | Wi-Fi di Raspberry Pi, Mac Intel, molti ARM | **ISC** → si porta | chiuso (FullMAC), nella corazza | Raspberry Pi |
| 12 | `wwan/mhi-pci`, `usb/qmi_wwan`, `usb/cdc_mbim` | modem 4G/5G M.2 dei portatili, chiavette | GPL → specifiche MBIM (pubblica) e QMI | firmware nel modem | hardware |
| 13 | `modem/cdc-acm`, `modem/option` + PPP | modem telefonici USB e modem 3G/4G in modo AT | GPL → specifica CDC (pubblica); PPP già in `net/src/ppp.rs` | no | QEMU (seriale) per il dialer |
| 14 | `vmxnet3`, `ethernet/dec/tulip`, `ethernet/intel/e100` | VMware, Hyper-V di prima generazione, PC vecchi | GPL → datasheet/specifica | no | QEMU |

Modem telefonico classico (linea fissa): un modem "vero" (con UART, classe PCI 07/03 o USB CDC-ACM) si usa con comandi AT `ATDT` e poi PPP, che abbiamo già. I "Winmodem" (softmodem) fanno il lavoro del modem sulla CPU con driver chiusi: non supportati (vedi sezione 2).

## 6. Prove

```bash
cargo test --manifest-path nicdrv/Cargo.toml    # driver contro modelli, corazza, catalogo (anche Bluetooth e kernel derivati)
cargo test --manifest-path router/Cargo.toml --test fuse   # fusione delle schede
x86/scripts/build.sh && x86/scripts/test-nic-compat.sh   # QEMU: rtl8139, pcnet, igb, tre reti insieme, schede ignote
x86/scripts/test-usb-rete.sh   # QEMU: schede USB insieme alla tastiera, attaccate e staccate a macchina accesa
x86/scripts/test-usb-radio.sh   # QEMU: Wi-Fi AR9271 (tre reti finte, coi dati) e Bluetooth (tastiera e mouse LE, tastiera e cuffie classiche, finti) insieme a tastiera e hub
x86/scripts/test-rete-unica.sh   # QEMU: tre schede fuse, Impostazioni › Rete (schermata x86/build/rete-unica.png)
```

## 7. Da verificare

- PCnet su VirtualBox vero (Am79C973), igb su I210/I211/I350 veri (avvio dopo il reset, PHY interna), RTL8139 su schede vere.
- Schede USB vere: telefoni Android, dock, adattatori. Le schede dietro un hub o un dock vanno, ma in QEMU l'hub è solo USB 1.1. Limiti: un frame per trasferimento in uscita, stato del cavo non letto (lo dice il DHCP), iPhone no.
- r8169 su schede vere: revisioni 8168c-h, collegamento senza patch della PHY, correzioni per revisione non incluse (ERI, EPHY, ASPM). Si usa la BAR0 di I/O o, se manca, la BAR di memoria.
- r8125 su schede vere: dei registri interni si toccano solo FIFO, formato dei descrittori e UPS; le altre regolazioni di Linux (code DMA, EEE, coalescenza) e la patch della PHY non ci sono.
- igc su schede vere: la PHY non si tocca; se un altro sistema l'ha lasciata spenta il collegamento non sale fino a uno spegnimento completo.
- e1000e: I219 dopo Windows o una sospensione (PHY in basso consumo profondo, ULP: lo sblocco completo richiede scritture nella PHY che la corazza vieta), convivenza col firmware ME (il semaforo EXTCNF_CTRL non è usato perché il driver non scrive nella PHY dei chipset).
- Collegare l'IOMMU (dominio per scheda) ai driver di rete.
- Interrupt MSI per i driver sans-io: oggi polling (come e1000).
- Licenze "GPL-2.0 (predefinita del kernel)" nel TSV: file senza SPDX, vale `COPYING` di Linux.

## 8. Kernel derivati, Bluetooth, Mac

Letti (solo fatti, come sopra):

| Kernel | Da dove | Cosa aggiunge alla rete |
|---|---|---|
| Android `android17-6.18` | `aosp-mirror/kernel_common` (GKI) | Quasi niente: i Wi-Fi e i modem dei telefoni (Qualcomm, MediaTek, Samsung, Unisoc) sono moduli **fuori albero** del produttore, non nel kernel comune. |
| SteamOS `7.3.9-valve2` | `evlaV/linux-integration` (copia pubblica di Valve) | ID USB in più per rtw89 (057c:8701, 2c4e:0124) e btusb (2c7c:0137): le schede di Steam Deck e dei suoi accessori. |
| OpenHarmony `kernel_linux_5.10` | `openharmony/kernel_linux_5.10` | Driver vecchi tolti da Linux: orinoco, prism54, hostap, rtl8712 (staging). Utili per hardware vecchio, tutti GPL. |
| Asahi (Apple Silicon) `7.3` | `AsahiLinux/linux`, ramo `asahi` | brcmfmac per i chip Broadcom dei Mac (file nuovi `interface_create`, `join_param`, `scan_param`, licenza **ISC**); le schede si trovano col device tree, non con ID PCI. |
| Mac Intel con chip T2 | `t2linux/linux-t2-patches` | Patch brcmfmac per BCM4355/4364, Bluetooth di MacPro7,1, eventi HCI Broadcom. |
| XNU e IONetworkingFamily | `apple-oss-distributions` | Solo l'infrastruttura (licenza APSL), **nessun driver hardware**: i driver Apple sono kext chiusi, non eseguibili qui. |

Il catalogo segna con un bit (`Family.src`) in quali kernel compare ogni famiglia: le schede di SteamOS e OpenHarmony vengono riconosciute come quelle di Linux.

Bluetooth:
- `btusb` (USB, classe E0/01/01) copre quasi tutti i portatili: Intel, Realtek, MediaTek, Qualcomm, Broadcom vogliono un **programma chiuso** a ogni accensione; poi il protocollo HCI è standard.
- Fatto (27/12/2026): il programma lo carica `bt/src/vendor.rs`, dalla sandbox dei firmware (archivi, modelli e licenze: [firmware/bluetooth/SOURCE.md](../firmware/bluetooth/SOURCE.md)). Intel dai 7260 (2013) ai BE200, Realtek dagli 8723A agli 8922A e le chiavette 8761, MediaTek MT7921, MT7922 e MT7925, Qualcomm QCA6174, QCA9377, WCN6855 e WCN7850. Le procedure non aspettano mai: la scrivania cede al più 4 ms per giro, e un Intel è pronto in circa un secondo (emulatore). Se il file manca o il controller lo rifiuta si prova lo stesso ad accenderlo, e la console dice perché.
- Prove: `bt/tests/vendor.rs`, un controller finto severo per marca coi file veri (i Realtek ricevono gli stessi byte che manderebbe il programma di FreeBSD); in QEMU un Intel e un Realtek finti (`test-usb-radio.sh`), anche dalla chiavetta e dal disco installato (`test-installer.sh`).
- Fatto (28/12/2026): gli Intel dei Core Ultra (AX211, BE201), anche quelli che vogliono due programmi (Lunar Lake e dopo), i MediaTek MT7663, MT7668, MT7902 e MT7920, i Qualcomm con ROM 2.0 e 3.0. I loro archivi (4,5 MB) stanno nel pacco di sistema ([file-di-sistema.md](file-di-sistema.md)), perché il modulo dei firmware è pieno.
- Mancano: gli Atheros AR3012, i MediaTek MT7927 e MT7935, i Broadcom dei PC (licenza da chiarire).
- `btintel_pcie` (Intel recenti, PCIe): GPL, da riscrivere dalla documentazione.
- `hci_bcm4377` (Bluetooth dei Mac Apple Silicon e T2): **GPL-2.0-only OR MIT**, portabile.
- Fatto (22/12/2026): controller USB standard, ricerca, abbinamento e uso di tastiere e mouse LE (`bt/`, `btusb.rs`; limiti in [rete-fusione.md](rete-fusione.md)).
- Fatto (23/12/2026): dispositivi classici (tastiere, mouse, gamepad), tasti del suono, luci, cuffie e casse ([audio.md](audio.md) §2 quater).
- QEMU non emula controller Bluetooth: provato solo contro un controller e dispositivi finti (`usb_radio_le.py`, `usb_radio_classico.py`, `usb_radio_cuffie.py`, con una crittografia indipendente). Hardware vero: **da verificare**.

Driver chiusi importanti (Broadcom `wl`, NDIS di Windows, softmodem): non si eseguono sulla nostra CPU nemmeno nella corazza, perché girerebbero col codice del kernel; si usano i driver aperti delle stesse schede (brcmfmac, b43) o si mostra la scheda in Impostazioni › Rete › Senza driver con la famiglia Linux.
