# Programmi dei controller Bluetooth

Qui non c'è nessun file del produttore: il sistema scarica solo quello che serve al controller del computer, quando la persona preme «Scarica» in Impostazioni › Bluetooth (o `bluetooth scarica`), e lo tiene in `/Library/Firmware/bluetooth`.

- **Origine:** `https://gitlab.com/kernel-firmware/linux-firmware`, commit `b50f6f2c307df1b7338fae0122ba8fc37df819e7` (`DOVE` in `desk/src/bluetooth.rs`), file non modificati.
- **Elenco chiuso:** `bt/src/files.txt`, nome, misura e SHA-256 di ogni file. L'impronta si guarda all'arrivo e a ogni lettura dal disco (`x86/kernel/src/btfw.rs`): un file diverso non entra nel controller.
- **Rifarlo:** scaricare `WHENCE` e i file del commit in una cartella, poi `python3 -I firmware/bluetooth/elenco.py CARTELLA > bt/src/files.txt`. Cambiato il commit, cambia anche `DOVE`.
- **Licenze** (dei produttori, permettono la ridistribuzione dei file non modificati; testi in `LICENSES/` di linux-firmware): Intel `LICENCE.ibt-firmware`, Realtek `LICENCE.rtlwifi-firmware.txt`, MediaTek `LICENCE.mediatek`, Qualcomm `LICENSE.QualcommAtheros-ath10k`.
