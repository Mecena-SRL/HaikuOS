# GPU AMD, dalle GCN alle RDNA 2

> RDNA, dal 2019: Radeon Pro 5300M, 5500M e 5600M (MacBook Pro 16" 2019, quello di Ivan), Radeon RX 5000 e 6000, Steam Deck, la grafica dentro i Ryzen 6000, 7000 e 9000. GCN, dal 2012: dalle Radeon HD 7000 alle Vega, coi Ryzen dal 2000 al 5000. Contratto: [gpu-driver.md](gpu-driver.md). Mappa: [gpu-famiglie.md](gpu-famiglie.md).

## 1. A che punto siamo

| Pezzo | Per quali schede | Stato |
|---|---|---|
| Traduttore dei nostri programmi (`hgpu/src/rdna.rs`) | tutte le RDNA, fino alle Radeon RX 9000, e tutte le GCN | fatto, provato in un simulatore |
| Driver (`gpudrv/src/amd.rs`) | RDNA 1: Navi 10, 12 e 14 (Radeon RX 5500, 5600, 5700, Radeon Pro del MacBook) | fatto, provato su una scheda finta |
| Driver | RDNA 2, schede: Navi 21, 22, 23 e 24 (da Radeon RX 6400 a 6950) | come sopra |
| Driver | RDNA 2, dentro un processore: Steam Deck, anche OLED; Ryzen 6000 e 7020 (portatili), 7000 e 9000 (da scrivania) | come sopra |
| Driver | l'ultima GCN: Vega 10, 12 e 20 (Radeon RX Vega 56 e 64, Radeon VII, MacBook Pro 15" 2018), Ryzen dal 2000 al 5000 | come sopra |
| Driver | la terza GCN e la quarta: Topaz, Tonga, Fiji (R9 285, 380, Fury, tante Radeon dei portatili), Polaris 10, 11 e 12 (Radeon RX 400 e 500, MacBook Pro 15" 2016 e 2017), Vega M | come sopra |
| Driver | la seconda GCN: Bonaire e Hawaii (Radeon HD 7790, R7 260 e 360, R9 290 e 390, iMac 2015 con la R9 M380); i processori Kaveri, Kabini e Mullins (A8 e A10 dal 2014, Athlon 5350 e i piccoli A4, A6 ed E) | come sopra |
| Driver | la prima GCN: Tahiti, Pitcairn, Verde, Oland e Hainan (Radeon HD 7000, R7 240 e 250, R9 270 e 280, Mac Pro 2013, MacBook Pro 15" 2015 con la R9 M370X) | come sopra |
| Driver | RDNA 3 (Radeon RX 7000, Ryzen 7040, 8040 e AI 300) e RDNA 4 (Radeon RX 9000) | da fare |
| Driver | due processori, Carrizo e Stoney (gli A e FX dei portatili del 2015 e 2016) | da fare |

**Mai provato su una scheda vera.**

## 2. Il traduttore

Un programma della nostra lingua ([gpu-api.md](gpu-api.md)) diventa istruzioni della scheda.

- **32 fili per volta** nelle RDNA, 64 nelle GCN. Li porta avanti un'onda; una maschera dice quali sono accesi.
- **Costanti, parametri e indirizzi dei buffer** stanno nei registri comuni all'onda o dentro le istruzioni: quelli dei fili restano liberi per i conti.
- **Il blocco sparisce** se il programma non usa memoria del blocco né barriere: ogni gruppo ha 64 fili.
- **Buffer coi loro limiti**, controllati dalla scheda: fuori si legge zero e non si scrive. Un programma non esce mai dai suoi dati.
- **Memoria del blocco** azzerata all'inizio, a pezzi interi da 512 byte: la scheda ci lascerebbe i dati di un'altra app.
- **Attese contate.** La memoria risponde dopo, in ordine: si aspetta solo il dato che serve, quando serve.
- **Divisioni** a 32 bit intere (la scheda non le ha) e in virgola mobile col metodo di AMD.
- **Difetti di RDNA 1** evitati sempre: costano poco e su RDNA 2 non fanno danno. Sono il salto lungo 63 parole, i buffer mescolati alla memoria del blocco attorno a un salto, la maschera che cambia mentre la memoria la sta leggendo.
- **Difetti di RDNA 3 e 4** evitati con un'attesa: nella prima un conto può leggere troppo presto il risultato di una funzione lenta (reciproco, radici, esponente, logaritmo); nella seconda i fili possono rileggere un confronto vecchio.
- **Un traduttore solo** per quattordici anni di schede: tra una generazione e l'altra cambiano i numeri delle istruzioni, la larghezza delle maschere e poche regole (`Gen`). Le GCN leggono dall'onda un valore solo per istruzione, e fino alle RX 500 una somma sporca il risultato dell'ultimo confronto. Nelle Radeon HD 7000 si fa a mano anche un pezzo delle divisioni: coi numeri a 64 bit la scheda lo sbaglia (LLVM lo evita), coi nostri a 32 non si sa.
- **Risultati dell'interprete** anche nei casi strani: divisione per zero, NaN, numeri troppo grandi, scorrimenti oltre 31.

Che cosa deve trovare un'onda quando parte lo dice la testa del file (`Kernel`, `HEAD`, `buffer`).

## 3. Prove (`hgpu/tests/rdna.rs`)

1. **Simulatore nostro** (`hgpu/tests/wave`), che legge i bit delle istruzioni e si ferma se il programma usa un dato prima che arrivi o cade in un difetto della scheda. 600 programmi a caso di norma, a turno sulle sette generazioni (`SEMI=1500` per di più), ogni operazione coi valori più scomodi, i programmi del sistema: stessi risultati dell'interprete.
2. **LLVM**, il compilatore che anche AMD usa, scrive le stesse istruzioni: con `SEMI=1200` circa 38.000 diverse per ognuna di dodici schede, dalla prima GCN a RDNA 4, zero differenze. Prova a parte: `cargo test --test rdna -- --ignored` (serve `llvm-18`).
3. **Guasti messi apposta** nel traduttore, 94 fino a RDNA 2 e 93 per RDNA 3 e 4, uno per volta: sfuggono solo quelli che non cambiano i risultati (nove: attese o somme più lunghe del necessario, un giro in meno per affinare una divisione, qualche programma rifiutato in più).

Radice, esponente, logaritmo e reciproco il simulatore li calcola come il processore: la loro precisione la dirà la scheda. Le divisioni intere sono provate anche con un reciproco sbagliato in su e in giù quanto la scheda può sbagliare.

## 4. Il driver (`gpudrv/src/amd.rs`)

Registri, memoria e orologio glieli dà il kernel (`Regs`, `Host`). Nel kernel `x86/kernel/src/agpu.rs` fa solo PCI, registri e firmware. Ciò che è uguale per ogni scheda vera sta in `gpudrv/src/board.rs`.

| Parte | File | Come |
|---|---|---|
| Firmware | `amd/psp.rs` | il processore di sicurezza della scheda li controlla e li avvia, uno per volta, nell'ordine di AMD |
| Memoria | `amd/pages.rs` | tabelle a 4 livelli nella memoria della scheda: da 4 GB la RAM, da 8 GB la memoria della scheda a pagine da 2 MB |
| Prima delle Vega | `amd/early.rs` | chi governa la corrente, che lì fa partire tutto il resto; i firmware scritti a mano; le tabelle a 2 livelli; l'orologio, misurato |
| La prima GCN | `amd/first.rs` | i comandi passano da chi disegna: le code, l'avvio, come si butta via un lancio senza fine |
| Accensione, differenze tra i modelli | `amd/chip.rs` | regolazioni di fabbrica in una tabella, unità spente lette dai fusibili, la coda |
| Suono dei monitor | `amd/sound.rs` | dalla prima GCN alle RDNA 3, anche le schede che non calcolano; HDMI e DisplayPort accesi dal firmware ([audio.md](audio.md), «Monitor e TV») |
| Comandi | `amd.rs` | una coda di calcolo, 8 invii in volo; niente interruzioni: la scheda scrive in RAM il numero dell'ultimo finito |

- **Firmware.** Sono di AMD, chiusi e firmati: senza, la scheda non esegue niente. Ivan li ha permessi, nella sandbox firmware ([firmware-sandbox.md](firmware-sandbox.md)). Stanno in `firmware/amdgpu`, un archivio per generazione, 1,8 MB in tutto (la prima GCN ne pesa 12 KB, la seconda 19); la licenza permette di darli insieme al sistema e vieta di guardarci dentro. Il kernel ne controlla l'impronta e apre solo l'archivio della scheda che trova.
- **Prima guardare, poi toccare.** Nome, misura della memoria, firmware, processore di sicurezza ancora spento: se qualcosa non torna il driver rinuncia senza aver scritto niente, e resta lo schermo del firmware.
- **Schermo.** Resta quello acceso dal firmware del computer: la scheda ci copia dentro il rettangolo cambiato. Sul MacBook lo schermo è attaccato proprio a questa scheda. Il driver tiene per sé 18 MB subito dopo lo schermo, prima delle Vega fino a 34; in cima alla memoria lascia stare ciò che ci ha messo il firmware.
- **Confini.** Ogni buffer ha i suoi limiti, controllati dalla scheda. Un indirizzo sbagliato trova una pagina a perdere e resta scritto nei registri.
- **Un programma che non finisce** entro 5 secondi si butta via e la coda riparte: gli altri lavori si rifanno. Dopo tre volte di fila il driver spegne motore e tabelle: la scheda non arriva più alla RAM.
- **Funziona?** «Informazioni» dice sotto il nome della scheda quanti miliardi di operazioni fa al secondo. Se non lo dice, calcola solo il processore.
- **Guai all'avvio.** Le righe `[amd]` restano sullo schermo 10 secondi, da fotografare. Nel menu di avvio «HaikuOS (grafica di base)» parte senza toccare le schede vere.

Da un modello all'altro cambia poco, e sta tutto in tabelle (`chip.rs`, `psp.rs`):

| | Prima GCN | Seconda GCN | Terza e quarta GCN | Vega e Ryzen dal 2000 al 5000 | RDNA 1 | RDNA 2, schede | RDNA 2, dentro un processore |
|---|---|---|---|---|---|---|---|
| Registri | nella finestra dei campanelli, che qui non ci sono; altrove la coda e chi bada al motore | in più, altrove chi bada al motore | altrove quasi tutti quelli della memoria | altrove la coda e gli errori delle tabelle delle pagine | quelli di partenza | si spostano il motore di calcolo e le sue tabelle delle pagine | in più, le tabelle del resto della scheda |
| Unità spente in fabbrica | una per una; in due modelli anche parte della cache | una per una | una per una | una per una | a coppie | anche file intere | anche file intere; su Steam Deck e Ryzen 6000 le tabelle vanno avvisate |
| Chi carica i firmware | il driver, quelli di chi disegna | il driver, una parola dopo l'altra, a motore fermo; solo quelli del calcolo | chi governa la corrente (SMU), che il driver deve prima avviare | il processore di sicurezza: nelle schede si accende in 2 passi, nei Ryzen è già acceso; il calcolo lo avvia il driver | si accende in 3 passi | in 4 | è quello del computer, già acceso: gli si danno solo i firmware del calcolo |
| Memoria | sua; tabelle a 2 livelli, pagine da 4 KB | sua, o nei processori una parte della RAM; tabelle come a sinistra | sua; tabelle come a sinistra | sua, o una parte della RAM | sua | sua | una parte della RAM, messa via dal firmware del computer |

**Prima delle Vega**, quattro cose in più. Ogni scheda batte il tempo a modo suo: il driver conta i battiti di un centesimo di secondo. Nella terza e nella quarta GCN il programma di chi governa la corrente si scrive parola per parola nella sua memoria, e parte in tre modi: subito, dopo il controllo della firma, o è già acceso. Ce ne sono fino a quattro per lo stesso chip: li sceglie la revisione, e nelle prime Polaris un fusibile. Le tabelle della memoria della scheda peserebbero 16 MB da scrivere all'avvio: si scrivono quando un programma ne chiede un pezzo.

**La prima GCN** non ha una coda per il solo calcolo: il driver usa quella di chi disegna, senza accendere il resto. Un lancio senza fine si toglie solo facendo ripartire da capo tutto il motore; lo schermo resta acceso. Due difetti noti si evitano sempre, e valgono anche per la seconda:

- un blocco con più di 256 fili gira da solo, se no la scheda può fermarsi (anche R7 260 e iMac 2015, Kabini e Mullins);
- l'annuncio di fine lavoro può arrivare prima dei dati: il driver aspetta i lanci, svuota le cache e solo dopo lo scrive.

Due Ryzen hanno firmware diversi a parità di numero PCI: il 3000 da scrivania si riconosce dalla revisione, il 2000 chiedendo a chi governa la corrente che versione è. Anche i Ryzen 2000 e 3000 più piccoli hanno il numero degli altri: li dice un registro.

Da fare, dopo la prima prova su una scheda vera:

- **Frequenza ed energia.** Oggi resta la frequenza che dà il firmware: la scheda può andare più piano di quanto sa.
- Riavvio della scheda intera: se il processore di sicurezza è già acceso (riavvio a caldo) oggi serve spegnere e riaccendere il computer.
- Modi video, cambio di pagina senza strappi, copie col motore a parte (SDMA).
- Le GCN che mancano nel §1, e le famiglie dopo (RDNA 3 e 4).
- In tre modelli di RX 480 Linux scrive anche due registri del regolatore di tensione (`gfx_v8_0.c`): qui non si fa.

Da verificare sulla scheda: se sul MacBook il processore di sicurezza è ancora spento quando parte HaikuOS; se il firmware usa altra memoria oltre a schermo e cima; se dentro un processore il calcolo si sveglia senza chiederlo a chi governa la corrente; se una Vega lavora bene col solo firmware che ha a bordo per ventola e frequenza (quello di Linux non lo si carica); prima delle Vega, se ventola e frequenza vanno bene col firmware caricato ma senza dirgli di regolarle, e nelle prime due GCN senza nemmeno caricarlo; nella prima GCN, se la coda di chi disegna calcola senza che si accenda il resto e se il motore riparte lasciando acceso lo schermo; la precisione delle funzioni del §3.

## 5. Prove del driver (`gpudrv/tests/amd.rs`)

QEMU non imita nessuna GPU AMD: il banco è una scheda finta, severa, per 48 modelli: cinque di RDNA 1, otto di RDNA 2, tre Vega, sei Ryzen dal 2000 al 5000 e ventisei prima delle Vega (`tests/amd/early.rs`, e `first.rs` per i sei della prima GCN).

- Il processore di sicurezza vuole ogni firmware al momento giusto e nel posto giusto. Ciò che la CPU scrive nella memoria della scheda arriva solo quando lo si spinge. Le voci vecchie delle tabelle e i dati nelle cache restano finché non si dice di dimenticarli. Comandi e registri si leggono dai bit, e i programmi girano nel simulatore del §3.
- Quindici prove: le tredici uguali per ogni scheda (`tests/banco`), una coi firmware veri (`firmware_veri`), una su tutti i modi in cui l'accensione può andare male (`non_si_accende`).
- 950 guasti messi apposta nel driver, uno per volta: 880 scoperti. Per gli altri o si è tolto codice che non serviva, o si sono rese più severe le prove: ora si vedono tutti, tranne dieci che non cambiano niente.
- I valori attesi dei registri vengono dai nomi e dai campi di Linux, non dal driver.
- In QEMU il kernel apre i sei archivi e ne riconosce le impronte: da 0,02 a 0,5 secondi ciascuno, sull'emulatore.

Questo dice che il driver fa ciò che fanno Linux e Mesa, non che la scheda sia d'accordo. **Mai provato su una scheda vera.**

## 6. Fonti

Mesa (`src/amd`), amdgpu di Linux e tinygrad, tutto MIT: elenco e licenza in [mesa-sources.md](mesa-sources.md).
