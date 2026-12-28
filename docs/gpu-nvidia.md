# GPU NVIDIA, Maxwell 2 e Pascal

> Dal 2014 al 2018: GeForce GTX 900 e GTX 10, fra cui la GTX 1060 di Ivan (chip GP106). Le istruzioni sono le stesse per tutte. Contratto: [gpu-driver.md](gpu-driver.md). Mappa: [gpu-famiglie.md](gpu-famiglie.md).

## 1. A che punto siamo

| Pezzo | Per quali schede | Stato |
|---|---|---|
| Traduttore dei nostri programmi (`hgpu/src/nv.rs`) | Maxwell 2 e Pascal (SM 5.2-6.2) | fatto, provato in un simulatore |
| Driver (`gpudrv/src/nvidia.rs`) | Pascal: GT 1030 (GP108), GTX 1050 (GP107), 1060 (GP106), 1070 e 1080 (GP104), 1080 Ti (GP102), e le Titan X, Quadro P e MX con gli stessi chip | fatto, provato su una scheda finta |
| Lo stesso driver | Maxwell 2: GTX 950 e 960 (GM206), 970 e 980 (GM204), 980 Ti e Titan X (GM200), e le Quadro M e le schede dei portatili con gli stessi chip | fatto, provato su una scheda finta |
| Driver | il Pascal dei server (GP100), le schede prima del 2014 e dopo il 2018 | da fare |

**Mai provato su una scheda vera.**

**Un limite che resta: la frequenza.** La scheda la cambia solo con un programma firmato che NVIDIA non ha mai pubblicato, e la firma non si aggira. Resta quella dell'avvio, scelta dalla scheda stessa: quanto è più lenta del massimo lo dirà la prima misura. Vale anche per il driver libero di Linux.

## 2. Il traduttore

Un programma della nostra lingua ([gpu-api.md](gpu-api.md)) diventa istruzioni della scheda.

- **Attese.** La scheda non controlla se un dato è pronto: ogni istruzione porta scritto quanto aspettare. Sono 6 cicli per un calcolo semplice, 13 per una condizione, una di sei barriere per ciò che ha un tempo suo (memoria, moltiplicazioni intere, funzioni).
- **Confini.** I limiti dei buffer li controlla il programma stesso: fuori legge zero e non scrive.
- **Memoria del blocco** azzerata prima di usarla: la scheda ci lascia i dati di chi c'era prima.
- **Argomenti** nel buffer costante 0: primo filo, primo blocco, parametri, numero dei fili, poi tre parole per ogni buffer (`buffer`). `Kernel::launch` scrive il descrittore del lancio (QMD 2.1, 1.7 per Maxwell).
- **Precisione.** Gli interi sono esatti, divisioni comprese. La divisione tra float sbaglia al più l'ultimo bit, in meno di un caso su cento anche tra i numeri più difficili.

Prove (`hgpu/tests/sm50.rs`): il simulatore `hgpu/tests/warp` esegue il codice macchina e si ferma se un'istruzione parte prima che un dato sia pronto, se un accesso esce dai limiti o se un bit non ha un significato. 400 programmi a caso danno gli stessi risultati dell'interprete (`SEMI=20000` ne prova di più). 256 forme di istruzione si leggono allo stesso modo nelle tavole di envytools. Di 116 guasti messi apposta le prove vedono tutti quelli che cambiano un risultato.

## 3. Il driver (`gpudrv/src/nvidia.rs`)

Registri, memoria e orologio glieli dà il kernel (`Regs`, `Host`). Nel kernel `x86/kernel/src/nvgpu.rs` fa solo PCI, registri e firmware. Ciò che è uguale per ogni scheda vera sta in `gpudrv/src/board.rs`.

