# GPU NVIDIA, da Maxwell 2 ad Ampere

> Dal 2014 al 2021: GeForce GTX 900 e GTX 10, fra cui la GTX 1060 di Ivan (chip GP106), GTX 16, RTX 20 e RTX 30. Contratto: [gpu-driver.md](gpu-driver.md). Mappa: [gpu-famiglie.md](gpu-famiglie.md).

## 1. A che punto siamo

| Pezzo | Per quali schede | Stato |
|---|---|---|
| Traduttore dei nostri programmi (`hgpu/src/nv.rs`) | Maxwell 2 e Pascal (SM 5.2-6.2) | fatto, provato in un simulatore |
| Lo stesso, con le istruzioni nuove | Turing (GTX 16 e RTX 20, SM 7.5) e Ampere (RTX 30, SM 8.6) | fatto, provato in un simulatore |
| Driver (`gpudrv/src/nvidia.rs`) | Pascal: GT 1030 (GP108), GTX 1050 (GP107), 1060 (GP106), 1070 e 1080 (GP104), 1080 Ti (GP102), e le Titan X, Quadro P e MX con gli stessi chip | fatto, provato su una scheda finta |
| Lo stesso driver | Maxwell 2: GTX 950 e 960 (GM206), 970 e 980 (GM204), 980 Ti e Titan X (GM200), e le Quadro M e le schede dei portatili con gli stessi chip | fatto, provato su una scheda finta |
| Lo stesso driver | Turing: GTX 1650 (TU117), 1660 e 1650 Super (TU116), RTX 2060 e 2070 (TU106), 2070 Super e 2080 (TU104), 2080 Ti e Titan RTX (TU102), e le Quadro T e RTX e le MX450 con gli stessi chip | fatto, provato su una scheda finta |
| Lo stesso driver | Ampere: RTX 3050 (GA106 e GA107), 3060 (GA106), 3060 Ti e 3070 (GA104), 3080 e 3090 (GA102), quelle dei portatili (anche GA103), e le RTX A2000-A6000 con gli stessi chip | fatto, provato su una scheda finta |
| Driver | il Pascal dei server (GP100), le schede prima del 2014 e dopo il 2021 | da fare |

**Mai provato su una scheda vera.**

**Un limite che resta: la frequenza.** La scheda la cambia solo con un programma firmato che NVIDIA non ha mai pubblicato, e la firma non si aggira. Resta quella dell'avvio, scelta dalla scheda stessa: quanto è più lenta del massimo lo dirà la prima misura. Vale anche per il driver libero di Linux.

## 2. Il traduttore

Un programma della nostra lingua ([gpu-api.md](gpu-api.md)) diventa istruzioni della scheda. Ciò che è uguale per tutte sta in `hgpu/src/nv.rs`; le istruzioni sono di due generazioni.

| | Maxwell 2 e Pascal (`nv/sm50.rs`) | Turing e Ampere (`nv/sm70.rs`) |
|---|---|---|
| Un'istruzione | 64 bit, più un terzo di parola di attese | 128 bit, attese comprese |
| A un ramo | trentadue fili vanno insieme, con una pila | ogni filo va per conto suo |
| Moltiplicazione tra interi | tre pezzi da 16 bit | una |
| Indirizzo di un buffer | somma a 64 bit a ogni accesso | registro del filo più una coppia uguale per tutti |

- **Attese.** La scheda non controlla se un dato è pronto: ogni istruzione porta scritto quanto aspettare. Sono 6 cicli per un calcolo semplice, 13 per una condizione (5 da Turing, se la legge un calcolo), uno di sei gettoni per ciò che ha un tempo suo (memoria, funzioni).
- **Incontri.** Da Turing chi si separa a un ramo si riunisce solo dove lo dice il programma. Uno di sedici registri tiene chi si aspetta (`BSSY`), alla fine ci si aspetta (`BSYNC`), chi salta altrove si toglie (`BREAK`), prima dagli incontri più dentro. Niente incontro dove si sa che i fili vanno insieme. Se i registri finiscono ci si riunisce all'incontro più fuori: più lento, ma giusto.
- **Confini.** I limiti dei buffer li controlla il programma stesso: fuori legge zero e non scrive.
- **Memoria.** Da Turing ciò che nessuno cambia si legge da una copia vicina ai fili, il resto passa dalla memoria di tutta la scheda; a ogni barriera le copie si buttano.
- **Memoria del blocco** azzerata prima di usarla: la scheda ci lascia i dati di chi c'era prima.
- **Argomenti** nel buffer costante 0: primo filo, primo blocco, parametri, numero dei fili, gli indirizzi dei buffer, quanti byte ha ognuno (`Kernel::args`). `Kernel::launch` scrive il descrittore del lancio (QMD 1.7 per Maxwell, 2.1 Pascal, 2.2 Turing, 3.0 Ampere).
- **Precisione.** Gli interi sono esatti, divisioni comprese. La divisione tra float sbaglia al più l'ultimo bit, in meno di un caso su cento anche tra i numeri più difficili.

