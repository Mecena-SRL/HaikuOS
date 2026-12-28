# Diapason: scrivere, registrare e mixare musica

> Ivan, 22/12/2026: «deve essere sia un potente strumento e facile strumento per creare musica che per registrarla che per fare mix… garage band e pro tools allo stesso tempo». Disegni approvati: 73 schermi (`design/banco/`), censimento di dieci programmi in [studio/diapason-censimento.md](studio/diapason-censimento.md).

## 1. Chi fa che cosa

| Pezzo | Dove | Ruolo |
|---|---|---|
| Brano | `suite/src/diapason/mod.rs` | Tracce, pezzi, accordi, sezioni, ciclo. Un file di testo `.diapason`, leggibile, che si riapre anche con righe sconosciute. |
| Montaggio | `suite/src/diapason/monta.rs` | Tagliare, spostare, accorciare, copiare. Un pezzo accorciato tiene tutto il suo contenuto (`Region::skip`); chi arriva copre chi c'era e due pezzi non si sovrappongono mai. |
| Note | `suite/src/diapason/scrivi.rs` | Leggere e riscrivere le note di un pezzo, e le mosse su quelle scelte (`Song::{suonate, scrivi, muovi}`). |
| Musicisti | `musicisti.rs`, `gen.rs`, `studio.rs` | Le note di un pezzo: scritte a mano, o suonate da batterista e musicisti seguendo gli accordi. |
| La mano | `mano.rs` | Come una persona suona ciò che è scritto (§4). |
| Motore | `sound.rs`, `plugin.rs`, `carattere.rs` | Strumenti, effetti (`prisma::audio::fx`), mix, i quattro caratteri di tutto il brano (§11). |
| Brano di prova | `vento.rs` | «Vento di mare», 42 battute, 7 tracce, solo strumenti registrati. `suite/examples/brano.rs` lo suona su file e pesa il motore. |
| Strumenti registrati | `suite/suoni/` | Dalle raccolte libere a un file solo, fuori dal kernel: §4. |
| Finestra | `desk/src/apps/diapason/mod.rs` | Gesti, tasti, menu, annulla, salvataggio. `vista.rs` disegna, `mixer.rs` e `finestra.rs` il mixer e le finestre degli effetti, `note.rs` è il pannello delle note, `facile.rs` la modalità Semplice, `canta.rs` e `testo.rs` Registra a finestra intera e il testo da cantare, `suona.rs` manda il suono alla scheda. |
| Banco | `desk/src/banco.rs` | Colori, fader, manopole, misuratori, M e S: gli stessi per Diapason e, quando ci sarà, per Moviola. |

Regole:

- **La testina è la scheda.** Il motore calcola 200 ms in anticipo e segna quale istante del brano sta in ogni blocco; la testina e i misuratori mostrano quello che si sente adesso. Senza scheda il tempo passa lo stesso, muto.
- **Ogni gesto si annulla** (60 passi) e si vede dove finirà prima di lasciare. Esc lo ferma.
- **Le note di un pezzo si disegnano una volta** e restano finché cambiano brano o ingrandimento: mentre suona si muovono solo testina e misuratori.
- **Un comando che non c'è ancora non si mostra**, nemmeno spento: Registra arriva con la sua tappa.
- Il volume è in dB, 0 all'84% della corsa, 12 dB ogni 28%.

## 2. La 0.1 in sei tappe

1. **Il brano vero**: aprire, suonare, montare. Fatta.
2. Note e strumenti che si suonano (anche da una tastiera MIDI). La griglia a 960 tick per movimento c'è (i brani salvati a 24 si aprono e suonano uguali), gli strumenti registrati (§4) e il pannello delle note (§5) anche. Si suonano dal vivo (§6): tastiera MIDI, tasti del computer, tasti disegnati. Fatta.
3. Mixer ed effetti con le loro finestre (§7). Fatta.
4. Registrare, con le «prove» (§6). Fatta.
5. Accordi (§8, fatti), musicisti (§9, fatti), Semplice (§11) e Registra a finestra intera (§6), fatti.
6. Il brano esce (§12): «Condividi il brano», il brano finito e la consegna. Fatto: la 0.1 è completa.

## 3. Il formato degli effetti

Un cuore solo per effetto (`prisma::audio::fx`), che Diapason e Moviola chiamano direttamente. Fuori dal sistema lo stesso cuore si veste da **CLAP** (licenza MIT, contratto in C, valori con nome e unità), e da lì `clap-wrapper` ricava **Audio Unit** per Logic e **VST3** per gli altri. AAX (Pro Tools) no: chiede un accordo e una firma di Avid.

## 4. Strumenti registrati

Ivan al primo ascolto (22/12/2026): «si sente, molto midi». I suoni calcolati restano, perché non pesano niente; accanto ci sono registrazioni vere. Tutte sono **CC0**, cioè si possono usare, cambiare e ridistribuire senza condizioni, tranne il piano elettrico, che è **CC BY 4.0** e vuole il nome di chi l'ha fatto.

