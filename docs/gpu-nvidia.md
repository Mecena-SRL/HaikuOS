# GPU NVIDIA Pascal (GTX 1060) nel microkernel GPU

> Stato: passo (a) fatto, passo (b) scritto (mai provato su scheda vera), il resto è piano. Nessuna prova su hardware vero (né emulatore): tutto ciò che non è letto nei sorgenti è **da verificare**.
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
| Ombra ROM | `0x088050` bit 0 spento durante la lettura, poi rimesso: **unica scrittura** del passo (a) | `nvkm_pci_rom_shadow` |
| PCIe | capacità PCI 0x10 (registri standard, non nouveau) | specifica PCIe |

- Righe: `[nv] bb:dd.f 10de:xxxx: PMC_BOOT_0 ..., chipset ..., PCIe GenN xM` e poi `[ok] NVIDIA GP106: VRAM 6144 MB, 45 C, VBIOS ok (N KB)`; ogni guasto ha la sua riga `[nv] ...` col valore letto.
- Senza schede NVIDIA nessuna riga del driver; solo `[mk] gpu-nvidia: fermo` del piano.
- La VRAM letta va al registro del monolite (`Res.vram_kb`).
- Valori `0xbadXXXXX` trattati come registro non leggibile: convenzione nota, **da verificare** su Pascal.
- Nessuna lista di modelli: si guarda la classe PCI 0x03 e PMC_BOOT_0.

## (b) Copie DMA senza firmware: MMU, canale, copy engine — scritto, da provare

Su Pascal FIFO e copy engine non chiedono firmware (`ce/gp102.c` e `fifo/gp100.c` non ne caricano). Codice in `nvgpu.rs` (seconda metà), parte solo se il passo (a) ha letto per intero un Pascal; in QEMU non c'è NVIDIA e non parte.

| Passo | Cosa scriviamo | Fonte nouveau |
|---|---|---|
| Motore | runlist del primo CE fuori dalla runlist di GR (tabella `0x022700`), PBDMA da `0x002390` | `gk104_top_parse`, `nvif_fifo_runlist_ce`, `gk104_runq_runm` |
| PMC | `0x000200`: bit 8 (FIFO) spento e riacceso, bit di reset del CE acceso | `nvkm_mc_reset`, `gk104_mc_reset` |
| FB | `0x100c10` pagina di flush in RAM; `0x100cc8/ccc/cc4` pagine di guasto MMU | `gf100_fb_sysmem_flush_page_init`, `gm200_fb_init` |
| PRAMIN | `0x001700` = base >> 16, finestra 1 MB a `0x700000` | `nv50_instobj_wr32_slow` |
| Tabelle | PD3→PD2→PD1→PD0; VRAM a pagine da 2 MB nel PD0, RAM a pagine da 4 KB (coerente + volatile) | `vmmgp100.c` |
| Istanza | `+0x200` PDB con VER2 e 64 KB, `+0x208` limite | `gp100_vmm_join` |
| TLB | `0x100cb8/0x100cec` PDB, `0x100cbc` = `0x80000001`, attesa su `0x100c80` | `gf100_vmm_invalidate` |
| BAR1 | `0x001704` = valido + istanza, attesa `0x001710` | `gf100_bar_bar1_init`, `gm107_bar_bar1_wait` |
| FIFO | `0x000204`, `0x002a04`, PBDMA `0x0401xx`, USERD in BAR1 `0x002254`, `0x002100/0x002140` | `gk104_fifo_init*`, `gk208_runq_init` |
| Canale | RAMFC, runlist gruppo+canale, `0x800000` bind, `0x800004` bit 10 avvio, `0x002270/74` invio | `gk104_chan_ramfc_write`, `gk110_runl_insert_cgrp`, `gp100_runl_insert_chan`, `gk104_runl_commit` |
| Comandi | GPFIFO 512 voci, GP_PUT in USERD `+0x8c` via BAR1; `SET_OBJECT 0xc1b5` sul sottocanale 4; copia `0x400..0x41c` + `LAUNCH_DMA 0x386`; semaforo host `0x10..0x1c` con WFI | `nvif_chan506f_*`, `nve0_bo_move_*`, `nvc0_fence_emit32` |
| Stop | `0x800004` bit 11, preempt `0x002634`, runlist vuota, unbind, registri di prima | `gk104_chan_stop`, `gk110_cgrp_preempt`, `gk104_chan_unbind` |

