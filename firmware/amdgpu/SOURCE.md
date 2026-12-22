# Firmware delle schede AMD Navi 10, 12 e 14

- Di AMD, chiusi e firmati: li controlla e li avvia il processore di sicurezza della scheda. Qui non si guardano dentro, tranne le intestazioni descritte nei sorgenti aperti di Linux (`amdgpu_ucode.h`, MIT).
- Origine: linux-firmware (https://gitlab.com/kernel-firmware/linux-firmware), commit `69bc1ab24120d05e10f9a223f7ef49a517d0cbf1`, cartella `amdgpu/`, file non modificati. Scaricati il 22/12/2026.
- Licenza: `LICENSE.amdgpu`. Si possono ridistribuire in forma binaria, con questo testo accanto; vietato decompilarli.
- Un archivio per famiglia, coi soli file che servono al calcolo: `sos smc sdma sdma1 ce pfp me mec rlc`, e per Navi 14 anche quelli delle schede da lavoro (`ce_wks pfp_wks me_wks mec_wks`). `mec2` manca perché è uguale a `mec`.
- Rifare un archivio: `tar --format=ustar --owner=0 --group=0 --numeric-owner --sort=name --mtime=@0 --mode=0644 -cf - navi14_{sos,smc,sdma,sdma1,ce,pfp,me,mec,rlc,ce_wks,pfp_wks,me_wks,mec_wks}.bin | gzip -9n > navi14.tar.gz`.
- Misure e impronte (BLAKE2s-256) stanno in `x86/kernel/src/fwbox.rs`; le confronta la prova `firmware_veri` di `gpudrv/tests/amd.rs`.
