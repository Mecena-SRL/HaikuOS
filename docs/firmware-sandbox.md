# Firmware originale in sandbox (design)

> Stato: design; elenco e controllo dei firmware in `x86/kernel/src/fwbox.rs` per la chiavetta Wi-Fi AR9271 e le schede AMD ([gpu-amd.md](gpu-amd.md) §4) e NVIDIA ([gpu-nvidia.md](gpu-nvidia.md) §5). Il kernel del Nexus 7 usa lo stesso file per quelli della sua GPU ([gpu-adreno.md](gpu-adreno.md) §6). Le ipotesi non provate sono segnate **da verificare**.
> Legato a [microkernel-layers.md](microkernel-layers.md), [resource-microkernels.md](resource-microkernels.md), [modem-sim7600.md](modem-sim7600.md), [gpu-nvdriver-studio.md](gpu-nvdriver-studio.md).

## Obiettivo

Usare il firmware del produttore solo per far funzionare l'hardware. Il firmware non deve:
- leggere memoria che non gli abbiamo dato;
- parlare con l'esterno (rete, radio, disco) se non per la funzione del dispositivo;
- cambiare regole o stato del sistema.

Non aggiriamo protezioni, firme o licenze del produttore. **Firmware chiuso permesso** (decisione di Ivan, 03/12/2026): anche proprietario (NVIDIA, Qualcomm, Broadcom), sempre e solo dentro questa sandbox. Se la licenza vieta di ridistribuirlo, non lo mettiamo nell'immagine: lo prende l'utente dal produttore e il sistema lo verifica con l'impronta.

## Due tipi di firmware

| Tipo | Esempi | Dove gira | Cosa possiamo fare |
|---|---|---|---|
| **A. Sul processore del dispositivo** | GSP delle GPU, Wi-Fi, modem, controller NVMe | Chip del dispositivo | Lo carichiamo e basta. Non lo vediamo girare: **lo confiniamo da fuori** |
| **B. Sulla nostra CPU** | ACPI (AML), option ROM, servizi UEFI, driver binari | CPU di sistema | **Lo eseguiamo noi** in una gabbia: spazio di indirizzi proprio o interprete |

## Regole comuni

1. **Elenco chiuso.** Ogni blob ha nome, versione, impronta BLAKE2 e licenza in un elenco nel sistema. Impronta diversa → non si carica.
2. **Sola lettura.** Il blob sta in pagine non scrivibili. Il driver lo copia nel dispositivo e basta.
3. **Solo il canale.** Il driver che ospita il firmware parla solo con `mk/src/chan.rs`: messaggi, buffer posseduti, concessioni. Nessun'altra capacità (niente rete, niente file).
4. **Guasto = stop.** Messaggio strano, timeout, DMA fuori zona → `supervisor` lo riavvia, poi lo ferma.
5. **Registro.** Ogni caricamento e ogni guasto finisce nel registro del monolite.

## Tipo A: confinare dal di fuori

- **DMA.** Con IOMMU (VT-d su x86, SMMU su ARM64) il dispositivo vede solo le pagine dei buffer del canale. **da verificare** su ogni piattaforma.
- **Senza IOMMU** (molti telefoni, GBA): buffer in una zona dedicata e copia ("bounce"). Il dispositivo è segnato **non fidato** e il monolite lo dice all'utente.
- **Interrupt e registri.** Solo quelli del dispositivo, mappati nel driver e in nessun altro.
- **Rete e radio.** Il firmware Wi-Fi o del modem può trasmettere da solo: non lo possiamo impedire del tutto. Riduciamo il rischio:
  - preferire chip **SoftMAC** (i frame li costruiamo noi) ai FullMAC;
  - comandi al modem filtrati da un elenco (già fatto per il SIM7600: [modem-sim7600.md](modem-sim7600.md));
  - il traffico passa dal nostro stack e dal firewall: il firmware non riceve mai dati di app in chiaro se c'è cifratura sopra (TLS, WireGuard).
- **GPU.** Il firmware GSP gira nella GPU. Vede solo la VRAM e le code del contesto aperto. VRAM azzerata tra un'app e l'altra.

## Tipo B: eseguire in gabbia

- **Spazio proprio.** Il codice gira in ring 3 / EL0 (già esiste per le app: `mk/userland`). Niente pagine del kernel.
- **I/O su elenco.** Porte e MMIO consentiti solo quelli del dispositivo. Ogni altro accesso → guasto.
- **Interprete quando si può.** ACPI AML va interpretato, non eseguito: l'interprete decide ogni accesso.
- **Nessuna chiamata di sistema** oltre a quelle del canale.

## Ordine di lavoro

1. Elenco dei blob con impronta e licenza (formato e controllo all'avvio). Fatto: `fwbox.rs` (tar dal modulo GRUB `nvfw`, BLAKE2s, misura, driver proprietario, licenza obbligatoria), sulla ISO e, dal 22/12/2026, anche sul disco installato. Manca: pagine in sola lettura.
2. ~~IOMMU su x86 (VT-d) in QEMU.~~ Primo passo fatto: `x86/kernel/src/iommu.rs`, prova `test-iommu.sh`. Manca: dominio per driver con solo i buffer concessi (mappa e smappa a ogni concessione, costo **da verificare**).
3. SMMU su ARM64 in QEMU (`virt,iommu=smmuv3`).
4. Firmware veri di tipo A: chiavetta Wi-Fi AR9271, GPU AMD, NVIDIA e Adreno, Bluetooth di Intel, Realtek, MediaTek e Qualcomm ([firmware/bluetooth/SOURCE.md](../firmware/bluetooth/SOURCE.md)), processore audio dei portatili Intel ([firmware/sof/SOURCE.md](../firmware/sof/SOURCE.md)). Wi-Fi: Intel AX200/AX201/AX210/AX211/BE200/BE201 (`iwl/`, file in `firmware/iwlwifi/`), Realtek RTL8851BE, RTL8852BE e RTL8852BTE (`rtw89/`, `firmware/rtw89/`) e MediaTek MT7921/MT7922/MT7920/MT7902/MT7925 (`mt7921/`, `firmware/mt7921/`), scritti: impronta e licenza controllate, registri dietro la corazza, chip SoftMAC. Manca: IOMMU attorno alla sua zona DMA (il codice c'è, nessuna scheda di rete lo usa ancora) e la prova su una scheda vera.
5. Interprete AML minimo per lo spegnimento e le batterie.

## Cosa non facciamo

- Modificare, decompilare o sbloccare firmware chiuso.
- Caricare firmware non nell'elenco.
- Ridistribuire noi firmware la cui licenza lo vieta.
- Dare al firmware accesso a rete, file o memoria di altri.
