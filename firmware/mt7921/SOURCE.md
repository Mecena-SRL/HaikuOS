# Firmware della Wi-Fi MediaTek MT7921 e MT7922

Firmware chiuso di MediaTek, non modificato. Va nella sandbox firmware (`docs/firmware-sandbox.md`): la CPU non lo esegue, lo carica la scheda, che ne controlla da sé la firma. Il programma porta anche i limiti di potenza per paese, che il driver passa al firmware così come sono.

- Origine: linux-firmware, https://gitlab.com/kernel-firmware/linux-firmware, cartella `mediatek/`, ramo `main`. Scaricato il 28/12/2026.
- Licenza: `LICENCE.mediatek` (indicata da `WHENCE`). Permette di usare e ridistribuire i file per schede con chip MediaTek, fuori dalla GPL. È la stessa dei file Bluetooth in `firmware/bluetooth/`.

| File | Scheda | Byte | SHA-256 | BLAKE2s-256 (`x86/kernel/src/fwbox.rs`) |
|---|---|---|---|---|
| `WIFI_MT7961_patch_mcu_1_2_hdr.bin` | MT7921: correzione | 92192 | `66adf9aef58a44ae8d3b572f81eb8d9c7ca7a67e72d2367ae9c2972a080d7935` | `e090101dc92246b2eedbbcf160a6d47a0f7092626d54daf6fd14afc3e20b0ac1` |
| `WIFI_RAM_CODE_MT7961_1.bin` | MT7921: programma | 888788 | `2a4718927c29a557463a42b7cb79172dac985bf4a2d9889c61c8c1defece48b8` | `b55b0b9251c7c186c94bb04d3752643562c6efe4030deda41eff512a18ad472e` |
| `WIFI_MT7922_patch_mcu_1_1_hdr.bin` | MT7922: correzione | 137632 | `88170a049a9447da71597d4130517a696936c70b58f1b3075aadfd0bc9483397` | `34079d97d9cf63599d0f6c35876bec798e06663dbb997a8b2dd94fe793caae5a` |
| `WIFI_RAM_CODE_MT7922_1.bin` | MT7922: programma | 1234260 | `c9ec89b9c819998d1a90542ca8d4ef623edcf73404eb250744f71cea438cef85` | `7076bb469ee1f3e71a6ca2d60a99b12082c88e8dde1a1150fda7cd413b8c01eb` |
