# GPU Intel: dalla 7ª alla 12ª generazione, Arc A e Core Ultra

> Dal 2012 al 2024 quasi ogni PC senza scheda a parte ha una di queste GPU, compresi il MacBook Pro 16" 2019 di Ivan (UHD 630) e i MacBook Pro 13" del 2013 (HD 4000 e Iris 5100). Non chiedono firmware: driver e programmi sono tutti nostri. Contratto: [gpu-driver.md](gpu-driver.md). Mappa: [gpu-famiglie.md](gpu-famiglie.md).

## 1. Quali

| Generazione | Processori | Moltiplica a 32 bit |
|---|---|---|
| 7 | Ivy Bridge (2012, HD 2500 e 4000), Haswell (2013, HD 4200-5000, Iris 5100, Iris Pro) | no |
| 8 | Broadwell (2014); Braswell e Cherry Trail | sì; no |
| 9 | Skylake, Kaby, Coffee, Whiskey, Amber, Comet Lake (2015-2020); Apollo e Gemini Lake | sì; no |
| 11 | Ice Lake (2019), Jasper ed Elkhart Lake (2021) | no |
| 12 | Tiger, Rocket, Alder e Raptor Lake (2020-2024): i Core dall'11ª alla 14ª generazione | no |
| 12,5 | Arc A e Flex (2022), schede con memoria propria; Core Ultra del 2023 (Meteor Lake) e del 2024-2025 (Arrow Lake: serie 200 S, HX, H e U) | no |

La generazione è quella della grafica, non quella scritta sulla scatola del processore. Restano fuori Bay Trail (gli Atom del 2013, una 7ª senza la cache in comune col processore), Iris Xe MAX (una 12ª con memoria propria) e ciò che è venuto dopo: le Arc B, i Core Ultra 200V e la serie 300 hanno altre istruzioni e altre tabelle.

## 2. Il traduttore (`hgpu/src/eu.rs`)

Un programma della nostra lingua ([gpu-api.md](gpu-api.md)) diventa istruzioni EU da 128 bit.

- **16 fili per volta.** Un thread della scheda ne porta avanti 16 insieme, 8 se i 128 registri non bastano. Se non bastano nemmeno così il programma è `TooBig` e lo prende un'altra scheda.
- **Costanti e parametri** stanno dentro le istruzioni, non occupano registri.
- **Il blocco sparisce** se il programma non usa memoria del blocco né barriere: ogni thread è un gruppo da 16, e un lancio può avere qualunque numero di fili.
- **Buffer** come superfici grezze coi loro limiti: la scheda stessa dà zero a chi legge fuori e butta ciò che si scrive fuori. Un programma non esce mai dai suoi dati.
- **Memoria del blocco** azzerata all'inizio (terrebbe i dati di un'altra app) e indirizzi chiusi dentro, tranne dove si vede già che non escono.
- **Stessi risultati dell'interprete** anche nei casi strani: divisione per zero, NaN, numeri troppo grandi per un intero, scorrimenti oltre 31. Seno e coseno sono i nostri: quelli della scheda perdono precisione lontano da zero.
- **Segno ricordato.** Un confronto usato subito da `if`, `break` o `sel` non si rifà.
- **La 7ª** ha le istruzioni in altre caselle, non conosce il mezzo float e azzera sempre i numeri piccolissimi (sotto 10⁻³⁸): lì, e solo lì, il risultato può non essere quello dell'interprete. Ivy Bridge fa in due volte, 8 fili e 8, ciò che Haswell fa in una (confronti, `mad`), parla con la memoria da un'altra porta e non ha registri uguali per tutti i thread.
- **La 12ª non aspetta da sola.** Le istruzioni sono le stesse in altre caselle, ma la scheda non controlla più se un registro è pronto: ogni istruzione dice chi deve aspettare, e lo calcola il traduttore (`W::put`). Non sa più dividere: la divisione è fatta di un reciproco e due correzioni. Le sue unità lavorano a coppie; un programma con barriere dentro un `if` o un ciclo le vuole separate (`Kernel::alone`).
- **La 12,5** (schede Arc A, Core Ultra) fa i conti tra float e quelli tra interi in due file che non si aspettano: il traduttore dice a ognuna quando aspettare l'altra. Non sa dividere nemmeno gli interi: un reciproco in float e una correzione, col risultato sempre esatto. Alla memoria parla con messaggi nuovi.

