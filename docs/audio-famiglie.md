# Audio: la mappa di tutte le famiglie

> Ordine di Ivan (22/12/2026): lo stesso lavoro delle GPU per il suono. Questo documento dice quali famiglie esistono, da dove si impara, con che licenza e che cosa è realistico. Motore e driver stanno in [audio.md](audio.md).
> I numeri li genera `tools/audio-catalog.py`: `haudio/src/catalog_gen.rs` (nomi, per il kernel) e [audio-famiglie.tsv](audio-famiglie.tsv) (una riga per famiglia: fonti, righe, licenza, firmware, traguardo, passo).

## 1. In breve

- **58 famiglie, 469 chip Intel HDA e 290 schede PCI**, dal 1981 a oggi, più USB, FireWire, telefoni e schede ARM. HaikuOS ne dice il nome all'avvio e in Informazioni; se manca il driver lo scrive nel registro.
- **Il suono è molto più regolare delle GPU.** Tre standard coprono quasi tutto ciò che si compra: Intel HDA dentro i PC, USB Audio fuori, USB MIDI per gli strumenti. Un driver ciascuno, non uno per modello.
- **Fatto:** Intel HDA e virtio-sound sui PC e su ARM64, AC97, USB Audio 1 e 2, USB MIDI, Mac col T2 ([audio-t2.md](audio-t2.md)) e di prima ([audio-mac.md](audio-mac.md)). Con lo stesso driver HDA vanno i codec Realtek, Conexant, Analog Devices, IDT, VIA e C-Media, perché ogni codec descrive da sé le sue prese.
- **Adesso:** le schede USB su ARM64, Nexus 7.
- **La parte difficile è nei portatili nuovi:** dal 2020 i microfoni e a volte gli altoparlanti passano da un processore audio (Intel, AMD) col firmware firmato, o da amplificatori che vogliono la taratura di fabbrica.
- **Decompilare non serve.** Ogni famiglia con un pubblico vero ha un driver aperto da cui prendere i fatti.

## 2. Che cosa è stato letto

| Albero | Versione | Licenza | Che cosa aggiunge |
|---|---|---|---|
| Linux (ALSA, ASoC, SOF, SoundWire, SLIMbus) | 7.4 | GPL, in parte doppia con BSD | tutto; i telefoni solo qui |
| FreeBSD | ramo principale, dicembre 2026 | BSD | HDA, USB, HDSP, Envy24, Emu10k, AMD ACP, Cirrus |
| OpenBSD | dicembre 2026 | ISC e BSD | HDA (azalia), USB Audio e MIDI, Apple M1 |
| Haiku-OS (il sistema nato da BeOS, non il nostro) | dicembre 2026 | MIT; Echo è LGPL | HDA, USB Audio, Envy24, Emu10k |

Android, Fedora, Valve e Chromium usano questi stessi driver Linux; i telefoni venduti aggiungono i loro, fuori dal kernel ufficiale.

## 3. Regole sul codice

Le stesse delle GPU ([gpu-famiglie.md](gpu-famiglie.md) §3): BSD e MIT si portano citando la fonte, della GPL si prendono solo i fatti, dei driver chiusi si osserva il comportamento e non entra codice decompilato. In più:

- **Firmware delle schede Echo e simili:** la licenza lo lascia distribuire solo dentro progetti GPL. Non entra nel repo: lo mette l'utente.
- **Firmware firmato** (Intel, AMD, Qualcomm): si carica l'originale nella sandbox, non si può cambiare.
- **Altoparlanti:** su un portatile sconosciuto si parte a volume basso. Alcuni reggono meno di quanto l'amplificatore può dare.

## 4. Le famiglie

