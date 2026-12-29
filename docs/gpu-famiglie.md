# GPU: la mappa di tutte le famiglie

> Ordine di Ivan (21/12/2026): studiare i kernel di oggi, tirarne fuori ciò che governa ogni tipo di GPU e riscriverlo per HaikuOS. Questo documento dice quali famiglie esistono, da dove si impara, con che licenza e che cosa è realistico. Il contratto dei driver sta in [gpu-driver.md](gpu-driver.md).
> I numeri li genera `tools/gpu-catalog.py`: `gpudrv/src/catalog_gen.rs` (modelli, per il kernel) e [gpu-famiglie.tsv](gpu-famiglie.tsv) (una riga per famiglia: fonte, righe, licenza, firmware, traguardo).

## 1. In breve

- **85 famiglie, 1659 modelli PCI**, più le GPU dei telefoni e delle schede ARM, dal 1994 a oggi. HaikuOS le riconosce già tutte all'avvio, anche più di una insieme; per una scheda nuova di una marca nota dice almeno la famiglia.
- **Traguardo «tutto»** (schermo, copie, calcolo, grafica) per 49 famiglie: Intel, AMD, NVIDIA, Adreno, Mali, PowerVR, Apple M1 e M2, Raspberry Pi, Vivante, macchine virtuali.
- **Traguardo «schermo»** (schermo, copie, riempimenti) per 31: schede vecchie che non sanno calcolare, schede dei server, alcune cinesi.
- **Solo il nome** per 5: Moore Threads, Lisuan e simili, Huawei Maleoon, Samsung Xclipse, Apple da M3 in poi. Non esistono né documenti né driver aperti: resta lo schermo preparato dal firmware d'avvio.
- **Decompilare quasi mai serve.** Per tutte le famiglie «tutto» qualcuno ha già pubblicato registri e istruzioni con licenza MIT, quasi sempre in Mesa. Partire da lì è più veloce, più sicuro e legale.

## 2. Che cosa è stato letto

| Albero | Versione | Che cosa aggiunge |
|---|---|---|
| Linux ufficiale (anche Fedora: stessi driver) | 7.4 | quasi tutto |
| Valve (SteamOS) | 7.3 | nessuna famiglia in più |
| Android | 17, kernel 6.18 | nomi in più nel device tree; i driver veri dei telefoni sono fuori dal kernel |
| Xiaomi e altri telefoni Qualcomm | rami pubblici | KGSL, il driver Qualcomm GPL della Adreno |
| Asahi (Apple Silicon) | 7.3.9 | GPU e schermo di M1 e M2 |
| Deepin, openEuler, OpenHarmony | 7.3 e 6.6, 6.6, 5.10 | Glenfly, Jingjia, Phytium, Engiant, Silicon Motion, schede molto vecchie |
| Mesa | ramo principale, 21/12/2026 | compilatori e registri di quasi tutte le famiglie |
| NVIDIA `open-gpu-kernel-modules`, `open-gpu-doc` | dicembre 2026 | classi e registri ufficiali, MIT |
| Apple IOGraphics, WhateverGreen | pubblici | come macOS parla con le schede (solo fatti) |
| OpenBSD, Haiku-OS | dicembre 2026 | gli stessi driver Linux portati altrove, e driver 2D con licenza MIT |
| Elenco pubblico `pci.ids` | 20/12/2026 | nomi delle schede AMD più nuove e delle marche cinesi |

Kernel di Chromium OS: su GitHub non c'è una copia ufficiale, e il sito di Google che lo ospita non è raggiungibile da qui. Per le GPU usa gli stessi driver di Linux.

## 3. Regole sul codice

