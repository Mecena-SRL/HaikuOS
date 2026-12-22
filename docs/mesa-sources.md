# Sorgenti Mesa consultati

Per tradurre i programmi della lingua GPU (`hgpu/`) in istruzioni NVIDIA Maxwell/Pascal si legge il compilatore di Mesa (richiesta di Ivan, 12/12/2026: "tutta la parte mesa, le istruzioni"). Il codice di HaikuOS è riscritto in Rust; da Mesa si prendono codifiche e sequenze, citando il file d'origine.

- Origine: pacchetto sorgente Ubuntu `mesa` versione `25.2.8-0ubuntu0.24.04.5` (`apt-get source --download-only mesa`), SHA-256 di `mesa_25.2.8.orig.tar.xz` `097842f3e49d996868b38688db87b006f7d4541e93ce86d2f341d8b3e7be7c93`, uguale a quello del `.dsc`. Nessun file del pacchetto è nel repo.
- `src/nouveau/compiler/nak/sm50.rs` (NAK, Copyright © 2023 Collabora, Ltd., MIT): codifiche delle istruzioni, parola di controllo, salti strutturati per SM < 70.
- `src/gallium/drivers/nouveau/codegen/nv50_ir_emit_gm107.cpp` (Copyright 2014 Red Hat Inc., MIT): codici operativi confrontati con NAK.
- `src/nouveau/compiler/nak/qmd.rs` (© 2024 Collabora, MIT) e `src/gallium/drivers/nouveau/nvc0/nve4_compute.c` (MIT): campi del QMD per Pascal e sequenza del lancio; `nvc0/drf.h` e `qmd.h` per la prova in C.
- `src/nouveau/headers/nvidia/classes/clc0c0.h`, `clc0c0qmd.h` (© 2016 NVIDIA, MIT): metodi di `PASCAL_COMPUTE_A` (uguali in `_B`) e bit del QMD V02_01.
- `src/nouveau/vulkan/nvk_cmd_dispatch.c`, `nvk_queue.c`, `nvk_device.c` (MIT): stato iniziale di calcolo e misura della memoria locale.
- `src/compiler/nir/nir_lower_idiv.c` (Copyright © 2015 Red Hat, MIT): divisione intera con reciproco in virgola mobile.

Per le GPU Intel ([gpu-intel.md](gpu-intel.md)) si legge Mesa al commit `e6c6daaa32a3eeb90d2c17e0bf74ec19e53844ad` (21/12/2026), tutto MIT e Copyright © 2006-2026 Intel Corporation:

- `src/intel/compiler/{brw,elk,gen}/`: codifica delle istruzioni EU, messaggi, salti, regole della generazione 9.
- `src/intel/dev/intel_device_info.c`: thread, fette e differenze tra le schede.
- `src/intel/genxml/gen80.xml`, `gen90.xml`, `gen110.xml`: comandi e tabelle in memoria.

## Licenza MIT (testo di Mesa)

Permission is hereby granted, free of charge, to any person obtaining a copy of this software and associated documentation files (the "Software"), to deal in the Software without restriction, including without limitation the rights to use, copy, modify, merge, publish, distribute, sublicense, and/or sell copies of the Software, and to permit persons to whom the Software is furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice (including the next paragraph) shall be included in all copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE.