| Strumento | Raccolta | Che cosa ne prendiamo |
|---|---|---|
| Pianoforte Steinway B | VCSL (Versilian Studios) | 21 note, 3 forze |
| Piano elettrico (Rhodes Mark I del 1977) | [jRhodes3d](https://github.com/sfzinstruments/jlearman.jRhodes3d) di Jeffrey Learman, CC BY 4.0 | 15 note, 3 forze |
| Violini, viole, violoncelli | VSCO 2 Community Edition | 18 note tenute, chiuse ad anello; 15 pizzicate, 2 forze, 2 colpi |
| Flauto, clarinetto, corno, trombone, tromba | VSCO 2 Community Edition | 10-11 note tenute, 2 forze (il flauto una) |
| Sassofono tenore | VCSL | 23 note tenute, 2 forze |
| Arpa | VCSL | 23 note, 2 forze |
| Chitarra acustica | Shinyguitar (Karoryfer) | 17 note, 4 forze, 2 colpi |
| Chitarra elettrica (Gretsch, dentro l'amplificatore di Diapason) | Black and Green Guitars (Karoryfer) | 16 note, 3 forze, 2 colpi |
| Basso elettrico | Black and Blue Basses (Karoryfer) | 21 note, 2 forze, 2 colpi |
| Batteria, quattro microfoni mescolati | Virtuosity Drums (Versilian Studios) | 10 pezzi, fino a 9 forze e 4 colpi |
| Mani, shaker, tamburello, campanaccio (nella batteria) | VCSL | 2-8 colpi |

- `suite/suoni/raccolte.sh` scarica, `fai.py` sceglie, taglia, accorda e scrive `<strumento>.sfz` coi campioni in Opus: 47 MB in tutto. La sezione fiati è fatta di sassofono, tromba e trombone insieme, con gli stessi campioni. Le note tenute si chiudono dove le due onde vanno più d'accordo, se no si sente uno scatto a ogni giro (`anello`). Il rombo della stanza e il ronzio sotto la nota si tolgono (`pulisci`): un amplificatore li tirerebbe su. Una voce registrata libera non l'abbiamo trovata.
- **Nel sistema** sono un file solo, `strumenti.tar`, nella release `suoni-N` (workflow «suoni», quando cambia `suite/suoni/VERSIONE`). Lo si scarica una volta, da «Scarica quello vero» sotto il suono della traccia (`desk/src/apps/diapason/suoni.rs`): a tratti che non fermano la scrivania, si riprende dopo un'interruzione, e l'ultimo tratto si scrive solo se l'impronta è quella scritta nel codice. Sta in `/Library/Audio`, uguale per tutti gli utenti. Cambiati i suoni: si alza VERSIONE e si aggiornano indirizzo, `NOME` e `FILE`.
- **Prendono il posto del suono calcolato** (`Patch::recorded`): nel brano non si scrive niente, quindi lo stesso brano suona anche dove il file non c'è. Uno strumento entra quando ha tutti i suoi campioni, anche mentre si suona. Restano calcolati, perché una raccolta libera non l'abbiamo trovata: chitarra classica, basso slap e col plettro, spazzole, coro, organi elettrici.
- **Si apre solo ciò che si suona**: la mappa dello strumento, poi un campione per passo della scrivania (`Bank::record`, `Bank::step`). Ogni campione si apre lungo quanto la nota più lunga che lo suona, e con un canale solo se i due sono uguali: «Vento di mare» ne apre 212, 66 MB in memoria. Con meno di 48 MB liberi resta il suono calcolato e il pannello lo dice («Poca memoria. Riprova»); uno strumento che il brano non usa più lascia la memoria.
- **La mano** (`mano.rs`): con i suoni veri Ivan ha detto ancora «sono sempre midi» (22/12/2026), perché a suonarli era la griglia. Adesso il tempo lo tiene un batterista vero (`Presa`), e gli altri seguono dove cadono i suoi colpi (`Aria`), ognuno col suo ritardo e il suo tocco (`Mano`). La chitarra ha sei corde: pennate in giù e in su, e una corda suona finché non la si ripizzica (`chitarra`). Il pianoforte porta fuori la melodia e cambia il pedale a ogni accordo; gli archi legano e crescono col volume.
- **Due colpi non sono mai uguali** (`human` in `sound.rs`): da uno all'altro cambiano di un poco l'altezza (fino a 12 centesimi un tamburo, 3 una corda, niente il pianoforte), la forza e la chiarezza, e chi suona più piano di com'è stato registrato il campione suona anche più scuro. Sono opcode SFZ (`pitch_random`, `amp_random`, `fil_random`, `lpf_1p` con `fil_veltrack`), quindi li capisce anche uno strumento portato da fuori. Lo stesso brano rifatto esce identico.
- **Nove batteristi sono persone** (`gen.rs`, `prese/`, 16 KB in tutto): Luca, Giada, Marco, Nina, Sara, Bruno, Tony, Rosa e Leo suonano ognuno una registrazione sua, 32 battute (Sara 64), metà di strofa e metà di ritornello. Sopra 60 di forza leggono il ritornello; l'ultima battuta di una sezione è quella della rullata, se se ne vogliono; al minimo di complessità restano gli ottavi, al massimo tutte le note fantasma. Bruno va in terzine, e chi lo segue anche. Theo, Kai ed Elena (elettronica, trap, house) restano macchine: in quella musica la griglia è giusta.
- **I musicisti che seguono gli accordi** (`studio.rs`): basso, tastiere e chitarra leggono una parte a lettere (`PARTI`, due battute tranquille e due piene per stile) e la suonano dietro al batterista di quel punto del brano (`tempo`). Il basso porta all'accordo dopo con una nota della scala, la destra sulla tastiera cerca il rivolto più vicino, la chitarra prende posizioni vere (aperte o col barré), e «Tenuto» lega le note in comune fra un accordo e l'altro. I modelli pronti li suonano loro, tutti sugli stessi accordi.
- Le prese vengono dal [Groove MIDI Dataset](https://magenta.tensorflow.org/datasets/groove) di Google Magenta (Gillick, Roberts, Engel, Eck, Bamman, 2019), licenza [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/): si usa e si cambia citando chi l'ha fatta. Abbiamo unito i bordi dei piatti e del rullante al loro centro, tolto i piatti sfiorati dalle vibrazioni e alzato la cassa dove il pedale era tarato basso (`suite/suoni/presa.py`).
- L'ascolto si fa con `SUONI=cartella suite/target/release/examples/brano file.wav`, e con `MODELLO="Hip hop"` davanti per un modello pronto.

## 5. Le note

Sotto il brano, con due clic su un pezzo, con N o dal posto sotto del titolo. È un pannello solo per ogni strumento: la batteria ha i nomi dei tamburi al posto dei tasti (`scrivi::RITMO`, prima quelli che si suonano sempre).

- **Quello che si vede è quello che resta**: la mossa che la mano sta facendo (`Mossa`) disegna la prova e, quando lascia, scrive il brano. Il gruppo si ferma tutto insieme ai bordi del pezzo e della tastiera.
- **La mano**: portare, tirare un bordo, Alt per una copia, un riquadro per sceglierne tante; due clic mettono una nota o la tolgono, e con la matita (B) basta premere e tirare. Quella sotto la mano va sulla griglia, le altre la seguono. La forza si tira dagli steli in fondo, o dal pannello di lato.
- **I tasti vanno dove si è premuto per ultimo**, ai pezzi o alle note: lo dice la riga accesa sotto «Note». Frecce, Maiusc per un'ottava, Q per metterle a tempo.
- **Chi suona da sé** (batterista, musicisti, giri) mostra le sue note; la prima che si cambia ne fa un pezzo scritto, e si annulla.
- Il pezzo è tutto nella vista fino a otto battute; la rotella ingrandisce sugli accordi, va avanti sulla forza, sale e scende sulle note.

## 6. Suonare dal vivo

`desk/src/apps/diapason/vivo.rs`, sopra al motore di [audio.md](audio.md) §2 bis.

- **Un interruttore solo**, «Suona dal vivo» nel pannello di lato o Ctrl+K, e vale per la traccia scelta: scegliendone un'altra la mano la segue. Sotto c'è il ritardo letto dalla scheda e, se ce ne sono, gli effetti saltati perché farebbero aspettare. Esc smette.
- **Chi suona**: una tastiera MIDI collegata; i tasti del computer (la fila A S D sono i bianchi, quella sopra i neri, Z X l'ottava, C V la forza, Maiusc più forte); i tasti disegnati in fondo alla finestra, dove più giù si preme e più forte suona. Si accendono tutti nello stesso posto, da qualunque parte arrivi la nota (`Motore::giu`). Per la batteria c'è un riquadro per tamburo. Intanto Spazio, le frecce e le scorciatoie con Ctrl funzionano come sempre.
- **Una voce o una chitarra vera** si ascolta invece di suonarla («Ascoltati dal vivo»). Il microfono si apre solo quando lo si chiede: scegliere una voce mentre si suona il pianoforte spegne, e la R accesa sulla traccia dice quando è aperto. Senza cuffie tace, e lo scrive.
- **Lo strumento registrato si apre intero** (`Bank::record` con la traccia dal vivo): prima ciò che serve al brano, poi un colpo per ogni tasto, poi le altre forze, cinque secondi per campione. Se la memoria finisce suona con quelli che ha, ogni tasto col più vicino. Resta aperto finché non si suona altro.
- **Le note del pannello si sentono** premendole, scrivendole, portandole su e giù, e toccando i tasti a sinistra: la traccia si apre per quello e si richiude quattro secondi dopo.

### Registrare e le prove

`desk/src/apps/diapason/registra.rs`; il modello è in `suite/src/diapason/prove.rs`.

- **Il tasto rosso, o R** (Ctrl+R mentre si suona la batteria, che usa la R): accende la traccia scelta, conta una battuta col metronomo e parte. Mentre il brano suona comincia lì, dal movimento in corso; premuto di nuovo smette e il brano va avanti; Spazio ferma tutto. Se il ciclo è acceso si parte da dove gira. Corallo è solo ciò che si registra adesso: il tasto, la R della traccia, il pezzo che nasce.
- **Una nota sta dove si sentiva il brano quando il tasto è sceso.** Il giro della scheda segna l'ora di ogni colpo al fotogramma (`Filo` in `suona.rs`) e il brano, che è 40 ms avanti, dice che cosa si sentiva allora: la finestra lenta non sposta niente (nella prova, entro 4 ms). Chi anticipa la prima nota di un giro la ritrova in cima al suo giro. Il pedale tiene le note.
- **Il pezzo finisce con la battuta dell'ultima nota**, non dove ci si è fermati. Se nel brano non c'è altro che tenga il tempo, il metronomo resta acceso; la traccia che si registra tace dove sta nascendo la prova nuova.
- **La cartella** (`Track::prove`): suonando di nuovo nello stesso punto, o a ogni giro del ciclo, ciò che c'era e ciò che arriva restano come prove numerate, e si sente l'ultima, tranne dove ce n'è già una verde. La prima registrazione da sola è un pezzo qualunque. Il numero accanto al nome dice quante sono, la freccia le apre. Una prova è una riga; un'altra strofa ricomincia dalla prima.
- **La voce unica** sono i pezzi della traccia (`Track::regions`), ognuno col numero della prova da cui viene (`Region::prova`). Si sceglie toccando un blocco, il nome di una prova per intero, il numero scritto sul pezzo, o Alt e le frecce, anche mentre suona. I blocchi sono di due battute, o di una se si è suonato poco, e cominciano prima di chi anticipa il tempo (`Song::blocchi`). Il confine fra due prove si trascina ed è uno solo. Una nota ritoccata nella voce unica torna nella sua prova (`custodisci`). Tutto si annulla, e nel file le prove sono righe `cartella` e `prova`.
- **Quello che hai suonato senza registrare** si può tenere lo stesso, dal menu Brano: dov'era se il brano suonava, alla testina se era fermo (l'ultima frase, fino a una pausa di quattro secondi).

### Il microfono

`desk/src/apps/diapason/{registra,nastri}.rs`; il suono registrato è un `Nastro` (`suite/src/diapason/nastro.rs`).

- **Una traccia nuova «Voce» o «Chitarra dal vivo»** (il «+» sotto le tracce, il menu Brano o la Cerca), poi il tasto rosso: stessi gesti delle note, stesse prove. La forma d'onda nasce mentre si canta. Senza cuffie ci si registra lo stesso, solo non ci si sente.
- **Ciò che si registra non è ciò che si ascolta.** L'ascolto salta per restare vicino e tace se fischia; la registrazione legge la scheda per conto suo (`Cosa::Ascolta`, `Voce::raccogli`) e non perde fotogrammi: se ne manca qualcuno ci mette silenzio, così il resto non si sposta. Il posto nel brano viene dall'orologio della scheda, medio su tutte le letture, meno il ritardo dichiarato (nella prova con un microfono finto, entro un millesimo).
- **Un canale o due lo decide il suono** (`Canali`): uguali, o uno 30 dB sotto l'altro, vuol dire un microfono solo, e resta al centro.
- **Un file per registrazione**, WAV a 24 bit e 48 kHz, in `Musica/Diapason` di chi registra (`nastri::Casa`; nel kernel `kfs::NASTRI`). Si scrive mentre si canta: se il computer si spegne il file c'è. I giri del ciclo sono prove dello stesso file, da punti diversi; un giro in silenzio, o fermato prima di una battuta, non è una prova. Se cambia il tempo del brano le registrazioni lo seguono.
- **In memoria stanno intere solo le registrazioni che si sentono**, a 16 bit alzati fin dove si può (chi canta piano non perde niente); delle altre prove solo l'onda. All'apertura si leggono a tratti; un pezzo senza file, o senza memoria, lo dice e tace.
- **I tagli cadono sul fotogramma**: fra una prova e l'altra un passaggio di 10 ms, due parti dello stesso canto restano attaccate, ai bordi liberi 2 ms perché non scrocchi (`Song::sounds`).
- **Anche una voce si può tenere senza averla registrata**: degli ultimi sei minuti, se la traccia era accesa.

Provato nel kernel in QEMU con una scheda finta che ha il microfono attaccato all'uscita: si registra, si spegne, alla riaccensione la forma d'onda c'è e suona (`x86/scripts/test-registra.sh`).

Dal 23/12 i brani `.diapason` si salvano davvero sul disco: prima il kernel ne rifiutava il nome.

Mancano la scelta dell'ingresso (1, 2, o tutti e due), i confini dei blocchi sui respiri e la lettura dal disco mentre suona: oggi una registrazione che si sente occupa 6 MB al minuto per canale.

### L'evidenziatore e «Rifai solo quelle»

`desk/src/apps/diapason/segna.rs`; i colori stanno in `Track::segni` (`suite/src/diapason/segni.rs`), righe `segno` nel file.

- **3 verde (mi piace), 2 giallo (così così), 1 rosso (da rifare)**; lo stesso di nuovo lo toglie. Ogni colore ha la sua altezza, così si legge anche senza distinguere i colori. Il verde va da solo nella voce unica, e con due verdi vale l'ultimo.
- **A che cosa va il colore** (`da_segnare`): mentre suona, al blocco sentito un movimento fa, perché si preme un attimo dopo; mentre si registra, alla prova che sta nascendo; da fermi, al blocco sotto il puntatore, al pezzo scelto o alla testina. Passando sopra un blocco ci sono anche i tre segni da premere, e col tasto destro si colora una prova intera.
- **«Rifai solo quelle»** è l'ultima riga della cartella, da quando c'è un colore: tratteggiate, le frasi senza un verde o un giallo (`Song::da_rifare`; due blocchi vicini fanno una frase, fino a quattro battute). Si parte una battuta prima (in cima al brano la conta il metronomo), si registra solo la frase, si passa alla prossima e si ricomincia dalla prima che manca; un tratteggio premuto comincia da quella. Il colore dato nella battuta fra una frase e l'altra è della frase appena finita. Quando non ne manca nessuna si ferma da solo; una frase in silenzio, o lasciata a metà, non è una prova.

Mancano i colori proposti da intonazione e tempo e «Ascolta dove passi».

### Registra a finestra intera

`desk/src/apps/diapason/canta.rs`, la parola di mezzo nel titolo. Sono la stessa traccia, le stesse prove e gli stessi colori, larghi una sezione per volta (otto battute se è lunga); passando a Crea si ritrova la vista che si aveva.

- **Dall'alto in basso**: su quale traccia e, a parole, se il volume è giusto; il brano in piccolo, dove un clic porta lì e una riga dice il colore migliore di ogni frase; la prova che nasce, con in grigio davanti alla testina ciò che c'è già; le parole; le prove; il tasto grande, che conta le battute prima di partire. A destra quante frasi mancano e «Rifai solo quelle».
- **L'evidenziatore si passa**: scelto il colore in alto, un clic in fondo a una prova colora la frase, tirando si prendono le parole intere (senza testo, i movimenti). Sopra, l'onda si tocca per sentire quella prova.
- **«Tu» e «La musica»**: il primo è il volume della traccia, il secondo abbassa il resto solo per chi registra, e il brano resta com'è.
- **Uno strumento risponde appena lo si sceglie**, coi suoi tasti in fondo; un microfono si apre quando si comincia a registrare e si chiude andando via. C (o il ciclo) fa girare la parte che si vede: ogni giro è una prova.

### Il testo da cantare

`desk/src/apps/diapason/testo.rs`; il modello è in `suite/src/diapason/parole.rs` (`Song::versi`, righe `verso` nel file).

- **Si incolla tutto insieme**, una riga per frase, dalla parte che si vede (Ctrl+V o il tasto sotto la voce). Una strofa riempie la sua sezione: quattro righe in otto battute sono due battute l'una. Una riga vuota passa alla sezione dopo; il nome fra quadre, «[Ritornello]», porta a quella.
- **O si scrive una frase per volta**: un clic dove manca, Invio passa alla prossima. Un clic su una frase la riscrive, tirandola si sposta a mezzi movimenti senza salire sulle vicine.
- **Le parole si dividono la frase a sillabe** e in fondo resta il respiro (`Verso::parole`): quella da cantare adesso è forte, quelle che vengono sono grigie. Non seguono ancora la voce registrata: metterle a tempo da sole è un passo dopo.

## 7. Il mixer e gli effetti

«Mixa» (X) è un'altra disposizione dello stesso brano.

- **Canali.** Uno per traccia, poi Sala, Eco e Uscita, che sono canali veri (`Song::canale`): hanno effetti, volume e muto. Gli effetti che prima erano impliciti (ampli, eq, compressore della traccia) diventano piastre alla prima apertura, e il suono resta identico (`Song::esplicito`).
- **Piastre.** Un clic apre l'effetto, il punto lo accende, trascinandola si riordina o si porta su un altro canale (con Alt si copia), «+» aggiunge uno dei quattordici effetti di sistema.
- **Volume del brano.** Sopra al mixer, grigio fino all'obiettivo di −14 LUFS e ambra oltre. Si calcola a pezzetti quando il brano è fermo e gli strumenti registrati sono tutti aperti, a 24 kHz (a 16 sbagliava di quasi 3 dB).
- **Finestra di un effetto.** Prima e Dopo, Differenza (tenuta premuta fa sentire solo ciò che cambia), a volume pari, quanto effetto, entra ed esce. Il disegno è la materia dell'effetto: curva a punti per l'equalizzatore, storia del suono con la soglia da tirare per compressore, limitatore e porta, coda per il riverbero, ripetizioni per l'eco.
- **Ciò che si guarda non si salva.** La finestra manda al motore `Watch`; il motore risponde nel `Mark` con `Probe` (dentro, fuori, quanto stringe), senza chiedere memoria.

**Linee di volume e direzione** (`automa.rs`): in Crea, `V` o il selettore in testata (Pezzi, Volume, Direzione) mettono la linea sulle tracce. Un clic aggiunge un punto, si tira fra i due vicini, due clic lo tolgono; il menu del tasto destro toglie il punto o la linea. Il cursore di una traccia con la linea la sposta tutta. Nelle finestre piccole i valori di un effetto che non ci stanno si scorrono con la rotella.

## 8. Gli accordi

`desk/src/apps/diapason/armonia.rs`; il modello è in `suite/src/diapason/accordi.rs`. Si aprono con A, dal posto sotto del titolo o dal menu «Accordi».

- **Stanno in un posto solo**, `Song::chords`: una riga nel righello, da quando il pannello è aperto, e il pannello sotto il brano. Ogni accordo dice il nome (o il grado) e una parola: «a casa», «vuole tornare», «a sorpresa».
- **Le quattro voci**: il basso e tre note sopra, che si muovono meno che possono (`voci`, la stessa scelta dei musicisti, `studio::vicino`). Si vede quale nota resta ferma e quale scende.
- **La ruota delle quinte**: al centro la tonalità, fuori i maggiori, dentro i minori; accesi quelli di casa, uniti da un filo quelli che nel brano si seguono. Un tocco suona l'accordo e lo **prova**: si sente e si vede nel brano prima di metterlo. Le note che se ne vanno sono tratteggiate, quelle che arrivano piene, e ogni traccia dice quante cambiano. «Metti qui» o Invio lo mette, Maiusc+Invio al posto di tutti quelli uguali, Esc lascia com'era; due clic lo mettono subito. «Prima» e «Dopo» scelgono che cosa si vede e si sente, «Differenza» lascia l'altra sotto.
- **Le note scritte seguono** (`Song::metti_accordo`): il basso e le note dell'accordo vecchio passano a quelle del nuovo muovendosi il meno possibile, quelle di passaggio restano se stanno nella tonalità. I musicisti seguono da sé; batteria, giri e registrazioni non si toccano. Ogni traccia può seguire tutto, solo il basso o niente (`Track::segue`).
- **I confini si trascinano**, T divide l'accordo in due, Canc lo toglie e quello prima si allunga, + e − cambiano quante battute si vedono. «Giri pronti» ne mette quattro, nella tonalità del brano.
- **Riconoscere**: «Da una traccia» legge gli accordi dalle note scritte (`accordi_da`: 39 battute su 42 giuste dalla chitarra di «Vento di mare», almeno 34 dal pianoforte). «Dalla tastiera»: tre tasti premuti insieme mentre si suona dal vivo diventano l'accordo provato.

Mancano gli accordi letti da una registrazione, il basso diverso dalla fondamentale («Do/Mi»), la scelta della posizione, e la scheda «Tempo e tonalità»: cambiare tonalità oggi non trasporta le note.

## 9. I musicisti

`desk/src/apps/diapason/musica.rs`; il modello è in `suite/src/diapason/musicisti.rs`, che cosa suonano in `gen.rs` e `studio.rs`. Si aprono con P o dalla scheda «Musicisti» sotto il brano.

- **Una traccia si affida a una persona** (`Song::affida`): dodici batteristi, quattro bassisti, cinque fra tastiere e archi, quattro chitarristi, ognuno con un nome e due parole. Le note scritte diventano pezzi suonati da lei, forti e ricchi com'erano; cambiando persona i pezzi restano dove sono. «Suono io» la riporta a chi scrive.
- **La batteria dall'alto**: attorno a ogni tamburo la battuta gira in senso orario, dal battere in cima, un punto per sedicesimo, più grande se il colpo è più forte. Un tocco sul tamburo lo fa sentire; un tocco su un punto mette o toglie il colpo in ogni battuta del pezzo (`Groove::tuoi`), e resta anche se lei cambia idea.
- **Il quadrato**: piano o forte, semplice o ricco, un punto numerato per ogni parte del brano. Quanto forte si tira anche dalla linea sulla traccia: è lo stesso numero.
- **Di lato**: forza, ricchezza, quanto sta indietro sul tempo, le rullate, che cosa suona della batteria, e che cosa ascolta. Dove si canta lascia spazio: i tom e le note più fitte si tolgono. «Un'altra idea» (I) dice la stessa cosa in un altro modo, sei idee in tutto; «Fallo diventare note» le lascia scritte.

Mancano gli accenti degli archi per il batterista e i batteristi con le spazzole.

## 10. Lo strumento

`desk/src/apps/diapason/strumento.rs`, scheda «Suono» o tasto U. Lo strumento della traccia è disegnato e si suona col puntatore; mentre il brano va, si vede che cosa sta suonando.

- **Chitarra, basso, archi** (`Manico`): i tasti sono alle distanze vere (`1 − 2^(−n/12)`), le dita stanno dove le mette un chitarrista (`Chord::corde`), le corde a vuoto hanno un cerchietto, quelle mute una croce, chi suona vibra. Sul manico si preme una nota sola; dalla bocca in là si pizzica quello che c'è sotto le dita, e passandoci sopra si fa la pennata. Le corde lasciate si spengono dopo due secondi e mezzo.
- **Batteria** dall'alto (la stessa di «Musicisti»), **tastiera** per tutto il resto: più giù si preme, più forte suona.
- **Otto accordi pronti**: i sei che stanno di casa nella tonalità, più due a sorpresa.
- **Quattro manopole** (`Track::knob`), le stesse in ogni modalità: dicono com'è il suono a parole («chiara», «poca»), mai in numeri.

## 11. Semplice

`desk/src/apps/diapason/facile.rs`. Dal menu Vista, o dalla parola a destra nel titolo: Semplice o Avanzata. È lo stesso brano e la stessa finestra con meno cose; passare dall'una all'altra non cambia niente di quello che si è scritto, e la scelta resta (`dia_facile`).

- **La finestra**: niente pannelli ai lati, il tempo in minuti e secondi, R M e S solo sulla traccia scelta, scritte un punto più grandi. Il pannello sotto c'è sempre, e mostra solo le schede che servono a quella traccia.
- **Note**: solo le righe della tonalità, col nome della nota; quelle fuori scala che ci sono già hanno la loro riga. Una nota trascinata fuori si toglie. «A tempo» porta tutte le note del pezzo verso la griglia, o le lascia come sono state suonate.
- **Passi**, al posto delle note di una batteria: una battuta, cinque tamburi, sedici caselle. Un clic mette o toglie; il pieno dice quanto forte.
- **Accordi**: i giri pronti a sinistra, coi nomi degli accordi in questa tonalità, e la ruota a destra.
- **Mixa**: un cursore per traccia, quanta sala e quanta eco. A destra i **quattro caratteri** di tutto il brano (`suite/src/diapason/carattere.rs`): Naturale, Caldo, Aperto, Forte, e quanto. Ognuno è la stessa fila di cinque effetti di sistema in fondo all'uscita: in Avanzata si vedono e si aprono come tutti gli altri. «Senti com'era» fa sentire il brano senza, e la barra dice se è alto quanto gli altri brani. «Vento di mare» passa da −17,4 LUFS a −15,0 (Naturale), −14,4 (Caldo), −14,6 (Aperto) e −12,6 (Forte), senza superare −1 dB (`CARATTERE=0..3 suite/examples/brano`).

Il limitatore in fondo all'uscita è l'ultima cosa: il volume dell'uscita passa prima di lui (`prisma/src/audio/mix.rs`), se no alzandolo si supererebbe il tetto.

## 12. Il brano esce

Il modello in `suite/src/diapason/consegna.rs`; la finestra in `desk/src/apps/diapason/`: `consegna.rs` (il foglio e la fila), `finito.rs` (il brano finito), `tavola.rs` (la consegna). In Mixa, in Avanzata, le tre viste si scelgono in alto: Mixer, Brano finito, Consegna.

- **`Uscita`** fa un file un pezzetto per volta: il brano intero (`Mix::Intero`), senza voce, solo voce, una traccia sola, il gruppo per il film; tutto o una parte, con la coda degli effetti che si spegne nell'ultimo secondo. `Come` dice il formato, i bit, i campioni al secondo e quanta coda. La finestra ne calcola quanto la macchina regge senza rallentare, e intanto si continua a lavorare: il file è del brano com'era quando lo si è chiesto.
- **Le note** (`Mix::Note`, `scambio.rs`): con le tracce, dal foglio o dalla consegna, esce anche `Note.mid`, un file MIDI con tempo, tonalità, sezioni e una traccia per strumento col suo nome, il suono General MIDI più vicino, volume e posto. Le note sono quelle che si sentono: musicisti, loop ed effetti sulle note compresi. In Logic o altrove si trascina insieme alle tracce e il brano continua lì.
- **Il contrario**: Apri con › Diapason su un `.mid` ne fa un brano nuovo (`Song::da_midi`), coi nostri strumenti; il file resta com'è. Una traccia per canale, il pedale allunga le note, chi sta più forte va a 0 dB. Tempo, misura e tonalità sono quelli con cui il file comincia (qui il brano ne ha uno solo); oltre le 256 battute si taglia. Provato con 23 file di programmi diversi e, in uscita, con un lettore non nostro (`mido`).
- **I formati**: WAV a 24 o 16 bit (sfumati), a 44,1, 48 o 96 kHz; MP3 a 320 kbit/s con titolo, autore e copertina, scritto da noi (`prisma/src/audio/mp3/enc.rs`: blocchi corti sui colpi, rumore sagomato, durata esatta al campione). Contro LAME a 320 su tre canzoni vere il rumore rispetto alla soglia è circa pari. 110 secondi di musica con gli strumenti registrati escono in 14 secondi.
- **Le tracce sommate danno il brano prima degli effetti d'uscita**: ogni file parte dallo stesso istante, senza gli effetti dell'uscita, che lavorano su tutto insieme.
- **«Condividi il brano»** (in Mixa, in fondo a destra, e nel menu Brano): la copertina con il titolo sopra (otto paesaggi, tre astratte, le ultime immagini di chi usa il computer), titolo e autore che si riscrivono lì, un ascolto con «Com'era» e «Adesso», il volume a parole, e quattro scelte col loro peso: la canzone, alla massima qualità, la base, le tracce. Titolo, autore e copertina stanno nel brano (`titolo`, `autore`, `copertina`).
- **Dove finisce**: nella Musica di chi lo fa, sul disco (`consegna::Casa`, `kfs::CONSEGNE`). Un file che c'è già non si tocca: il nuovo prende un numero. Uno lasciato a metà si butta. La scrivania tiene in memoria solo l'inizio del file, che basta a vederlo (`Fs::add_casa`), e lo legge tutto quando lo si ascolta; cancellarlo o rinominarlo in File vale anche sul disco (`kfs::musica_segui`).
- **La consegna**: le parti in riga (tutto il brano, ogni sezione una volta), i mix in colonna, un punto dove li si vuole; dove un mix non ha niente il punto non c'è. Quanti file, come si chiamano e quanto pesano si vede prima. La tavola sta nel brano (`Song::tavola`) e si annulla. Le consegne si mettono in fila una dopo l'altra (`Consegna::dopo`), ognuna col brano com'era quando la si è chiesta.
- **Il brano finito** è l'uscita guardata da vicino: tono, larghezza e volume girano gli stessi effetti del mixer, che nascono al loro posto la prima volta che li si tocca (`Song::rifinisce`).
  - La fascia del tono è dove stanno di solito i brani finiti (Pestana, Ma e Reiss, «Spectral Characteristics of Popular Commercial Recordings 1950-2010», AES 135): larga 9 dB, a volume tolto. Ambra è solo ciò che ne esce.
  - Tutto viene da una misura sola fatta a riposo (`mixer::Volume`), a 48 kHz: volume, picco vero, 72 altezze col loro centro e i loro lati ogni quarto di secondo, quanto trattiene il limitatore. Mentre suona si vedono i tre secondi intorno alla testina, senza calcolare niente. Un punto tirato si aggiunge al disegno a conto fatto, e la misura vera arriva dopo, da sinistra a destra.
  - «Com'era» e «Adesso» si sentono a volume pari: il più forte si abbassa (`Engine::origlia` misura il brano prima degli effetti nello stesso giro).
  - «Come arriverà»: i servizi di musica in rete portano tutti a −14 LUFS e alzano solo finché il picco lascia un decibel (la regola di Spotify); televisione −23 (EBU R128), cinema −27.
- «Manda» non c'è: Messaggi porta allegati fino a 512 KB, e una canzone ne pesa dieci volte tanto.

## 13. Provare

- `cd desk && cargo test --release --lib diapason`; `cd suite && cargo test --release --features host diapason`.
- Immagini: `HAIKU_HOUR=21 desk/target/release/examples/preview 1680 1050 DIR diapason`; con `PUNTI="300,347;300,370"` apre anche le finestre degli effetti.
- Nel kernel, in QEMU con una scheda HDA: `x86/scripts/test-diapason.sh`; gli strumenti registrati, dallo scaricamento all'ascolto dopo un riavvio: `x86/scripts/test-suoni.sh strumenti.tar`; una canzone salvata, che si ritrova in Musica dopo un riavvio: `x86/scripts/test-condividi.sh`.

## 14. Che cosa manca, detto chiaro

- Il brano si calcola su un altro processore (`Engine::split`, [audio.md](audio.md) §6). «Vento di mare» prende circa un decimo di un core dell'host; in QEMU senza KVM i conti con la virgola sono molto più lenti, va a circa un quarto della velocità giusta e il suono è a pezzi.
- Cambiare il tempo mentre suona si sente quando si lascia il valore; volumi, panorami e tutto il resto subito.
- I campioni aperti restano in memoria finché il brano li usa: per brani grandi vanno letti dal disco mentre suonano.
- Provato in QEMU, mai su un PC vero.
- Diapason gira dentro la scrivania, non isolato come le app piccole: va spostato fuori prima di aprire plugin di altri.
- Il mixer e le finestre sono provati nell'anteprima e nelle prove automatiche, con una scheda finta: non in QEMU né su un PC vero. Mancano i bus creati a mano (platea) e la linea di volume dell'Uscita.