1. HaikuOS è MIT o Apache 2.0. **MIT e BSD** si possono portare in Rust citando la fonte, guardando la licenza file per file.
2. **GPL**: si prendono i fatti (numeri dei registri, ordine dei passi), il codice si riscrive da zero. Colonna «Fatti» nel catalogo.
3. **Driver chiusi**: si può osservare come parlano con la scheda e scrivere codice nostro da note nostre. Codice decompilato, o tradotto da codice decompilato, nel repo non entra. Niente materiale trapelato, niente firme aggirate.
4. **Firmware chiuso originale**: permesso da Ivan, sempre nella sandbox ([firmware-sandbox.md](firmware-sandbox.md)), con impronta e licenza.

## 4. Le famiglie

| Marca | Famiglie | Firmware | Da dove si prende | Traguardo | Dove si prova |
|---|---|---|---|---|---|
| Macchine virtuali | virtio-gpu, VMware, QXL, VirtualBox, Bochs, Hyper-V | no | Linux e Mesa, MIT; Bochs e Hyper-V fatti | tutto (virtio, VMware), schermo | QEMU |
| Intel | Gen4 → Gen12 (2006-2024) | non serve | i915 e Mesa, MIT; manuali pubblici | tutto | MacBook di Ivan (Gen9) |
| Intel | Arc, Core Ultra, Xe2, Xe3 (2022 → oggi) | GuC chiuso; Arc A e Core Ultra fino ad Arrow Lake ne fanno a meno | xe e Mesa, MIT | tutto | nessuna macchina |
| Intel | i740 → Gen3 (1998-2010) | no | i915 MIT, i810 fatti | schermo | nessuna macchina |
| AMD | GCN 1 → RDNA 4, CDNA (2012 → oggi) | chiuso, firmato da Vega in poi | amdgpu e Mesa, MIT; manuali pubblici | tutto | MacBook di Ivan (Navi 14) |
| AMD/ATI | TeraScale (2007-2012) | chiuso, senza firma | radeon e Mesa, MIT | tutto | nessuna macchina |
| ATI | Mach64, Rage 128, R100 → R500 (1994-2007) | non serve per il 2D | radeon MIT, il resto fatti | schermo | QEMU (Rage 128, RV100) |
| NVIDIA | Tesla (2006-2010) | non serve | nouveau, MIT | tutto | nessuna macchina |
| NVIDIA | Fermi, Kepler, Maxwell 1 (2010-2014) | esiste libero (nouveau) | nouveau, MIT | tutto | nessuna macchina |
| NVIDIA | Maxwell 2 → Blackwell (2014 → oggi) | firmato; da Turing il GSP fa quasi tutto | nouveau, NVK e moduli aperti NVIDIA, MIT | tutto | desktop di Ivan (Pascal) |
| NVIDIA | Riva → GeForce 7, Tegra 2-4 (1997-2013) | no | nouveau MIT, il resto fatti | schermo | nessuna macchina |
| Qualcomm | Adreno 200 → 800 (2008 → oggi) | chiuso, firmato da Adreno 5xx | Mesa (freedreno) MIT; msm GPL, solo fatti | tutto | Nexus 7 di Ivan (Adreno 320) |
| ARM | Mali T, G31 → G78 (2012-2022) | non serve | Mesa (panfrost) MIT; kernel GPL, solo fatti | tutto | nessuna macchina |
| ARM | Mali G310 → G1 (2021 → oggi) | CSF chiuso | panthor e tyr doppia licenza, Mesa MIT | tutto | nessuna macchina |
| ARM | Mali 300-470 (2008-2016) | non serve | lima, doppia licenza, e Mesa MIT | schermo (non calcola con gli interi) | nessuna macchina |
| Imagination | PowerVR Rogue, A, B (2014 → oggi) | chiuso | kernel doppia licenza, Mesa MIT | tutto | nessuna macchina |
| Apple | M1, M2 (2020-2023) | già nella macchina | Asahi doppia licenza, Mesa MIT | tutto | nessuna macchina |
| Broadcom | Raspberry Pi 0-5 | no | Mesa MIT; kernel GPL, solo fatti | tutto | nessuna macchina |
| VeriSilicon | Vivante GC (NXP e altri) | no | Mesa MIT; kernel GPL, solo fatti | tutto | nessuna macchina |
| Cinesi | Glenfly Arise, Jingjia JM, Loongson, Phytium | Jingjia chiuso | Arise MIT, gli altri fatti | schermo (istruzioni segrete) | nessuna macchina |
| Senza fonti | Moore Threads, Lisuan, Sietium, Innosilicon, Maleoon, Xclipse, Apple M3+ | chiuso | niente | nome | |
| Server e vecchie PCI | ASPEED, Matrox, S3, SiS, VIA, 3dfx, Trident, Cirrus… | no | quasi sempre fatti | schermo | QEMU (Cirrus) |