Come si lancia un programma lo dice la testa del file (`Kernel`, `HEAD`).

## 3. Prove (`hgpu/tests/eu.rs`)

Nessuna scheda vera, per ora. Tre controlli indipendenti:

1. **Simulatore nostro** della scheda, istruzione per istruzione: programmi a caso (400 di norma, `SEMI=3000` per di più) su nove schede, e i programmi del sistema. I risultati devono essere bit per bit quelli dell'interprete. Divisione, radice, logaritmo ed esponente però il simulatore li calcola come l'interprete: la loro precisione la dirà la scheda. Dalla 12ª i risultati lenti arrivano solo quando qualcuno li aspetta, e un thread può trascinarsi dietro il compagno a corsie spente: chi dimentica un'attesa legge roba vecchia.
2. **`iga64`, lo strumento ufficiale di Intel**, rilegge ciò che scriviamo: deve vederci le stesse istruzioni. 463 mila istruzioni di sei generazioni, zero differenze; Ivy Bridge, che lo strumento non conosce, è confrontata con le istruzioni di prova di Mesa. Prova a parte: `SEMI=1500 cargo test --release --test eu -- --ignored`.
3. **Bit che non usiamo** sempre a zero.

Nel traduttore della 12,5 sono stati messi apposta 110 errori, uno per volta: le prove hanno trovato tutti quelli che cambiano qualcosa. I cinque rimasti fanno solo aspettare di più, o tolgono un'attesa ripetuta.

Un errore che nessuna delle tre vedeva, corretto il 27/12/2026 confrontandoci con `iga64` usato da assemblatore: una costante a 16 bit va scritta uguale nelle due metà della parola (lo chiede il manuale della Skylake), noi riempivamo solo quella bassa. Ora il simulatore si ferma se le due metà sono diverse.

Da verificare sulla scheda: precisione di quelle funzioni, anche coi numeri piccolissimi (denormali).

## 4. Il driver (`gpudrv/src/intel.rs`)

Registri, memoria e orologio glieli dà il kernel (`Regs`, `Host`): così si prova senza scheda. Nel kernel `x86/kernel/src/igpu.rs` fa solo PCI e registri; poi è una scheda come le altre (`gpus.rs`). Ciò che è uguale per ogni scheda vera (memorie, fila degli invii, ripartenze) sta in `gpudrv/src/board.rs`.

| Parte | File | Come |
|---|---|---|
| Accensione, differenze tra i modelli | `intel/chip.rs` | sveglia, unità accese lette dai fusibili, riavvio, cache, orologio, frequenza; 126 correzioni in tre tabelle, una riga l'una |
| Memoria | `intel/pages.rs` | tabelle a 4 livelli solo nostre; la 7ª ha solo la tabella globale, in comune con lo schermo: i primi 256 MB restano com'erano. Dove non c'è niente la scheda trova una pagina a zero |
| Comandi | `intel.rs`, `intel/xe.rs` (lancio della 12,5) | un contesto (la 7ª non ne ha bisogno), un anello, 8 invii in volo; niente interruzioni: la scheda scrive in RAM il numero dell'ultimo finito |
| Copie e schermo | `hgpu/src/kernels.rs` | programmi della nostra lingua, come tutto il resto |
| Schermo dopo la sospensione | `intel/screen.rs` | il pannello interno di Ivy Bridge, Haswell e Broadwell |
| Suono dei monitor | `intel/sound.rs`, `intel/aux_ch.rs` | HDMI e DisplayPort accesi dal firmware ([audio.md](audio.md), «Monitor e TV») |