Scelte nostre (**da verificare** sulla scheda):
- **Una sola mappa**: VRAM in identità sui primi 256 MB (VA = offset VRAM), usata sia dal canale sia da BAR1. Così con BAR1 virtuale (serve per USERD, che l'host legge da BAR1) il framebuffer GOP resta dov'era. Se la VBIOS ha già BAR1 virtuale (`0x001704` bit 31) non parte.
- **Zona privata**: gli ultimi 2 MB dei primi 256 MB di VRAM (tabelle, istanze, runlist, USERD, buffer di prova). Che GOP e VBIOS non la usino è **da verificare**.
- Canale 0, gruppo 0; PCI: bus master acceso, INTx spento (polling).
- Classe `0xc1b5` per tutti i GP10x (nouveau `gp102_ce`, GP100 escluso già al passo (a)).

Righe di avvio:
- `[ok] NVIDIA: motore di copia, N MB/s`: prova RAM→VRAM→RAM su 512 KB riuscita; N conta i due versi.
- `[ok] NVIDIA: flush dello schermo col motore di copia (runlist R)`: lo schermo GOP sta in BAR1 di questa scheda a 32 bit; `fb::flush`/`flush_rect` copiano da `fb::BACK` con `nvgpu::copy`/`copy_rect` (sincroni). Altrimenti `[nv] schermo GOP non su questa scheda ...: motore di copia spento` e flush con la CPU.
- `[nv] <passo>: ...` + `[nv] motore di copia spento, schermo GOP com'era`: guasto in un passo (runlist, MMU, BAR1, `canale: SET_OBJECT`, `copia RAM->VRAM`, `prova: dati diversi`), con `PFIFO_INTR`, `GP_GET/PUT`, guasto MMU o PBDMA letti. Si ferma il canale e si rimettono BAR1, finestra PRAMIN, pagine MMU e comando PCI.
- `[nv] copia: ...` + `ripiego sulla CPU`: un flush è fallito dopo l'avvio; da lì copia la CPU.

Restano: guasti MMU in `0x002800 + 0x10·unità` solo letti nella riga d'errore; IOMMU (`iommu.rs`) non usato; MSI dopo; canale fuori dal canale mk (chiamate dirette, come primo passo).

Rischio: che nouveau usi davvero il CE su GP10x senza firmware GR è **da verificare** (noi scegliamo un CE fuori dalla runlist di GR).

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

Licenza: `LICENCE.nvidia` ("Redistributable"). Ridistribuzione permessa **solo** per sistemi con licenza open source approvata OSI, file non modificati e copia della licenza allegata; vietati reverse engineering e traduzione. HaikuOS è MIT o Apache 2.0 (scelta di Ivan, 03/12/2026): i blob si possono includere, non modificati, con `LICENCE.nvidia` accanto.

## (d) Verso la lingua GPU (`hgpu/`)

1. Backend nuovo in `hgpu`: dal `Program` alle istruzioni Maxwell/Pascal. Riferimento: il compilatore di Mesa (`nv50_ir`, emettitore GM107, licenza MIT), **da verificare** quanto serve.
2. Lancio con `PASCAL_COMPUTE_B` sul canale del passo (b); risultati letti col copy engine, come `gpu_sum` in `vgpu.rs`.
3. Backend `fusion` come per virtio-gpu: `DeviceSpec` con VRAM vera e `copy_engine: true`.
4. Poi 3D (`PASCAL_B`) per la scrivania, solo se il guadagno su GOP + CPU è misurabile.

## Immagine di prova
Il passo (b) scrive sulla scheda: gira solo con la feature `nv-ce`
(`KERNEL_FEATURES=nv-ce bash x86/scripts/mkiso.sh`). L'immagine normale fa solo il passo (a), così se la
prova blocca il PC basta riavviare con la chiavetta normale.
