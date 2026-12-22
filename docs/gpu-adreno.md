# GPU Qualcomm Adreno 3xx

> Dal 2012 al 2014: Adreno 305, 306, 307, 320 e 330, fra cui la 320 del Nexus 7 2013 di Ivan. Le istruzioni sono le stesse per tutte. Contratto: [gpu-driver.md](gpu-driver.md). Mappa: [gpu-famiglie.md](gpu-famiglie.md).

## 1. A che punto siamo

| Pezzo | Per quali schede | Stato |
|---|---|---|
| Traduttore dei nostri programmi (`hgpu/src/ir3.rs`) | tutte le 3xx | fatto, provato in un simulatore |
| Driver | Adreno 320 (Nexus 7 2013) | da fare |
| Accensione nel kernel ARMv7 | Nexus 7 2013 | da fare: corrente e orologio della GPU, IOMMU, due microcodici di Qualcomm |

**Mai provato su una scheda vera.**

**Che cosa aspettarsi.** È una GPU piccola e di dodici anni fa, più lenta di quelle dei computer. Serve a togliere lavoro al processore del tablet, ancora più lento.

## 2. Il traduttore

Un programma della nostra lingua ([gpu-api.md](gpu-api.md)) diventa istruzioni della scheda, da 64 bit l'una.

- **Attese.** La scheda non controlla se un dato è pronto. Il risultato di un calcolo si legge tre istruzioni dopo, sei se serve a memoria, funzioni e salti: il traduttore mette in mezzo istruzioni vuote. Memoria e funzioni hanno un tempo loro, e chi usa ciò che danno le aspetta con un segno.
- **Rami.** Sedici fili vanno insieme (o otto: la scheda sa fare tutti e due). Quando si dividono prosegue chi è più indietro, e dove si ritrovano ci vuole un segno.
- **Confini.** I limiti dei buffer li controlla il programma stesso: chi è fuori legge una parola che vale sempre zero, o scrive in una che nessuno legge.
- **Memoria del blocco in RAM**, azzerata prima di usarla. La scheda ne ha una sua da 32 KB, ma nessuno ha mai scritto come la divide tra i blocchi.
- **Il blocco sparisce** se il programma non usa memoria del blocco né barriere: ogni gruppo ha 128 fili.
- **Costanti.** Parametri, indirizzi e numeri che non stanno dentro un'istruzione vanno tra le 2048 parole che la scheda tiene per ogni lancio (`Kernel::consts`).
- **Programmi troppo grandi.** Se i fili che si aspettano a una barriera non ci stanno tutti insieme la scheda si ferma per sempre: il traduttore rifiuta il programma, e lo fa il processore.
- **Precisione.** Gli interi sono esatti, divisioni comprese. La divisione tra float può sbagliare gli ultimi bit: la scheda parte da un reciproco approssimato.

Seno, coseno e il conto dei bit li scriviamo con le operazioni di base: quelli della scheda perdono precisione lontano da zero, o non funzionano.

## 3. Prove (`hgpu/tests/ir3.rs`)

1. **Simulatore nostro** (`hgpu/tests/fiber`), che legge i bit delle istruzioni e tiene il tempo al posto della scheda. Si ferma se un dato si usa prima che arrivi, se dei fili si ritrovano dove manca il segno, se un accesso esce dai limiti o cade nella memoria di un altro blocco. 400 programmi a caso di norma (`SEMI=6000` per di più), ogni operazione coi valori più scomodi: stessi risultati dell'interprete.
2. **Tavole pubbliche di Mesa**: 2145 forme di istruzione, lette dalle tavole e da noi, zero differenze.
3. **Guasti messi apposta** nel traduttore, 163, uno per volta. I primi giri ne lasciavano passare 55: ora ci sono prove anche per quelli, o si è tolto il codice che non serviva. Sfugge solo ciò che rende il programma un po' più lento. Le prove nuove valgono per tutti i traduttori (`tests/caso`, `angoli`): Intel, AMD e NVIDIA le passano.

Da verificare sulla scheda, perché nessuno lo ha mai scritto:

- se la 320 vuole sedici fili per volta, come la 306, o otto;
- quanto sono precisi reciproco, radice, logaritmo ed esponente, e come arrotonda da intero a float;
- che cosa danno le conversioni fuori dai limiti, e minimo e massimo quando manca un numero: il traduttore non ci si affida.

## 4. Fonti

Mesa (freedreno, ir3 e il lanciatore di calcoli di Qualcomm per la 306), MIT: elenco in [mesa-sources.md](mesa-sources.md). Il driver di Linux è GPL: solo fatti, nessuna riga copiata.
