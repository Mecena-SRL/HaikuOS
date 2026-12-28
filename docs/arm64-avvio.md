# Avvio del kernel ARM64 su macchine diverse

Il kernel (`arm64/`) non ha più gli indirizzi di QEMU `virt` scritti dentro: li legge dal device tree. Lo stesso file parte su QEMU `virt` e su Xilinx Versal (in QEMU), che hanno RAM, GIC e seriale in posti diversi.

## Come si avvia
- `cargo build --release`, poi `python3 scripts/immagine.py target/aarch64-unknown-none/release/haiku-arm64 haiku.img`.
- `haiku.img` è nel formato «Image» di Linux: lo avviano U-Boot (`booti`), QEMU (`-kernel`) e gli altri firmware che lo conoscono. Condizioni del protocollo: x0 = indirizzo del device tree, MMU spenta, kernel a un indirizzo multiplo di 2 MB, un core solo acceso. Se l'indirizzo non è multiplo di 2 MB il kernel lo dice e si ferma.
- L'ELF continua ad andare con QEMU `virt`: senza x0 il device tree si cerca all'inizio della RAM di quella macchina.

## Cosa succede
1. `_start` (`main.rs`): da EL2 scende a EL1, applica le rilocazioni (il kernel è linkato a `0x40200000` ma gira dove lo mettono), azzera la `.bss`, toglie dalle cache le righe vecchie.
2. `mmu::early`: una mappa di solo kernel e device tree.
3. `haiku_mk::fdt::board` legge la scheda: RAM (`memory`), zone vietate (`/reserved-memory` con `no-map`), GIC v2 o v3, seriale PL011 (quella di `stdout-path`, anche come alias), interrupt del timer virtuale, PSCI con `smc` o `hvc`, virtio-mmio, fw_cfg, il PCI con la configurazione in memoria (`pci-host-ecam-generic` con `dma-coherent`). Gli indirizzi dentro un bus passano dalle sue `ranges`; i nodi con `status = "disabled"` si saltano.
4. `mmu::enable`: la mappa vera. Solo la RAM e i dispositivi della scheda; il resto, zone vietate comprese, non è mappato.
5. Con la scrivania, `ecam::init`: se il firmware non ha dato bus e indirizzi alle schede PCI li dà lui (`haiku_tbolt::pci::root`). L'elenco delle schede è `pci.rs` del kernel x86-64. Per ora lo usa solo il suono: Intel HDA, la scheda delle macchine virtuali sui Mac con chip Apple, e virtio-sound.

La zona delle app è a `0x60_8000_0000`, lontano da RAM e dispositivi. La RAM da lì in su non si usa.

## Prove
`arm64/scripts/test-scheda.sh`: Versal col tocco, `virt` con l'Image e 4 GB, kernel a cavallo di due GB partito da EL2, indirizzo storto. Il lettore: `cargo test -p haiku-mk`, anche con blob tagliati e guasti.

## Limiti
- Mai provato su una scheda vera.
- **Seriale solo PL011.** Molte schede hanno una 16550 (`snps,dw-apb-uart`): lì il kernel parte senza scrivere niente.
- Solo device tree, niente ACPI: i server Arm che danno solo ACPI non partono.
- Mouse e tastiera solo virtio agli indirizzi fissi: in UTM passano dall'USB, che su ARM64 manca, e la scrivania non parte.
- Interrupt solo dal GIC: niente AIC dei Mac Apple.
- Su Raspberry Pi i core si accendono in altro modo (`spin-table`, senza PSCI): questo kernel ne userebbe uno. Per le Pi c'è `rpi/`.
- L'heap è ancora una zona fissa dentro l'immagine (1 MB, 96 MB con la scrivania), non tutta la RAM.
