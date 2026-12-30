# Sorgenti Linux consultati

Per la radio Wi-Fi AR9271 e il motore grafico NVIDIA si leggono i driver di Linux (scelta di Ivan, 10/12/2026). Il codice di HaikuOS è riscritto in Rust; da Linux si prendono registri, sequenze e tabelle, citando il file d'origine.

- Origine: pacchetto Ubuntu `linux-source-6.8.0` versione `6.8.0-155.155` (`apt-get download`), SHA-256 del .deb `b580f0485d883b864f5d0f4e791d0ec6e2ba8bec626b3b406589c92f1309b2d9`. Nessun file del pacchetto è nel repo.
- Per scansione, trasmissione e associazione AR9271 (11/12/2026): stessi file dal tag `v6.8` di Linux su GitHub (`raw.githubusercontent.com/torvalds/linux/v6.8/...`), più `net/wireless/util.c` per le frequenze dei canali.
- `drivers/net/wireless/ath/ath9k/` (ath9k, ath9k_htc): licenza ISC (Atheros), compatibile con MIT/Apache 2.0; la nota di copyright va citata dove si copiano tabelle (`wifi/src/ar9271.rs`).
- `drivers/gpu/drm/nouveau/nvkm/`: licenza MIT (Red Hat, NVIDIA e altri). `engine/gr/` per `nvgr/`; il resto, che accende la scheda (`gpudrv/src/nvidia/`), da Linux 7.4: elenco dei file in [mesa-sources.md](mesa-sources.md).
- `drivers/firmware/efi/libstub/x86-stub.c` (GPL-2.0, `apple_set_os`): letti solo i fatti, cioè nome e forma del protocollo, le due frasi, gli otto modelli. Il codice di `x86/boot/setos.rs` è nostro.

Mappa di tutte le fonti (Linux, Android, Valve, XNU, T2, Asahi, Mesa) e regole di riuso: [driver-sources.md](driver-sources.md).

## Licenza ISC di ath9k (testo completo)

Copyright (c) 2008-2011 Atheros Communications Inc.

Permission to use, copy, modify, and/or distribute this software for any purpose with or without fee is hereby granted, provided that the above copyright notice and this permission notice appear in all copies.

THE SOFTWARE IS PROVIDED "AS IS" AND THE AUTHOR DISCLAIMS ALL WARRANTIES WITH REGARD TO THIS SOFTWARE INCLUDING ALL IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS. IN NO EVENT SHALL THE AUTHOR BE LIABLE FOR ANY SPECIAL, DIRECT, INDIRECT, OR CONSEQUENTIAL DAMAGES OR ANY DAMAGES WHATSOEVER RESULTING FROM LOSS OF USE, DATA OR PROFITS, WHETHER IN AN ACTION OF CONTRACT, NEGLIGENCE OR OTHER TORTIOUS ACTION, ARISING OUT OF OR IN CONNECTION WITH THE USE OR PERFORMANCE OF THIS SOFTWARE.

## Licenza nouveau (MIT), per `nvgr/` e `gpudrv/src/nvidia/`

Copyright 2012-2022 Red Hat Inc.
Copyright (c) 2016-2017, NVIDIA CORPORATION. All rights reserved.

Permission is hereby granted, free of charge, to any person obtaining a copy of this software and associated documentation files (the "Software"), to deal in the Software without restriction, including without limitation the rights to use, copy, modify, merge, publish, distribute, sublicense, and/or sell copies of the Software, and to permit persons to whom the Software is furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE COPYRIGHT HOLDER(S) OR AUTHOR(S) BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE.

## CPU (21/12/2026)

Per il microkernel CPU si sono letti Linux v7.4, i kernel di Valve, Android, openEuler/OpenHarmony (Huawei), Asahi e XNU di Apple, più le config dei kernel di Ubuntu 26.10, Alpine e Asahi: versioni, commit, SHA-256 e regola delle licenze (solo fatti, nessun codice GPL o APSL) in [cpu-linux.md](cpu-linux.md).
