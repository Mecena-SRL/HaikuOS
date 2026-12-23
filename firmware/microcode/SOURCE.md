# Microcodice delle CPU x86

Come si usa: [docs/microcode.md](../../docs/microcode.md). File non modificati, preparati con `tools/microcode.py`.

- `intel/`: pacchetto Ubuntu `intel-microcode_3.20260227.1ubuntu1_amd64.deb` (`pool/main/i/intel-microcode`), SHA-256 `7e9cc1e24698d8ce0a659f1e42d9622361df635aff3c032741adb36d996a2b11`; originale: https://github.com/intel/Intel-Linux-Processor-Microcode-Data-Files. 140 aggiornamenti in 105 file. Licenza: `LICENSE.intel-ucode`.
- `amd/`: linux-firmware, cartella `amd-ucode`, ramo `main` al commit `d418cdea` (10/12/2026), https://gitlab.com/kernel-firmware/linux-firmware. Licenza: `LICENSE.amd-ucode`. Le revisioni minime in `cpu/src/ucode.rs` vengono dal suo `README`: a ogni aggiornamento dei file vanno riguardate.

Mancano, perché solo di server e grandi 0,6-1,7 MB l'uno: Intel 06-8f, 06-ad, 06-ae, 06-af, 06-cf.
