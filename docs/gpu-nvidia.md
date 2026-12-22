# GPU NVIDIA Pascal (GTX 1060) nel microkernel GPU

> Stato: passo (a) fatto, passi (b) e (c, fino a FECS/GPCCS) scritti (mai provati su scheda vera), il resto è piano. Nessuna prova su hardware vero (né emulatore): tutto ciò che non è letto nei sorgenti è **da verificare**.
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
- **Zona privata**: gli ultimi 2 MB dei primi 256 MB di VRAM (tabelle, istanze, runlist, USERD, buffer di prova), più i 2 MB sotto per la WPR del passo (c). Lo schermo GOP deve finire sotto i 252 MB. Che GOP e VBIOS non usino questi 4 MB è **da verificare**.
- Canale 0, gruppo 0; PCI: bus master acceso, INTx spento (polling).
- Classe `0xc1b5` per tutti i GP10x (nouveau `gp102_ce`, GP100 escluso già al passo (a)).

Righe di avvio:
- `[ok] NVIDIA: motore di copia, N MB/s`: prova RAM→VRAM→RAM su 512 KB riuscita; N conta i due versi.
- `[ok] NVIDIA: flush dello schermo col motore di copia (runlist R)`: lo schermo GOP sta in BAR1 di questa scheda a 32 bit; `fb::flush`/`flush_rect` copiano da `fb::BACK` con `nvgpu::copy`/`copy_rect` (sincroni). Altrimenti `[nv] schermo GOP non su questa scheda ...: motore di copia spento` e flush con la CPU.
- `[nv] <passo>: ...` + `[nv] motore di copia spento, schermo GOP com'era`: guasto in un passo (runlist, MMU, BAR1, `canale: SET_OBJECT`, `copia RAM->VRAM`, `prova: dati diversi`), con `PFIFO_INTR`, `GP_GET/PUT`, guasto MMU o PBDMA letti. Si ferma il canale e si rimettono BAR1, finestra PRAMIN, pagine MMU e comando PCI.
- `[nv] copia: ...` + `ripiego sulla CPU`: un flush è fallito dopo l'avvio; da lì copia la CPU.

Restano: guasti MMU in `0x002800 + 0x10·unità` solo letti nella riga d'errore; IOMMU (`iommu.rs`) non usato; MSI dopo; canale fuori dal canale mk (chiamate dirette, come primo passo).

Rischio: che nouveau usi davvero il CE su GP10x senza firmware GR è **da verificare** (noi scegliamo un CE fuori dalla runlist di GR).

## (c) Firmware firmato: ACR su SEC2, FECS e GPCCS — scritto fino al caricamento, da provare

Solo immagine `nv-ce`, dopo il passo (b) riuscito (serve la mappa GPU del canale). Codice in `x86/kernel/src/nvgpu/acr.rs` e `x86/kernel/src/fwbox.rs`. Flusso di nouveau (`acr/gp102.c`, `sec2/gp102.c`, `falcon/*.c`, `nvfw/*.h`; GP106 = `gp102_acr`, `gp102_sec2`, `gp104_gr`).

### Consegna del firmware (sandbox, tipo A di firmware-sandbox.md)

- File in `firmware/nvidia/` del repo, **non modificati**, con `LICENCE.nvidia` (presi dal mirror GitHub `endlessm/linux-firmware`; i 4 file `gp106/gr/*` controllati contro gli hash git di linux-firmware, gli altri uguali a un secondo mirror).
- Solo la ISO di prova: `KERNEL_FEATURES=nv-ce bash x86/scripts/mkiso.sh` mette `boot/nvfw.tar` (tar ustar) e `grub.cfg` lo carica come modulo `nvfw` se c'è. Il disco BIOS e la ISO normale non cambiano.
- `loader.asm`: primo modulo = kernel; il modulo di nome `nvfw` va copiato a 48 MB (`0x03000000`, max 4 MB) **prima** del kernel, e solo se non copre l'origine del kernel; a `0x630` scrive `'NVFW'`, indirizzo, byte. `mem::fw_module`/`init_phys` tengono quelle pagine fuori dall'allocatore.
- `fwbox::get(driver, percorso)`: elenco chiuso di 20 file con driver (`gpu-nvidia`), misura e BLAKE2s-256; rifiuta file fuori elenco, di un altro driver, assenti, di misura o impronta diversa, e tutto se manca `LICENCE.nvidia`. Ritorna `&'static [u8]`: il driver copia nella GPU (o in una sua copia da ritoccare), la CPU non esegue nulla. Le pagine non sono ancora protette da scrittura (**da fare**).
- Riga d'avvio (anche in QEMU, senza scheda): `[ok] firmware NVIDIA: 20 file verificati (BLAKE2s), 201 KB, modulo nvfw` oppure `[nv] firmware: <file>: <motivo>`.

