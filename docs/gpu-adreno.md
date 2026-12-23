# GPU Qualcomm Adreno 3xx

> Dal 2012 al 2014: Adreno 305, 306, 307, 320 e 330, fra cui la 320 del Nexus 7 2013 di Ivan. Le istruzioni sono le stesse per tutte. Contratto: [gpu-driver.md](gpu-driver.md). Mappa: [gpu-famiglie.md](gpu-famiglie.md).

## 1. A che punto siamo

| Pezzo | Per quali schede | Stato |
|---|---|---|
| Traduttore dei nostri programmi (`hgpu/src/ir3.rs`) | tutte le 3xx | fatto, provato in un simulatore |
| Driver (`gpudrv/src/adreno.rs`) | Adreno 320 (Nexus 7 2013) | fatto, provato su un tablet finto |
| Kernel (`armv7/src/gpu.rs`) | Nexus 7 2013 | fatto: accende la GPU, la prova e le fa disegnare metà schermo. Immagine e istruzioni: [nexus7.md](nexus7.md) |
| Driver | le altre 3xx | da fare: ogni chip accende la sua GPU in un altro modo, e qualcuna vuole altri microcodici |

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

## 3. Prove del traduttore (`hgpu/tests/ir3.rs`)

1. **Simulatore nostro** (`hgpu/tests/fiber`), che legge i bit delle istruzioni e tiene il tempo al posto della scheda. Si ferma se un dato si usa prima che arrivi, se dei fili si ritrovano dove manca il segno, se un accesso esce dai limiti o cade nella memoria di un altro blocco. 400 programmi a caso di norma (`SEMI=6000` per di più), ogni operazione coi valori più scomodi: stessi risultati dell'interprete.
2. **Tavole pubbliche di Mesa**: 2220 forme di istruzione, lette dalle tavole e da noi, zero differenze.
3. **Guasti messi apposta** nel traduttore, 162, uno per volta. I primi giri ne lasciavano passare 60: ora ci sono prove anche per quelli, o si è tolto il codice che non serviva. Sfugge solo ciò che rende il programma un po' più lento. Le prove nuove valgono per tutti i traduttori (`tests/caso`, `angoli`): Intel, AMD e NVIDIA le passano.

I tre programmi che dipingono la scrivania (`hdraw`) stanno nei suoi limiti.

Da verificare sulla scheda, perché nessuno lo ha mai scritto:

- se la 320 vuole sedici fili per volta, come la 306, o otto;
- quanto sono precisi reciproco, radice, logaritmo ed esponente, e come arrotonda da intero a float;
- che cosa danno le conversioni fuori dai limiti, e minimo e massimo quando manca un numero: il traduttore non ci si affida.

## 4. Il driver (`gpudrv/src/adreno.rs`)

Registri, memoria e orologio glieli dà il kernel (`Regs`, `Host`). Ciò che è uguale per ogni scheda vera sta in `gpudrv/src/board.rs`.

| Parte | File | Come |
|---|---|---|
| Corrente e orologi | `adreno/soc.rs` | nel telefono la GPU si accende dai registri del chip: interruttore, cinque orologi, tre parti tenute ferme mentre parte |
| Memoria | `adreno/pages.rs` | due unità uguali traducono ciò che la GPU chiede: vede 512 MB di indirizzi suoi, e di RAM solo le pagine che il driver le mostra |
| Avvio, fila, arresto | `adreno/chip.rs` | registri coi numeri della 320 in Linux, i due microcodici, 1024 parole di fila |
| Lanci | `adreno.rs` | 8 invii in volo; niente interruzioni: la GPU scrive in RAM il numero dell'ultimo finito |

- **Velocità.** Lavora a 128 MHz e a riposo scende a 27. Il chip arriva a 400, ma di più vuole una tensione più alta, che si chiede a un altro processore del telefono: da fare.
- **La memoria è la RAM**, e la cache della GPU il processore non la vede: alla fine di ogni invio va tutta in RAM. Il kernel dà alla GPU solo RAM che non passa dalla cache del processore.
- **Un lancio per volta.** Ogni lancio aspetta quello prima. Se i suoi blocchi hanno una memoria, vanno a pezzi: ce ne stanno 32 dei più grandi in 1 MB.
- **Confini fra programmi.** I limiti li controlla il programma tradotto. Ciò che sfuggisse troverebbe solo pagine del driver: il resto della RAM la GPU non lo vede, e prima di partire si prova che le due unità traducano davvero.
- **Un programma che non finisce** entro 5 secondi si butta via: si chiude la porta della GPU sulla RAM, si riaccende tutto e gli altri lavori vanno avanti. Dopo tre volte di fila la GPU resta ferma.

Da verificare sul tablet, oltre a ciò che dice il §3:

- se chi avvia il tablet lascia già accesa la corrente della GPU, e se la strada verso la RAM ha un orologio abbastanza veloce senza chiederlo;
- se più lanci di fila nello stesso invio vanno: gli esempi pubblici ne fanno uno per volta;
- che cosa fa la GPU quando chiede una pagina che non vede.

## 5. Prove del driver (`gpudrv/tests/adreno.rs`)

Nessun emulatore imita questo chip: il banco è un Nexus 7 finto, severo, trovato in quattro stati diversi (tutto spento, lasciato acceso, a metà).

- Un orologio cambiato mentre gira, un registro toccato senza corrente, una riga di cache dimenticata, una pagina resa mentre la GPU la ricorda: si ferma tutto. I valori giusti vengono dai sorgenti di Linux, Android e Mesa, non dal driver. I comandi si leggono dai bit, e i programmi girano nel simulatore del §3.
- Quattordici prove: le nove uguali per ogni scheda (`tests/banco`), pezzi rotti prima e durante il lavoro (`tablet_rotti`), la GPU lasciata a metà e ripresa da un altro driver (`lasciata`), il riposo, gli indirizzi finiti, i lanci troppo grandi. Passano anche a 32 bit.
- 220 guasti messi apposta nel driver, uno per volta. I primi giri ne lasciavano passare 39. Due non cambiano niente; per gli altri il tablet finto è diventato più severo, o si è tolto il codice che non serviva.

- L'immagine intera per il tablet, su un processore ARM emulato attaccato a questo tablet finto ([nexus7.md](nexus7.md)). Ha trovato un difetto: chi rinunciava a una GPU bloccata e ricominciava le toglieva l'orologio mentre lavorava. Ora prima la ferma (`Board::off`).

Questo dice che il driver fa ciò che fanno Linux e Mesa, non che il tablet sia d'accordo. **Mai provato su un tablet vero.**

## 6. Microcodici

La GPU legge i comandi con due programmi di Qualcomm, chiusi: senza, non parte. Ivan ha permesso i firmware chiusi (3/12/2026), nella sandbox ([firmware-sandbox.md](firmware-sandbox.md)). Stanno in `firmware/qcom`, 10 KB, presi da linux-firmware e non modificati. La licenza (`LICENSE.qcom`) permette di ridistribuirli col suo testo accanto, per macchine col chip di Qualcomm, e vieta di smontarli: il driver li copia nella GPU e basta. Viaggiano in coda al kernel del tablet (`armv7/scripts/mkboot.py`), non dentro; nella ISO per i computer non ci sono.

## 7. Fonti

Mesa (freedreno, ir3, registri, e il lanciatore di calcoli di Qualcomm per la 306) e gli esempi di Rob Clark per la 320, MIT: elenco in [mesa-sources.md](mesa-sources.md). I driver di Linux e del kernel Android di quei tablet sono GPL: solo fatti (registri, valori, ordine), nessuna riga copiata.
