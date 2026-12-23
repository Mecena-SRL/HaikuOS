# Firmware delle Wi-Fi Intel AX200, AX201 e AX210

Firmware chiuso di Intel, API 77 (in `WHENCE` versione 74.3cda2a2c.0, per la AX210 74.f92b5fed.0), non modificato. Va nella sandbox firmware (`docs/firmware-sandbox.md`): la CPU non lo esegue, lo carica la scheda.

- Origine: linux-firmware, https://gitlab.com/kernel-firmware/linux-firmware, cartella `intel/iwlwifi/`, ramo `main`. Scaricato il 22/12/2026.
- Licenza: `LICENCE.iwlwifi-firmware` (nel sorgente `LICENSES/LICENCE.iwlwifi-firmware`). Permette di ridistribuire i file binari non modificati con l'avviso accanto; vieta di decompilarli.

| File | Scheda | Byte | SHA-256 | BLAKE2s-256 (`x86/kernel/src/fwbox.rs`) |
|---|---|---|---|---|
| `iwlwifi-cc-a0-77.ucode` | AX200 | 1368100 | `19db22bb74427b2be3490ea3dcd19f1a4f1821233c9bfdec822be5a10cf8d335` | `adecf9ded0175a8a91ac3172db167059f8cac0e483fe1df150cfd4bdeac7cfdc` |
| `iwlwifi-QuZ-a0-hr-b0-77.ucode` | AX201 con MAC QuZ | 1406720 | `8f1b9bb98739a402d8414b7855b2c42256550ede329d06947d0f431f538dde77` | `536d8a81924b9079a9fdf645e5c1313b3e4b6ee63e20be3328ba2a729f20ad85` |
| `iwlwifi-ty-a0-gf-a0-77.ucode` | AX210 | 1594276 | `fd8977dbfacfe50b8a6601479aa9ffd21d01e274e4a9efd13935dd9d667fd45b` | `d34502535929b09e568f251bbea5fbb032defa79794970db12f42a69df9cab5e` |
| `iwlwifi-ty-a0-gf-a0.pnvm` | AX210, dati della radio | 55020 | `1d9aaf7c2d5bae0cf974a2297164b220473e631bee5aca3453cc2a6959743799` | `73c6a20771c0b8f5026a9d491ef336f7e305316a45b945bd926d3d553567b3b2` |

Le AX201 con MAC Qu vogliono `iwlwifi-Qu-b0-hr-b0-77.ucode` o `iwlwifi-Qu-c0-hr-b0-77.ucode`: esistono in linux-firmware ma non sono qui, per non gonfiare la ISO (il modulo firmware ha 8 MB in tutto). Su quelle macchine il driver riconosce la scheda e scrive quale file manca.