- **Difetti noti della 12ª**, aggirati come fa Linux: un evento può non arrivare mai in memoria (dopo 10 µs lo si legge dai registri), gli indirizzi di partenza si danno prima di passare dal disegno al calcolo, prima di un riavvio si ferma anche chi legge i comandi in anticipo.
- **Registri portati dai lanci.** La scheda li legge da una cache sua, e un invio poteva trovarci quelli dell'invio di prima: dal 28/12/2026 ogni invio la svuota, come fa Linux. Riguardava tutte le generazioni.
- **La 12,5** ha più motori di calcolo, a parte da quello del disegno, uno per ogni quarto di una Arc: il driver usa il primo acceso e gli dà tutte le unità. Un lancio è un comando solo. Molti registri esistono in più copie, una per unità, e una copia spenta in fabbrica risponde zero: prima di leggerli il driver dice quale vuole (`Hw::steer`).
- **Le Arc hanno memoria propria.** Anello, contesto e tabelle delle pagine stanno lì: 10 MB subito dopo lo schermo del firmware, scritti dalla CPU attraverso la finestra della scheda (BAR 2). Il resto è delle app. In cima restano fuori le tabelle della sua compressione e ciò che si è tenuto il firmware. Nel sonno S3 quella memoria si spegne: al risveglio la scheda risponde `Lost` e il suo lavoro passa alle altre.
- **Schermo.** Resta quello acceso dal firmware, alla sua misura: la scheda ci copia dentro il rettangolo cambiato. Prima di fidarsi, il kernel manda un'immagine quasi nera e guarda dalla CPU se è arrivata; se no resta la copia di sempre.
- **Un programma che non finisce** entro 5 secondi fa ripartire la scheda: gli altri lavori si rifanno e l'errore si dice una volta. Dopo tre volte di fila il driver si spegne e resta lo schermo di sempre.
- **Funziona?** «Informazioni» dice sotto il nome della scheda quanti miliardi di operazioni fa al secondo. Se non lo dice, calcola solo il processore.
- **Guai all'avvio.** Le righe `[intel]` restano sullo schermo 10 secondi, da fotografare. Nel menu di avvio «HaikuOS (grafica di base)» parte senza toccare le schede vere.
- **Sospensione (S3).** La scheda dimentica tutto tranne la RAM. Prima si leggono i circa 400 registri dello schermo acceso dal firmware, poi al risveglio si riscrivono nell'ordine di i915; da capo si rifà ciò che non si copia: la corrente del pannello, con le sue pause, e l'addestramento del collegamento, in cui il pannello dice quanto forte vuole il segnale. Così non serve scegliere nessun modo video. All'avvio la riga `[intel] pannello: 4 corsie a 2700 Mbit/s, dopo il sonno si riaccende` dice che il pannello è uno di quelli che si sanno rifare; al risveglio `pannello riacceso in N ms, collegamento buono`. Il calcolo riparte su tutte le generazioni.
- **Energia.** Frequenza massima mentre lavora, minima dopo un decimo di secondo di riposo.
- **MacBook Pro con due schede grafiche.** Il firmware del Mac spegne la Intel a chi non dice di essere un sistema Apple. Lo dice GRUB prima del kernel, con un programma UEFI di 3 KB (`x86/boot/setos.rs`), solo sugli otto modelli che ne hanno bisogno, fra cui il 16" del 2019, e mai con «grafica di base». Lo schermo resta alla AMD: la Intel aiuta a calcolare. Provato in QEMU con un firmware finto (`x86/scripts/test-setos.sh`), **da verificare sul Mac**.

Da fare, dopo la prima prova su una scheda vera:

- Riposo profondo (RC6): senza, da ferma consuma di più. L'8ª e la 9ª generazione vogliono prima uno stato 3D vuoto (`gen8_renderstate.c` e `gen9_renderstate.c` in i915).
- Schermo dopo la sospensione dalla 9ª generazione grafica in poi (Skylake, 2015) e sulle uscite esterne: dove non torna, il computer non si sospende ([power.md](power.md)).
- Modi video e cambio di pagina senza strappi: della parte schermo si spegne soltanto la copia compressa, se il firmware l'ha lasciata accesa, perché non si accorge di ciò che la scheda scrive.
- Cherry Trail chiede la frequenza per un'altra strada: per ora resta quella del firmware. Cannon Lake non parte.
- La 7ª ha molte cose decise dal ferro, **da verificare**: arrotondamento di `mad`, calcolo senza contesto, 128 thread insieme sulla HD 4000, velocità senza dire al processore quanto correre insieme alla grafica.
- Alder Lake-P, Raptor Lake, Arc e Core Ultra in Linux passano da un firmware che fa da portiere (GuC); il driver usa la coda diretta, che c'è ancora (la usa anche i915, se gli si toglie il GuC con `enable_guc=0`): **da verificare** proprio lì.
- Arc: a computer appena acceso la scheda può non avere ancora finito di prepararsi; Linux la aspetta, noi guardiamo solo se la memoria è pronta, **da verificare**.

## 5. Prove del driver (`gpudrv/tests/intel.rs`)

QEMU non imita nessuna GPU Intel: il banco è una scheda finta, severa, per 27 modelli. I registri tacciono se dorme, le voci vecchie delle tabelle restano finché non le si dice di dimenticarle, chi non vede la cache della CPU trova la RAM com'è, gli eventi arrivano tardi; comandi e stati si leggono dai bit e i programmi girano nel simulatore del §3.

- Ventidue prove: le tredici uguali per ogni scheda vera (`tests/banco`: quella comune a tutte, programmi a caso con `SEMI=n`, schermo, tre notti di sonno, una scena 3D, la scrivania, programmi senza fine, coda piena, memoria che finisce, memoria del blocco, orologio, dati di un'altra app, buffer vuoti e lunghi), la frequenza, la tabella del firmware, i limiti (tanti registri, blocchi grandi, indirizzi finiti), due per lo schermo, quattro per la 12,5 (memoria della scheda, quale motore accendere, una lista che non finisce, tabelle piene).
- **Il pannello finto** (`tests/intel/screen.rs`) imita sei computer (un Ivy Bridge, tre Haswell, due Broadwell). Si ferma se un passo arriva fuori ordine o troppo presto, risponde male a metà dei messaggi, cambia idea su quanto forte vuole il segnale, a volte rifiuta il collegamento due volte; il firmware può averlo riacceso a modo suo, o il computer non essersi addormentato. 1440 sonni: l'immagine torna sempre, coi registri di prima.
- Guasti messi apposta nel driver, uno per volta (per la 7ª 140, per lo schermo 200, per la 12,5 217): restano nascosti solo quelli che non fanno danno, come una sveglia ripetuta o 32 byte presi in più.
- Un errore vero, trovato il 22/12/2026 provando la scheda NVIDIA finta e corretto: se un programma fermo da 5 secondi finiva proprio mentre lo si buttava via, il driver poteva credere finiti anche gli invii dopo, e lasciar riusare la loro memoria troppo presto. Ora la scheda finta lo fa sempre.
- `TRACCIA=file` scrive ogni comando letto: confrontati campo per campo con le descrizioni di Mesa (`genxml`), nessuna differenza.

Questo dice che il driver fa ciò che fanno Linux e Mesa, non che la scheda sia d'accordo. **Mai provato su una scheda vera.**

## 6. Fonti

Mesa (`src/intel`, MIT), il driver i915 di Linux (MIT), per la 7ª anche i manuali di Ivy Bridge e Haswell, per la 12ª il compilatore e il driver di calcolo di Intel (IGC e NEO, MIT) e i manuali pubblici, per la 12,5 anche `xe`, l'altro driver di Linux (MIT); elenco e licenza in [mesa-sources.md](mesa-sources.md). `ocloc` e `iga64` (pacchetti Ubuntu `intel-ocloc` e `libigc-tools`, MIT) servono solo da confronto: niente di loro è nel repo.
