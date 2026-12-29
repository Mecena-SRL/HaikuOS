# Sorgenti Mesa consultati

Per tradurre i programmi della lingua GPU (`hgpu/`) in istruzioni NVIDIA si legge il compilatore di Mesa (richiesta di Ivan, 12/12/2026: "tutta la parte mesa, le istruzioni"). Il codice di HaikuOS è riscritto in Rust; da Mesa si prendono codifiche e sequenze, citando il file d'origine.

- Origine: pacchetto sorgente Ubuntu `mesa` versione `25.2.8-0ubuntu0.24.04.5` (`apt-get source --download-only mesa`), SHA-256 di `mesa_25.2.8.orig.tar.xz` `097842f3e49d996868b38688db87b006f7d4541e93ce86d2f341d8b3e7be7c93`, uguale a quello del `.dsc`. Nessun file del pacchetto è nel repo.
- `src/nouveau/compiler/nak/sm50.rs`, `calc_instr_deps.rs`, `legalize.rs` (NAK, Copyright © 2022-2023 Collabora, Ltd., MIT): codifiche delle istruzioni, attese e barriere, salti strutturati per SM < 70.
- `src/gallium/drivers/nouveau/codegen/nv50_ir_emit_gm107.cpp` (Copyright 2014 Red Hat Inc., MIT): codici operativi confrontati con NAK; `lib/gm107.asm`: routine vere, per le attese.
- envytools `envydis/gm107.c` (MIT, commit `f102b82381f3f11cee113d16374c87091db039d9`): tavole delle istruzioni, lette come testo per confrontare ogni parola che il traduttore scrive.
- `src/nouveau/compiler/nak/qmd.rs` (© 2024 Collabora, MIT) e `src/gallium/drivers/nouveau/nvc0/nve4_compute.c` (MIT): campi del QMD per Pascal e sequenza del lancio; `nvc0/drf.h` e `qmd.h` per la prova in C.
- Per Turing e Ampere, da `mesa/mesa` commit `e6c6daaa`: `src/nouveau/compiler/nak/{sm70_encode,sm75_instr_latencies,sm80_instr_latencies,qmd,from_nir}.rs` (NAK, © 2022-2025 Collabora e Red Hat, MIT): codifiche a 128 bit, tempi, incontri, descrittore; `src/gallium/drivers/nouveau/codegen/nv50_ir_emit_gv100.cpp` (© 2020 Red Hat, MIT), per confronto; `src/nouveau/headers/nvidia/classes/{clc3c0qmd,clc6c0qmd}.h` (NVIDIA, MIT): bit dei QMD V02_02 e V03_00.
- `src/nouveau/headers/nvidia/classes/clc0c0.h`, `clc0c0qmd.h` e `clb1c0.h`, `clb1c0qmd.h` (© 2016 NVIDIA, MIT): metodi di `PASCAL_COMPUTE_A` (uguali in `_B`) e `MAXWELL_COMPUTE_B`, bit del QMD V02_01 e V01_07.
- `src/nouveau/vulkan/nvk_cmd_dispatch.c`, `nvk_queue.c`, `nvk_device.c` (MIT): stato iniziale di calcolo e misura della memoria locale.
- `src/compiler/nir/nir_lower_idiv.c` (Copyright © 2015 Red Hat, MIT): divisione intera con reciproco in virgola mobile.

Per accendere la scheda (`gpudrv/src/nvidia.rs`, `nvidia/`) si legge nouveau, il driver di Linux, allo stesso commit di i915 (più sotto): ogni file porta la licenza MIT, Copyright © 2012-2022 Red Hat Inc. e 2016-2017 NVIDIA CORPORATION. Da `drivers/gpu/drm/nouveau/`:

