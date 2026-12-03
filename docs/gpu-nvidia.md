# GPU NVIDIA Pascal (GTX 1060) nel microkernel GPU

> Stato: passo (a) fatto, il resto è piano. Nessuna prova su hardware vero (né emulatore): tutto ciò che non è letto nei sorgenti è **da verificare**.
> Fonte: nouveau di Linux (`drivers/gpu/drm/nouveau`, licenza MIT; registri e flusso ripresi da lì, letti il 03/12/2026) e linux-firmware (`WHENCE`, `LICENSES/LICENCE.nvidia`).
> Legato a [firmware-sandbox.md](firmware-sandbox.md), [gpu-nvdriver-studio.md](gpu-nvdriver-studio.md), [resource-microkernels.md](resource-microkernels.md), [virtio-gpu.md](virtio-gpu.md), [gpu-api.md](gpu-api.md).

Decisione di Ivan (03/12/2026): firmware NVIDIA firmato ammesso, solo dentro la sandbox firmware.

## Limite da sapere subito: niente cambio di frequenza

- Su Pascal il cambio di frequenza passa dal firmware PMU, che NVIDIA non ha mai pubblicato. In nouveau GP106 non ha la parte `clk` (tabella `nv136_chipset` in `nvkm/engine/device/base.c`) e la PMU è dichiarata "senza firmware" (`gm200_pmu_nofw` in `nvkm/subdev/pmu/gp102.c`).
- Quindi la scheda resta alle frequenze di avvio scelte dalla VBIOS. Quanto è più lenta del massimo (GTX 1060: base 1506 MHz, boost 1708 MHz, cifre NVIDIA **da verificare**) non è scritto nei sorgenti di nouveau: **da verificare** misurando sulla scheda di Ivan.
- Non aggiriamo la firma: niente PMU modificata, niente overclock.

## (a) Prova in sola lettura — fatto

`x86/kernel/src/nvgpu.rs`, microkernel `gpu-nvidia` in `drivers.rs` (opzionale, solo dopo la memoria).

| Cosa | Registro (BAR0) | Fonte nouveau |
|---|---|---|
| Chip e revisione | `0x000000` PMC_BOOT_0: chipset = bit 28:20 (0x136 = GP106) | `nvkm_device_ctor` |
| Ordine dei byte | `0x000004` PMC_BOOT_1: 0x01000001 = big endian, ci fermiamo | `nvkm_device_endianness` |
| VRAM | `0x100ce0`: (bit 9:4) << (bit 3:0 + 20) byte, ×15/16 se bit 30 | `gp102_fb_vidmem_size` |
| Temperatura | `0x020460`: bit 29 valida, °C = (bit 16:3) >> 8 | `gp100_temp_get` |
| VBIOS | PROM a `0x300000` (1 MB), firma 0xAA55, intestazione IFR "NVGI" se c'è | `shadowrom.c` |
| Ombra ROM | `0x088050` bit 0 spento durante la lettura, poi rimesso: **unica scrittura** | `nvkm_pci_rom_shadow` |
| PCIe | capacità PCI 0x10 (registri standard, non nouveau) | specifica PCIe |

- Righe: `[nv] bb:dd.f 10de:xxxx: PMC_BOOT_0 ..., chipset ..., PCIe GenN xM` e poi `[ok] NVIDIA GP106: VRAM 6144 MB, 45 C, VBIOS ok (N KB)`; ogni guasto ha la sua riga `[nv] ...` col valore letto.
- Senza schede NVIDIA nessuna riga del driver; solo `[mk] gpu-nvidia: fermo` del piano.
- La VRAM letta va al registro del monolite (`Res.vram_kb`).
- Valori `0xbadXXXXX` trattati come registro non leggibile: convenzione nota, **da verificare** su Pascal.
- Nessuna lista di modelli: si guarda la classe PCI 0x03 e PMC_BOOT_0.

## (b) Copie DMA senza firmware: MMU, canale, copy engine

Su Pascal FIFO e copy engine non chiedono firmware (`ce/gp102.c` e `fifo/gp100.c` non ne caricano). Passi:

1. **Memoria d'istanza.** Finestra PRAMIN (`0x700000`, base in `0x001700` a blocchi da 64 KB, `shadowramin.c`) per scrivere in VRAM prima di avere BAR2.
2. **MMU.** Tabelle di pagina nel formato GP100 (`mmu/gp100.c` → `vmmgp100.c`, indirizzi a 49 bit, **da verificare** livelli e bit). Uno spazio di indirizzi per contesto = la quota VRAM per app del monolite.
3. **BAR1/BAR2.** Blocchi d'istanza in `0x001704` (BAR1) e `0x001714` (BAR2), bit 31 = valido (`bar/gf100.c`).
4. **Canale host.** Gruppo `KEPLER_CHANNEL_GROUP_A` (0xa06c) e canale `PASCAL_CHANNEL_GPFIFO_A` (0xc06f), runlist come `gp100_runl`. GPFIFO + campanello = il nostro `mk/src/ring.rs` + `mk/src/chan.rs`.
5. **Copy engine.** Classi `PASCAL_DMA_COPY_A/B` (0xc0b5/0xc1b5). Primi usi: flush dello schermo da `fb::BACK` (RAM) alla superficie GOP in VRAM, memcpy e riempimenti in VRAM.
6. **Guasti.** Registri di fault MMU `0x002800 + 0x10·unità` (`gp100_fifo_intr_mmu_fault_unit`) → riga di log e stop del canale.
7. **DMA confinato.** Dominio IOMMU (`iommu.rs`) con soli i buffer del canale. Prima in polling, MSI dopo.