| Parte | File | Come |
|---|---|---|
| Firmware | `nvidia/falcon.rs` | un piccolo processore della scheda (SEC2, nei Maxwell il PMU) controlla le firme, li chiude in un pezzo di memoria che nessuno può più riscrivere, e carica i due che servono al motore di calcolo |
| Ventola | `nvidia/rom.rs` | solo Maxwell: legge dalla ROM della scheda il programma che la comanda |
| Suono dei monitor | `nvidia/sound.rs` | da Kepler a Pascal, anche le schede che non calcolano; HDMI e DisplayPort accesi dal firmware ([audio.md](audio.md), «Monitor e TV») |
| Memoria | `nvidia/pages.rs` | tabelle a 4 livelli (2 nei Maxwell) nella memoria della scheda: da 4 GB la RAM, da 16 GB la memoria della scheda |
| Accensione, motore, coda | `nvidia/chip.rs`, crate `nvgr` | registri di fabbrica dagli elenchi di NVIDIA, unità spente lette dalla scheda, lo stato da cui parte un programma |
| Comandi | `nvidia.rs` | una coda di calcolo, 8 invii in volo; niente interruzioni: la scheda scrive in RAM il numero dell'ultimo finito |

- **Prima guardare, poi toccare.** Nome, memoria libera, firmware, elenco dei motori: se qualcosa non torna il driver rinuncia senza aver scritto niente, e resta lo schermo del firmware.
- **Otto chip, un driver.** Da uno all'altro cambiano quali firmware servono (`CHIPS`) e le misure del motore (`nvgr::topo::Chip`). GP107 e GP108, prima di ricevere i programmi firmati, vogliono il motore spento per 50 ms, se no poi può non rispondere: lo dice Linux.
- **Maxwell e la ventola.** Il PMU, che all'accensione comanda la ventola, è anche l'unico che sa controllare le firme. Il driver lo prende in prestito, ogni volta che il motore parte, e subito dopo gli rimette il suo programma, letto dalla ROM (Linux non lo fa). Se nella ROM non lo trova, la ventola resta com'è e una riga `[nvidia]` lo dice.
- **Maxwell e la memoria.** La scheda la dice a pezzi. Si usa solo quella che tutte le cache servono alla pari: in una GTX 970, 3,5 GB su 4.
- **Schermo.** Resta quello acceso dal firmware del computer: la scheda ci copia dentro il rettangolo cambiato.
- **Memoria della scheda.** Il driver sta nel pezzo libero più grande: lascia stare lo schermo, i primi 256 KB, l'ultimo MB e ciò che le uscite video dicono di usare. Per sé tiene 38 MB. Ne mostra 16 GB, 12 in un Maxwell: di una scheda che ne ha 24 il resto non si usa.
- **Confini fra programmi.** Tabelle, firmware e coda non li vede nessun programma. Lo stato del motore lo tocca solo il motore. I programmi si possono solo leggere ed eseguire.
- **Un programma che non finisce** entro 5 secondi si butta via e il motore riparte: gli altri lavori si rifanno. Dopo tre volte di fila il driver spegne motore e tabelle: la scheda non arriva più alla RAM.
- **Funziona?** «Informazioni» dice sotto il nome della scheda quanti miliardi di operazioni fa al secondo. Se non lo dice, calcola solo il processore.
- **Guai all'avvio.** Le righe `[nvidia]` restano sullo schermo 10 secondi, da fotografare. Nel menu di avvio «HaikuOS (grafica di base)» parte senza toccare le schede vere.

Da fare, dopo la prima prova su una scheda vera: copie col motore a parte, modi video, cambio di pagina senza strappi.

Da verificare sulla scheda:

- che il firmware del computer lasci la finestra sulla memoria com'è all'accensione, e non usi altra memoria oltre a quella detta sopra;
- la frequenza dell'avvio, quindi la velocità;
- in un Maxwell, che la ventola riprenda a girare come prima;
- radice, reciproco, seno e gli altri conti che il simulatore fa come il processore.

## 4. Prove del driver (`gpudrv/tests/nvidia.rs`)

QEMU non imita nessuna GPU NVIDIA: il banco è una scheda finta, severa, in 8 modelli, uno per chip, con unità, memoria, uscite video, code e ROM diverse.

