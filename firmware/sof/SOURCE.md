# Firmware del processore audio dei portatili Intel

- Sound Open Firmware (https://www.sofproject.org), compilato e firmato da Intel: gira nel processore audio, mai sulla CPU. Il codice è aperto, ma quasi tutti i portatili accettano solo la copia firmata.
- Origine: pacchetto `firmware-sof-signed` 2025.12.2-1 di Ubuntu (SHA-256 `a3b497ddf20a9dbac0a774df027a12e3cf196da53b9f933edde06f877efa1613`), cartelle `intel/sof-ipc4/*/intel-signed` e, per `cavs18` e `cavs20`, `intel/sof/intel-signed`; file non modificati. Scaricato il 28/12/2026.
- Licenza accanto, `LICENCE.sof`: la parte di Intel del file `copyright` del pacchetto (BSD-3-Clause, MIT e simili, più una licenza di brevetto limitata al programma). Permette di ridistribuirlo col suo testo.
- Un archivio per generazione. Di file uguali con nomi diversi ce n'è uno solo: quale serve a ogni computer lo sa `chip` in `haudio/src/sof.rs`.

| Archivio | File | Portatili |
|---|---|---|
| `cavs18` | `sof-cnl` | Core di 8ª, 9ª e 10ª generazione: Whiskey, Coffee e Comet Lake |
| `cavs20` | `sof-icl`, `sof-jsl` | Core di 10ª Ice Lake; Pentium e Celeron Jasper Lake |
| `cavs25` | `sof-tgl`, `sof-tgl-h`, `sof-adl`, `sof-adl-n`, `sof-adl-s` | Core dall'11ª alla 14ª generazione, serie N |
| `ace1` | `sof-mtl`, `sof-arl-s` | Core Ultra serie 1, e 200 H, U, S, HX |
| `ace2` | `sof-lnl` | Core Ultra 200 V |
| `ace3` | `sof-ptl`, `sof-wcl` | Core Ultra serie 3 |

- `cavs18` e `cavs20` parlano un'altra lingua (IPC3, `haudio/src/ipc3.rs`). Fuori: Gemini Lake e Apollo Lake (`sof-apl`), che quasi solo i Chromebook accettano.
- Rifare un archivio, dalla cartella coi suoi file: `tar --format=ustar --owner=0 --group=0 --numeric-owner --mtime=@0 --mode=0644 --sort=name -cf - * | xz --format=lzma --lzma1=preset=9e,lc=0,lp=2,pb=2 > NOME.tar.lzma`.
- Misure e impronte (BLAKE2s-256) stanno in `x86/kernel/src/fwbox.rs`; le confronta la prova `i_firmware_di_intel` di `haudio/src/sof.rs`, che apre gli archivi come il kernel.