Rischio: che nouveau usi davvero il CE su GP10x senza firmware GR è **da verificare**.

## (c) Firmware firmato: ACR su SEC2, poi GR

Flusso di nouveau (`acr/gp102.c`, `sec2/gp102.c`, `gr/gp104.c`, usato anche da GP106):

1. **VPR scrub** se richiesto (`0x100cd0` bit 4): `nvdec/scrubber.bin` gira in modo HS sul falcon NVDEC (`fb/gp102.c`).
2. **WPR.** Il driver prepara in VRAM la regione protetta: intestazioni `wpr_header_v1` + LSB per ogni falcon (SEC2, FECS, GPCCS) con immagini e firme.
3. **ACR HS.** `acr/bl.bin` + `acr/ucode_load.bin` girano su SEC2 in modo heavy-secure: controllano le firme e chiudono la WPR.
4. **RTOS SEC2.** `sec2/desc|image|sig.bin` (o le versioni `-1`): è SEC2 che avvia FECS e GPCCS (`bootstrap_owner = NVKM_ACR_LSF_SEC2`).
5. **GR.** Liste `sw_nonctx`, `sw_ctx`, `sw_bundle_init`, `sw_method_init` applicate dal driver, contesto d'oro da FECS. Classi `PASCAL_B` (0xc197, 3D) e `PASCAL_COMPUTE_B` (0xc1c0).
6. **Spegnimento.** `acr/unload_bl.bin` + `acr/ucode_unload.bin`.

Nella sandbox (tipo A di firmware-sandbox.md): elenco chiuso con impronta BLAKE2, pagine in sola lettura, copia nella WPR e basta; il firmware vede solo VRAM e i buffer del canale; timeout o guasto → `supervisor` ferma il driver e torna GOP.

### File per GP106 (linux-firmware, `nvidia/gp106/`)

Molti sono collegamenti (`Link:` in `WHENCE`) a `gp102/` o `gm200/`: vanno presi i file veri.

| File | Vero file |
|---|---|
| `acr/bl.bin`, `acr/ucode_load.bin`, `acr/unload_bl.bin`, `acr/ucode_unload.bin` | `gp102/acr/` |
| `sec2/desc.bin`, `image.bin`, `sig.bin`, `desc-1.bin`, `image-1.bin`, `sig-1.bin` | `gp102/sec2/` |
| `gr/fecs_bl.bin`, `gr/gpccs_bl.bin` | `gm200/gr/` |
| `gr/fecs_inst.bin`, `gr/gpccs_inst.bin`, `gr/sw_ctx.bin`, `gr/sw_nonctx.bin`, `gr/sw_bundle_init.bin`, `gr/sw_method_init.bin` | `gp102/gr/` |
| `gr/fecs_data.bin`, `gr/fecs_sig.bin`, `gr/gpccs_data.bin`, `gr/gpccs_sig.bin` | `gp106/gr/` (propri) |
| `nvdec/scrubber.bin` | `gp102/nvdec/` |

Licenza: `LICENCE.nvidia` ("Redistributable"). Ridistribuzione permessa **solo** per sistemi con licenza open source approvata OSI, file non modificati e copia della licenza allegata; vietati reverse engineering e traduzione. Il repository oggi non ha un file di licenza: prima di includere i blob serve una licenza OSI (**da decidere**). Senza, Ivan può copiarli da sé sulla sua macchina (uso personale, punto 2.1.1).

## (d) Verso la lingua GPU (`hgpu/`)

1. Backend nuovo in `hgpu`: dal `Program` alle istruzioni Maxwell/Pascal. Riferimento: il compilatore di Mesa (`nv50_ir`, emettitore GM107, licenza MIT), **da verificare** quanto serve.
2. Lancio con `PASCAL_COMPUTE_B` sul canale del passo (b); risultati letti col copy engine, come `gpu_sum` in `vgpu.rs`.
3. Backend `fusion` come per virtio-gpu: `DeviceSpec` con VRAM vera e `copy_engine: true`.
4. Poi 3D (`PASCAL_B`) per la scrivania, solo se il guadagno su GOP + CPU è misurabile.
