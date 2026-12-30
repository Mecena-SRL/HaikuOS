# Firmware delle Wi-Fi Realtek RTL8852BE, RTL8852BTE e RTL8851BE

Firmware chiuso di Realtek, non modificato. Va nella sandbox firmware (`docs/firmware-sandbox.md`): la CPU non lo esegue, lo carica la scheda. Lo stesso file porta anche le tabelle della radio, dei guadagni e delle potenze per paese, che il driver legge.

- Origine: linux-firmware, https://gitlab.com/kernel-firmware/linux-firmware, cartella `rtw89/`, ramo `main`. Scaricato il 22/12/2026.
- Licenza: `LICENCE.rtlwifi-firmware.txt` (nel sorgente `LICENSES/LICENCE.rtlwifi-firmware.txt`, indicata da `WHENCE`). Permette di ridistribuire i file binari non modificati con l'avviso accanto; vieta di decompilarli.

| File | Scheda | Byte | SHA-256 | BLAKE2s-256 (`x86/kernel/src/fwbox.rs`) |
|---|---|---|---|---|
| `rtw8852b_fw-2.bin` | RTL8852BE | 1594394 | `0b8b054e2e4ac0a5643bb13ad4618d0f1f369a02720602afb9ff0c8ec987aaba` | `f4cf98f5207926f7e300928dcbbf222dcae3070b735768d488b2c658d7351fee` |
| `rtw8852bt_fw.bin` | RTL8852BTE | 928458 | `b6ace5c57c594bd169eee3f4ebad60d1bacbebc622cb6993d1b34c734636e4b0` | `793225330e2d5789df5081a443ccaba573b5c98e80cad15ad29213c77ec11309` |
| `rtw8851b_fw-1.bin` | RTL8851BE | 1408706 | `1c4ccb5fa06bf5649146025e95993db66876a1fbc0bd766ec05686587f69c1b7` | `44917049c11e346503f828cb14341b954450cdbfaca1709d4f02180383742405` |

Il secondo e il terzo vengono dallo stesso archivio attraverso il pacchetto Ubuntu dei firmware Realtek (SHA-256 `bf1467efbb459ecb81cd2bd66b1a484fceaa8ca9539e5c440ab27e3d993665a7`, scaricato il 28/12/2026). Del secondo c'è anche una versione 1, ma senza le regole di potenza per paese, che il driver usa.