### Passi scritti

| Passo | Cosa facciamo | Fonte nouveau |
|---|---|---|
| Falcon | base dalla tabella `0x022700` (SEC2 tipo 0x0d, NVDEC 0x10), PMU a `0x10a000`; acceso/spento con PMC + `0x3c0` + attesa pulizia `0x10c`; IMEM `0x180/184/188` a blocchi da 256 con etichetta, DMEM `0x1c0/1c4`, EMEM SEC2 `0xac0/ac4` | `gm200_flcn_enable/disable`, `gp102_flcn_reset_eng`, `gm200_flcn_*_pio`, `gp102_flcn_emem_pio` |
| Firmware HS | `nvfw_bin_hdr` + `nvfw_hs_header` + load header; firma prod/debug scelta dal bit 20 del registro debug e scritta nella **copia**; avvio: mailbox `0x040`=0xcafebeef, `0x104`, `0x100`=2, attesa arresto, controllo mailbox | `nvkm_falcon_fw_ctor_hs`, `nvkm_falcon_fw_patch`, `gm200_flcn_fw_boot` |
| VPR | `0x100cd0`=2, bit 4 = bloccata → `nvdec/scrubber.bin` su NVDEC caricato a mano (mailbox 0), poi ricontrollo | `gp102_fb_vpr_scrub(_required)`, `nvkm_fb_mem_unlock` |
| WPR | intestazioni `wpr_header_v1` (FECS, GPCCS, SEC2; proprietario SEC2, FECS/GPCCS "lazy"), `lsb_header_v1` con firma LS, immagini, descrittori BL (`flcn_bl_dmem_desc_v1`, v2 per SEC2 con argv EMEM), indirizzi già spostati; costruita in RAM e copiata col motore di copia; ombra + WPR di 256 KB ciascuna a 252 MB | `gp102_acr_wpr_layout/_build/_patch/_alloc`, `nvkm_acr_lsfw_load_*`, `gm200_gr_acr_bld_write`, `gp102_sec2_acr_bld_write_1` |
| ACR HS | `acr/bl.bin` in cima a IMEM, `ucode_load.bin` in RAM del canale letto via DMA virtuale (istanza `IB_ACR` sulla stessa mappa), descrittore `flcn_acr_desc_v1` (regione WPR, ombra) nella copia; mailbox 0 atteso; poi `0x100cd4` (2/3) deve dare la WPR | `gp102_acr_load_setup`, `gm200_acr_hsfw_load_bld`, `gm200_flcn_bind_inst`, `gm200_acr_wpr_check` |
| RTOS SEC2 | `0x014`, avvio, messaggio d'avvio (32 byte, unità 1) dalla coda messaggi `0xa30/0xa34` con posizione delle code | `nvkm_sec2_init`, `gp102_sec2_initmsg`, `nvkm_falcon_msgq_recv_initmsg` |
| FECS, GPCCS | comando ACR `BOOTSTRAP_FALCON` (unità 8, reset sì) per FECS (2) e GPCCS (3), risposta con `error_code` 0; GR acceso nel PMC se spento | `gp102_sec2_acr_bootstrap_falcon`, `nvkm_falcon_cmdq_send`, `gf100_gr_init_ctxctl_ext` |
| Spegnimento | comando UNLOAD (unità 6) a SEC2, attesa arresto, SEC2 spento; ACR unload HS su PMU (`unload_bl.bin` + `ucode_unload.bin`, mailbox 0x1d) che riapre la WPR | `nvkm_sec2_fini`, `nvkm_acr_unload`, `gp102_acr_unload_fwif` |

Righe d'avvio (in ordine; ogni `[nv]` ferma il passo e si torna al passo (b) con lo schermo GOP com'era):
- `[ok] NVIDIA: firmware firmato dalla sandbox (...)` / `[nv] firmware: ...`
- `[ok] NVIDIA: VPR non bloccata, scrubber non serve` o `... VPR ripulita (scrubber HS su NVDEC)` / `[nv] VPR: ...`
- `[ok] NVIDIA: WPR pronta in VRAM 0x...-0x... (FECS, GPCCS, SEC2), ombra a 0x...` / `[nv] WPR: ...`
- `[ok] NVIDIA: ACR HS su SEC2, WPR chiusa 0x...-0x...` / `[nv] ACR: SEC2 ... CPUCTL, mailbox` (SEC2 spento)
- `[ok] NVIDIA: RTOS SEC2 pronto (comandi a 0x..., messaggi a 0x...)`, `[ok] NVIDIA: FECS e GPCCS caricati da SEC2 (firme LS accettate)` / `[nv] SEC2: ...`
- `[ok] NVIDIA: SEC2 fermo, WPR riaperta (ACR unload su PMU)` / `[nv] ACR unload: ... (la WPR resta chiusa, fuori dallo schermo)`
- `[nv] GR: liste sw_*, contesto d'oro e PASCAL_COMPUTE_B non ancora scritti, fermo qui`

