# Firmware dei controller Bluetooth

- Chiusi, dei produttori: girano nel controller, mai sulla CPU. Qui non si guardano dentro, tranne le intestazioni che dicono come mandarli.
- Origine: linux-firmware (https://gitlab.com/kernel-firmware/linux-firmware), commit `b50f6f2c307df1b7338fae0122ba8fc37df819e7`, file non modificati. Scaricati il 23/12/2026. `mt7920` e `mt7902`: commit `217ca6e4`, dal pacchetto Ubuntu detto in [../mt7921/SOURCE.md](../mt7921/SOURCE.md).
- Licenze, accanto ai file come chiedono: tutte permettono di ridistribuirli in forma binaria e vietano di decompilarli.
- Un archivio per famiglia. Di file uguali con nomi diversi ce n'è uno solo: i nomi li sa `bt/src/vendor.rs`.

| Archivio | Controller | Cartella d'origine | Licenza |
|---|---|---|---|
| `intel-7` | Wireless 7260, 7265, 3160 (2013-2015) | `intel/` | `LICENCE.ibt-firmware` |
| `intel-8` | 8260, 8265 | `intel/` | la stessa |
| `intel-9` | 9260, 9460, 9560 | `intel/` | la stessa |
| `intel-ax200` | Wi-Fi 6 AX200, AX201 | `intel/` | la stessa |
| `intel-ax210` | Wi-Fi 6E AX210, AX211 | `intel/` | la stessa |
| `intel-be200` | Wi-Fi 7 BE200 | `intel/` | la stessa |
| `realtek` | da RTL8723A a RTL8922A, e le chiavette RTL8761 | `rtl_bt/` | `LICENCE.rtlwifi-firmware.txt` |
| `mt7961`, `mt7922`, `mt7925` | MT7921, MT7922 (AMD RZ616), MT7925 (RZ717) | `mediatek/` | `LICENCE.mediatek` |
| `qualcomm` | QCA6174, QCA9377, WCN6855, WCN7850 | `qca/` | `LICENSE.QualcommAtheros-ath10k`, `NOTICE.qca` |


Il modulo `nvfw` è pieno: questi stanno in `pacco/` e viaggiano nel pacco di sistema (`sistema/lista.txt`), con le stesse licenze.

| Archivio in `pacco/` | Controller | Cartella d'origine | Licenza |
|---|---|---|---|
| `intel-ax211` | AX211 dei Core Ultra (Meteor e Arrow Lake); 9462 e 9560 dei Core dal 2021 | `intel/` | `LICENCE.ibt-firmware` |
| `intel-be201` | Wi-Fi 7 BE200 e BE201 su Arrow Lake | `intel/` | la stessa |
| `intel-0190` | Lunar, Panther e Wildcat Lake collegati via USB, con AX211 o BE201: due programmi | `intel/` | la stessa |
| `intel-02a2` | Scorpius 2 (dopo Panther Lake): due programmi, due firme | `intel/` | la stessa |
| `mt7668` | MT7663, MT7668 | `mediatek/` | `LICENCE.mediatek` |
| `mt7902`, `mt7920` | MT7902, MT7920 | `mediatek/` | la stessa |
| `qualcomm-2` | QCA6174 con ROM 2.0, 2.1 e 3.0 | `qca/` | `LICENSE.QualcommAtheros-ath10k`, `NOTICE.qca` |

- Fuori: gli Atheros AR3012 (2011-2014), i MediaTek MT7927 (nessun file nell'origine) e MT7935, gli Intel collegati via PCIe (non è USB: altro driver), i Broadcom dei PC (i loro `.hcd` non hanno una licenza che permetta di ridistribuirli; quelli dei Mac non ne vogliono).
- Rifare un archivio, dalla cartella coi suoi file: `tar --format=ustar --owner=0 --group=0 --numeric-owner --mtime=@0 --mode=0644 --sort=name -cf - * | xz --format=lzma --lzma1=preset=9e,lc=0,lp=2,pb=2 > NOME.tar.lzma`.
- Misure e impronte (BLAKE2s-256) stanno in `x86/kernel/src/fwbox.rs`; le confronta la prova `elenco` di `bt/tests/vendor.rs`, che apre gli archivi come il kernel.

## Il codice che li carica

`bt/src/vendor.rs` è scritto da noi. Da questi programmi viene il modo di parlare con ogni marca, e qualche tabella.

Intel e Realtek, da `usr.sbin/bluetooth/{iwmbtfw,rtlbtfw}` di FreeBSD (BSD-2-Clause):

```
Copyright (c) 2013 Adrian Chadd <adrian@freebsd.org>
Copyright (c) 2019 Vladimir Kondratyev <wulf@FreeBSD.org>
Copyright (c) 2023 Future Crew LLC.

Redistribution and use in source and binary forms, with or without
modification, are permitted provided that the following conditions
are met:
1. Redistributions of source code must retain the above copyright
notice, this list of conditions and the following disclaimer.
2. Redistributions in binary form must reproduce the above copyright
notice, this list of conditions and the following disclaimer in the
documentation and/or other materials provided with the distribution.

THIS SOFTWARE IS PROVIDED BY THE AUTHOR AND CONTRIBUTORS ``AS IS'' AND
ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE
IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE
ARE DISCLAIMED. IN NO EVENT SHALL THE AUTHOR OR CONTRIBUTORS BE LIABLE
FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR CONSEQUENTIAL
DAMAGES (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS
OR SERVICES; LOSS OF USE, DATA, OR PROFITS; OR BUSINESS INTERRUPTION)
HOWEVER CAUSED AND ON ANY THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT
LIABILITY, OR TORT (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY
OUT OF THE USE OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF
SUCH DAMAGE.
```

MediaTek, da `drivers/bluetooth/btmtk.c` di Linux (ISC):

```
Copyright (C) 2021 MediaTek Inc.

Permission to use, copy, modify, and/or distribute this software for any purpose with or without fee is hereby
granted, provided that the above copyright notice and this permission notice appear in all copies.

THE SOFTWARE IS PROVIDED "AS IS" AND THE AUTHOR DISCLAIMS ALL WARRANTIES WITH REGARD TO THIS SOFTWARE INCLUDING ALL
IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS. IN NO EVENT SHALL THE AUTHOR BE LIABLE FOR ANY SPECIAL, DIRECT,
INDIRECT, OR CONSEQUENTIAL DAMAGES OR ANY DAMAGES WHATSOEVER RESULTING FROM LOSS OF USE, DATA OR PROFITS, WHETHER IN AN
ACTION OF CONTRACT, NEGLIGENCE OR OTHER TORTIOUS ACTION, ARISING OUT OF OR IN CONNECTION WITH THE USE OR PERFORMANCE OF
THIS SOFTWARE.
```

Qualche fatto è controllato anche in bumble (https://github.com/google/bumble, Copyright 2021-2024 Google LLC, Apache 2.0: testo in `LICENSE-APACHE`). Dai driver GPL di Linux (`btintel`, `btrtl`, `btusb`) solo fatti: numeri, ordine dei passi, quali file sono uguali. Nessuna riga.
