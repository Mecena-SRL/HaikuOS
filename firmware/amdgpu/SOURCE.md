# Firmware delle GPU AMD, dalla prima GCN alle RDNA 2

- Di AMD, chiusi e firmati: li controlla e li avvia il processore di sicurezza della scheda; prima delle Vega, chi governa la corrente; prima della terza GCN li scrive il driver nella scheda. Qui non si guardano dentro, tranne le intestazioni descritte nei sorgenti aperti di Linux (`amdgpu_ucode.h`, MIT).
- Origine: linux-firmware (https://gitlab.com/kernel-firmware/linux-firmware), commit `69bc1ab24120d05e10f9a223f7ef49a517d0cbf1`, cartella `amdgpu/`, file non modificati. Scaricati dal 22 al 27/12/2026.
- Licenza: `LICENSE.amdgpu`. Si possono ridistribuire in forma binaria, con questo testo accanto; vietato decompilarli.
- Un archivio per generazione, coi soli file che servono al calcolo: compressi insieme pesano la metà, perché le schede sorelle si somigliano. Dentro, `generazione/famiglia_pezzo.bin`. `mec2` c'è solo per `kaveri`: altrove è uguale a `mec`, o Linux non lo carica.

| Archivio | Famiglia | Pezzi | Come si chiamano in linux-firmware |
|---|---|---|---|
| `rdna1` | `navi10`, `navi12`, `navi14` | `sos smc sdma sdma1 ce pfp me mec rlc`; per Navi 14 anche quelli delle schede da lavoro (`ce_wks pfp_wks me_wks mec_wks`) | uguale |
| `rdna2` | `navi21` | `sos smc sdma ce pfp me mec rlc` | `sienna_cichlid_*` |
| | `navi22`, `navi23`, `navi24` | gli stessi | `navy_flounder_*`, `dimgrey_cavefish_*`, `beige_goby_*` |
| | `vangogh`, `rembrandt` | `toc sdma ce pfp me mec rlc` | `vangogh_*`, `yellow_carp_*` |
| | `raphael` | gli stessi | `psp_13_0_5_toc`, `sdma_5_2_6`, `gc_10_3_6_*` |
| | `mendocino` | gli stessi | `psp_13_0_8_toc`, `sdma_5_2_7`, `gc_10_3_7_*` |
| `gcn1` | `tahiti`, `pitcairn`, `verde`, `oland`, `hainan` | `pfp me ce rlc` | uguale |
| `gcn2` | `bonaire`, `hawaii`, `kabini`, `mullins` | `mec rlc` | uguale |
| | `kaveri` | `mec mec2 rlc` | uguale |
| `gcn3` | `topaz`, `tonga`, `fiji`, `vegam` | `smc rlc ce pfp me mec sdma sdma1` | uguale |
| | `polaris10`, `polaris11`, `polaris12` | gli stessi | uguale, ma `ce pfp me mec` sono i file che finiscono per `_2` |
| | `topaz`, `tonga`, `polaris*` | `smc` di certe revisioni: `smc_k`, `smc_k2`, `smc_sk` | `*_k_smc`, `*_k2_smc`, `*_smc_sk` |
| `vega` | `vega10`, `vega12`, `vega20` | `sos mec rlc` | uguale |
| | `raven2`, `renoir` | `mec rlc` | uguale (`renoir` vale anche per `green_sardine`) |
| | `raven` | `mec rlc rlc_kicker` | uguale, e `raven_kicker_rlc` |
| | `picasso` | `mec rlc rlc_am4` | uguale (`mec` è quello di `raven`) |

- Rifare un archivio, da una cartella coi file già rinominati: `tar --format=ustar --owner=0 --group=0 --numeric-owner --mtime=@0 --mode=0644 --sort=name -cf - vega/*.bin | xz --format=lzma --lzma1=preset=9e,lc=0,lp=2,pb=2 > vega.tar.lzma`.
- Misure e impronte (BLAKE2s-256) stanno in `x86/kernel/src/fwbox.rs`; le confronta la prova `firmware_veri` di `gpudrv/tests/amd.rs`, che apre gli archivi come il kernel.
