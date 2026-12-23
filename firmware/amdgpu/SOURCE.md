# Firmware delle GPU AMD, RDNA 1 e 2

- Di AMD, chiusi e firmati: li controlla e li avvia il processore di sicurezza della scheda. Qui non si guardano dentro, tranne le intestazioni descritte nei sorgenti aperti di Linux (`amdgpu_ucode.h`, MIT).
- Origine: linux-firmware (https://gitlab.com/kernel-firmware/linux-firmware), commit `69bc1ab24120d05e10f9a223f7ef49a517d0cbf1`, cartella `amdgpu/`, file non modificati. Scaricati il 22 e il 23/12/2026.
- Licenza: `LICENSE.amdgpu`. Si possono ridistribuire in forma binaria, con questo testo accanto; vietato decompilarli.
- Un archivio per famiglia, coi soli file che servono al calcolo; dentro, `famiglia_pezzo.bin`. `mec2` manca perché è uguale a `mec`.

| Archivio | Pezzi | Come si chiamano in linux-firmware |
|---|---|---|
| `navi10`, `navi12`, `navi14` | `sos smc sdma sdma1 ce pfp me mec rlc`; per Navi 14 anche quelli delle schede da lavoro (`ce_wks pfp_wks me_wks mec_wks`) | uguale |
| `navi21` | `sos smc sdma ce pfp me mec rlc` | `sienna_cichlid_*` |
| `navi22` | gli stessi | `navy_flounder_*` |
| `navi23` | gli stessi | `dimgrey_cavefish_*` |
| `navi24` | gli stessi | `beige_goby_*` |
| `vangogh` | `toc sdma ce pfp me mec rlc` | `vangogh_*` |
| `rembrandt` | gli stessi | `yellow_carp_*` |
| `raphael` | gli stessi | `psp_13_0_5_toc`, `sdma_5_2_6`, `gc_10_3_6_*` |
| `mendocino` | gli stessi | `psp_13_0_8_toc`, `sdma_5_2_7`, `gc_10_3_7_*` |

- Rifare un archivio, coi file già rinominati e nello stesso ordine: `tar --format=ustar --owner=0 --group=0 --numeric-owner --mtime=@0 --mode=0644 -cf - $(tar tzf vecchio.tar.gz) | gzip -9n > navi21.tar.gz`.
- Misure e impronte (BLAKE2s-256) stanno in `x86/kernel/src/fwbox.rs`; le confronta la prova `firmware_veri` di `gpudrv/tests/amd.rs`.