**Prove.** Nove, uguali per le due generazioni (`hgpu/tests/nv`, lanciate da `sm50.rs` e `sm70.rs`). Un simulatore per generazione (`hgpu/tests/warp`) esegue il codice macchina e si ferma se un'istruzione parte prima che un dato sia pronto, se un accesso esce dai limiti o se un bit non ha un significato. Quello nuovo fa andare avanti ogni filo per conto suo, in un ordine a caso, e si ferma se un incontro non torna. 400 programmi a caso danno gli stessi risultati dell'interprete (`SEMI=20000` ne prova di più).

- Istruzioni vecchie: 256 forme si leggono allo stesso modo nelle tavole di envytools. Di 116 guasti messi apposta le prove vedono tutti quelli che cambiano un risultato.
- Istruzioni nuove: codifiche confrontate una per una con le sorgenti di Mesa. Dei 273 guasti messi apposta le prove ne vedono 265: gli altri otto cambiano solo la velocità, o un'attesa che un'altra copre già. Il simulatore ha trovato due errori veri: il registro di chi cambia la memoria del blocco senza volere il valore di prima, e l'ordine in cui chi salta lascia gli incontri (uno su seimila programmi a caso).

Da verificare su una GTX 16 o una RTX:

- `BREAK`: il compilatore di Mesa non lo usa mai (chi salta passa comunque dall'incontro e poi salta di nuovo). Che chi aspetta riparta quando gli altri si tolgono lo dicono uno [studio dei rami sulle GPU NVIDIA](https://arxiv.org/html/2407.02944v1) e il [brevetto](https://patents.google.com/patent/US10067768);
- un float che non è un numero, convertito a intero, dà zero col bit 77 (`NTZ`): Mesa lo lascia spento, il compilatore di NVIDIA lo accende.

## 3. Il driver (`gpudrv/src/nvidia.rs`)

Registri, memoria e orologio glieli dà il kernel (`Regs`, `Host`). Nel kernel `x86/kernel/src/nvgpu.rs` fa solo PCI, registri e firmware. Ciò che è uguale per ogni scheda vera sta in `gpudrv/src/board.rs`.

| Parte | File | Come |
|---|---|---|
| Firmware | `nvidia/falcon.rs` | un piccolo processore della scheda (SEC2, nei Maxwell il PMU, dalle Turing SEC2 e il GSP) controlla le firme, li chiude in un pezzo di memoria che nessuno può più riscrivere, e carica i due che servono al motore di calcolo |
| Ventola | `nvidia/rom.rs` | solo Maxwell: legge dalla ROM della scheda il programma che la comanda |
| Suono dei monitor | `nvidia/sound.rs` | da Kepler ad Ampere, anche le schede che non calcolano; HDMI e DisplayPort accesi dal firmware ([audio.md](audio.md), «Monitor e TV») |
| Memoria | `nvidia/pages.rs` | tabelle a 4 livelli (2 nei Maxwell) nella memoria della scheda: da 4 GB la RAM, da 16 GB la memoria della scheda |
| Accensione, motore, coda | `nvidia/chip.rs`, crate `nvgr` | registri di fabbrica dagli elenchi di NVIDIA, unità spente lette dalla scheda, lo stato da cui parte un programma |
| Comandi | `nvidia.rs` | una coda di calcolo, 8 invii in volo; niente interruzioni: la scheda scrive in RAM il numero dell'ultimo finito |

- **Prima guardare, poi toccare.** Nome, memoria libera, firmware, elenco dei motori: se qualcosa non torna il driver rinuncia senza aver scritto niente, e resta lo schermo del firmware.
- **Diciotto chip, un driver.** Da uno all'altro cambiano i firmware, una cartella per chip, e le misure del motore (`CHIPS`, `nvgr::topo::Chip`). GP107 e GP108, prima di ricevere i programmi firmati, vogliono il motore spento per 50 ms, se no poi può non rispondere: lo dice Linux.
- **Maxwell e la ventola.** Il PMU, che all'accensione comanda la ventola, è anche l'unico che sa controllare le firme. Il driver lo prende in prestito, ogni volta che il motore parte, e subito dopo gli rimette il suo programma, letto dalla ROM (Linux non lo fa). Se nella ROM non lo trova, la ventola resta com'è e una riga `[nvidia]` lo dice.
- **Turing.** La scheda finisce di accendersi da sé, e il driver aspetta che lo dica. Chi controlla le firme è in due pezzi: il primo, su SEC2, chiude la memoria; il secondo, sul GSP, ci carica SEC2. La coda guarda la fila solo quando suona un campanello. Il grande programma chiuso con cui NVIDIA fa comandare queste schede al GSP (decine di MB) non serve: si fa come Linux senza.
- **Ampere.** I programmi firmati se li prende da sé il piccolo processore, dalla RAM; di ognuno ci sono più firme, e un fusibile della scheda dice quale vale. La fila delle code ha registri suoi, che la scheda dice dove stanno, e non si spegne col motore: per ripartire, chi legge i comandi deve prima lasciare la coda.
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
- radice, reciproco, esponenziale e gli altri conti che il simulatore fa come il processore;
- in un'Ampere, che chi legge i comandi lasci la coda anche col motore spento, dopo un programma che non finisce, e quanto è grande lo stato del motore (qui ci stanno 5,5 MB).

## 4. Prove del driver (`gpudrv/tests/nvidia.rs`)

QEMU non imita nessuna GPU NVIDIA: il banco è una scheda finta, severa, in 18 modelli, uno per chip, con unità, memoria, uscite video, code e ROM diverse.

- Vuole ogni pezzo dei firmware veri al suo posto, e i registri nell'ordine di Linux. Ciò che la CPU scrive nella memoria della scheda arriva tardi, e da ogni strada si vede solo il suo. Le voci vecchie delle tabelle e i dati nelle cache restano finché non si dice di dimenticarli. I comandi si leggono dai bit, e i programmi girano nel simulatore del §2. I firmware non si eseguono: si guarda solo se sono quelli, e dove stanno.
- Diciannove prove: le tredici uguali per ogni scheda (`tests/banco`), l'accensione che va male in ogni modo (`non_si_accende`), la ventola, le schede senza schermo, cinque da 12 e 24 GB, la fila degli invii che gira, i firmware veri.
- I registri scritti per accendere il motore sono gli stessi di nouveau, compilato a parte e fatto girare con le stesse letture: 60 disposizioni di unità per GP104 e GP106, tutte e 12 quelle di GP107 e GP108, 5 di GP102, 24 per i Maxwell, 60 per le Turing, 60 per le Ampere (`nvgr/tests`).
- 241 guasti messi apposta nel driver, uno per volta: 209 scoperti. Per gli altri 32 o si è tolto codice che non serviva, o si è resa più severa la scheda finta. Ora ne sfugge uno solo: il limite degli 8 MB di programmi, che nessuna prova riempie. Altri 64 su ciò che cambia da un chip all'altro: scoperti tutti tranne uno, che non cambia niente. E 137 sui Maxwell: 119 scoperti subito, gli altri dopo aver tolto due righe di troppo e reso più severa la scheda finta. E 149 sulle Turing: 146 scoperti; degli altri tre uno è ancora il limite degli 8 MB, due non cambiano niente. E 164 sulle Ampere: 151 scoperti subito; per undici la scheda finta è diventata più severa, e gli altri due toccavano codice che non serviva, tolto.
- La scheda finta ha trovato sei errori veri del driver, corretti: un indirizzo sbagliato dato a SEC2, voci vecchie delle tabelle mai fatte dimenticare, memoria presa oltre la fine se la scheda non dice bene quanta ne ha, il GSP delle Turing lasciato acceso, con le nostre tabelle, quando la scheda si ferma, troppo poco posto per un buffer del motore di una RTX 3080 o 3090, e la fila delle Ampere lasciata piena. Un settimo stava nel driver Intel ([gpu-intel.md](gpu-intel.md) §5).

Questo dice che il driver fa ciò che fa Linux, non che la scheda sia d'accordo. **Mai provato su una scheda vera.**

## 5. Firmware

Sono di NVIDIA, chiusi e firmati: senza, il motore di calcolo non parte. Ivan li ha permessi (3/12/2026), nella sandbox firmware ([firmware-sandbox.md](firmware-sandbox.md)). Stanno in `firmware/nvidia`, un archivio compresso per generazione, 650 KB in tutto (470 le Ampere), presi da linux-firmware e non modificati ([SOURCE.md](../firmware/nvidia/SOURCE.md)); il kernel ne controlla misura e impronta (`fwbox.rs`).

| Per chi | File di ogni chip |
|---|---|
| Chi controlla le firme (ACR, su SEC2; nei Maxwell sul PMU, e con chi riapre la memoria chiusa; dalle Turing metà su SEC2 e metà sul GSP) | `acr/*.bin` |
| SEC2 | `sec2/{desc,image,sig}.bin`, nelle Ampere anche `hs_bl_sig.bin` |
| Motore di calcolo (FECS e GPCCS) | `gr/{fecs,gpccs}_bl.bin` chi li avvia, `_inst` i programmi, `_data` e `_sig` dati e firme |
| Registri e stato di partenza | `gr/sw_*.bin`; nelle Ampere tutto in `gr/NET_img.bin`, coi programmi e i dati qui sopra |
| Memoria chiusa all'accensione (NVDEC) | `nvdec/scrubber.bin` |

Licenza `LICENCE.nvidia`, sempre accanto ai file: si possono dare insieme a un sistema con licenza libera (HaikuOS è MIT o Apache 2.0), non modificati; vieta di tradurli e di guardarci dentro. Il programma della ventola non è fra questi: il driver lo prende dalla ROM della scheda in cui gira, e lo rimette dov'era.

## 6. Fonti

Nouveau (Linux e Mesa), i manuali di NVIDIA e il suo driver per le schede Tegra, tutto MIT: elenco in [mesa-sources.md](mesa-sources.md). Il driver chiuso di NVIDIA non è servito ([gpu-nvdriver-studio.md](gpu-nvdriver-studio.md)).
