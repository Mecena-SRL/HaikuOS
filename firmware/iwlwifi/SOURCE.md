# Firmware delle Wi-Fi Intel AX200, AX201, AX210 e AX211

Firmware chiuso di Intel, API 77 e, per il MAC So, 72 (in `WHENCE` versione 74.3cda2a2c.0, per la AX210 74.f92b5fed.0), non modificato. Va nella sandbox firmware (`docs/firmware-sandbox.md`): la CPU non lo esegue, lo carica la scheda.

- Origine: linux-firmware, https://gitlab.com/kernel-firmware/linux-firmware, cartella `intel/iwlwifi/`, ramo `main`. Scaricato il 22/12/2026, i file `Qu` e `so` il 23/12/2026.
- Licenza: `LICENCE.iwlwifi-firmware` (nel sorgente `LICENSES/LICENCE.iwlwifi-firmware`). Permette di ridistribuire i file binari non modificati con l'avviso accanto; vieta di decompilarli.

| File | Scheda | Byte | SHA-256 | BLAKE2s-256 (`x86/kernel/src/fwbox.rs`) |
|---|---|---|---|---|
| `iwlwifi-cc-a0-77.ucode` | AX200 | 1368100 | `19db22bb74427b2be3490ea3dcd19f1a4f1821233c9bfdec822be5a10cf8d335` | `adecf9ded0175a8a91ac3172db167059f8cac0e483fe1df150cfd4bdeac7cfdc` |
| `iwlwifi-QuZ-a0-hr-b0-77.ucode` | AX201 con MAC QuZ | 1406720 | `8f1b9bb98739a402d8414b7855b2c42256550ede329d06947d0f431f538dde77` | `536d8a81924b9079a9fdf645e5c1313b3e4b6ee63e20be3328ba2a729f20ad85` |
| `iwlwifi-ty-a0-gf-a0-77.ucode` | AX210 | 1594276 | `fd8977dbfacfe50b8a6601479aa9ffd21d01e274e4a9efd13935dd9d667fd45b` | `d34502535929b09e568f251bbea5fbb032defa79794970db12f42a69df9cab5e` |
| `iwlwifi-ty-a0-gf-a0.pnvm` | AX210, dati della radio | 55020 | `1d9aaf7c2d5bae0cf974a2297164b220473e631bee5aca3453cc2a6959743799` | `73c6a20771c0b8f5026a9d491ef336f7e305316a45b945bd926d3d553567b3b2` |
| `iwlwifi-Qu-b0-hr-b0-77.ucode` | AX201 con MAC Qu, passo B | 1406576 | `5e53c77a19f0cfabe039541bad814f90f47a6fec75ca6e3274610167c25897de` | `5bb6b98e0f3d93130365565b507e6282fca6570f9be3843394a5eeae848f881f` |
| `iwlwifi-Qu-c0-hr-b0-77.ucode` | AX201 con MAC Qu, passo C | 1406592 | `71bfd1f64299dcc32a6b3ff068a3b7c189f56a78d9d90add4b79cd463506700e` | `97f9093e61ffe98baf5dbc6d5fd54b41510821663855ded6e66fb059271f4a6c` |
| `iwlwifi-so-a0-gf-a0-72.ucode` | AX211 (e AX210 con MAC So) | 1560532 | `69fd0b6f3165da435cb67bdd7fce504978780b69506a8c48a597d5c87bc99e73` | `5b646dcc4ca194b240b1d0ea10fe8bcd760c051094db7cc76991c8a20a37cd7a` |
| `iwlwifi-so-a0-gf-a0.pnvm` | AX211, dati della radio | 55208 | `7340883f82bf6151c7494b32c73aefc690817b1fd3f67c39fd54070ac8f30345` | `9ac38320b94a80b059b7c253f6292cd229d37a0d69731036e348395e1c553e8a` |
| `iwlwifi-so-a0-hr-b0-72.ucode` | AX201 con MAC So | 1470384 | `9cbe5de12153790e4c3ad2fc54ceaecec6821b229d75ebbca9f37ecf31d5a9db` | `ef1ed372fe370eebfa9b86525cfd0ef2d497cf63d94c0e1761720e3d1c74897e` |

Per il MAC So linux-firmware non ha l'API 77 (solo 72, 83 e 89): la 72 usa quasi gli stessi comandi della 77, la 83 no. Il driver legge dal file quali forme usare (`fw::Image::version`). Mancano la AX411 (`so-a0-gf4-a0`, due radio insieme) e le 9560 (`jf-b0`): il driver le riconosce e lo dice.

Nella ISO viaggiano in due archivi compressi, `ax200` e `ax210` (`x86/scripts/mkfw.sh`): si somigliano, insieme pesano 1,5 MB invece di 12. Il kernel li apre e controlla l'impronta di ogni file.
