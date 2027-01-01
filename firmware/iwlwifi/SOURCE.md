# Firmware delle Wi-Fi Intel AX200, AX201, AX210, AX211, BE200 e BE201

Firmware chiuso di Intel, API 77 e, per il MAC So, 72 (in `WHENCE` versione 74.3cda2a2c.0, per la AX210 74.f92b5fed.0), API 92 per la BE200 (89.67ce4588.0) e 93 per la BE201 (90.26a2cb89.0), non modificato. Va nella sandbox firmware (`docs/firmware-sandbox.md`): la CPU non lo esegue, lo carica la scheda.

- Origine: linux-firmware, https://gitlab.com/kernel-firmware/linux-firmware, cartella `intel/iwlwifi/`, ramo `main`. Scaricato il 22/12/2026, i file `Qu` e `so` il 23/12/2026, `gl` e `bz` il 1/1/2027.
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
| `iwlwifi-gl-c0-fm-c0-92.ucode` | BE200 | 1913128 | `c7092f1f78676f9e9c2c4d12716401db2116b009c5d7c464e8387c5b1c645d6f` | `a83a91761f43970bd9e5036bf89102a58b3162caa533ddbdccced8dd2426cb83` |
| `iwlwifi-gl-c0-fm-c0.pnvm` | BE200, dati della radio | 295036 | `f481e3b0403ca43a0a444b01c04fa4d1582868afcb026b1e697905f0039ccfa3` | `51069818f2e2a21fdd64019d5c65127afc14717e9c8beef209ffadbb63cd7fbe` |
| `iwlwifi-bz-b0-fm-c0-93.ucode` | BE201 | 1931432 | `5f817e8b9c2b0f3e79b15a171edaec8531707e454bf935c6bce29cc890de9b30` | `da8354ee6aa7d26e71468851fee764653dda1caedc1585d0329a00ac0653f7d5` |
| `iwlwifi-bz-b0-fm-c0.pnvm` | BE201, dati della radio | 295356 | `2da92f02418fbde8d8210eb582d9697faa222f8ee2da229e29b8a108ea5c4c5c` | `4015038995fe6b82b71d7040883be22a004b97e1494fa9e1e6e0c4cc0e9cacaf` |

Per il MAC So linux-firmware non ha l'API 77 (solo 72, 83 e 89): la 72 usa quasi gli stessi comandi della 77, la 83 no. Il driver legge dal file quali forme usare (`fw::Image::version`). Per BE200 e BE201 linux-firmware ha API più nuove (fino alla 101 e oltre): la 92 e la 93 sono le ultime con gli stessi comandi fra loro che il driver conosce. Mancano le radio Wh (BE211), la AX411 (`so-a0-gf4-a0`, due radio insieme) e le 9560 (`jf-b0`): il driver le riconosce e lo dice.

Nella ISO viaggiano in un archivio compresso, `iwlwifi` (`x86/scripts/mkfw.sh`): si somigliano, insieme pesano 1,8 MB invece di 14,8. Il kernel li apre e controlla l'impronta di ogni file.
