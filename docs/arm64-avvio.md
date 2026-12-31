# Avvio del kernel ARM64 su macchine diverse

Il kernel (`arm64/`) non ha più gli indirizzi di QEMU `virt` scritti dentro: li legge dal device tree. Lo stesso file parte su QEMU `virt` e su Xilinx Versal (in QEMU), che hanno RAM, GIC e seriale in posti diversi.

## Come si avvia
- `cargo build --release`, poi `python3 scripts/immagine.py target/aarch64-unknown-none/release/haiku-arm64 haiku.img`.
- `haiku.img` è nel formato «Image» di Linux: lo avviano U-Boot (`booti`), QEMU (`-kernel`) e gli altri firmware che lo conoscono. Condizioni del protocollo: x0 = indirizzo del device tree, MMU spenta, kernel a un indirizzo multiplo di 2 MB, un core solo acceso. Se l'indirizzo non è multiplo di 2 MB il kernel lo dice e si ferma.
- L'ELF continua ad andare con QEMU `virt`: senza x0 il device tree si cerca all'inizio della RAM di quella macchina.

## Cosa succede
1. `_start` (`main.rs`): da EL2 scende a EL1, applica le rilocazioni (il kernel è linkato a `0x40200000` ma gira dove lo mettono), azzera la `.bss`, toglie dalle cache le righe vecchie.
2. `mmu::early`: una mappa di solo kernel e device tree.
3. `haiku_mk::fdt::board` legge la scheda: RAM (`memory`), zone vietate (`/reserved-memory` con `no-map`), GIC v2 o v3, seriale PL011 o 16550 (quella di `stdout-path`, anche come alias), interrupt del timer virtuale, PSCI con `smc` o `hvc`, virtio-mmio, fw_cfg, il PCI con la configurazione in memoria (`pci-host-ecam-generic` con `dma-coherent`), lo schermo lasciato acceso dal firmware (`simple-framebuffer`, 32 bit per punto). Gli indirizzi dentro un bus passano dalle sue `ranges`; i nodi con `status = "disabled"` si saltano.
4. `mmu::enable`: la mappa vera. Solo la RAM e i dispositivi della scheda; il resto, zone vietate comprese, non è mappato. Gli indirizzi sono a 48 bit: i server grandi mettono GIC e PCI ben oltre i 512 GB.
5. Con la scrivania, `ecam::init`: se il firmware non ha dato bus e indirizzi alle schede PCI li dà lui (`haiku_tbolt::pci::root`). L'elenco delle schede è `pci.rs` del kernel x86-64. Per ora lo usano il suono (Intel HDA, la scheda delle macchine virtuali sui Mac con chip Apple, e virtio-sound) e il tablet virtio-input.
6. `usbin.rs`: mouse, tastiere e schermi a tocco USB. Il driver del controller (`xhci.rs`) e i report (`usbtouch.rs`) sono quelli del kernel x86-64.

La zona delle app è a `0x60_8000_0000`, lontano da RAM e dispositivi. Quel GB non si usa per altro.

## Da un firmware UEFI, anche solo con ACPI
`arm64/avvio` è un caricatore UEFI (`EFI/BOOT/BOOTAA64.EFI`). Legge `haikuos/kernel.img` dallo stesso disco, lo mette in RAM, lascia il firmware e salta al kernel come farebbe U-Boot.

- Se il firmware dà un device tree, passa quello.
- Se dà solo ACPI (i server Arm), ne costruisce uno: CPU e GIC dalla MADT, timer dalla GTDT, PSCI dalla FADT, console dalla SPCR, nodi NUMA dalla SRAT, processori, cluster, core e thread dalla PPTT, RAM dalla mappa di memoria UEFI, PCI Express dalla MCFG con gli indirizzi già dati dal firmware alle schede. Il kernel legge così un formato solo, e la federazione dei processori funziona allo stesso modo.
- In tutti e due i casi aggiunge lo schermo del firmware (GOP): la scrivania ci si disegna alla sua risoluzione.
- Disco pronto da scrivere su una chiavetta: `arm64/avvio/scripts/disco.sh` → `build/haikuos-arm64-kernel.img`.
- Se qualcosa manca lo scrive a schermo e torna al firmware.

`arm64/uefi` è un'altra cosa: un programma che gira dentro il firmware, senza il kernel.

## Prove
- `arm64/scripts/test-scheda.sh`: Versal col tocco, `virt` con l'Image e 4 GB, kernel a cavallo di due GB partito da EL2, indirizzo storto, seriale 16550 su Raspberry Pi 3 (senza GIC: si ferma e lo dice).
- `arm64/avvio/scripts/test-uefi.sh`: firmware EDK2 con solo ACPI, un processore e poi due (thread, NUMA, GICv3, da EL2); firmware col device tree; dischi guasti.
- `arm64/scripts/test-usb.sh` (`uefi`: da firmware con solo ACPI): la scrivania comandata da tastiera dietro un hub, mouse, due controller di gioco finti, e un puntatore assoluto attaccato a macchina accesa.
- `arm64/avvio/scripts/test-uefi-desk.sh`: la scrivania sullo schermo del firmware, col tocco e l'audio dal PCI.
- I lettori sull'host, anche con blob e tabelle tagliati e guasti: `cargo test -p haiku-mk` e `cargo test --lib` in `arm64/avvio`.

## Limiti
- Mai provato su una scheda o un server veri.
- Seriale PL011 o 16550. Sulla 16550 è provata solo la scrittura.
- Con ACPI non si vedono i dispositivi descritti nel DSDT (codice AML): in QEMU niente virtio agli indirizzi fissi, solo sul PCI.
- Un bus PCI radice solo: i server grandi ne hanno diversi. Dischi NVMe e rete su ARM64 sono da fare.
- Lo schermo del firmware serve lineare, a 32 bit per punto; la risoluzione non si cambia.
- Con ACPI non si leggono le classi di efficienza dei core (grandi e piccoli contano uguale).
- Secure Boot va spento: il caricatore non è firmato.
- Interrupt solo dal GIC: niente AIC dei Mac Apple né Raspberry Pi 3. Le Pi con U-Boot e senza PSCI userebbero un core solo; per le Pi c'è `rpi/`.
- USB: solo controller xHCI sul PCI (non quelli dentro i chip, descritti dal firmware senza PCI). Vanno tastiere, mouse, schermi a tocco, puntatori assoluti, controller di gioco (`usbpad.rs`, gli stessi dell'x86) e hub; non ancora chiavette, audio, webcam e rete. Provati solo in QEMU, e gli schermi a tocco nemmeno lì.
- L'heap è ancora una zona fissa dentro l'immagine (1 MB, 96 MB con la scrivania), non tutta la RAM.