| Dove | Famiglie | Firmware | Da dove si prende | Traguardo | Passo |
|---|---|---|---|---|---|
| Dentro il PC | Intel HDA con Realtek, Conexant, Analog Devices, IDT, VIA, C-Media | no | FreeBSD, OpenBSD, Haiku-OS | tutto | fatto |
| Dentro il PC | AC97 Intel, SiS, NVIDIA, AMD | no | OpenBSD | tutto | fatto |
| Dentro il PC | HDMI e DisplayPort | no | nouveau, i915 e amdgpu di Linux (MIT) | tutto | NVIDIA 2012-2022, Intel 2012-2023 e AMD 2012-2024 fatti; RTX 40 e RX 9000 2 |
| Dentro il PC | Cirrus CS4206 e CS4208 dei Mac, 2009-2017 | no | FreeBSD, OpenBSD, manuale pubblico; Linux, fatti | tutto | fatto |
| Dentro il PC | Cirrus CS8409 dei Mac 2016-2017, Creative Core3D | no; Creative sì | Linux, fatti | tutto; Creative stereo | 2 |
| Portatili dal 2020 | DSP Intel e AMD, SoundWire, amplificatori intelligenti | firmato o di fabbrica | SOF (doppia licenza), FreeBSD per AMD | altoparlanti e microfoni | microfoni Intel dall'11ª generazione, SoundWire coi chip Realtek e microfoni AMD fatti; Cirrus su SoundWire e SoundWire su AMD 2 |
| Macchine virtuali | virtio-sound; AudioPCI di VMware | no | specifica pubblica; FreeBSD | tutto | virtio-sound fatto, sui PC e su ARM64; AudioPCI 2 |
| Fuori, USB | USB Audio 1 e 2 (il 3 dopo) | no | specifiche pubbliche, FreeBSD, OpenBSD | tutto, multicanale | fatto |
| Fuori, USB | USB MIDI 1 (il 2 dopo) | no | specifiche pubbliche, OpenBSD | tutto | fatto |
| Fuori, USB | Mixer interni di Focusrite Scarlett, RME, Audient, Tascam | no | Linux, fatti | il suono va già con USB Audio; manca il mixer | 3 |
| Fuori, USB | Native Instruments, Line 6, Tascam, Edirol di prima dello standard | a volte | Linux, fatti | suono e MIDI | 3 |
| Senza fili | Cuffie e casse Bluetooth | no | specifiche pubbliche | ascolto, tasti, volume e microfono | fatto |
| Schede PCI | Sound Blaster, Audigy, X-Fi, Xonar, Envy24 (M-Audio), CMI8738 | no | FreeBSD e Haiku-OS, o Linux, fatti | tutto; X-Fi stereo | 3 |
| Da studio | RME, Echo, Digigram, Lynx, AudioScience | spesso | FreeBSD per RME, Linux, fatti | tutto | 3 |
| Da studio | FireWire (MOTU, Fireface, DICE, BridgeCo) | a volte | Linux, fatti | tutto; serve prima il FireWire | 4 |
| Apple | MacBook col T2 (2018-2020) | già nel T2 | trasporto già nostro, audio Linux, fatti | tutto | **1** |
| Apple | M1 e M2 | no | OpenBSD, Linux, fatti | stereo | 3 |
| Apple | da M3 in poi | ignoto | niente | nome | |
| Telefoni e ARM | Qualcomm, MediaTek, Samsung | firmato o chiuso | Linux, fatti | altoparlante, cuffie, microfono | 3 |
| Telefoni e ARM | Qualcomm fino al 2014 (Nexus 4, 5, 7) | firmato | solo il kernel Android, fatti | altoparlante, cuffie, microfono | **1**, incerto |
| Telefoni e ARM | Raspberry Pi, Rockchip, Allwinner, NXP, Amlogic, TI, Tegra | no | Linux, fatti; Amlogic doppia licenza | tutto o stereo | 3 |
| Vecchie | ISA (Sound Blaster, GUS, AdLib), Yamaha, ESS, Aureal, SGI, Sun | no | dove c'è FreeBSD e OpenBSD | stereo | 4 |
| Console | Game Boy Advance, Nintendo 64, Dreamcast | no | documenti pubblici | stereo | 3 |

Passi: 1 adesso, 2 il resto dei PC comuni, 3 esterne particolari, da studio e ARM, 4 storiche.

## 5. Le macchine di Ivan

| Macchina | Audio | Che cosa aspettarsi |
|---|---|---|
| Macchina virtuale | HDA, AC97, virtio-sound | Va. |
| Desktop Intel i5 | Intel HDA, quasi di certo Realtek; HDMI della GTX 1060 | Il driver è pronto, da provare, anche per il monitor in HDMI o DisplayPort. |
| MacBook Pro 13" 2013 | Intel HDA, Cirrus CS4206 o CS4208 | Il driver è pronto, da provare: altoparlanti, cuffie, ottica, microfoni ([audio-mac.md](audio-mac.md)). |
| MacBook Pro 16" 2019 | dietro il chip T2; i monitor dalla Radeon Pro | Il driver è pronto, da provare: cuffie, altoparlanti col loro filtro, microfoni ([audio-t2.md](audio-t2.md)), e i monitor collegati prima di accendere. |
| Nexus 7 2013 | processore audio Qualcomm Q6, codec WCD9310 su SLIMbus | Difficile: Linux ufficiale non ha questo codec, e il firmware del Q6 è firmato e sta sul tablet. Intanto suona da una cuffia o DAC USB. |

## 6. Che cosa hanno in comune

Ogni scheda, dalla Sound Blaster al telefono, è un anello di fotogrammi e una posizione che avanza. È tutto ciò che il contratto `Card` chiede. Cambia solo chi sposta i campioni:

| Famiglia | Chi muove i campioni | Dove si legge la posizione |
|---|---|---|
| HDA, AC97, schede PCI | la scheda, dalla RAM | registro, o contatore scritto in RAM |
| USB | il controller USB, un pacchetto ogni 125 µs o 1 ms | pacchetti consegnati; la scheda dice quanti ne vuole |
| FireWire | il controller, un pacchetto ogni 125 µs | l'ora scritta nei pacchetti |
| DSP Intel, AMD, Qualcomm | un firmware | messaggi, o memoria condivisa |
| virtio-sound | il PC che ospita | pezzi restituiti |
| Telefoni, schede ARM | il DMA del chip verso una linea I2S | registro del DMA |

## 7. Rifare il catalogo

`python3 -I tools/audio-catalog.py . linux=<albero> [freebsd=<albero>] [openbsd=<albero>] [haiku=<albero>]`: sette secondi, bastano alberi parziali. Prove: `cargo test --manifest-path haudio/Cargo.toml` e `x86/scripts/test-audio.sh`.
