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

## 4. Il driver (`gpudrv/src/intel.rs`)

Registri, memoria e orologio glieli dà il kernel (`Regs`, `Host`): così si prova senza scheda. Nel kernel `x86/kernel/src/igpu.rs` fa solo PCI e registri; poi è una scheda come le altre (`gpus.rs`). Ciò che è uguale per ogni scheda vera (memorie, fila degli invii, ripartenze) sta in `gpudrv/src/board.rs`.

| Parte | File | Come |
|---|---|---|
| Accensione, differenze tra i modelli | `intel/chip.rs` | sveglia, unità accese lette dai fusibili, riavvio, cache, orologio, frequenza; 72 correzioni in tre tabelle, una riga l'una |
| Memoria | `intel/pages.rs` | tabelle a 4 livelli solo nostre; dove non c'è niente la scheda trova una pagina a zero |
| Comandi | `intel.rs` | un contesto, un anello, 8 invii in volo; niente interruzioni: la scheda scrive in RAM il numero dell'ultimo finito |
| Copie e schermo | `hgpu/src/kernels.rs` | programmi della nostra lingua, come tutto il resto |

- **Schermo.** Resta quello acceso dal firmware, alla sua misura: la scheda ci copia dentro il rettangolo cambiato. Prima di fidarsi, il kernel manda un'immagine quasi nera e guarda dalla CPU se è arrivata; se no resta la copia di sempre.
- **Un programma che non finisce** entro 5 secondi fa ripartire la scheda: gli altri lavori si rifanno e l'errore si dice una volta. Dopo tre volte di fila il driver si spegne e resta lo schermo di sempre.
- **Funziona?** «Informazioni» dice sotto il nome della scheda quanti miliardi di operazioni fa al secondo. Se non lo dice, calcola solo il processore.
- **Guai all'avvio.** Le righe `[intel]` restano sullo schermo 10 secondi, da fotografare. Nel menu di avvio «HaikuOS (grafica di base)» parte senza toccare le schede vere.
- **Energia.** Frequenza massima mentre lavora, minima dopo un decimo di secondo di riposo.
- **MacBook Pro con due schede grafiche.** Il firmware del Mac spegne la Intel a chi non dice di essere un sistema Apple. Lo dice GRUB prima del kernel, con un programma UEFI di 3 KB (`x86/boot/setos.rs`), solo sugli otto modelli che ne hanno bisogno, fra cui il 16" del 2019, e mai con «grafica di base». Lo schermo resta alla AMD: la Intel aiuta a calcolare. Provato in QEMU con un firmware finto (`x86/scripts/test-setos.sh`), **da verificare sul Mac**.

Da fare, dopo la prima prova su una scheda vera:

- Riposo profondo (RC6): senza, da ferma consuma di più. L'8ª e la 9ª generazione vogliono prima uno stato 3D vuoto (`gen8_renderstate.c` e `gen9_renderstate.c` in i915).
- Dopo una sospensione la scheda si riprende solo quando scadono i 5 secondi; lo schermo di un PC vero non si riaccende da solo.
- Modi video e cambio di pagina senza strappi: la parte schermo della scheda oggi non si tocca.
- Cherry Trail chiede la frequenza per un'altra strada: per ora resta quella del firmware. Cannon Lake non parte. Dalla 12ª generazione in poi serve un altro driver.

## 5. Prove del driver (`gpudrv/tests/intel.rs`)

QEMU non imita nessuna GPU Intel: il banco è una scheda finta, severa, per 12 modelli. I registri tacciono se dorme, le voci vecchie delle tabelle restano finché non le si dice di dimenticarle, chi non vede la cache della CPU trova la RAM com'è, gli eventi arrivano tardi; comandi e stati si leggono dai bit e i programmi girano nel simulatore del §3.

- Dodici prove: le undici uguali per ogni scheda vera (`tests/banco`: quella comune a tutte, programmi a caso con `SEMI=n`, schermo, programmi senza fine, coda piena, memoria che finisce, memoria del blocco, orologio, dati di un'altra app, un disegno 3D, la scrivania) e la frequenza.
- Guasti messi apposta nel driver, uno per volta: restano nascosti solo quelli che non fanno danno, come una sveglia ripetuta.
- Un errore vero, trovato il 22/12/2026 provando la scheda NVIDIA finta e corretto: se un programma fermo da 5 secondi finiva proprio mentre lo si buttava via, il driver poteva credere finiti anche gli invii dopo, e lasciar riusare la loro memoria troppo presto. Ora la scheda finta lo fa sempre.
- `TRACCIA=file` scrive ogni comando letto: confrontati campo per campo con le descrizioni di Mesa (`genxml`), nessuna differenza.

Questo dice che il driver fa ciò che fanno Linux e Mesa, non che la scheda sia d'accordo. **Mai provato su una scheda vera.**

## 6. Fonti

Mesa (`src/intel`, MIT), il driver i915 di Linux (MIT) e i manuali pubblici di Intel: elenco e licenza in [mesa-sources.md](mesa-sources.md). `ocloc` e `iga64` (pacchetti Ubuntu `intel-ocloc` e `libigc-tools`, MIT) servono solo da confronto: niente di loro è nel repo.
