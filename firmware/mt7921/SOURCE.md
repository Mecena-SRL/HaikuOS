# Firmware della Wi-Fi MediaTek MT7921, MT7922, MT7920, MT7902 e MT7925

Firmware chiuso di MediaTek, non modificato. Va nella sandbox firmware (`docs/firmware-sandbox.md`): la CPU non lo esegue, lo carica la scheda, che ne controlla da sé la firma. Il programma porta anche i limiti di potenza per paese, che il driver passa al firmware così come sono.

- Origine: linux-firmware, https://gitlab.com/kernel-firmware/linux-firmware, cartella `mediatek/`, ramo `main`. Scaricato il 28/12/2026. I file di MT7920, MT7902 e MT7925 (cartella `mediatek/mt7925/`) vengono dallo stesso archivio al commit `217ca6e4` (19/3/2026), dal pacchetto Ubuntu `linux-firmware-mediatek_20260319.git217ca6e4-0ubuntu1_all.deb`, SHA-256 `a6286360f1293e8fe9f16c9fe2b4e01dfd83bec748e55ff738f69ad5d94f2d41`, controllato con l'indice firmato di Ubuntu.
- Licenza: `LICENCE.mediatek` (indicata da `WHENCE`). Permette di usare e ridistribuire i file per schede con chip MediaTek, fuori dalla GPL. È la stessa dei file Bluetooth in `firmware/bluetooth/`.

| File | Scheda | Byte | SHA-256 | BLAKE2s-256 (`x86/kernel/src/fwbox.rs`) |
|---|---|---|---|---|
| `WIFI_MT7961_patch_mcu_1_2_hdr.bin` | MT7921: correzione | 92192 | `66adf9aef58a44ae8d3b572f81eb8d9c7ca7a67e72d2367ae9c2972a080d7935` | `e090101dc92246b2eedbbcf160a6d47a0f7092626d54daf6fd14afc3e20b0ac1` |
| `WIFI_RAM_CODE_MT7961_1.bin` | MT7921: programma | 888788 | `2a4718927c29a557463a42b7cb79172dac985bf4a2d9889c61c8c1defece48b8` | `b55b0b9251c7c186c94bb04d3752643562c6efe4030deda41eff512a18ad472e` |
| `WIFI_MT7922_patch_mcu_1_1_hdr.bin` | MT7922: correzione | 137632 | `88170a049a9447da71597d4130517a696936c70b58f1b3075aadfd0bc9483397` | `34079d97d9cf63599d0f6c35876bec798e06663dbb997a8b2dd94fe793caae5a` |
| `WIFI_RAM_CODE_MT7922_1.bin` | MT7922: programma | 1234260 | `c9ec89b9c819998d1a90542ca8d4ef623edcf73404eb250744f71cea438cef85` | `7076bb469ee1f3e71a6ca2d60a99b12082c88e8dde1a1150fda7cd413b8c01eb` |
| `WIFI_MT7961_patch_mcu_1a_2_hdr.bin` | MT7920: correzione | 100384 | `a766c4e39815e554c80ce5b1596095ff283a60db93356679fecd6494f71cee23` | `fb5c825d73caec45d50249bdfb1f3ed8d045071a06782afb314be66ab0889785` |
| `WIFI_RAM_CODE_MT7961_1a.bin` | MT7920: programma | 802808 | `3edec74ffe341b917e7fa4ddb2b68851411f2416555f10619a5900fa4b141e6c` | `cb342456d45ecc12fe085c0c9f2c52064f5d6f8b667dd79823ceab65857fd1af` |
| `WIFI_MT7902_patch_mcu_1_1_hdr.bin` | MT7902: correzione | 119328 | `d73ba9e982f781221a2b9f10c42031f20a9dce046929fc0d55c791a417efe30a` | `d60e8f193685fa0e2874b46478c4a3130ef97989acf4bca464a3dc18cd36bce3` |
| `WIFI_RAM_CODE_MT7902_1.bin` | MT7902: programma | 716944 | `b5958ac72c71fb8405e080f52d378d02b484812b9f1010c8843727056bbfc998` | `efd07ba630b13eda7e17a7ac263c4e1969780af986194d2ea0d2c0904725563b` |
| `WIFI_MT7925_PATCH_MCU_1_1_hdr.bin` | MT7925: correzione | 197792 | `8b68c73d375cff6dc21a2dd2f29d6f3633e8a2b0875255c9158660fad3abeeb3` | `6f43f4494665847a2cf7894f934945a76976c8e8b3b2dbfd10ab0d704afcefa8` |
| `WIFI_RAM_CODE_MT7925_1_1.bin` | MT7925: programma | 1246968 | `f156ca1008bc1f37c110e3028450819f3e6f5226d4c57a36582dc95c5a21451d` | `0f517de1af7550365524e9beed9a69fd2125f537187a59142383dafead6218bc` |
