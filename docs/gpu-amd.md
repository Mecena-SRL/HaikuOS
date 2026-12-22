# GPU AMD, RDNA 1 e 2

> Dal 2019 al 2022: Radeon Pro 5300M, 5500M e 5600M (MacBook Pro 16" 2019, quello di Ivan), Radeon RX 5000 e 6000, Steam Deck, processori Ryzen 6000. Le istruzioni sono le stesse per tutte. Contratto: [gpu-driver.md](gpu-driver.md). Mappa: [gpu-famiglie.md](gpu-famiglie.md).

## 1. A che punto siamo

| Pezzo | Stato |
|---|---|
| Traduttore dei nostri programmi (`hgpu/src/rdna.rs`) | fatto, provato in un simulatore |
| Driver (accensione, memoria, coda di calcolo) | da fare, comincia dalla scheda del MacBook (Navi 14) |

**Mai provato su una scheda vera.**

## 2. Il traduttore

Un programma della nostra lingua ([gpu-api.md](gpu-api.md)) diventa istruzioni della scheda.

- **32 fili per volta.** Un'onda porta avanti 32 fili insieme; una maschera dice quali sono accesi.
- **Costanti, parametri e indirizzi dei buffer** stanno nei registri comuni all'onda o dentro le istruzioni: quelli dei fili restano liberi per i conti.
- **Il blocco sparisce** se il programma non usa memoria del blocco né barriere: ogni gruppo ha 64 fili.
- **Buffer coi loro limiti**, controllati dalla scheda: fuori si legge zero e non si scrive. Un programma non esce mai dai suoi dati.
- **Memoria del blocco** azzerata all'inizio, a pezzi interi da 512 byte: la scheda ci lascerebbe i dati di un'altra app.
- **Attese contate.** La memoria risponde dopo, in ordine: si aspetta solo il dato che serve, quando serve.
- **Divisioni** a 32 bit intere (la scheda non le ha) e in virgola mobile col metodo di AMD.
- **Difetti di RDNA 1** evitati sempre: costano poco e su RDNA 2 non fanno danno. Sono il salto lungo 63 parole, i buffer mescolati alla memoria del blocco attorno a un salto, la maschera che cambia mentre la memoria la sta leggendo.
- **Risultati dell'interprete** anche nei casi strani: divisione per zero, NaN, numeri troppo grandi, scorrimenti oltre 31.

Che cosa deve trovare un'onda quando parte lo dice la testa del file (`Kernel`, `HEAD`, `buffer`).

## 3. Prove (`hgpu/tests/rdna.rs`)

1. **Simulatore nostro** (`hgpu/tests/wave`), che legge i bit delle istruzioni e si ferma se il programma usa un dato prima che arrivi o cade in un difetto della scheda. 400 programmi a caso di norma (`SEMI=1500` per di più), ogni operazione coi valori più scomodi, i programmi del sistema: stessi risultati dell'interprete.
2. **LLVM**, il compilatore che anche AMD usa, rilegge ciò che scriviamo: 17.902 istruzioni diverse, 130 forme, zero differenze, per RDNA 1 e per RDNA 2. Prova a parte: `cargo test --test rdna -- --ignored` (serve `llvm-18`).
3. **Guasti messi apposta** nel traduttore, 54, uno per volta: 50 scoperti. Gli altri quattro non cambiano i risultati: attese di troppo, un giro in meno per affinare una divisione.

Radice, esponente, logaritmo e reciproco il simulatore li calcola come il processore: la loro precisione la dirà la scheda. Le divisioni intere sono provate anche con un reciproco sbagliato in su e in giù quanto la scheda può sbagliare.

## 4. Il driver, che cosa serve

- **Firmware chiuso e firmato da AMD.** Senza, la scheda non esegue niente: non c'è modo di scriverlo noi. Ivan l'ha permesso, confinato nella sandbox firmware ([firmware-sandbox.md](firmware-sandbox.md)). Tutto il resto è nostro.
- **Una coda di calcolo sola** per cominciare: copie, riempimenti, programmi, orologio.
- **Schermo:** resta quello acceso dal firmware del computer, la scheda ci copia dentro l'immagine. Sul MacBook lo schermo è attaccato proprio a questa scheda.

## 5. Fonti

Mesa (`src/amd`), amdgpu di Linux e tinygrad, tutto MIT: elenco e licenza in [mesa-sources.md](mesa-sources.md).