- Vuole ogni pezzo dei firmware veri al suo posto, e i registri nell'ordine di Linux. Ciò che la CPU scrive nella memoria della scheda arriva tardi, e da ogni strada si vede solo il suo. Le voci vecchie delle tabelle e i dati nelle cache restano finché non si dice di dimenticarli. I comandi si leggono dai bit, e i programmi girano nel simulatore del §2. I firmware non si eseguono: si guarda solo se sono quelli, e dove stanno.
- Sedici prove: le dieci uguali per ogni scheda (`tests/banco`), l'accensione che va male in ogni modo (`non_si_accende`, 36 casi), la ventola, una scheda senza schermo, due da 24 GB, la fila degli invii che gira, i firmware veri.
- I registri scritti per accendere il motore sono gli stessi di nouveau, compilato a parte e fatto girare con le stesse letture: 60 disposizioni di unità per GP104 e GP106, tutte e 12 quelle di GP107 e GP108, 5 di GP102, 24 per i Maxwell (`nvgr/tests`).
- 241 guasti messi apposta nel driver, uno per volta: 209 scoperti. Per gli altri 32 o si è tolto codice che non serviva, o si è resa più severa la scheda finta. Ora ne sfugge uno solo: il limite degli 8 MB di programmi, che nessuna prova riempie. Altri 64 su ciò che cambia da un chip all'altro: scoperti tutti tranne uno, che non cambia niente. E 137 sui Maxwell: 119 scoperti subito, gli altri dopo aver tolto due righe di troppo e reso più severa la scheda finta.
- La scheda finta ha trovato tre errori veri del driver, corretti: un indirizzo sbagliato dato a SEC2, voci vecchie delle tabelle mai fatte dimenticare, e memoria presa oltre la fine se la scheda non dice bene quanta ne ha. Un quarto stava nel driver Intel ([gpu-intel.md](gpu-intel.md) §5).

Questo dice che il driver fa ciò che fa Linux, non che la scheda sia d'accordo. **Mai provato su una scheda vera.**

## 5. Firmware

Sono di NVIDIA, chiusi e firmati: senza, il motore di calcolo non parte. Ivan li ha permessi (3/12/2026), nella sandbox firmware ([firmware-sandbox.md](firmware-sandbox.md)). Stanno in `firmware/nvidia`, 66 file, circa 400 KB, presi da linux-firmware (commit `69bc1ab24120`) e non modificati, uno solo di quelli uguali; il kernel ne controlla misura e impronta (`fwbox.rs`).

| Per chi | File |
|---|---|
| Chi controlla le firme (ACR, su SEC2; nei Maxwell sul PMU, e con chi riapre la memoria chiusa) | `gp102/acr/{bl,ucode_load}.bin`, `{gm200,gm206}/acr/*.bin` |
| SEC2 | `gp102/sec2/{desc,image,sig}-1.bin` |
| Motore di calcolo (FECS e GPCCS) | `{gm200,gp107}/gr/*_bl.bin` chi li avvia, `{gm200,gp102,gp104,gp107,gp108}/gr/*_inst.bin` i programmi, `*/gr/*_{data,sig}.bin` dati e firme, ogni chip le sue |
| Registri e stato di partenza | `{gm200,gp102,gp107}/gr/sw_*.bin` |
| Memoria chiusa all'accensione (NVDEC) | `gp102/nvdec/scrubber.bin` |

Licenza `LICENCE.nvidia`, sempre accanto ai file: si possono dare insieme a un sistema con licenza libera (HaikuOS è MIT o Apache 2.0), non modificati; vieta di tradurli e di guardarci dentro. Il programma della ventola non è fra questi: il driver lo prende dalla ROM della scheda in cui gira, e lo rimette dov'era.

## 6. Fonti

Nouveau (Linux e Mesa), i manuali di NVIDIA e il suo driver per le schede Tegra, tutto MIT: elenco in [mesa-sources.md](mesa-sources.md). Il driver chiuso di NVIDIA non è servito ([gpu-nvdriver-studio.md](gpu-nvdriver-studio.md)).
