# Firmware delle GPU NVIDIA

- Di NVIDIA, chiusi e firmati: li controlla e li avvia la scheda. Qui non si guardano dentro, tranne le intestazioni descritte nei sorgenti aperti di Linux (`nvkm/nvfw`, MIT).
- Origine: linux-firmware (https://gitlab.com/kernel-firmware/linux-firmware), commit `69bc1ab24120d05e10f9a223f7ef49a517d0cbf1`, cartella `nvidia/`, file non modificati. Scaricati dal 22 al 28/12/2026.
- Licenza: `LICENCE.nvidia`. Si possono ridistribuire insieme a un sistema con licenza libera, con questo testo accanto; vietato decompilarli.
- Un archivio per generazione, coi soli file che servono al calcolo. Dentro, una cartella per chip, intera: molti file sono uguali da un chip all'altro (in linux-firmware collegamenti, righe `Link:` di `WHENCE`) e compressi insieme non pesano.

| Archivio | Chip | File di ognuno |
|---|---|---|
| `gm` | `gm200 gm204 gm206` | `acr/{bl,ucode_load,ucode_unload}`, il motore di calcolo |
| `gp` | `gp102 gp104 gp106 gp107 gp108` | `acr/{bl,ucode_load}`, `nvdec/scrubber`, `sec2/{desc,image,sig}` (la versione `-1`, che per `gp108` è l'unica), il motore di calcolo |
| `tu` | `tu102 tu104 tu106 tu116 tu117` | `acr/{bl,ucode_ahesasc,ucode_asb}`, `nvdec/scrubber`, `sec2/{desc,image,sig}`, il motore di calcolo e `gr/sw_veid_bundle_init` |
| `ga` | `ga102 ga103 ga104 ga106 ga107` | `acr/{ucode_ahesasc,ucode_asb}`, `nvdec/scrubber`, `sec2/{desc,image,sig,hs_bl_sig}`, `gr/{fecs,gpccs}_{bl,sig}`, `gr/NET_img` |

Motore di calcolo: `gr/{fecs,gpccs}_{bl,inst,data,sig}`, `gr/sw_{nonctx,ctx,bundle_init,method_init}`. Nelle Ampere `gr/NET_img` tiene i programmi, i dati e gli elenchi, ognuno col suo numero.

- Rifare un archivio, dalla cartella che contiene quelle dei chip: `tar --format=ustar --owner=0 --group=0 --numeric-owner --mtime=@0 --mode=0644 --sort=name -cf - gp*/*/*.bin | xz --format=lzma --lzma1=preset=9e,lc=0,lp=0,pb=0 > gp.tar.lzma`.
- Misure e impronte (BLAKE2s-256) stanno in `x86/kernel/src/fwbox.rs`; le confronta `gpudrv/tests/firmware`, che apre gli archivi come il kernel.