- `nvkm/falcon/{base,gm200,gp102,ga100,ga102,cmdq,msgq,qmgr,fw}.c`, `nvkm/nvfw/`, `include/nvfw/`: piccoli processori, forma dei firmware, messaggi.
- `nvkm/subdev/acr/{base,gm200,gp102,gv100,tu102,ga100,ga102,lsfw}.c`, `nvkm/engine/sec2/{gp102,tu102,ga102}.c`, `nvkm/subdev/gsp/{ga100,ga102}.c`, `nvkm/engine/nvdec/ga102.c`, `nvkm/subdev/pmu/gm200.c`, `nvkm/subdev/fb/{gp102,tu102,ga100,ga102,ramgf100,ramgm200}.c`: chi controlla le firme, memoria chiusa all'accensione, quanta memoria ha un Maxwell.
- `nvkm/subdev/bios/{image,pcir,npde,bit,pmu,P0260}.c`, `nvkm/subdev/devinit/gm200.c`, `nvkm/engine/gr/gm107.c`: la ROM della scheda, il programma della ventola, gli sbalzi di corrente.
- `nvkm/subdev/mmu/vmm{gf100,gp100,gv100,tu102}.c`, `nvkm/subdev/bar/`, `nvkm/subdev/{mc,top,instmem}/`: tabelle delle pagine, finestre sulla memoria, elenco dei motori.
- `nvkm/engine/fifo/{gk104,gk110,gm107,gp100,gv100,tu102,ga100,ga102}.c`, `nvkm/engine/gr/{gf100,gm200,gp102,gp104,gp107,gp108,tu102,ga102}.c`, `ctx*.c`: coda e motore di calcolo (il secondo nel crate `nvgr/`).

Per confronto, sempre MIT e di NVIDIA CORPORATION: il suo driver per le schede Tegra, che conosce anche la GTX 1060 (`linux-nvgpu`, copia pubblica `OE4T/linux-nvgpu`, commit `7fbefcbf4b39643ab414454e6e4154865b333757`; per le Ampere il commit `8a0a5345705e069e398a79dbcba96c5db54a37f1`), le intestazioni e `kernel_falcon_ga102.c` di `NVIDIA/open-gpu-kernel-modules` (commit `f6913565e860631c94879f463d0f3e0a7e7da9e2`), e i manuali di `NVIDIA/open-gpu-doc` (`manuals/volta/gv100`, `pascal/gp100-mmu-format.pdf`, `classes/host/clc06f.h`, `classes/compute/clc1c0.h`, `clc1c0qmd.h`).

Per le GPU Intel ([gpu-intel.md](gpu-intel.md)) si legge Mesa al commit `e6c6daaa32a3eeb90d2c17e0bf74ec19e53844ad` (21/12/2026), tutto MIT e Copyright © 2006-2026 Intel Corporation:

- `src/intel/compiler/{brw,elk,gen}/`: codifica delle istruzioni EU, messaggi, salti, regole di ogni generazione; `elk/tests/gen{7,7.5}/`: istruzioni di confronto per la 7ª.
- `src/intel/dev/intel_device_info.c`: thread, fette e differenze tra le schede.
- `src/intel/genxml/gen70.xml`, `gen75.xml`, `gen80.xml`, `gen90.xml`, `gen110.xml`, `gen120.xml`, `gen125.xml`: comandi e tabelle in memoria.
- `src/intel/isl/isl_surface_state.c`, `src/intel/common/intel_l3_config.c`, `src/intel/vulkan{,_hasvk}/genX_*.c`, `src/gallium/drivers/iris/iris_state.c`: buffer, cache L3, stato iniziale e lancio.

Per accendere la scheda (`gpudrv/src/intel.rs`, `intel/`) si legge i915, il driver di Linux, al commit `87b69755cfd30f028f8f8822a7f1ea88036f7d88` (20/12/2026). Linux è GPL, questi file no: ognuno porta la licenza MIT qui sotto, Copyright © 2008-2020 Intel Corporation. Da `drivers/gpu/drm/i915/`:

- `intel_uncore.c`, `gt/intel_reset.c`, `gt/intel_workarounds.c`, `gt/intel_sseu.c`, `gt/intel_mocs.c`, `gt/intel_rps.c`, `gt/intel_gt_clock_utils.c`: sveglia, riavvio, correzioni, fusibili, cache, frequenza, orologio.
- `gt/intel_ggtt.c`, `gt/intel_gtt.c`, `gt/gen8_ppgtt.c`: tabelle delle pagine.
- `display/intel_pps.c`, `intel_dp_aux.c`, `intel_dp_link_training.c`, `intel_ddi.c`, `intel_ddi_buf_trans.c`, `g4x_dp.c`, `intel_dp.c`: corrente del pannello, canale di servizio, addestramento, uscite (`intel/screen.rs`).
- `display/intel_display.c`, `intel_display_power.c`, `intel_display_power_well.c`, `intel_cdclk.c`, `intel_pch_refclk.c`, `intel_backlight.c`, `hsw_ips.c`, `i9xx_plane.c`: ordine di accensione, orologi, luce, immagine.
- `gt/intel_ring_submission.c`, `gt/gen6_engine_cs.c`, `gt/gen7_renderclear.c`, `intel_clock_gating.c`: tutto ciò che è solo della 7ª.
- `gt/intel_lrc.c`, `gt/intel_execlists_submission.c`, `gt/gen8_engine_cs.c`: contesto, coda, eventi, comandi di fine lavoro.

Per la 12,5 (Arc A, Core Ultra) si legge anche `xe`, l'altro driver Intel di Linux, stesso commit e stessa licenza, Copyright © 2021-2024 Intel Corporation. Da `drivers/gpu/drm/xe/`:

- `xe_execlist.c`, `xe_lrc.c`, `xe_hw_engine.c`, `xe_ring_ops.c`, `xe_gt_ccs_mode.c`: coda diretta, contesto, motori di calcolo, fine lavoro.
- `xe_wa.c`, `xe_tuning.c`, `xe_gt_mcr.c`, `xe_gt_topology.c`, `xe_mocs.c`, `xe_pat.c`, `xe_force_wake.c`, `xe_guc_pc.c`, `regs/`: correzioni, registri in più copie, unità accese, cache, sveglia, frequenza.
- `xe_vram.c`, `xe_ggtt.c`, `xe_pt.c`: memoria della scheda e tabelle delle pagine.

Per la 12ª generazione si leggono anche, di Intel Corporation e con la stessa licenza MIT:

- `intel/intel-graphics-compiler` (IGC), commit `af656b305ccb1cfaf6deedab62c815bc6b8161ba`, `visa/` (Copyright © 2017-2026): attese tra istruzioni, unità a coppie, che cosa la 12ª non ha più.
- `intel/compute-runtime` (NEO), commit `5e6340e8c9998d9825d89ba83a465f9b1bd60488`, `shared/source/gen12lp/`, `xe_hpg_core/` e `command_stream/` (Copyright © 2019-2026): lancio, unità separate, cache L3, fine di una lista.

Per le GPU AMD ([gpu-amd.md](gpu-amd.md)) si legge la stessa Mesa, file MIT di Valve Corporation, Advanced Micro Devices, Red Hat e Bas Nieuwenhuizen. Da `src/amd/`:

- `compiler/README-ISA.md`, `compiler/aco_insert_NOPs.cpp`, `aco_insert_waitcnt.cpp`, `aco_assembler.cpp`, `aco_opcodes.py` (Copyright © 2018-2019 Valve Corporation): difetti di ogni generazione, attese della memoria, numeri delle istruzioni.
- `common/ac_descriptors.c`, `ac_shader_util.h`, `ac_gpu_info.c`, `registers/gfx10.json` (Copyright 2012-2017 Advanced Micro Devices, Inc.): descrittori dei buffer, registri di lancio, misure.
- `common/amdgpu_devices.c` (Copyright 2023 Google LLC): quante unità ha ogni modello e quali sono spente su schede vere.

Per accendere la scheda (`gpudrv/src/amd.rs`, `amd/`) si legge amdgpu, il driver di Linux, allo stesso commit di i915: anche qui ogni file porta la licenza MIT, Copyright © 2008-2024 Advanced Micro Devices, Inc. Da `drivers/gpu/drm/amd/`:

- `amdgpu/psp_v3_1.c`, `psp_v10_0.c`, `psp_v11_0.c`, `psp_v12_0.c`, `psp_v13_0.c`, `amdgpu_psp.c`, `psp_gfx_if.h`, `amdgpu_ucode.h`: processore di sicurezza, ordine e forma dei firmware.
- `pm/powerplay/smumgr/{smu7,iceland,tonga,fiji,polaris10,vegam}_smumgr.c`, `pm/powerplay/inc/smu_ucode_xfer_vi.h`, `smu7*.h`, `amdgpu/amdgpu_cgs.c`: prima delle Vega, chi governa la corrente, come si avvia e come carica gli altri firmware.
- `amdgpu/gmc_v6_0.c`, `gmc_v7_0.c`, `gmc_v8_0.c`, `gmc_v9_0.c`, `gmc_v10_0.c`, `gfxhub_v1_0.c`, `gfxhub_v2_0.c`, `gfxhub_v2_1.c`, `mmhub_v1_0.c`, `mmhub_v2_0.c`, `mmhub_v2_3.c`, `amdgpu_vm.h`: tabelle delle pagine.
- `amdgpu/gfx_v6_0.c`, `gfx_v7_0.c`, `gfx_v8_0.c`, `gfx_v9_0.c`, `gfx_v10_0.c`, `amdgpu_amdkfd_gfx_v7.c`, `amdgpu_amdkfd_gfx_v8.c`, `amdgpu_amdkfd_gfx_v9.c`, `amdgpu_amdkfd_gfx_v10.c`, `sid.h`, `cikd.h`, `vid.h`, `soc15d.h`, `nvd.h`, `include/cik_structs.h`, `include/vi_structs.h`, `include/v9_structs.h`, `include/v10_structs.h`: regolazioni di fabbrica, coda di calcolo, comandi.
- `amdgpu/si.c`, `cik.c`, `vi.c`, `soc15.c`, `nv.c`, `nbio_v2_3.c`, `nbio_v6_1.c`, `nbio_v7_0.c`, `nbio_v7_2.c`, `nbio_v7_4.c`, `hdp_v4_0.c`, `hdp_v5_0.c`, `pm/powerplay/smumgr/smu10_smumgr.c`, `include/asic_reg/`, `include/*_ip_offset.h`, `display/include/dal_asic_id.h`: strade fra CPU e scheda, indirizzi dei registri, nomi dei modelli.

L'ordine dei passi si è confrontato con quello di tinygrad (`tinygrad/runtime/support/am/`, commit `f64436c1ae771061a627044ef627453bfdc6f78d`, MIT, Copyright © 2024 the tiny corp).

Per le GPU Qualcomm ([gpu-adreno.md](gpu-adreno.md)) si legge Mesa al commit `e6c6daaa32a3eeb90d2c17e0bf74ec19e53844ad`, file MIT di Rob Clark, Google, Igalia, Valve e Qualcomm. Da `src/freedreno/`:

- `isa/ir3*.xml` (Copyright © 2020 Google, Inc.): codifiche delle istruzioni.
- `ir3/`, soprattutto `ir3.h`, `ir3_delay.c`, `ir3_legalize.c`, `ir3_reconvergence.c`, `ir3_compiler_nir.c`, `ir3_nir*.c` (Copyright © 2013-2015 Rob Clark, 2019-2020 Google, Inc., 2019 Igalia S.L., 2023 Valve Corporation): attese, segni, rami, che cosa danno le istruzioni nei casi strani.
- `computerator/a3xx.cc` (Copyright © Qualcomm Technologies, Inc. and/or its subsidiaries): come si lancia un calcolo, provato da loro su una Adreno 306.
- `registers/adreno/{a3xx,adreno_common,adreno_pm4}.xml` (Copyright © 2013-2017 Rob Clark): nomi e campi dei registri e dei comandi.
- `src/gallium/drivers/freedreno/a3xx/fd3_*.c` (Copyright © 2013 Rob Clark): come si danno alla GPU programmi e costanti.

E da `freedreno/freedreno`, commit `aa1e03a4f0881b9c3d02f23f080352419eccc9c9`, `fdre-a3xx/{freedreno,program}.c` (MIT, Copyright © 2012 Rob Clark): il primo lancio di un calcolo su una Adreno 320 vera.

## Licenza MIT (testo di Mesa, i915, amdgpu e tinygrad)

Permission is hereby granted, free of charge, to any person obtaining a copy of this software and associated documentation files (the "Software"), to deal in the Software without restriction, including without limitation the rights to use, copy, modify, merge, publish, distribute, sublicense, and/or sell copies of the Software, and to permit persons to whom the Software is furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice (including the next paragraph) shall be included in all copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE.
