# Firmware della Wi-Fi Realtek RTL8852BE

Firmware chiuso di Realtek, non modificato. Va nella sandbox firmware (`docs/firmware-sandbox.md`): la CPU non lo esegue, lo carica la scheda. Lo stesso file porta anche le tabelle della radio, dei guadagni e delle potenze per paese, che il driver legge.

- Origine: linux-firmware, https://gitlab.com/kernel-firmware/linux-firmware, cartella `rtw89/`, ramo `main`. Scaricato il 22/12/2026.
- Licenza: `LICENCE.rtlwifi-firmware.txt` (nel sorgente `LICENSES/LICENCE.rtlwifi-firmware.txt`, indicata da `WHENCE`). Permette di ridistribuire i file binari non modificati con l'avviso accanto; vieta di decompilarli.

| File | Scheda | Byte | SHA-256 | BLAKE2s-256 (`x86/kernel/src/fwbox.rs`) |
|---|---|---|---|---|
| `rtw8852b_fw-2.bin` | RTL8852BE | 1594394 | `0b8b054e2e4ac0a5643bb13ad4618d0f1f369a02720602afb9ff0c8ec987aaba` | `f4cf98f5207926f7e300928dcbbf222dcae3070b735768d488b2c658d7351fee` |