Le CPU MediaTek usano Mali o PowerVR, quelle Rockchip e Allwinner Mali, le Exynos fino alla 2100 Mali: nessun driver a parte.

## 5. Che cosa hanno in comune

Ogni GPU moderna è fatta degli stessi pezzi. Un driver nostro è una traduzione di questi pezzi nel contratto comune.

| Famiglia | Memoria | Coda dei comandi | Istruzioni |
|---|---|---|---|
| Intel Gen7 | una tabella sola, 2 GB, in comune con lo schermo | anello nei registri | EU, 128 bit, da 8 a 16 fili |
| Intel Gen8+ | tabelle a 4 livelli, 48 bit; una tabella globale per lo schermo | anello più «execlist»; motori disegno, copia, video | EU, 128 bit, da 8 a 32 fili |
| AMD GCN, RDNA | tabelle a 4 livelli, 48 bit | anelli PM4 (disegno, calcolo) e SDMA (copie), campanello | registri scalari e vettoriali, 64 o 32 fili |
| NVIDIA Fermi+ | tabelle da 2 a 5 livelli | canali con lista di comandi, semafori; motori GR, CE, video | SM50…: 64 bit fino a Pascal, 128 da Volta |
| Adreno | da a3xx dietro l'IOMMU del telefono | anello PM4 | ir3, 64 bit |
| Mali fino a G78 | tabelle proprie, 4 livelli | catene di lavori in memoria, tre sportelli | Midgard, Bifrost, Valhall |
| Mali da G310, PowerVR, Apple | tabelle proprie | code in memoria lette da un firmware | Valhall, USC, AGX |
| virtio-gpu | RAM della macchina, a pezzi | code virtio | TGSI, tradotto dal PC che ospita |

## 6. Ordine di lavoro

1. virtio-gpu sul contratto comune, provata in QEMU.
2. Il carico diviso tra più schede nel monolite, provato con schede diverse nella stessa macchina virtuale.
3. Le macchine di Ivan: Intel Gen9 e AMD Navi 14 (MacBook), NVIDIA Pascal (desktop), Adreno 320 (Nexus 7).
4. Le altre famiglie «tutto», cominciando da chi non chiede firmware; poi quelle «schermo», partendo da ciò che QEMU sa imitare.

Un driver mai acceso sulla scheda vera resta segnato **mai su scheda vera** in [gpu-driver.md](gpu-driver.md) §4, anche se tutte le prove passano.

## 7. Driver proprietari in sandbox

Ivan vuole poter installare anche i driver originali di Linux e Windows, chiusi in sandbox. Serve prima la compatibilità con quei sistemi (`docs/compat-layer.md`). Il contratto è già pronto: per il monolite un driver proprietario sarà un'altra scheda `Gpu`, fuori dal kernel, con la sua quota e dietro l'IOMMU.

## 8. Rifare il catalogo

`python3 -I tools/gpu-catalog.py . linux=<albero> mesa=<albero> [altro=<albero> ...] [pciids=<pci.ids>]`: circa quattro secondi, bastano alberi parziali. Prova: `cargo test --manifest-path gpudrv/Cargo.toml` e `x86/scripts/test-gpu-catalog.sh` (sette schede in una macchina virtuale).
