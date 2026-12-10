# Sorgenti Linux consultati

Per la radio Wi-Fi AR9271 e il motore grafico NVIDIA si leggono i driver di Linux (scelta di Ivan, 10/12/2026). Il codice di HaikuOS è riscritto in Rust; da Linux si prendono registri, sequenze e tabelle, citando il file d'origine.

- Origine: pacchetto Ubuntu `linux-source-6.8.0` versione `6.8.0-155.155` (`apt-get download`), SHA-256 del .deb `b580f0485d883b864f5d0f4e791d0ec6e2ba8bec626b3b406589c92f1309b2d9`. Nessun file del pacchetto è nel repo.
- `drivers/net/wireless/ath/ath9k/` (ath9k, ath9k_htc): licenza ISC (Atheros), compatibile con MIT/Apache 2.0; la nota di copyright va citata dove si copiano tabelle (`wifi/src/ar9271.rs`).
- `drivers/gpu/drm/nouveau/nvkm/engine/gr/`: licenza MIT (Red Hat e altri).

## Licenza ISC di ath9k (testo completo)

Copyright (c) 2008-2011 Atheros Communications Inc.

Permission to use, copy, modify, and/or distribute this software for any purpose with or without fee is hereby granted, provided that the above copyright notice and this permission notice appear in all copies.

THE SOFTWARE IS PROVIDED "AS IS" AND THE AUTHOR DISCLAIMS ALL WARRANTIES WITH REGARD TO THIS SOFTWARE INCLUDING ALL IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS. IN NO EVENT SHALL THE AUTHOR BE LIABLE FOR ANY SPECIAL, DIRECT, INDIRECT, OR CONSEQUENTIAL DAMAGES OR ANY DAMAGES WHATSOEVER RESULTING FROM LOSS OF USE, DATA OR PROFITS, WHETHER IN AN ACTION OF CONTRACT, NEGLIGENCE OR OTHER TORTIOUS ACTION, ARISING OUT OF OR IN CONNECTION WITH THE USE OR PERFORMANCE OF THIS SOFTWARE.