**da verificare** sulla scheda: tutto il passo; in particolare che la RAM di sistema vada bene per l'immagine HS via DMA virtuale (nouveau fa lo stesso, con memoria DMA coerente), che bastino GR acceso nel PMC senza il reset di nouveau, la versione SEC2 "-1" (nouveau la prova per prima; la "0" non è nel repo), che l'unload su PMU riapra davvero la WPR, i tempi d'attesa (presi da nouveau: 10 ms pulizia, 2 s arresto, 1 s risposta).

### File (linux-firmware, `nvidia/gp106/` → file veri)

| Usato per | File nel repo (`firmware/nvidia/`) |
|---|---|
| ACR | `gp102/acr/bl.bin`, `ucode_load.bin`, `unload_bl.bin`, `ucode_unload.bin` |
| SEC2 | `gp102/sec2/desc-1.bin`, `image-1.bin`, `sig-1.bin` |
| FECS/GPCCS | `gm200/gr/fecs_bl.bin`, `gpccs_bl.bin`; `gp102/gr/fecs_inst.bin`, `gpccs_inst.bin`; `gp106/gr/fecs_data.bin`, `fecs_sig.bin`, `gpccs_data.bin`, `gpccs_sig.bin` |
| VPR | `gp102/nvdec/scrubber.bin` |
| GR (dopo) | `gp102/gr/sw_ctx.bin`, `sw_nonctx.bin`, `sw_bundle_init.bin`, `sw_method_init.bin` (letti e controllati da `nvgpu/gr.rs` all'avvio nv-ce, non ancora scritti nella scheda) |

Licenza: `LICENCE.nvidia` ("Redistributable"). Ridistribuzione permessa **solo** per sistemi con licenza open source approvata OSI, file non modificati e copia della licenza allegata; vietati reverse engineering e traduzione. HaikuOS è MIT o Apache 2.0 (scelta di Ivan, 03/12/2026): i blob stanno nel repo e nella ISO di prova non modificati, con `LICENCE.nvidia` accanto (anche dentro `nvfw.tar`).

### Cosa manca per GR (prossimo passo, da nouveau `gr/gf100.c`, `gm200.c`, `gp102.c`, `ctxgf100.c`, `ctxgp102.c`)

1. **Non spegnere** dopo il caricamento: tenere SEC2 e la WPR finché GR serve (oggi si spegne tutto per tornare puliti).
2. `gf100_gr_oneinit`: GPC/TPC/PPC da `0x409604`, `GPC_UNIT(0x2608)`, `0x0c30`; tile e sm_id (`gm200_gr_oneinit_tiles`, `gf100_gr_oneinit_sm_id`) **fatti** in `nvgr/src/topo.rs` (uguali al C di nouveau su 60 configurazioni), letti dopo FECS/GPCCS; mancano i buffer globali (pagepool, bundle, attrib) in VRAM.
3. `gf100_gr_init` per GP106 (`gp104_gr`): `0x400500`, MMU dei GPC (`gm200_gr_init_gpc_mmu`), lista `sw_nonctx` (formato `gk20a_gr_load_sw`: coppie indirizzo/valore), attesa idle, zcull, LTC/FBP attivi, maschera PES, eccezioni **fatti** in `nvgr/src/init.rs` (stesse scritture del C di nouveau su 60 configurazioni), scritti dopo la topologia; ZBC saltato (solo 3D).
4. Avvio di FECS/GPCCS **fatto** (`init::ctxctl`): `0x409800`=0, `0x41a10c`/`0x40910c`=0, start, attesa `0x409800` bit 0; watchdog e misure del contesto con i metodi FECS `0x10`, `0x16`, `0x25`. **Da verificare** su scheda: noi scriviamo i registri dopo il caricamento da SEC2 (nouveau prima), e FECS resta acceso quando la WPR si riapre.
5. Contesto d'oro **scritto** (`nvgr/src/ctx.rs`: `main`, `patch`, `bind`, `save`, uguali al C di nouveau su 60 configurazioni; `x86/kernel/src/nvgpu/gr.rs` `golden`): buffer globali e immagine in VRAM da 240 MB (zona libera **da verificare**), istanza `IB_GR` con la mappa del canale, FECS legato, liste `sw_ctx`/`sw_bundle_init`/`sw_method_init`, salvataggio; il kernel stampa misura e impronta dell'immagine. ZBC saltato (solo 3D). Mai provato su scheda vera.
6. Oggetto `PASCAL_COMPUTE_B` (0xc1c0) **scritto** (`nvgpu/gr.rs` `compute`): canale 1 nel gruppo 1 sulla runlist di GR, contesto copiato dall'immagine d'oro col motore di copia, lista mmio dei buffer globali, `SET_OBJECT` sul sottocanale 1 e semaforo; poi il canale si ferma e si toglie. `Ring`, `ramfc`, `runlist`, `commit` in `nvgpu.rs` ora valgono per più canali. Mai provato su scheda vera.

Fatto (10/12/2026): `x86/kernel/src/nvgpu/gr.rs` legge le quattro liste (formati av, aiv, metodi), controlla misure e registri; riga `[ok] GR: liste sw_* lette: 312 registri, 518 nel contesto, 960 bundle, 1536 metodi (classi [c197, 902d, c1c0])` nell'ISO nv-ce. I punti 2-6 si scrivono sui sorgenti di nouveau del pacchetto Ubuntu `linux-source-6.8.0` (docs/linux-sources.md), la parte di conto nel crate sans-io `nvgr/` provata sull'originale C.

Misura: in nouveau `gf100.c` (2660 righe) e `ctxgf100.c` (1587) coprono queste parti, in buona parte comuni a più chip; le liste vanno prese dai file `sw_*` (già nel repo), non riscritte.

## (d) Verso la lingua GPU (`hgpu/`)

1. **Traduttore** `hgpu/src/sm50.rs`, completo (22/12/2026, riscritto da capo): tutte le operazioni della lingua, per le schede Maxwell 2 e Pascal (SM 5.2-6.2). Origine in [mesa-sources.md](mesa-sources.md).
   - **Attese.** La scheda non controlla se un dato è pronto, quindi ogni istruzione porta scritto quanto aspettare: 6 cicli per un calcolo semplice, 13 per una condizione, una di sei barriere per ciò che ha un tempo suo (memoria, moltiplicazioni intere, funzioni). Prima erano 15 cicli per tutto.
   - **Confini.** Tutte le app stanno in un solo spazio di indirizzi, quindi i limiti dei buffer li controlla il programma stesso: fuori legge zero e non scrive. La memoria del blocco si azzera prima di usarla, perché la scheda ci lascia i dati di chi c'era prima.
   - **Argomenti** nel buffer costante 0: primo filo, primo blocco, parametri, numero dei fili, poi tre parole per ogni buffer (`sm50::buffer`). `Kernel::launch` scrive il descrittore del lancio (QMD 2.1).
   - **Precisione.** Gli interi sono esatti, divisioni comprese. La divisione tra float sbaglia al più l'ultimo bit, in meno di un caso su cento anche tra i numeri più difficili.
   - **Prove** (`hgpu/tests/sm50.rs`): il simulatore `hgpu/tests/warp` esegue il codice macchina e si ferma se un'istruzione parte prima che un dato sia pronto, se un accesso esce dai limiti o se un bit non ha un significato. 400 programmi a caso danno gli stessi risultati dell'interprete (`SEMI=20000` ne prova di più). 256 forme di istruzione si leggono allo stesso modo nelle tavole di envytools. Di 116 guasti messi apposta nel traduttore le prove vedono tutti quelli che cambiano un risultato. **Mai su scheda vera.**
2. **Lancio di prova** (12/12/2026, solo ISO `nv-ce`): `gr.rs::launch` mette codice, argomenti e descrittore nella zona di calcolo (4 MB sotto la WPR), imposta memoria locale per la pila dei salti, regione dei programmi e finestre (`nvk_push_dispatch_state_init`, `nvk_queue`), lancia con `SEND_PCAS_A`/`SEND_SIGNALING_PCAS_B` e confronta `splitmix_sum` (128 fili) con la CPU. Mai su scheda vera. Lo sostituirà il driver sul contratto comune ([gpu-driver.md](gpu-driver.md)).
3. Backend `fusion` come per virtio-gpu: `DeviceSpec` con VRAM vera e `copy_engine: true`.
4. Poi 3D (`PASCAL_B`) per la scrivania, solo se il guadagno su GOP + CPU è misurabile.

## Immagine di prova
I passi (b) e (c) scrivono sulla scheda: girano solo con la feature `nv-ce`
(`KERNEL_FEATURES=nv-ce bash x86/scripts/mkiso.sh`). L'immagine normale fa solo il passo (a), così se la
prova blocca il PC basta riavviare con la chiavetta normale.
