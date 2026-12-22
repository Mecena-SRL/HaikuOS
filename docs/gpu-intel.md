# GPU Intel, dall'8ª all'11ª generazione

> Dal 2014 al 2021 quasi ogni PC senza scheda a parte ha una di queste GPU, compreso il MacBook Pro 16" 2019 di Ivan (UHD 630). Non chiedono firmware: driver e programmi sono tutti nostri. Contratto: [gpu-driver.md](gpu-driver.md). Mappa: [gpu-famiglie.md](gpu-famiglie.md).

## 1. Quali

| Generazione | Processori | Moltiplica a 32 bit |
|---|---|---|
| 8 | Broadwell (2014); Braswell e Cherry Trail | sì; no |
| 9 | Skylake, Kaby, Coffee, Whiskey, Amber, Comet Lake (2015-2020); Apollo e Gemini Lake | sì; no |
| 11 | Ice Lake (2019), Jasper ed Elkhart Lake (2021) | no |

Dalla 12ª (Tiger Lake, Arc) le istruzioni hanno un'altra forma e un firmware fa da portiere: verranno dopo, partendo da qui.

## 2. Il traduttore (`hgpu/src/eu.rs`)

Un programma della nostra lingua ([gpu-api.md](gpu-api.md)) diventa istruzioni EU da 128 bit.

- **16 fili per volta.** Un thread della scheda ne porta avanti 16 insieme, 8 se i 128 registri non bastano. Se non bastano nemmeno così il programma è `TooBig` e lo prende un'altra scheda.
- **Costanti e parametri** stanno dentro le istruzioni, non occupano registri.
- **Il blocco sparisce** se il programma non usa memoria del blocco né barriere: ogni thread è un gruppo da 16, e un lancio può avere qualunque numero di fili.
- **Buffer** come superfici grezze coi loro limiti: la scheda stessa dà zero a chi legge fuori e butta ciò che si scrive fuori. Un programma non esce mai dai suoi dati.
- **Memoria del blocco** azzerata all'inizio (terrebbe i dati di un'altra app) e indirizzi chiusi dentro, tranne dove si vede già che non escono.
- **Stessi risultati dell'interprete** anche nei casi strani: divisione per zero, NaN, numeri troppo grandi per un intero, scorrimenti oltre 31. Seno e coseno sono i nostri: quelli della scheda perdono precisione lontano da zero.
- **Segno ricordato.** Un confronto usato subito da `if`, `break` o `sel` non si rifà.

Come si lancia un programma lo dice la testa del file (`Kernel`, `HEAD`).

## 3. Prove (`hgpu/tests/eu.rs`)

Nessuna scheda vera, per ora. Tre controlli indipendenti:

1. **Simulatore nostro** della scheda, istruzione per istruzione: programmi a caso (400 di norma, `SEMI=3000` per di più) su quattro schede, e i programmi del sistema. I risultati devono essere bit per bit quelli dell'interprete. Divisione, radice, logaritmo ed esponente però il simulatore li calcola come l'interprete: la loro precisione la dirà la scheda.
2. **`iga64`, lo strumento ufficiale di Intel**, rilegge ciò che scriviamo: deve vederci le stesse istruzioni. 336 mila istruzioni, 500 forme, zero differenze. Prova a parte: `SEMI=1500 cargo test --release --test eu -- --ignored`.
3. **Bit che non usiamo** sempre a zero.

Da verificare sulla scheda: precisione di quelle funzioni, anche coi numeri piccolissimi (denormali).

## 4. Il driver

Da scrivere: `gpudrv/src/intel.rs`. Accendere la scheda, tabelle delle pagine, coda «execlist» del motore di disegno, lancio (`GPGPU_WALKER`), punti d'arrivo in RAM. Sul MacBook il firmware nasconde la GPU Intel se all'avvio non gli si dice, con una chiamata EFI, che parte un sistema Apple: va fatto nel nostro avvio.

## 5. Fonti

Mesa (`src/intel`, MIT) e i manuali pubblici di Intel: elenco e licenza in [mesa-sources.md](mesa-sources.md). `ocloc` e `iga64` (pacchetti Ubuntu `intel-ocloc` e `libigc-tools`, MIT) servono solo da confronto: niente di loro è nel repo.
