# Moviola: censimento dei programmi di montaggio

Chiesto da Ivan il 22/12/2026: partire da Avid e capire ogni finestra e ogni funzione, poi lo stesso con Premiere, vedere che cosa è condiviso e che cosa è speciale, decidere che cosa vogliamo noi; con i blocchi in mano, semplificarli per la modalità bloccata senza rompere le altre. Stesse 12 aree di `diapason-censimento.md`, così alla fine si accomuna.

257 funzioni: 196 in comune fra Avid e Premiere, 15 solo di Avid, 33 solo di Premiere, 13 che nessuno dei due ha e che si prendono da Final Cut, DaVinci o iMovie. La colonna «Da noi» è una proposta: **166 da tenere, 68 da unire a un altro blocco, 23 fuori**. Diventano 41 blocchi.

**Tieni**: ha un posto suo, un comando, un gesto. **Unisci**: finisce dentro un blocco che fa già una cosa simile, o la fa il sistema. **Fuori**: non la facciamo, o più avanti. Modalità: S Semplice, A Avanzata, P Pro; minuscola vuol dire che funziona da sola, senza comandi in vista.

**Quanto è sicuro.** I nomi delle finestre vengono dalle guide e dalle note di versione in fondo; quelli col segno § sono conoscenza generale e vanno ricontrollati prima di scrivere il comportamento di un blocco. Solo funzioni e comportamenti: niente testi, disegni o icone presi dagli altri.

## 1. Banco

Finestre, schede, disposizioni, schermi.

| Finestra | Funzione | A che serve | Avid | Premiere | Altri | Comune o speciale | Blocco nostro | Da noi | Modalità |
|---|---|---|---|---|---|---|---|---|---|
| Banco | Pannelli agganciati in una finestra sola | ogni pannello ha un posto e i vicini si adattano | finestra unica dal 2019, strumenti che si agganciano | panels, dock | DaVinci: pannelli fissi; Final Cut: finestra unica | comune | Tessera | tieni | s A P |
| Banco | Schede nella stessa tessera | più pannelli uno sopra l'altro, si sceglie dal nome | bin e strumenti a schede (tab) | gruppi di pannelli, anche impilati | — | comune | Tessera | tieni | P |
| Banco | Pannello staccato | un pannello in un foglio suo, da mettere dove vuoi | strumenti flottanti (float) | floating window, Ctrl trascinando | DaVinci: oscilloscopi in una finestra a parte | comune | Tessera | tieni | P |
| Banco | Bordi e incroci che si trascinano | cambiare misura ai pannelli, all'incrocio due misure insieme | bordi dei pannelli | dividers e intersections | tutti | comune | Tessera | tieni | A P |
| Banco | Pannello a tutta misura | un tasto ingrandisce il pannello sotto il puntatore e poi lo rimette | — | Maximize Frame | DaVinci: Full Screen Timeline | solo Premiere | Tessera | tieni | A P |
| Banco | Disposizioni col nome | salvare il banco e richiamarlo con un tasto | Workspaces Edit, Color, Effects, Audio, tasti W1-W12 | 15 workspaces pronti più i tuoi | DaVinci: Layout Presets; Final Cut: Workspaces | comune | Disposizioni | tieni | A P |
| Banco | Torna alla disposizione salvata | rimettere tutto in ordine dopo aver spostato | Restore to Saved | Reset to Saved Layout | DaVinci: Reset UI Layout | comune | Disposizioni | unisci | A P |
| Banco | Pagine fisse per lavoro | una pagina per ogni mestiere, sempre uguale | — | Import, Edit, Export | DaVinci: Media, Cut, Edit, Fusion, Color, Fairlight, Deliver | solo Premiere | Disposizioni | tieni | A |
| Banco | Programma ridotto per ruolo | nascondere quello che a una persona non serve | ruoli e profili (versione Enterprise) | — | — | solo Avid | Disposizioni | unisci | S A P |
| Schermi | Secondo schermo | visore, tempo o strumenti sull'altro monitor | Workspaces per più monitor | pannelli flottanti, la configurazione si salva | DaVinci: Dual Screen; Final Cut: Secondary Display | comune | Disposizioni | tieni | A P |
| Schermi | Il film pulito a tutto schermo | l'immagine senza comandi, per il cliente o la TV | Full Screen Playback, uscita video | secondo monitor, Transmit § | DaVinci: Video Clean Feed; Final Cut: External Display | comune | Visore | tieni | S A P |
| Comandi | Tavolozza dei comandi | tutti i comandi in una finestra, da mettere su tasti e pulsanti | Command Palette (anche sul posto, Active Palette) | Button Editor dei monitor § | — | comune | Comandi | tieni | P |
| Comandi | Tastiera disegnata | vedere e cambiare le scorciatoie | Keyboard | Keyboard Shortcuts | Final Cut: Command Editor; DaVinci: Keyboard Customization § | comune | Comandi | tieni | A P |
| Comandi | Tasti degli altri programmi | chi arriva da Avid o Premiere ritrova le sue mani | tastiere di Premiere e di DaVinci | tastiere di Avid e di Final Cut § | DaVinci: idem § | comune | Comandi | tieni | A P |
| Comandi | Superfici di controllo | cursori e ruote veri sulla scrivania | Avid Dock, Avid S1 | Control Surface | DaVinci: i suoi pannelli § | comune | Comandi | fuori: più avanti, col motore delle periferiche | P |
| Comandi | Colori e luce del programma | più chiaro, più scuro, colore d'evidenza | luminosità e colori dell'interfaccia | Appearance | — | comune | Sistema | unisci | s a p |
| Comandi | Posti vuoti che dicono che cosa fare | un pannello senza niente ti spiega il primo passo | suggerimenti nei bin e nella timeline vuoti | «Importa per iniziare» § | iMovie: idem § | comune | Tessera | tieni | S A P |
| Comandi | Lezioni dentro il programma | imparare mentre lavori | suggerimenti, finestra delle novità | Learn | Final Cut: progetto di prova | comune | Sistema | unisci | S A P |

## 2. Materiale

Riprese, suoni, film e da dove arrivano.

| Finestra | Funzione | A che serve | Avid | Premiere | Altri | Comune o speciale | Blocco nostro | Da noi | Modalità |
|---|---|---|---|---|---|---|---|---|---|
| Contenitori | Contenitori | raccogliere riprese, suoni e film in cartelle | Bins, Bin Container | Project panel, bins | DaVinci: Media Pool; Final Cut: librerie ed eventi | comune | Materiale | tieni | S A P |
| Contenitori | Più contenitori aperti insieme | confrontare e spostare da uno all'altro | ogni bin è una finestra o una scheda | bin in una scheda o un pannello suo | — | comune | Materiale | tieni | P |
| Contenitori | Vista a fotogrammi | riconoscere la ripresa e scorrerla col puntatore | Frame view | Icon view | Final Cut: skimming | comune | Materiale | tieni | S A P |
| Contenitori | Vista a elenco | dati in colonna, ordinare, filtrare | Text view, colonne tue | List view | tutti | comune | Materiale | tieni | A P |
| Contenitori | Vista libera | mettere le riprese in giro come foto su un tavolo | Frame view, fotogrammi spostabili | Freeform view | — | comune | Materiale | tieni | P |
| Contenitori | Vista a copione | la ripresa con accanto il testo delle note | Script view | — | — | solo Avid | Materiale | unisci | P |
| Contenitori | Colonne e viste salvate | tornare in un attimo alle colonne che ti servono | Bin Views | Metadata Display § | Final Cut: Column Sets | comune | Materiale | unisci | P |
| Contenitori | Colori sulle riprese | distinguere scene, camere, giornate | colori dei clip | Labels | DaVinci: Clip Color, Flags § | comune | Materiale | tieni | A P |
| Contenitori | Cuore e scarta, parole chiave | dire subito quali riprese sono buone | — | — | Final Cut e iMovie: Rate, Keywords | solo altri | Materiale | tieni | S A P |
| Contenitori | Raccolte che si riempiono da sole | una regola («con Anna», «preferite») e la cartella si aggiorna | — | Search bin § | Final Cut: Smart Collections; DaVinci: Smart Bins § | solo Premiere | Materiale | tieni | A P |
| Contenitori | Cerca e setaccia | trovare per nome, data, colore, qualunque colonna | Find Bin, Sift, ricerca nelle colonne | Search panel | tutti | comune | Materiale | unisci | S A P |
| Contenitori | Cerca per quello che si vede | scrivi «barca al tramonto» e trovi la ripresa | — | Media Intelligence: immagini, suoni, riprese simili | Final Cut: ricerca visiva § | solo Premiere | Materiale | fuori: più avanti, serve un motore che riconosce le immagini | S A P |
| Contenitori | Parte di una ripresa col suo nome | tenere solo il pezzo buono di una ripresa lunga | Subclips | Subclips | DaVinci: Subclips | comune | Materiale | unisci | A P |
| Contenitori | Metti in fila | le riprese scelte diventano un premontato | AutoSequence | Automate to Sequence | DaVinci: Source Tape | comune | Materiale | tieni | S A P |
| Contenitori | Unire suono e immagine registrati a parte | il suono buono del registratore va sotto la ripresa giusta | AutoSync §, gruppi per forma d'onda | Merge Clips, Synchronize | Final Cut: Sync Audio and Video | comune | Materiale | tieni | s A P |
| Contenitori | Aprire i file di chi li conserva | vedere e togliere i media che non servono più | Media Tool | Media Cache | Final Cut: Manage Render Files | comune | Materiale | unisci | P |
| Scheda | Dati della ripresa | macchina, obiettivo, scena, take, note | Inspector, colonne | Metadata, Info | DaVinci: Metadata Editor; Final Cut: Info | comune | Aspetto | tieni | A P |
| Importa | Sfogliare e vedere prima di prendere | entrare nella scheda della camera e scegliere | Source Browser | Media Browser, Import | DaVinci: Media Storage; Final Cut: Import | comune | Materiale | unisci | S A P |
| Importa | Collegare o copiare | lasciare i file dove sono, o portarli nel progetto | Link, Import | Ingest | Final Cut: Leave files in place | comune | Materiale | tieni | s A P |
| Importa | Copie leggere | montare fluido anche file pesantissimi | proxy a due risoluzioni | Proxy | tutti | comune | Materiale | tieni | s A P |
| Importa | Preparare e raccogliere i file | tutto in un formato e in un posto solo | Consolidate, Transcode | Project Manager § | Final Cut: Consolidate; DaVinci: Media Management § | comune | Materiale | tieni | A P |
| Importa | Ricollegare i file spostati | il film ritrova le riprese che hanno cambiato posto | Relink, Dynamic Relink | Relink, Offline | tutti | comune | Materiale | tieni | S A P |
| Importa | Materiale da comprare | musica, filmati e modelli in vendita | Marketplace | Stock § | Final Cut: Content Hub | comune | — | fuori: niente vendite dentro il programma | — |
| Importa | Biblioteche nella nuvola | colori, grafica e riprese in rete | Content Core | Libraries | — | comune | — | fuori: niente che funzioni solo con un abbonamento | — |
| Importa | Immagini e suoni inventati | generare quello che non hai girato | — | Generative tools | Final Cut: Image Playground | solo Premiere | — | fuori: il film è quello girato | — |
| Copione | Copione legato alle riprese | ogni battuta sa in quali riprese è stata detta | Script window, ScriptSync AI | — | — | solo Avid | Copione | tieni | P |
| Copione | Trascrizione delle voci | leggere quello che si dice, chi parla | Transcript Tool | Text panel, Transcript | DaVinci: Transcribe § | comune | Copione | tieni | A P |
| Copione | Trovare una frase | cerchi le parole, arrivi al fotogramma | PhraseFind AI | ricerca nella trascrizione | — | comune | Copione | unisci | A P |
| Copione | Montare dal testo | scegli o cancelli le frasi e il film segue | dalla trascrizione alla sequenza | Text-Based Editing, Paper Edit | DaVinci: dalla trascrizione § | comune | Copione | tieni | A P |
| Copione | Togliere pause ed esitazioni | via i silenzi e gli «ehm» in un colpo | — | Delete pauses, filler words | DaVinci: Remove Silence § | solo Premiere | Copione | unisci | S A P |

## 3. Ascolto e visione

Visori, riproduzione, confronto.

| Finestra | Funzione | A che serve | Avid | Premiere | Altri | Comune o speciale | Blocco nostro | Da noi | Modalità |
|---|---|---|---|---|---|---|---|---|---|
| Visore | Il film | vedere quello che stai montando | Composer, lato Record | Program Monitor | tutti | comune | Visore | tieni | S A P |
| Visore | La ripresa prima di montarla | guardarla, segnare inizio e fine | Composer, lato Source; pop-up monitor | Source Monitor | Final Cut: Event Viewer; DaVinci: Source Viewer | comune | Visore | unisci | S A P |
| Visore | Le ultime riprese aperte | tornare a una ripresa senza cercarla | menu del Source monitor | menu del Source Monitor § | — | comune | Visore | unisci | A P |
| Visore | Tutte le riprese come un nastro solo | scorrere la giornata intera senza aprire niente | — | — | DaVinci: Source Tape | solo altri | Visore | tieni | S A P |
| Visore | Forma d'onda al posto dell'immagine | scegliere il punto a orecchio | Waveform Map | onda nel Source Monitor § | — | comune | Visore | unisci | A P |
| Visore | Spostare, ingrandire, ritagliare sull'immagine | si prende l'immagine e la si mette a posto | maniglie degli effetti | maniglie nel Program Monitor | Final Cut: Transform, Crop, Distort | comune | Visore | tieni | S A P |
| Visore | Guide, righelli, zone sicure | tenere titoli e volti dove si vedono | griglie e zone sicure § | Guides, Safe Margins, Snap | DaVinci: Safe Area § | comune | Visore | tieni | A P |
| Visore | Dati sopra il visore, non sul film | leggere camera, timecode, nome | righe di dati sopra i monitor | Overlays | Final Cut: Viewer Overlays | comune | Visore | unisci | A P |
| Visore | Ingrandire il quadro | controllare il fuoco | Reduce, Enlarge | Zoom level | tutti | comune | Visore | unisci | S A P |
| Visore | Qualità della riproduzione | scendere di qualità per non perdere fotogrammi | Video Quality Menu | Playback Resolution | DaVinci: Timeline Proxy § | comune | Visore | unisci | s a P |
| Visore | Fotogrammi persi | sapere se quello che vedi è fluido davvero | segni di riproduzione sopra la timeline | Dropped Frame Indicator | — | comune | Visore | unisci | P |
| Visore | Comandi disegnati a parte | scegliere quali pulsanti stanno sotto il visore | pulsanti del Composer, dalla palette | Button Editor § | — | comune | Riga dei comandi | tieni | P |
| Riproduzione | Riproduci, passo, inizio e fine | muoversi nel film | pulsanti e tasti | pulsanti e tasti | tutti | comune | Riga dei comandi | tieni | S A P |
| Riproduzione | J K L | indietro, fermo, avanti, sempre più veloce | J-K-L | J-K-L | tutti | comune | Riga dei comandi | tieni | S A P |
| Riproduzione | Scorrere col puntatore | passi sopra e l'immagine corre | — | hover scrub sulle miniature | Final Cut e iMovie: Skimming | solo Premiere | Riga dei comandi | tieni | S A P |
| Riproduzione | Riproduci da qui a qui, in giro | riascoltare un punto finché va bene | Play In to Out, Play Loop § | Play In to Out, Loop § | tutti | comune | Riga dei comandi | unisci | A P |
| Riproduzione | Timecode grande | leggere il tempo da lontano, con più righe insieme | Timecode window | Timecode panel | Final Cut: finestra del timecode | comune | Riga dei comandi | tieni | P |
| Confronto | Prima e dopo, due momenti insieme | uguagliare due inquadrature | tre monitor del colore, split | Comparison View | Final Cut: Comparison Viewer; DaVinci: Wipe, Split Screen | comune | Confronto | tieni | A P |
| Confronto | Visori che scorrono insieme | tenere allineate ripresa e film | Gang | Gang Source and Program | DaVinci: Gang Viewers § | comune | Confronto | unisci | P |
| Confronto | Dal film alla ripresa | aprire la ripresa intera da cui viene il fotogramma | Match Frame, Reverse Match Frame | Match Frame, Reverse Match Frame § | Final Cut: Reveal in Browser | comune | Visore | tieni | A P |
| Multicamera | Gruppo di camere | più riprese dello stesso momento, allineate | Group clips | Multi-Camera Source Sequence | Final Cut: Multicam; DaVinci: Multicam | comune | Multicamera | tieni | A P |
| Multicamera | Tutte le camere insieme | vedi tutte le inquadrature e tocchi quella giusta | quattro o nine split | Multi-Camera view | tutti | comune | Multicamera | tieni | A P |
| Multicamera | La camera segue chi parla | il primo giro lo fa il computer | Multicam Auto Cut | — | DaVinci: Multicam SmartSwitch | solo Avid | Multicamera | tieni | A P |
| Speciali | Video a 360 gradi | girare lo sguardo dentro la ripresa | — | VR Video § | Final Cut: 360-degree video | solo Premiere | — | fuori: lo usano in pochi, pesa per tutti | — |
| Speciali | Video in rilievo | due occhi, due immagini | Stereoscopic 3D | — | Final Cut: Spatial video; DaVinci: Stereoscopic 3D | solo Avid | — | fuori: lo usano in pochi, pesa per tutti | — |

## 4. Tempo

La linea del tempo e le sue viste.

| Finestra | Funzione | A che serve | Avid | Premiere | Altri | Comune o speciale | Blocco nostro | Da noi | Modalità |
|---|---|---|---|---|---|---|---|---|---|
| Linea del tempo | Tempo a tracce | righe fisse per immagine e suono, i pezzi stanno dove li metti | Timeline | Timeline | DaVinci: Edit | comune | Tempo | tieni | A P |
| Linea del tempo | Tempo magnetico | i pezzi stanno attaccati, quelli legati li seguono, niente buchi | — | — | Final Cut: Magnetic Timeline; iMovie | solo altri | Tempo | tieni | S A P |
| Linea del tempo | Il film intero sopra, il dettaglio sotto | sapere sempre dove sei senza ingrandire e rimpicciolire | Sequence Map | — | DaVinci: Cut, due linee del tempo | solo Avid | Tempo | tieni | S A P |
| Linea del tempo | Viste salvate | un modo di guardare il tempo per ogni lavoro | Timeline Views | preset di altezza e di visualizzazione | — | comune | Tempo | tieni | A P |
| Linea del tempo | Altezza delle tracce | grande quella su cui lavori, piccole le altre | altezza per traccia | minimize, expand tracks | tutti | comune | Testa di traccia | tieni | A P |
| Linea del tempo | Ingrandire e seguire la testina | dal film intero al fotogramma | Focus, scale bar | barra dello zoom | tutti | comune | Tempo | tieni | S A P |
| Linea del tempo | Più film aperti insieme | passare da un montaggio all'altro | — | sequenze in schede | DaVinci: Stacked Timelines | solo Premiere | Progetto | unisci: più film nello stesso progetto, con le stesse riprese; ci si passa dal nome in alto | S A P |
| Linea del tempo | Guardare la ripresa come linea del tempo | la ripresa srotolata, con le sue tracce | Toggle Source/Record in Timeline | sequenza aperta come sorgente § | DaVinci: Source Timeline | comune | Tempo | unisci | P |
| Tracce | Blocca, muto, solo, spegni | decidere che cosa si tocca e che cosa si sente | Track Control Panel | testata delle tracce, personalizzabile | tutti | comune | Testa di traccia | tieni | A P |
| Tracce | Dove arriva quello che inserisco | scegliere la traccia di arrivo di immagine e suono | track selectors, patching | source patching, track targeting | DaVinci: Destination | comune | Testa di traccia | unisci | P |
| Tracce | Tracce legate fra loro | tagli qui e le altre restano a tempo | sync locks, sync breaks | sync lock | DaVinci: Auto Track Selector | comune | Testa di traccia | unisci | s a P |
| Tracce | Ruoli | dialoghi, musica, effetti: colore, ordine, esportazione | — | tipi di suono di Essential Sound | Final Cut: Roles, Audio Lanes | solo Premiere | Testa di traccia | tieni | s A P |
| Pezzi | Fotogrammi, onda, nome | decidere che cosa si vede sul pezzo | Fast Menu: fotogrammi, onda a tre altezze, testi | chiave inglese: 17 voci | Final Cut: Clip Appearance | comune | Pezzo | tieni | s A P |
| Pezzi | Colore per traccia, camera, ripresa | capire a colpo d'occhio da dove viene | Clip Color, Source Clip Color, colore della traccia | Label colors | Final Cut: colore dei ruoli | comune | Pezzo | tieni | A P |
| Pezzi | Segno degli effetti sul pezzo | vedere che cosa è stato ritoccato | icone degli effetti | FX badges | tutti | comune | Pezzo | tieni | s A P |
| Pezzi | Fotogrammi usati due volte | non ripetere la stessa inquadratura per sbaglio | Dupe Detection | Show Duplicate Frames | Final Cut: Duplicate Ranges | comune | Pezzo | tieni | P |
| Pezzi | Tagli che non tagliano niente | ritrovare e ricucire i tagli inutili | segno sul taglio (add edit) | Show Through Edits | — | comune | Pezzo | unisci | P |
| Pezzi | Curve sul pezzo | volume e movimento disegnati sopra | fotogrammi chiave nella timeline | Video e Audio Keyframes, uno per volta dal segno «fx» | Final Cut: Video Animation, una fascia per effetto; DaVinci: Keyframes e Curves in un cassetto | comune | Curve nel tempo | tieni: solo sotto il pezzo scelto | A P |
| Pezzi | Film dentro il film | chiudere una scena in un pezzo solo | sequenze annidate, collapse § | Nest | Final Cut: Compound Clip; DaVinci: Compound Clip | comune | Gruppo | tieni | A P |
| Pezzi | Un foglio di regolazione sopra tutto | un effetto che vale per quello che sta sotto | effetto su traccia vuota § | Adjustment Layer | Final Cut: Adjustment Clip; DaVinci: Adjustment Clip | comune | Gruppo | tieni | A P |
| Pezzi | Prove nello stesso posto | tre versioni di un'inquadratura, scegli guardando | — | — | Final Cut: Auditions; DaVinci: Take Selector | solo altri | Gruppo | tieni | A P |
| Segni | Segnalibri | un colore, una nota, un punto da ricordare | Markers, 16 colori, finestra dei segni | Markers panel | tutti | comune | Indice | tieni | S A P |
| Segni | Elenco del film | tutti i pezzi, titoli e segni in una lista che ti porta lì | Timeline Finder | Sequence Index | Final Cut: Timeline Index; DaVinci: Edit Index | comune | Indice | tieni | A P |
| Segni | Note sul pezzo | scrivere che cosa manca, sul pezzo stesso | Timeline Clip Notes | — | Final Cut: Notes | solo Avid | Indice | unisci | A P |
| Segni | Capitoli | i punti a cui saltare nel film finito | — | Chapter markers | Final Cut: Chapter markers | solo Premiere | Indice | unisci | S A P |

## 5. Taglio

Inserire, spostare, accorciare, agganciare.

| Finestra | Funzione | A che serve | Avid | Premiere | Altri | Comune o speciale | Blocco nostro | Da noi | Modalità |
|---|---|---|---|---|---|---|---|---|---|
| Inserire | Inserire spingendo | entra e gli altri si spostano a destra | Splice-in | Insert | Final Cut: Insert | comune | Dove lo metto | tieni | S A P |
| Inserire | Inserire coprendo | copre quello che c'è, la durata non cambia | Overwrite | Overwrite | Final Cut: Overwrite | comune | Dove lo metto | tieni | A P |
| Inserire | In coda | va in fondo al film | — | — | Final Cut: Append; DaVinci: Append at End | solo altri | Dove lo metto | tieni | S A P |
| Inserire | Sopra, legato | sta sopra un pezzo e lo segue | — | — | Final Cut: Connect; iMovie: Cutaway; DaVinci: Place on Top | solo altri | Dove lo metto | tieni | S A P |
| Inserire | Al posto di | prende il posto di un pezzo e tiene la durata | Replace | Replace With Clip § | Final Cut: Replace; iMovie: Replace | comune | Dove lo metto | tieni | S A P |
| Inserire | A misura | cambia velocità per riempire lo spazio giusto | Fit to Fill § | Fit to Fill § | DaVinci: Fit to Fill | comune | Dove lo metto | unisci | P |
| Inserire | Punto contro punto | allineare un gesto a un suono | Sync Point Editing | — | DaVinci: Smart Insert | solo Avid | Dove lo metto | unisci | P |
| Inserire | Al suo minuto | il pezzo va dove dice il suo timecode | Spot to Timecode | — | — | solo Avid | Dove lo metto | unisci | P |
| Inserire | Inizio e fine da portare dentro | prendere solo la parte buona, su ripresa e film | Mark In, Mark Out | In, Out | tutti | comune | Attrezzo | tieni | s A P |
| Togliere | Togli e chiudi il buco | il resto del film si avvicina | Extract | Extract, Ripple Delete | tutti | comune | Attrezzo | tieni | S A P |
| Togliere | Togli e lascia il buco | il resto del film non si muove | Lift | Lift | Final Cut: Replace with Gap | comune | Attrezzo | unisci | A P |
| Togliere | Dividi | tagliare in due sotto la testina o sotto il puntatore | Add Edit | Razor, Add Edit | tutti | comune | Attrezzo | tieni | S A P |
| Spostare | L'attrezzo che cambia col punto | uno solo: fa la cosa giusta secondo dove lo appoggi | Smart Tool | Selection con Ctrl e Alt | DaVinci: Trim Edit Mode; Final Cut: Trim | comune | Attrezzo | tieni | S A P |
| Spostare | Spinge o Libero | gli altri pezzi si spostano oppure restano dove sono | frecce e rulli gialli o rossi | Ripple contro Selection | Final Cut: Position | comune | Attrezzo | tieni | s A P |
| Spostare | Accorciare da un lato | tirare il bordo di un pezzo | rullo singolo, Ripple Trim | Ripple Edit | tutti | comune | Attrezzo | unisci | S A P |
| Spostare | Spostare il taglio fra due pezzi | uno si allunga e l'altro si accorcia | doppio rullo | Rolling Edit | tutti | comune | Attrezzo | unisci | S A P |
| Spostare | Cambiare la parte che si vede | il pezzo resta lì, dentro scorre la ripresa | Slip | Slip | tutti | comune | Attrezzo | unisci | S A P |
| Spostare | Far scivolare fra i vicini | il pezzo si sposta e i vicini si adattano | Slide | Slide | tutti | comune | Attrezzo | unisci | A P |
| Spostare | Suono e immagine che non tagliano insieme | la voce arriva prima, o resta dopo | prelap, postlap, overlap | tagli J e L | Final Cut: Split Edits | comune | Attrezzo | tieni | S A P |
| Spostare | Scegli tutto da qui in poi | spostare il resto del film in blocco | Select Right, Select Left § | Track Select | Final Cut: Select Forward | comune | Attrezzo | unisci | A P |
| Spostare | Calamita | i bordi si agganciano a testina, tagli e segni | Snap to Edit | Snap | tutti | comune | Attrezzo | tieni | S A P |
| Spostare | Suono e immagine legati | si muovono insieme, o ognuno per sé | Link Selection | Linked Selection | Final Cut: Detach Audio | comune | Attrezzo | tieni | S A P |
| Spostare | Gruppo di pezzi | muoverli tutti come uno | — | Group | DaVinci: Link Clips | solo Premiere | Gruppo | unisci | A P |
| Rifinire | Rifinire il taglio ascoltando | il punto gira in continuo e lo sposti coi tasti | Trim Mode, J-K-L Trim | Trim Mode, Dynamic Trimming | DaVinci: Dynamic Trim; Final Cut: Precision Editor | comune | Taglio fine | tieni | S A P |
| Rifinire | Due o quattro fotogrammi mentre tiri | vedi l'ultimo che esce e il primo che entra | four-frame display | composite preview durante il trim | Final Cut: Two-up display | comune | Taglio fine | tieni | s A P |
| Rifinire | Un fotogramma o dieci alla volta | piccoli passi coi tasti | trim di uno e di dieci | trim di uno e di molti | tutti | comune | Taglio fine | unisci | S A P |
| Rifinire | Taglia fino alla testina | via quello che c'è prima, o dopo | Top, Tail, Extend | Ripple Trim to Playhead §, Extend Edit | Final Cut: Trim Start, Trim End | comune | Taglio fine | tieni | S A P |
| Rifinire | Sotto il fotogramma | suono più preciso dell'immagine | automazione sotto il fotogramma | Audio Time Units § | DaVinci: Fairlight; Final Cut: un ottantesimo di fotogramma | comune | Taglio fine | tieni | A P |
| Passaggi | Passaggio sul taglio | dissolvenza con un tasto, poi si cambia | Quick Transition | Default Transition | tutti | comune | Pezzo | tieni | S A P |
| Passaggi | Dissolvenza dal bordo | si tira l'angolo del pezzo | Head Fade, Tail Fade | fade handles, suono e immagine | Final Cut: Fade handles; DaVinci: Fade handles | comune | Pezzo | tieni | S A P |
| Velocità | Più lento, più veloce | cambiare passo, anche a tratti e con curve | Timewarp, Motion Effect | Rate Stretch, Time Remapping | Final Cut: Retime; DaVinci: Retime Controls | comune | Velocità | tieni | S A P |
| Velocità | Fermo immagine | il quadro si ferma e il film va avanti | Freeze Frame § | Freeze Frame | tutti | comune | Velocità | unisci | S A P |
| Velocità | Al contrario, replay | rivedere un momento | Reverse Motion § | Reverse Speed § | iMovie: Instant Replay; Final Cut: Rewind | comune | Velocità | unisci | S A P |
| Velocità | Allungare inventando i fotogrammi | due secondi che non hai girato | — | Generative Extend | — | solo Premiere | — | fuori: il film è quello girato | — |
| Aiuti | Ritrovare i tagli in un filmato finito | un file unico torna a pezzi | — | Scene Edit Detection | DaVinci: Scene Cut Detection; Final Cut: Detect Edits | solo Premiere | Attrezzo | tieni | S A P |
| Aiuti | Tagli a tempo di musica | i pezzi si agganciano ai colpi | — | solo nell'app per telefono | Final Cut: le battute su tutto il film; DaVinci: Beat Detection, a pagamento; iMovie: Beat markers § | solo altri | Attrezzo | tieni | S A P |
| Aiuti | Cambiare tanti pezzi insieme | una modifica sola per cento pezzi | effetto salvato, due clic sui pezzi scelti (Bulk Edit rinomina soltanto) | Properties su più clip | Final Cut: selezione multipla | comune | Aspetto | tieni | A P |
| Aiuti | Copia l'aspetto | colore, volume ed effetti da un pezzo all'altro | effetto trascinato su più clip | Paste Attributes § | iMovie: Copy effects; DaVinci: Paste Attributes | comune | Aspetto | tieni | S A P |

## 6. Suono

Mixer, catena, misuratori.

| Finestra | Funzione | A che serve | Avid | Premiere | Altri | Comune o speciale | Blocco nostro | Da noi | Modalità |
|---|---|---|---|---|---|---|---|---|---|
| Mixer | Mixer delle tracce | un cursore per traccia, più quello del film | Audio Mixer | Audio Track Mixer | DaVinci: Fairlight Mixer; Final Cut: nessun mixer, i ruoli | comune | Mixer | tieni | A P |
| Mixer | Mixer del pezzo | il cursore lavora sul pezzo sotto la testina | Audio Mixer, Clip | Audio Clip Mixer | — | comune | Mixer | unisci | P |
| Mixer | Gruppi e mandate | tutte le voci in un cursore, un riverbero per tutti | cursori legati, fino a dieci gruppi | submix, sends | DaVinci: FlexBus | comune | Mixer | tieni | P |
| Mixer | Scrivere i volumi ascoltando | muovi i cursori e il film li ricorda | Auto, Live | Read, Latch, Touch, Write | DaVinci: Automation | comune | Mixer | tieni | P |
| Mixer | Destra e sinistra | mettere il suono nello spazio | Pan | Pan | tutti | comune | Mixer | unisci | A P |
| Mixer | Canali: mono, stereo, 5.1 | dire a ogni canale dove deve andare | tracce multicanale | Channel mapping | Final Cut: Audio Channels | comune | Mixer | tieni | s A P |
| Mixer | Suono tutto intorno | altoparlanti attorno e sopra | 5.1 e 7.1 | Ambisonics | DaVinci: Atmos §; Final Cut: Surround | comune | Mixer | fuori: più avanti, col motore audio | P |
| Pezzo | Volume sul pezzo | una linea da alzare, con i suoi punti | Clip Gain, fotogrammi chiave | linea del volume | tutti | comune | Pezzo | tieni | S A P |
| Pezzo | Sentire mentre scorri | trovare la parola col puntatore | Audio Scrub | Audio Scrub § | Final Cut: Audio Skimming | comune | Riga dei comandi | unisci | s A P |
| Misuratori | Livelli | vedere se è troppo forte | Audio Tool: due scale, il picco che resta | Audio Meters | Final Cut: rosso anche sull'onda; tutti | comune | Misuratori | tieni | S A P |
| Misuratori | Quanto è forte per la TV o il web | la misura che chiedono emittenti e siti (LUFS) | con un'aggiunta (RX Loudness Control) | Loudness Meter, un effetto | DaVinci: Loudness, con la curva; Final Cut: MultiMeter, un effetto | comune | Misuratori | unisci | A P |
| Catena | Equalizzatore | togliere il rimbombo, dare chiarezza | Audio EQ | Parametric EQ § | Final Cut: Equalizer; DaVinci: EQ | comune | Catena | tieni | A P |
| Catena | Compressore, limite, sibilanti | tenere la voce sempre alla stessa forza | AudioSuite, AAX | Dynamics § | DaVinci: Dynamics | comune | Catena | tieni | A P |
| Catena | Effetti sulla traccia, dal vivo | un effetto per tutta la traccia mentre suona | track effects (AAX), cinque posti | effetti nel Track Mixer, cinque posti | DaVinci: Fairlight FX | comune | Catena | tieni | P |
| Catena | Effetti calcolati sul pezzo | l'effetto diventa un suono nuovo | AudioSuite | Render and Replace § | DaVinci: Bounce § | comune | Catena | unisci | P |
| Voce e musica | Suono facile | dici se è voce, musica o ambiente e compaiono i comandi giusti | — | Essential Sound | iMovie: Enhance; Final Cut: Enhance Audio, con un segno verde o giallo | solo Premiere | Voce e musica | tieni | S A P |
| Voce e musica | Voce pulita | via il vento e il rumore di fondo | — | Enhance Speech | Final Cut: Voice Isolation §; DaVinci: Voice Isolation | solo Premiere | Voce e musica | tieni | S A P |
| Voce e musica | Due voci una sull'altra | separare chi parla insieme | — | Separate Crosstalk | DaVinci: Dialogue Separator § | solo Premiere | Voce e musica | fuori: più avanti, serve un motore che riconosce le voci | P |
| Voce e musica | La musica fa spazio alla voce | si abbassa da sola quando qualcuno parla | Audio Ducking, a righe | Ducking; dalla 27 i punti si rifanno | iMovie: Lower volume of other clips; DaVinci: Ducker, sulla traccia; Final Cut: a mano | comune | Voce e musica | tieni | S A P |
| Voce e musica | Tutto alla stessa forza | voci registrate in giorni diversi, stesso volume | — | Loudness Match, Auto-match | Final Cut: Loudness; DaVinci: Dialogue Leveler | solo Premiere | Voce e musica | tieni | s A P |
| Voce e musica | Musica a misura | la canzone si accorcia da sola fino alla fine del film | — | Remix | DaVinci: AI Music Editor § | solo Premiere | Voce e musica | fuori: più avanti, con Diapason | S A P |
| Voce e musica | Che suono è | riconoscere da solo voce, musica, rumori | — | Auto tags | Final Cut: Audio analysis | solo Premiere | Voce e musica | unisci | s A P |
| Voce e musica | Passare il suono a chi lo mixa | il montaggio audio si apre nel programma del suono, e torna | AAF, e la sessione di Pro Tools dal 2022 | AAF; Edit in Audition § | DaVinci: Fairlight, o un AAF per Pro Tools; Final Cut: i ruoli, e un altro programma che fa l'AAF | comune | Scambio | tieni: con Diapason è lo stesso film, niente da mandare; il mix che torna si riattacca da solo, pezzo per pezzo | A P |
| Voce e musica | Tutto il suono in una traccia sola | chiudere il missaggio | Audio Mixdown | — | — | solo Avid | Esporta | unisci: è la consegna «Suono», tracce separate e un filmato coi tempi | P |

## 7. Immagine

Luce, colore, sorgenti.

| Finestra | Funzione | A che serve | Avid | Premiere | Altri | Comune o speciale | Blocco nostro | Da noi | Modalità |
|---|---|---|---|---|---|---|---|---|---|
| Colore | Una stanza per il colore | tutto quello che serve al colore, il resto si fa da parte | Color Correction, workspace Color | Color, Color Mode | DaVinci: Color page | comune | Disposizioni | unisci | A P |
| Colore | Luce, contrasto, temperatura | le regolazioni che servono sempre | HSL Controls | Basic Correction | iMovie: Color; Final Cut: Color Adjustments | comune | Luce e colore | tieni | S A P |
| Colore | Ruote | ombre, mezzi toni e luci, ognuno col suo colore | Hue Offsets, tre ruote | Color Wheels; dalla 27 un comando ne muove due | DaVinci: Lift, Gamma, Gain, Offset; Final Cut: Color Wheels | comune | Luce e colore | tieni | A P |
| Colore | Curve | piegare luce e colori punto per punto | Curves | RGB Curves, Hue Saturation | Final Cut: Color Curves; DaVinci: Curves | comune | Luce e colore | tieni | A P |
| Colore | Solo questo colore | la pelle, il cielo, una giacca: tocchi quello e basta | correzione secondaria (Symphony) | HSL Secondary | DaVinci: Qualifier; Final Cut: Color Mask | comune | Luce e colore | tieni | A P |
| Colore | Colore da solo | un tasto e l'immagine è bilanciata | correzione automatica | Auto | iMovie: Auto; Final Cut: Balance Color | comune | Luce e colore | tieni | S A P |
| Colore | Uguale a quest'altra | due riprese diverse sembrano girate insieme | NaturalMatch; Color Match, con due pipette | Color Match | iMovie: Match Color; Final Cut: Match Color, passandoci sopra; DaVinci: Color Match, Shot Match | comune | Luce e colore | tieni | S A P |
| Colore | Mescolare i canali, tela dei colori | ritocchi da specialista | — | — | DaVinci: RGB Mixer, Color Warper | solo altri | — | fuori: più avanti: ruote, curve e nodi bastano | P |
| Colore | Dove vale la correzione | sul pezzo, su tutta la ripresa, su un gruppo, sul film | relational grading | clip, group, sequence | DaVinci: gruppi, nodi della timeline § | comune | Luce e colore | tieni | A P |
| Colore | Nodi | la strada che fa l'immagine: in fila, in parallelo, a strati | effetti uno dentro l'altro, «Step In» | pila in Effect Controls, Adjustment Layer | DaVinci: Node Editor, dalla 21 anche in elenco, Fusion; Final Cut: una scheda per correzione | solo altri | Nodi | tieni | s A P |
| Stili | LUT e stili pronti | dare un sapore al film, vederlo prima di applicarlo | LUT importate, anche per lo schermo; effetto Color LUT | Look, LUT; dalla 27 Style, più d'uno insieme | DaVinci: LUT Browser, passandoci sopra; Final Cut: Color Presets, Custom LUT; iMovie: filtri | comune | LUT e stili | tieni | S A P |
| Stili | Tenere un colore riuscito | salvarlo e rimetterlo su un'altra ripresa | correzione salvata nel bin | Save Preset | DaVinci: Gallery | comune | LUT e stili | tieni | A P |
| Misure | Oscilloscopi | vedere luce e colore come numeri e disegni | Al posto dell'immagine accanto | Lumetri Scopes; dalla 27 anche nell'angolo mentre muovi | DaVinci: Video Scopes, col punto sotto la freccia; Final Cut: Video Scopes, Range Check | comune | Oscilloscopi | tieni | A P |
| Misure | Striscia dei pezzi | tutte le inquadrature in fila per confrontarle | tre monitor: prima, adesso, dopo | Clip Grid | DaVinci: Thumbnail timeline, Lightbox | comune | Confronto | tieni | A P |
| Sorgenti | Colori di partenza e d'arrivo | camere diverse, uno spazio solo | Color Management, Source Settings | Color Management, tone mapping | DaVinci: Color Management §; Final Cut: Camera LUT, Color Conform | comune | Progetto | tieni: si sceglie nel progetto, di partenza Rec. 709; le camere in Log si traducono da sole | s A P |
| Sorgenti | Negativo digitale | sviluppare il file grezzo della cinepresa | Source Settings § | Source Settings § | DaVinci: Camera Raw; Final Cut: ProRes RAW | comune | Aspetto | tieni | P |
| Sorgenti | Luce oltre il bianco (HDR) | schermi più luminosi | spazi colore HDR | HDR | DaVinci: HDR; Final Cut: HDR | comune | Progetto | fuori: più avanti, servono schermi e motore | P |
| Sorgenti | Inquadrare la ripresa | scegliere la parte da usare di un'immagine più grande | FrameFlex | Scale, Position | iMovie: Crop; DaVinci: Sizing | comune | Visore | tieni | S A P |

## 8. Effetti e plugin

Effetti, maschere, generatori, plugin.

| Finestra | Funzione | A che serve | Avid | Premiere | Altri | Comune o speciale | Blocco nostro | Da noi | Modalità |
|---|---|---|---|---|---|---|---|---|---|
| Effetti | Libreria degli effetti | cercare, vedere in piccolo, trascinare | Effect Palette, solo nomi | Effects panel, con figure | Final Cut: Effects browser, sul tuo fotogramma; DaVinci: Effects Library, passandoci sopra | comune | Effetti | tieni | S A P |
| Effetti | Valori dell'effetto | i cursori di quello che hai scelto | Effect Editor | Effect Controls, Properties | Final Cut: Inspector; DaVinci: Inspector | comune | Aspetto | tieni | S A P |
| Effetti | Valori che cambiano nel tempo | punti e curve | grafici dei fotogrammi chiave; «Fixed», «Elastic» se il pezzo si allunga | fotogrammi chiave e curve, il valore e la velocità | Final Cut: Keyframe Editor; DaVinci: Keyframes, Curves, dalla 21 si ripete e va avanti e indietro | comune | Curve nel tempo | tieni | S A P |
| Effetti | Più effetti uno dentro l'altro | l'ordine conta, si sposta col dito | nesting | pila in Effect Controls | tutti | comune | Catena | tieni | A P |
| Effetti | Effetti salvati | il tuo effetto, pronto per la prossima volta | effetti salvati nel bin | Presets | Final Cut: Presets | comune | Effetti | unisci | A P |
| Effetti | Fusione | come un'immagine si mescola a quella sotto | — | Blend Modes | Final Cut: Blend Modes; DaVinci: Composite | solo Premiere | Aspetto | tieni | A P |
| Effetti | Calcolo degli effetti | il film va fluido anche con molti effetti | Render, ExpertRender §, Background Render | Render In to Out, barra rossa e gialla § | Final Cut: Background rendering | comune | Sistema | unisci | s a P |
| Passaggi | Passaggi fra i pezzi | dissolvenze, tendine, spinte | Effect Palette | Video Transitions | tutti | comune | Effetti | tieni | S A P |
| Passaggi | Taglio nascosto dentro una frase | due parti di un'intervista diventano una | FluidMorph § | Morph Cut | Final Cut: Flow; DaVinci: Smooth Cut § | comune | Effetti | fuori: più avanti, serve un motore che inventa il movimento | A P |
| Maschere | Maschere | l'effetto vale solo dentro una forma | forme nell'Effect Editor, AniMatte § | Masks | Final Cut: Shape Mask, Color Mask; DaVinci: Window, Maiusc+H mostra che cosa prende | comune | Maschere | tieni | A P |
| Maschere | Il soggetto ritagliato da solo | la persona si stacca dallo sfondo | — | Object Mask, passandoci sopra | Final Cut: Magnetic Mask, punti che prendono e tolgono; DaVinci: Magic Mask | solo Premiere | Maschere | tieni: il cielo e la cosa che tocchi si prendono da soli; una persona intera più avanti, serve un motore che la riconosca | A P |
| Maschere | Inseguire | la maschera o il titolo seguono chi si muove | due riquadri: che cosa ricordare, dove cercarlo | mask tracking, avanti e indietro insieme | Final Cut: l'effetto lasciato su un volto lo segue; DaVinci: Tracker, in un pannello suo | comune | Maschere | tieni | s A P |
| Maschere | Coprire un volto | sfocare e seguire, in un gesto solo | Blur, Mosaic con tracking | Mosaic con maschera § | Final Cut: un effetto lasciato sul volto | comune | Maschere | tieni | S A P |
| Maschere | Sfondo verde | togliere il verde e mettere un altro posto | SpectraMatte | Ultra Key | iMovie: Green Screen; DaVinci: Keyer § | comune | Maschere | tieni | S A P |
| Immagine | Ferma la mano | la ripresa mossa diventa ferma | Stabilize | Warp Stabilizer | tutti | comune | Effetti | tieni | S A P |
| Immagine | Più immagini insieme | una nell'angolo, due affiancate | 3D PIP | Position, Scale | iMovie: Picture in Picture, Split Screen | comune | Visore | tieni | S A P |
| Immagine | Muoversi dentro una foto | avvicinarsi piano a un volto | Pan & Zoom | Position, Scale con fotogrammi chiave | iMovie: Ken Burns; Final Cut: Ken Burns | comune | Visore | tieni | S A P |
| Immagine | Lo stesso film in verticale | il soggetto resta nel quadro | — | Auto Reframe | Final Cut: Smart Conform; DaVinci: Smart Reframe § | solo Premiere | Esporta | tieni: segue chi conta, e la finestra stretta la sposti tu se preferisci | S A P |
| Immagine | Rumore, grana, difetti | pulire o sporcare la pellicola | — | — | DaVinci: Motion Effects, Film Grain §; Final Cut: Noise Reduction | solo altri | Effetti | tieni | A P |
| Immagine | Comporre con molti livelli | un minimo di effetti visivi senza cambiare programma | 3D Warp § | Dynamic Link con After Effects § | DaVinci: Fusion; Final Cut: Motion | comune | Nodi | tieni | P |
| Plugin | Plugin d'immagine | effetti fatti da altri | AVX | plugin di After Effects § | DaVinci: OpenFX | comune | Gestore dei plugin | tieni | A P |
| Plugin | Plugin di suono | effetti e strumenti VST | AAX | VST §, Audio Units § | DaVinci: VST, Audio Units § | comune | Gestore dei plugin | tieni | A P |
| Plugin | Elenco dei plugin | che cosa c'è, che cosa funziona, spegnere quello che si pianta | nessuno: si spostano i file | Manage Video Effects, Audio Plug-in Manager | Final Cut: avviso all'apertura; DaVinci: Video Plugins, Audio Plugins | comune | Gestore dei plugin | tieni | A P |
| Plugin | Pannelli di altri dentro il programma | uno strumento in più nel banco | Extensions, SDK | Extensions § | Final Cut: Workflow Extensions | comune | Gestore dei plugin | fuori: più avanti, dopo i plugin | P |
| Generatori | Testa del film | conto alla rovescia, cartello con titolo, rullo, durata, formato, e la coda | a mano: si cambia l'ora d'inizio, si aggiunge del vuoto, si montano barre, tono e un conto già pronto | Universal Counting Leader, undici secondi; il cartello è un titolo | Final Cut: Counting, un generatore di numeri; DaVinci: con LeaderKit un blocco solo, per ogni destinatario | comune | Testa del film | tieni: sta prima dello zero e appartiene alla consegna, il film non si sposta | S A P |
| Generatori | La nota sul 2 | un fotogramma di suono due secondi prima del film, per capire se immagine e suono vanno insieme | dall'Audio Tool, o nel conto già pronto | «Cue Blip on 2» nella finestra del conto | LeaderKit: nel conto e nella coda | comune | Testa del film | unisci | A P |
| Generatori | Barre e nota | controllare colori e volume all'inizio del master | SMPTE_Bars, e il tono dall'Audio Tool | Bars and Tone | DaVinci: SMPTE Bars § | comune | Testa del film | unisci: solo nelle consegne che le vogliono | A P |
| Generatori | Fondi e forme | un nero, un colore, una sfumatura, un segnaposto | — | Color Matte, Black Video | Final Cut: Generators, Placeholders; iMovie: Backgrounds | solo Premiere | Effetti | tieni | S A P |
| Generatori | Dati sull'immagine | timecode, camera, scena, take stampati sul film | Timecode Burn-In, un effetto su una traccia in cima: quattro letture, si trascinano sull'immagine | Metadata & Timecode Burn-in: una riga per effetto, più di venti dati | DaVinci: Data Burn-In, una finestra a parte, e in uscita si toglie con una voce; Final Cut: Timecode, un generatore | comune | Dati sull'immagine | tieni: sono della copia, non del film | A P |
| Generatori | Una copia per ciascuno | lo stesso film col nome di chi lo riceve, grande e leggero in mezzo | — | Name Overlay in Export, una per volta § | DaVinci: Custom Text nel Data Burn-In | solo Premiere | Dati sull'immagine | tieni: scrivi i nomi una volta, ed esce un filmato per ognuno | A P |

## 9. Scrivere

Titoli, crediti, sottotitoli.

| Finestra | Funzione | A che serve | Avid | Premiere | Altri | Comune o speciale | Blocco nostro | Da noi | Modalità |
|---|---|---|---|---|---|---|---|---|---|
| Titoli | Titoli | scrivere sul film | Titler+: una casella sull'immagine, poi l'Effect Editor | strumento testo e Properties | Final Cut: Basic Title; DaVinci: Text, Text+, MultiText | comune | Titoli | tieni: si scrive sull'immagine, con due clic | S A P |
| Titoli | Modelli da riempire | cambi il nome e il resto si adatta | un titolo tenuto in un contenitore | Motion Graphics Templates | Final Cut: la colonna Titles; DaVinci: Fusion Titles | comune | Titoli | tieni: passandoci sopra si vede già sulla tua immagine, con le tue parole | S A P |
| Titoli | Stile che vale per tutti | cambi un titolo e cambiano tutti i fratelli | il titolo nuovo nasce con l'aspetto dell'ultimo | Linked Style, Track Style | Final Cut: aspetti salvati, poi ognuno per sé | solo Premiere | Titoli | tieni: quelli nati dallo stesso modello sono già legati, «Solo questo» ne stacca uno | S A P |
| Titoli | Entrata e uscita | come la scritta compare e se ne va | punti nel tempo degli effetti | punti nel tempo, o un modello | Final Cut: dissolvenza, il resto in Motion; DaVinci: Fusion | comune | Titoli | tieni: si prova passandoci sopra | S A P |
| Titoli | Titoli in tre dimensioni | lettere con spessore e luce | — | — | Final Cut: 3D Titles | solo altri | — | fuori: pesanti e fuori moda | — |
| Titoli | Correggere i testi | cerca, sostituisci, ortografia su tutto il film | Find and Replace nei bin | l'elenco nella scheda Text, Replace All, Spelling | Final Cut: Find and Replace Title Text | comune | Titoli | unisci: titoli, crediti e sottotitoli in un elenco solo | A P |
| Crediti | Titoli di coda | scorrono lisci, senza tremare | Titler+ con «Roll» e due chiavi da rifare a ogni riga in più | «Roll» in fondo a Properties; trema se il passo non è intero | Final Cut: Scrolling, due colonne pronte; DaVinci: Scroll, il conto dei punti è a mano | comune | Crediti | tieni: sempre un numero intero di punti per fotogramma | S A P |
| Crediti | Crediti da un elenco | ruoli e nomi in una tabella, l'impaginazione viene da sé | si incolla, ma è un testo solo | modelli con dati | DaVinci 21: MultiText da un file CSV; programmi a parte: Endcrawl, Cinecred | solo Premiere | Crediti | tieni: incolli da dove vuoi e si divide da solo | S A P |
| Sottotitoli | Sottotitoli | una traccia loro, si leggono e si correggono in elenco | SubCap: ognuno è un pezzo | Captions: una riga in cima e un elenco; tagliandoli il testo si ripete | Final Cut: titoli, oppure closed captions attaccate al pezzo; DaVinci: una riga ST1 | comune | Sottotitoli | tieni: attaccati alla voce, tagliando a ogni metà restano le sue parole | S A P |
| Sottotitoli | Sottotitoli dalla voce | scritti da soli e già a tempo | da Transcript a SubCap | Create captions dalla trascrizione | Final Cut: Generate Captions; DaVinci: Create Subtitles from Audio, solo a pagamento | comune | Sottotitoli | tieni | S A P |
| Sottotitoli | Il tempo di leggerli | quante lettere per riga, quante al secondo, quanto restano | — | lettere per riga, durata e righe quando li crei | DaVinci: lettere al secondo, in rosso; Final Cut: rossi se fuori dal formato | solo Premiere | Sottotitoli | tieni: 42 per riga, 17 al secondo, mai meno di cinque sesti di secondo | s A P |
| Sottotitoli | In un'altra lingua | tradotti e affiancati | — | Translate captions, una traccia per lingua | Final Cut: più lingue | solo Premiere | Sottotitoli | tieni: si scrivono accanto o si aprono da un file; tradurli da soli viene dopo | A P |
| Sottotitoli | Parola per parola | la parola detta si accende | — | Single-word captions | Final Cut: Highlight, per parola; DaVinci: Word Highlight | solo Premiere | Sottotitoli | unisci | S A P |
| Sottotitoli | File per TV e siti | leggere e scrivere i formati di scambio | si apre un file di sottotitoli | SRT, SCC § | Final Cut: iTT, SRT, CEA-608; DaVinci: SRT | comune | Sottotitoli | unisci: .srt dentro e fuori, .vtt dentro | A P |
| Stile | Stile del film | titoli, passaggi e colore scelti insieme | — | — | iMovie: Themes | solo altri | Disposizioni | fuori: più avanti, quando titoli e passaggi sono fatti | S |
| Stile | Traccia guidata | un film già diviso in scene da riempire | — | Project templates | iMovie: Trailers | solo Premiere | Progetto | unisci: posti vuoti con scritto che cosa ci va; trascini una ripresa e prende la durata giusta | S A P |

## 10. Registrare

Voce, camera, schermo.

| Finestra | Funzione | A che serve | Avid | Premiere | Altri | Comune o speciale | Blocco nostro | Da noi | Modalità |
|---|---|---|---|---|---|---|---|---|---|
| Registra | La voce sul film | guardi e parli, il pezzo compare nel tempo | Audio Punch-In | Voice-over Record | iMovie: Voiceover; Final Cut e DaVinci: Record Voiceover | comune | Registra | tieni: una riga di testo, una frase, un pezzo con le sue prove; rifarne una non tocca le altre | S A P |
| Registra | Testo da leggere e conto alla rovescia | parti al momento giusto senza carta in mano | — | conto alla rovescia, secondi prima e dopo | DaVinci: gobbo sull'immagine, nella pagina Cut | solo Premiere | Registra | unisci: il testo è posato sul film, lungo quanto durerà; il conto è il film stesso, tre secondi prima | S A P |
| Registra | Registrare dal mixer | su una traccia armata, riprovando un punto | punch-in su una traccia | Audio Track Mixer | DaVinci: Fairlight | comune | Registra | unisci: coi segni [ e ] solo quel tratto; le prove restano 1, 2, 3 nello stesso pezzo | P |
| Registra | Dalla fotocamera | registri e la ripresa è già nel materiale | Capture | — | iMovie: Record; Final Cut: Record | solo Avid | Registra | tieni: il volto è un pezzo a parte, sopra la voce | S A P |
| Registra | Riversare da nastro | videoregistratori e cassette | Capture Tool, Deck Controller | Capture § | iMovie: tape-based cameras | comune | — | fuori: macchine che non ci sono più | — |
| Registra | Montare mentre si registra | dirette e telegiornali | Edit While Capture | file che crescono § | DaVinci: Live Overwrite | comune | — | fuori: è il mestiere dei telegiornali | — |

## 11. Consegna

Esportare, coda, scambio, revisione.

| Finestra | Funzione | A che serve | Avid | Premiere | Altri | Comune o speciale | Blocco nostro | Da noi | Modalità |
|---|---|---|---|---|---|---|---|---|---|
| Esporta | Formati pronti | scegli dove va il film e il resto è già giusto | Output, Export to File, e le scelte dietro «Options»; modelli Send To | la pagina Export: destinazioni con un interruttore | iMovie: Share; DaVinci: la pagina Deliver; Final Cut: Destinations | comune | Esporta | tieni: si sceglie chi lo riceve, e si vede il film come lo vedrà lui | S A P |
| Esporta | Più consegne insieme | cinema, web e provino con un comando solo | — | più destinazioni accese, poi Media Encoder | Final Cut: Bundle; DaVinci: più lavori in coda | solo Premiere | Esporta | tieni: si spuntano, e un tasto le fa uscire tutte | A P |
| Esporta | Coda | si esporta mentre continui a montare | Background Queue | Media Encoder, un programma a parte | DaVinci: Render Queue, si corregge con la matita; Final Cut: in sottofondo, la percentuale in alto | comune | Esporta | tieni: esce il film com'era quando l'hai chiesto | s A P |
| Esporta | Che cosa è cambiato | dall'ultima copia a questa, da mandare insieme al film | Change List, per la pellicola | — | DaVinci: confronto fra due linee del tempo § | solo Avid | Esporta | tieni: si scrive da solo, pronto da copiare in una mail | A P |
| Esporta | Un fotogramma | la foto per la locandina | Graphic Export | Export Frame § | Final Cut: Still Image; iMovie: Export Image | comune | Visore | unisci | S A P |
| Esporta | Pubblicare sui siti | dal programma al canale | YouTube, Vimeo | Social | iMovie: Social Platforms | comune | Sistema | unisci | S A P |
| Esporta | Pacchetti per cinema e TV | consegne con regole fisse | IMF, AS-11 | AS-11 § | DaVinci: IMF, DCP §; LeaderKit: le durate per RAI, Mediaset, Sky, DPP, Netflix | comune | Esporta | tieni: durate, volume e ora d'inizio già dentro; dove la misura non è pubblica lo dice | P |
| Esporta | Controllo prima di consegnare | neri dimenticati, livelli fuori norma, dati che mancano, sottotitoli troppo lunghi | — | — | Final Cut: Detect out-of-gamut; LeaderKit: controlli che avvisano senza bloccare | solo altri | Esporta | tieni: ti ci porta, o aggiusta da solo, e non blocca mai | s A P |
| Scambio | Lista dei tagli | il montaggio in un file che gli altri leggono | List Tool: EDL, OTIO | EDL | DaVinci: EDL § | comune | Scambio | tieni: tagli, riprese e cambi; tocchi una riga e il film va lì | P |
| Scambio | Il progetto per altri programmi | portare tutto altrove senza rifarlo | AAF, sessione di Pro Tools | AAF, OMF, XML, OTIO | Final Cut: XML; DaVinci: XML, AAF, OTIO | comune | Scambio | tieni: si dice il programma, non il formato; prima di mandare si vede che cosa passa, che cosa diventa filmato, che cosa resta qui | A P |
| Scambio | Liste per la pellicola | che cosa stampare e tagliare: tagli, doppi, cambi | FilmScribe: Cut List, Change List, Pull List | — | — | solo Avid | Scambio | tieni: le stesse liste, anche in metri di pellicola | P |
| Scambio | Riversare su nastro | consegna in cassetta | Export to Device | — | — | solo Avid | — | fuori: macchine che non ci sono più | — |
| Revisione | Note sul fotogramma | chi guarda scrive dove, tu trovi il segno nel tempo | review | Frame.io, o si ricopiano a mano dalla mail | — | comune | Dati sull'immagine | tieni: si incolla la mail, i numeri li legge da solo e ogni nota va al suo punto; una pagina dove chi guarda scrive viene dopo | A P |
| Revisione | Far vedere a distanza mentre monti | il regista guarda da casa | SRT, NDI | SRT | — | comune | — | fuori: più avanti | P |

## 12. Progetto e sistema

Impostazioni, storia, insieme.

| Finestra | Funzione | A che serve | Avid | Premiere | Altri | Comune o speciale | Blocco nostro | Da noi | Modalità |
|---|---|---|---|---|---|---|---|---|---|
| Progetto | Misura, fotogrammi, colore | come nasce il film | Format, «Choose for me» dalla prima ripresa | una ripresa sul foglio New Item; Sequence Settings | Final Cut: dalla prima ripresa; DaVinci: Project Settings, i fotogrammi si fissano alla prima ripresa | comune | Progetto | tieni: decide la prima ripresa, e si cambia quando si vuole, fotogrammi compresi | S A P |
| Progetto | Riprese diverse nello stesso film | misure e velocità mescolate | formati misti § | un avviso alla prima diversa, poi Set to Frame Size | Final Cut: Spatial Conform; DaVinci: Mixed frame rate | comune | Progetto | unisci: una scelta per specie (più grandi, più veloci, in piedi, in Log), non una per pezzo | s A P |
| Progetto | Modelli di progetto | ripartire da un banco già pronto | Sequence Templates | Project templates | DaVinci: Presets | comune | Progetto | tieni: un film tuo diventa una traccia: stessi tempi, stessi titoli | A P |
| Progetto | Lavorare in più persone | uno monta, l'altro fa il suono, nessuno si pesta i piedi | Shared Projects, Bin Locks | Productions, Team Projects, Project Locking | DaVinci: progetti condivisi § | comune | Progetto | fuori: più avanti: prima il film di uno solo | P |
| Storia | Elenco di quello che hai fatto | tornare indietro di venti passi in un colpo | lista degli annullamenti § | History | DaVinci: History § | comune | Storia | tieni | A P |
| Storia | Salvataggio continuo | niente si perde, mai | Auto-save, Attic | Auto Save | Final Cut: salva da solo | comune | Sistema | unisci | s a p |
| Storia | Versioni del film | la versione di ieri, quella per il produttore | sequenze duplicate §, differenza fra due sequenze | sequenze duplicate § | Final Cut: Snapshots § | comune | Storia | tieni | A P |
| Sistema | Lavori in corso | che cosa sta calcolando, quanto manca | Background Queue | Progress | Final Cut: Background Tasks | comune | Sistema | unisci | S A P |
| Sistema | Registro degli errori | che cosa è andato storto | Console | Events | — | comune | Sistema | unisci | P |
| Sistema | Calcolatrice dei tempi | sommare durate e metri di pellicola | Calculator | — | — | solo Avid | Sistema | unisci | A P |
| Sistema | Prova della macchina | sapere se il computer regge | Hardware tool | rapporto di compatibilità § | — | comune | Sistema | unisci | A P |
| Sistema | Impostazioni | poche in vista, le altre dietro | User, Project, Site Settings | Preferences | tutti | comune | Sistema | unisci | S A P |
| Sistema | Aiutante a parole | chiedere a voce o per iscritto | Ready to Edit, pannello Gemini in prova | AI Assistant | — | comune | — | fuori: più avanti | S A P |

## I nostri blocchi

Cinque regole valgono per tutti, ed è quello che tiene insieme le tre modalità:

1. **Il film è uno solo.** Cambiare modalità non lo cambia: cambia quanto se ne vede.
2. **Niente sparisce.** Quello che una modalità non sa modificare resta in vista come un sigillo: il nome, acceso o spento, la quantità, «Apri in Pro».
3. **Semplice decide da sola, ma lo scrive.** Quello che fa da sola diventa valori normali: in Pro li ritrovi e li ritocchi.
4. **Gli stessi gesti.** Un gesto imparato in Semplice fa la stessa cosa in Pro, che ne aggiunge altri.
5. **Lo stesso blocco.** Non sono tre programmi: è lo stesso pezzo che mostra meno.

**Il banco**

| Blocco | Che cos'è | Semplice | Avanzata | Pro |
|---|---|---|---|---|
| Tessera | ogni pannello: una testa col nome, il corpo, un bordo da tirare | Due pannelli e il tempo, fermi: non c'è niente da sistemare. Su uno schermo stretto si mettono in fila da soli | Quattro posti fissi (materiale, visore, aspetto, tempo): si allargano, si stringono, si chiudono dal titolo | Tutto si sposta prendendolo dal nome, sempre, senza un modo per comporre (Ivan, 22/12/2026): al bordo divide, sopra un nome si impila, in mezzo resta libero. Quelli liberi si attaccano con la calamita e si muovono insieme, su uno, due o tre schermi; una puntina tiene fermo il pezzo scelto |
| Disposizioni | il banco salvato con un nome, su uno o due schermi | Una sola, quella giusta | Sei pagine nel titolo: Materiale, Montaggio, Effetti, Colore, Suono, Esporta. Sul secondo schermo il visore, il tempo o gli strumenti | Le tue, un tasto ognuna: quella che lasci si salva da sola, «Com'era» la rimette in ordine |
| Comandi | un elenco solo di tutto quello che si può fare | Una riga di verbi sotto il film, che cambia con quello che scegli: Dividi, Volume, Velocità, Filtri, Testo, Elimina | Si trovano da Cerca, ognuno col suo tasto; una tastiera disegnata, anche con le mani di Avid o di Premiere | Un comando trascinato sulla testa di una tessera diventa un pulsante |

**Il materiale**

| Blocco | Che cos'è | Semplice | Avanzata | Pro |
|---|---|---|---|---|
| Materiale | riprese, suoni, foto e film, e i posti da cui arrivano | Miniature per giornata: passi sopra e la vedi in grande; stella per tenere, × per scartare; si trascina nel film o si tocca «Metti in fila» | Fotogrammi, Nastro o Elenco, ogni cartella ricorda la sua; I e O segnano passando, P tiene, X scarta; la riga chiara dice quale parte è già nel film; una ricerca tenuta è una cartella che si riempie da sola; copie leggere con un interruttore | Anche un Tavolo dove metterle a mucchi; ogni cartella è una finestra da tirare fuori; colonne a scelta, vista a copione, file da ricollegare, preparare, raccogliere |
| Aspetto | i valori e i dati di quello che hai scelto | Non è un pannello: i cursori che servono compaiono sotto il film | A destra, solo le pagine che servono: Immagine, Suono, Effetti, Dati. Con niente scelto parla del pezzo che vedi. I numeri si tirano o si scrivono, anche coi conti; su più pezzi «—» dove sono diversi. Ogni gruppo si spegne, e si dà a un altro pezzo tirandone il nome | Ogni pagina è una finestra da tirare fuori; una puntina lo ferma su un pezzo; accanto a ogni valore il rombo dei fotogrammi chiave |
| Copione | le parole dette, legate alle immagini | «Togli le pause» sul pezzo che parla | Le parole con chi le dice: una frase scelta entra nel film, una cancellata sparisce | Il copione vero: ogni battuta con tutte le riprese in cui è stata detta |

**La visione**

| Blocco | Che cos'è | Semplice | Avanzata | Pro |
|---|---|---|---|---|
| Visore | l'immagine, e quello che si può fare sopra | Uno solo: tocchi una ripresa e vedi quella, tocchi il film e torna il film. Si inquadra prendendo l'immagine dagli angoli | Uno o due affiancati, ripresa e film; guide, zone sicure, dati sopra | Quanti ne vuoi, legati fra loro o no; uno pulito sull'altro schermo |
| Riga dei comandi | riprodurre, fermarsi, segnare | Riproduci, il tempo, schermo intero | La riga al buio già scelta: tempo, [ ], passo, durata; J K L sulla tastiera | I pulsanti che vuoi tu; il timecode grande in una tessera sua, con più righe |
| Confronto | due momenti uno accanto all'altro | Tieni premuta l'immagine e vedi com'era prima | Tendina fra prima e dopo; la striscia dei pezzi per uguagliare i colori | Più visori insieme, quattro momenti, fotogrammi tenuti da parte |
| Multicamera | più camere dello stesso momento | È un pezzo solo; «Cambia inquadratura» mostra le altre | Tutte le camere nel visore: tocchi quella giusta mentre suona. Il primo giro lo fa chi parla | Camere in una tessera loro, da quattro a sedici; suono e immagine cambiano ognuno per sé |

**Il tempo**

| Blocco | Che cos'è | Semplice | Avanzata | Pro |
|---|---|---|---|---|
| Tempo | la linea del tempo, con le sue viste salvate | Una riga che non lascia buchi: titoli e musica seguono i pezzi. Sopra, il film intero | Magnetica o a tracce, un tocco per cambiare; viste già pronte | Viste tue: magnetica, a tracce, a segmenti, a due piani; che cosa si vede, altezze, colori, come si comportano i vicini |
| Testa di traccia | la targhetta di ogni riga | Non c'è: voci, musica e rumori si mettono in ordine da soli | Nome, altezza, muto, lucchetto | Anche solo, bersaglio, legame di sincronia, catena e misuratore: scegli quali tenere |
| Pezzo | un pezzo di film, di suono o di testo, con le sue maniglie | Miniature e nome. L'angolo tira la dissolvenza, la linea alza il volume, il segno sul taglio cambia il passaggio | Fotogrammi, onda, nome o tutto; colore per riga, ripresa o camera. Agli angoli quanto dura e come sale; fra [ e ] il volume cambia solo lì; i segni di colore, effetti e misure aprono l'Aspetto, con Alt si spengono; riga ambra sui fotogrammi ripetuti; la nota resta col pezzo | Scena e ciak nel nome; metà alta copre e metà bassa spinge |
| Indice | segnalibri, note, elenco del film | Segnalibri e capitoli sul righello | Tutti i pezzi, i titoli e i segni in un elenco che ti porta lì; note di chi ha guardato | Una tabella con le colonne che vuoi; testi da correggere, durate da sommare |
| Gruppo | più pezzi che diventano uno | È un pezzo solo; doppio clic e si apre | Scena chiusa in un pezzo, prove nello stesso posto, foglio di regolazione sopra tutto | Aperto in una tessera del tempo sua, accanto al film |

**Il taglio**

| Blocco | Che cos'è | Semplice | Avanzata | Pro |
|---|---|---|---|---|
| Attrezzo | uno solo, che cambia secondo dove lo appoggi | Il bordo accorcia, il centro sposta, il taglio fra due pezzi si tira: lo dice prima, accanto alla freccia. «A tempo» mette i tagli sulla musica, mai in mezzo a una frase | Nove attrezzi, in vista quelli che usi; un tasto tenuto lo presta finché lo tieni. Un tratto segnato si toglie e la musica va avanti; da qui in poi si prende tutto insieme; «Spinge» o «Libero» in vista. Un filmato finito ritrova i suoi tagli, con righe alte quanto sono sicuri | Le tue mani da Avid, Premiere, Final Cut o DaVinci: i tasti, gli attrezzi in vista e, per Avid, la metà alta che copre e quella bassa che spinge |
| Dove lo metto | come entra una ripresa nel film | Fra due pezzi entra, sopra un pezzo lo copre e lo segue, in fondo si accoda | Sei arrivi, sull'immagine del film mentre trascini e sotto la ripresa: Entra, Copri, Sopra, In coda, Al posto di, A misura. Il film mostra già come verrà | Gli stessi, coi tasti da 1 a 6 e Invio per l'ultimo; [ e ] del film dicono dove e quanto. Anche Punto contro punto |
| Taglio fine | rifinire il punto esatto | Un clic sul bordo: grandi, l'ultimo fotogramma che esce e il primo che entra, e il punto gira mentre lo sposti. Sotto ci sono le parole: ne tocchi una e il taglio va lì | I punti guardati restano e si confrontano con un tocco. Il bordo si ferma fra una frase e l'altra; più bordi si spostano insieme; quattro immagini quando un pezzo scorre. «Rivedi tutti» va da un taglio all'altro | Anche il suono, di un millesimo alla volta. Se la ripresa finisce, si rallenta o si tiene ferma l'ultima immagine: niente fotogrammi inventati |
| Velocità | più lento, più veloce, fermo | Cinque velocità, per tutto il pezzo o solo qui; al contrario, fermo qui, rivedi | Una linea sola sul pezzo: in mezzo è com'è, più su corre, più giù rallenta fino a fermarsi, sotto zero torna indietro. Con Alt da qui in poi, fra [ e ] solo lì. Quanto deve durare si tira o si scrive; il suono resta finché regge | Il cambio secco o morbido, lungo quanto vuoi. Una tacca dice fin dove i fotogrammi sono veri; più piano di così li crea, li sfuma o li ripete |

**Il suono**

| Blocco | Che cos'è | Semplice | Avanzata | Pro |
|---|---|---|---|---|
| Mixer | i volumi, uno accanto all'altro | Tre cursori: Voci, Musica, Rumori; una frase dice se il volume va bene, «Aggiusta» lo sistema | Un canale per riga e l'uscita: lo stesso volume della testa di traccia. Il numero si scrive, anche «+3»; effetti e mandate hanno il loro posto, con sotto quanto lavorano; le righe che non usi si chiudono in tutti i canali | Traccia o Pezzo (segue la testina); canali legati dalla catena, Alt ne muove uno; «Scrivi» disegna il volume sul pezzo mentre ascolti; S tenuto fa sentire solo quello che hai sotto |
| Catena | gli effetti in fila, di suono e d'immagine | Un effetto è un interruttore, «Voce pulita»: dietro c'è quello vero | Un filo solo: immagine, suono del pezzo, traccia, uscita. I quindici effetti di sistema, gli stessi di Diapason, coi loro disegni; uno si apre al suo posto; l'ordine si tira, e se uno starebbe meglio prima lo dice | Un effetto è anche una finestra; Prima e Dopo è un interruttore, Differenza sovrappone le due visuali; una catena si tiene con un nome e si rimette altrove; plugin e VST |
| Misuratori | quanto è forte | Un misurino sotto l'immagine; toccato, dice con una frase se va bene | Il volume di tutto il film già disegnato, prima di ascoltarlo: ambra dove passa, e ci si va toccando. Per chi è: Rete −14 LUFS, TV −23, Piattaforme −27 sulla voce; «Aggiusta» porta l'uscita lì e mette un tetto ai picchi | Anche quanto pesa ogni riga; la spia di un picco porta al punto; la consegna avvisa prima di esportare |
| Voce e musica | i lavori di suono che servono sempre | Tre interruttori: voce pulita, la musica fa spazio, voci alla stessa forza. Accanto, che cosa hanno fatto | Gli stessi, con la quantità. Tutto il film in tre fili: com'era in grigio, com'è adesso a colori. Che suono è lo capisce da sola | Anche i tempi. Una buca si ritocca sul tempo, e quella toccata resta tua; se la voce si sposta la musica la segue; «Fanne dei punti» e la fai a mano |

**L'immagine**

| Blocco | Che cos'è | Semplice | Avanzata | Pro |
|---|---|---|---|---|
| Luce e colore | correggere e dare un tono | «Da solo», «Uguale a…», e tre cursori: luce, contrasto, calore | «Da solo» scrive che cosa ha fatto. Ruote col nome del colore, una curva che si tira anche dall'immagine, un colore solo, «Bianco» con un clic. Prima e Dopo divisi da una riga che si tira. Per chi vale è sempre scritto: il pezzo, la ripresa, il film | Ogni strumento in una tessera; ogni correzione è un nodo. Come in Avanzata, mentre muovi un comando lo strumento giusto compare nell'angolo dell'immagine |
| Nodi | la strada che fa l'immagine, per colore ed effetti | Non si vedono: quello che è stato fatto in Pro è un sigillo con la sua quantità | L'elenco: la ripresa, il pezzo, il film, nell'ordine in cui lavorano. Ogni nodo dice con parole che cosa fa; il pallino lo spegne, la riga si tira, «Fin qui» mostra l'immagine a quel punto, un cursore dice quanto | Lo stesso elenco, o il disegno: cambi uno e cambia l'altro. I fili si fanno da soli: un clic ne fa nascere uno lì (G in fila, H accanto), lasciato sopra un altro lavorano insieme. Una maschera si presta tirandola, con Alt al contrario |
| LUT e stili | un sapore già pronto | Stili in miniatura sul tuo fotogramma, con la quantità | Passandoci sopra li vedi grandi nel film, con Alt dici quanto, fino a quattro insieme. Cerca capisce parole comuni. Le tue LUT sono una cartella di miniature, un colore riuscito diventa uno stile | La camera in Log si traduce da sola, con un interruttore; la consegna ha la sua. I valori entrano nel film. In quali pezzi è usato ogni stile |
| Oscilloscopi | luce e colore misurati | Non ci sono: un avviso se il chiaro è bruciato, con accanto «Aggiusta» | Uno, accanto alle ruote: Parata, Onda, Vettori, Istogramma. Passi sull'immagine e un cerchietto dice dove cade; passi sullo strumento e l'immagine dice chi è | Uno, due o quattro, dove vuoi. Com'era prima resta sotto, in grigio |

**Gli effetti**

| Blocco | Che cos'è | Semplice | Avanzata | Pro |
|---|---|---|---|---|
| Effetti | effetti, passaggi, fondi | Cinque, dentro «Stile», provati sul tuo fotogramma | Le figure sono il tuo fotogramma; passandoci sopra lo vedi grande nel film, con Alt dici quanto. Due clic li mettono su tutti i pezzi scelti, un passaggio gira sul taglio più vicino. Cerca capisce parole tue, errori e nomi di altri programmi | Anche i tuoi salvati, i plugin in un gruppo a parte e gli effetti di suono |
| Curve nel tempo | valori che cambiano | «Fissa» o «Si muove»: due riquadri sull'immagine, com'è all'inizio e com'è alla fine | I punti e la curva sotto il pezzo scelto. Quello che si muove già, se lo cambi, mette il punto da sé (R per il primo). Fra due punti cinque modi: morbido, dritto, parte piano, arriva piano, fermo e poi salta. La strada si vede e si tira sull'immagine | Anche tutte le curve in una tessera, coi numeri accanto: maniglie, più punti insieme spostati o stirati, ricomincia da capo, avanti e indietro. I punti stanno attaccati alla ripresa: se il pezzo si accorcia non si perdono |
| Maschere | l'effetto solo lì | «Copri»: tocchi un volto o una targa, e resta coperto anche se si muove; «Sfondo verde» | Si disegna sull'immagine, dal mezzo della cosa: cerchio, riquadro, linea, a mano libera; il cielo e la cosa che tocchi si prendono da soli. I comandi sono lì, «Insegui» è già acceso su chi si muove, H mostra che cosa prende. Vale per il colore e per ogni effetto | Più maschere insieme: si sommano, si tolgono, o resta la parte in comune; la stessa per più nodi |
| Gestore dei plugin | gli effetti fatti da altri | Non c'è | L'elenco, con l'interruttore: vale subito, e dice in quali pezzi è usato | Quanto pesano sul fotogramma dove sei, su 40 millesimi; quello pesante si calcola una volta. Ognuno gira in una stanza sua: se si pianta il film resta aperto. Se manca, il film tiene l'immagine già fatta. Uno nuovo si prova da solo. Un file solo, nel Cestino è tolto |
| Testa del film | barre, cartello, nero e conto prima del film; la coda dopo | Un interruttore: tre, due, uno | Scegli per chi è, e le durate sono già giuste. Il cartello lo scrive il film, si corregge sull'immagine, dice che cosa è finito e che cosa no | Quattro aspetti, le durate si tirano dai bordi, la nota sul 2, l'ora d'inizio, il rullo, la coda |
| Dati sull'immagine | tempo, ripresa, versione e il nome di chi riceve, sopra una copia | Non c'è | Undici voci che mostrano già che cosa direbbero, nove posti, tre grandezze, il marchio; una copia per ciascun nome | Le risposte incollate vanno al loro punto del film e si spuntano; nella versione dopo restano quelle aperte |

**La scrittura**

| Blocco | Che cos'è | Semplice | Avanzata | Pro |
|---|---|---|---|---|
| Titoli | scritte sul film | Un modello visto già sulla tua immagine, si scrive lì, dura il tempo di leggerlo | Quelli uguali cambiano insieme, «Solo questo» ne stacca uno; come entra e come esce; l'etichetta che segue una persona | Ogni misura, i modelli tuoi, tutti i testi del film in un elenco con cerca e cambia |
| Crediti | i titoli di coda | Incolli l'elenco e si divide da solo; i primi nomi fermi, poi scorre | La tabella è già il film: asse e aria si tirano sull'immagine, le musiche le scrive il film, marchi grandi uguali | Il passo in punti interi per fotogramma, la durata fissata tirando il pezzo, due colonne |
| Sottotitoli | quello che si dice, scritto | Una frase per volta, tre aspetti, su o giù per tutti | Si leggono come una pagina, attaccati alla voce; rosso se non si fa in tempo; la parola che si accende | Un'altra lingua accanto, i rumori e chi parla, .srt dentro e fuori, stampati o da accendere |

**L'arrivo e la partenza**

| Blocco | Che cos'è | Semplice | Avanzata | Pro |
|---|---|---|---|---|
| Registra | la voce, la camera | Un microfono sotto l'immagine: tre, due, uno, una frase per volta, e «Rifai» | Il testo da leggere è posato sul film, ogni riga lunga quanto durerà. Detta una va da solo alla prossima, e salta dove nessuno parla. Le prove 1, 2, 3 insieme; il testo sull'immagine; la camera in un pezzo a parte; avvisa se la frase finisce addosso a chi parla | Lo stesso in una finestra sua, e solo un tratto coi segni [ e ]. Senza testo, le parole si scrivono mentre le dici |
| Esporta | il film finito | Quattro scelte: Ovunque, Per il web, In verticale, Il meglio | Quattordici consegne divise per chi le riceve, più d'una insieme, i controlli prima, e intanto monti | Ogni voce si cambia e diventa una consegna tua; solo un tratto; che cosa è cambiato; rifare quelle già uscite |
| Scambio | il lavoro che continua in un altro programma | Non c'è | Dici il programma, non il formato. Prima di mandare vedi, anche sul tempo, che cosa passa, che cosa diventa filmato, che cosa resta qui. Con Diapason è lo stesso film. Quello che torna si guarda nel film e poi si prende; il mix si riattacca da solo | Il formato si può cambiare; le liste di tagli, riprese e cambi, in tempo, fotogrammi o metri di pellicola |
| Progetto | com'è fatto il film | Prende tutto dalla prima ripresa. La forma si vede passandoci sopra; quanto deve durare; una traccia da cui partire | Anche misura, fotogrammi e colore, da cambiare quando vuoi, e una scelta sola per le riprese diverse. Un film tuo diventa modello, e nello stesso progetto ce ne stanno più d'uno | Lo stesso, dal nome del film in alto |
| Storia | quello che hai fatto | Annulla e Ripeti | L'elenco dei passi, le versioni col nome | Due versioni del film una accanto all'altra |

**Comuni con Diapason**: Tessera, Disposizioni, Tempo, Testa di traccia, Pezzo, Mixer, Catena, Misuratori, Curve nel tempo (là Automazione), Gestore dei plugin, Esporta (là Consegna), Nodi, Indice, Storia. Si disegnano una volta sola, qui, con quello che a Diapason serve in più (vedi in fondo a `diapason-censimento.md`).

## Fonti lette

**Avid Media Composer**: [First User's Guide](https://usermanual.wiki/avid/MCFirstUGEN.272748579/html), [novità 2026.8](https://www.avid.com/resource-center/whats-new-avid-media-composer-2026-8), [2025.12](https://www.avid.com/resource-center/whats-new-avid-media-composer-202512), [2025.6](https://www.avid.com/resource-center/whats-new-avid-media-composer-20256), [2024.6](https://resources.avid.com/SupportFiles/attach/WhatsNew_MediaComposer_v24.6.pdf), [confronto fra le versioni](https://www.avid.com/es/media-composer/comparison), [la nuova interfaccia del 2019](https://www.provideocoalition.com/mc2019/), [montaggio di base](https://support.emerson.edu/hc/en-us/articles/21709228732699-Basic-Editing-in-Avid), [colore](https://support.emerson.edu/hc/en-us/articles/21709359489947-Color-Correction-in-Avid), [montare dal testo](https://www.avid.com/media-composer/text-based-editing), [tastiere degli altri, 2022.7](https://www.provideocoalition.com/avid-media-composer-updated-to-2022-7-now-with-competing-keyboard-layouts/), [2022.10](https://www.avid.com/resource-center/whats-new-in-media-composer-2022-10), [2024.10](https://www.avid.com/resource-center/avid-media-composer-launches-new-features-202410), [tutte le versioni](https://www.softpedia.com/progChangelog/Avid-Media-Composer-Changelog-185871.html), [Smart Tool](https://subscription.packtpub.com/book/business-and-other/9781849693004/appB/ch09lvl1sec164/smart-tool-overview), [modi di rifinire](https://subscription.packtpub.com/book/business-and-other/9781849693004/appB/ch09lvl1sec158/trimming-methods), [tasti e palette](https://blog.frame.io/2024/06/17/the-avid-keyboard-shortcuts-you-should-be-using/), [viste del tempo](https://www.screenlight.tv/blog/2013/07/09/customizing-your-avid-media-composer-timeline), [strumenti poco usati](https://www.provideocoalition.com/some_avid_tools_you_might_not_use/), [liste per la pellicola](https://www.oreilly.com/library/view/editing-digital-film/9780240804705/15_chapter-title-7.html).

**Premiere**: [indice della guida](https://helpx.adobe.com/premiere/desktop/add-video-effects.html), [pannelli](https://helpx.adobe.com/en/premiere-pro/using/panels.html), [disposizioni](https://helpx.adobe.com/ie/premiere-pro/using/workspaces.html), [preferenze](https://helpx.adobe.com/au/premiere/desktop/get-started/preferences-and-settings/preferences-overview.html), [versione 27](https://nofilmschool.com/adobe-premiere-update-27-0), [voci della linea del tempo](https://larryjordan.com/articles/adobe-premiere-pro-cc-the-wrench-in-the-timeline/), [personalizzarla](https://www.premiumbeat.com/blog/customize-the-premiere-pro-timeline/), [conto alla rovescia](https://helpx.adobe.com/il_en/premiere/desktop/add-video-effects/commonly-used-effects/create-a-counting-leader.html), [dissolvenze dal bordo](https://community.adobe.com/questions-734/now-in-beta-video-transition-handles-in-premiere-pro-311998), [gestore dei plugin audio](https://helpx.adobe.com/media-encoder/using/adding-third-party-plugins.html).

**Il volume che chiedono**: [EBU R 128](https://tech.ebu.ch/docs/r/r128v4_0.pdf) per la TV europea (−23 LUFS, picco vero a −1); [YouTube](https://www.meterplugs.com/blog/2019/09/18/youtube-changes-loudness-reference-to-14-lufs.html) abbassa quello che passa −14 LUFS e [non alza il resto](https://productionadvice.co.uk/stats-for-nerds/); [Netflix](https://us.auphonic.com/blog/2020/10/08/dialog-loudness-normalization/) chiede −27 misurati sulla voce.

**Nodi, maschere, curve nel tempo**: Avid, [guida agli effetti](https://resources.avid.com/SupportFiles/attach/Mcfx70.pdf), [effetti uno dentro l'altro](https://cloud.wikis.utexas.edu/wiki/spaces/comm/pages/33425956/AVID+-+Effects+Nesting), [i punti](https://support.emerson.edu/hc/en-us/articles/21709343546267-Keyframing-Effects-in-Avid), [le curve](https://blog.frame.io/2024/02/07/insider-tips-finesse-avid-keyframes-with-effect-parameter-graphs), [«Fixed» ed «Elastic»](https://www.provideocoalition.com/day-18-28daysofquicktips-avid-media-composer-keyframes-fixed-vs-elastic-and/); Premiere, [l'ordine degli effetti](https://community.adobe.com/questions-729/faq-video-effects-order-and-how-it-affects-your-visuals-1383510), [le maschere nuove](https://community.adobe.com/announcements-732/now-released-new-masking-tools-311921), [i grafici](https://helpx.adobe.com/ie/premiere/desktop/add-video-effects/control-effects-and-transitions-using-keyframes/edit-keyframes-graphs.html); Final Cut, [più correzioni](https://support.apple.com/en-asia/guide/final-cut-pro/ver9f5631358/mac), [maschera di forma](https://support.apple.com/en-by/guide/final-cut-pro/vera352bed48/13.0/mac/27), [magnetica](https://support.apple.com/en-by/guide/final-cut-pro/ver1d67e3a53/13.0/mac/27), [un effetto su un volto](https://support.apple.com/en-by/guide/final-cut-pro/ver02684fa6a/13.0/mac/27), [i punti sopra il pezzo](https://support.apple.com/en-by/guide/final-cut-pro/ver8e3f20ea/13.0/mac/27); DaVinci, [i nodi](https://ltbits.github.io/davinci-resolve-manuals/DR12/DR12-RM-30.pdf), [le finestre](https://ltbits.github.io/davinci-resolve-manuals/DR12/DR12-RM-27.pdf), [novità della 21](https://documents.blackmagicdesign.com/SupportNotes/DaVinci_Resolve_21_New_Features_Guide.pdf), [la 21 raccontata](https://www.provideocoalition.com/?p=304679).

**Titoli, crediti, sottotitoli**: Avid, [Titler+](https://cloud.wikis.utexas.edu/wiki/x/cwj_AQ), [la 2024.10](https://www.provideocoalition.com/?p=287379), [titoli che scorrono](https://cloud.wikis.utexas.edu/wiki/spaces/comm/pages/33425754), [SubCap](https://cloud.wikis.utexas.edu/wiki/x/zAr_AQ), [dal testo ai sottotitoli](https://www.avid.com/resource-center/avid-media-composer-launches-new-features-202410); Premiere, [aggiungere il testo](https://www.adobe.com/learn/premiere-pro/web/add-image-text-adjust-size), [gli stili collegati](https://helpx.adobe.com/sg/premiere/desktop/add-text-images/stylize-text/apply-linked-and-track-styles.html), [l'elenco dei testi](https://community.adobe.com/t5/premiere-pro-beta-discussions/new-feature-alert-graphics-tab-for-easy-text-editing-spell-check-and-search-amp-replace/m-p/12939448), [i crediti della 25.1](https://community.adobe.com/t5/premiere-pro-beta-discussions/simple-credit-roller-in-newest-version-25-1-0/m-p/14943239), [creare i sottotitoli](https://helpx.adobe.com/premiere-pro-next/add-text-images/insert-captions/create-captions.html), [il taglio che ripete il testo](https://community.adobe.com/feature-requests-730/split-caption-at-text-under-playhead-1326669); Final Cut, [i titoli](https://support.apple.com/guide/final-cut-pro/ver4e3251c/mac), [i loro aspetti](https://support.apple.com/guide/final-cut-pro/verc5832fb0c/mac), [cerca e cambia](https://support.apple.com/guide/final-cut-pro/verc5d34470/mac), [i crediti](https://larryjordan.com/articles/final-cut-pro-x-create-scrolling-credits/), [i sottotitoli](https://support.apple.com/guide/final-cut-pro/verd6d52c4e8/mac), [le closed captions](https://support.apple.com/guide/final-cut-pro/vere399dab5e/mac); DaVinci, [i titoli](https://tryuncle.com/learn/davinci-resolve/add-text-titles), [MultiText](https://jayaretv.com/fusion/davinci-resolve-multitext-tool-explained/), [i crediti](https://cloud.wikis.utexas.edu/wiki/x/VAf_AQ) e [il conto dei punti](https://davinciresolveclub.com/davinci-resolve-rolling-credits.md), [i sottotitoli](https://www.steakunderwater.com/VFXPedia/__man/Resolve18-6/DaVinciResolve18_Manual_files/part1278.htm). Programmi solo per i crediti: [Endcrawl](https://www.provideocoalition.com/create-movie-credits-like-a-pro/), [Cinecred](https://flathub.org/en/apps/com.cinecred.cinecred), [GlideCrawl](https://digitalproduction.com/2026/12/14/glidecrawl-gives-end-credits-a-steady-roll.md); [i ruoli](https://nofilmschool.com/new-endcrawl-template) e [il loro ordine](https://evercast.us/blog/film-credits). Le regole di chi riceve i sottotitoli: Netflix, [in italiano](https://partnerhelp.netflixstudios.com/hc/en-us/articles/215349898-Italian-Timed-Text-Style-Guide) (42 lettere per riga, 17 al secondo) e [per tutti](https://partnerhelp.netflixstudios.com/hc/en-us/articles/215758617-Timed-Text-Style-Guide-General-Requirements) (da cinque sesti di secondo a sette secondi).

**Testa, dati, consegna**: Avid, [barre, tono e ora d'inizio](https://support.emerson.edu/hc/en-us/articles/21709370512795-Prepping-for-Resolve-Avid), [la testa standard](https://2pop.calarts.edu/technicalsupport/using-standard-leader/?seq_no=2), [i dati stampati](https://cloud.wikis.utexas.edu/wiki/spaces/comm/pages/33440834/AVID+-+Add+Source+Timecode+Burn+In+to+Sequence), [la 4.0](https://resources.avid.com/SupportFiles/attach/WhatsNew_v4.0MediaComposer.pdf), [esportare](https://cloud.wikis.utexas.edu/wiki/spaces/comm/pages/33425702/AVID+-+Macintosh+and+Windows+-+Media+Composer+2020+-+How+to+export+a+H264+QuickTime); Premiere, [il conto alla rovescia](https://helpx.adobe.com/il_en/premiere/desktop/add-video-effects/commonly-used-effects/create-a-counting-leader.html), [i dati stampati](https://community.adobe.com/announcements-732/discuss-new-metadata-timecode-burn-in-effect-312512), [la pagina Export](https://larryjordan.com/articles/the-new-export-interface-in-adobe-premiere-pro-22-3/), [Media Encoder](https://community.adobe.com/questions-729/i-want-to-edit-another-project-while-my-video-is-exporting-1404444), [le note dei clienti](https://playpause.io/blogs/burn-in-timecode-premiere-pro); Final Cut, [Counting](https://larryjordan.com/articles/fcpx-countdown-clock/), [Timecode](https://support.apple.com/guide/final-cut-pro/verca9e960b/mac), [condividere un file](https://support.apple.com/kb/PH26141?locale=en_BH&viewlocale=en_BH), [le destinazioni](https://support.apple.com/guide/final-cut-pro/ver9fd008a21/mac); iMovie, [Share](https://support.apple.com/102371); DaVinci, [Data Burn-In](https://www.steakunderwater.com/VFXPedia/__man/Resolve18-6/DaVinciResolve18_Manual_files/part383.htm), [Deliver](https://ltbits.github.io/davinci-resolve-manuals/DR18/DR18-RM14-Deliver.pdf). [LeaderKit](https://github.com/Mecena-SRL/LeaderKit), GPL v3: qui solo i fatti, durate e ore d'inizio. Le regole di chi riceve: [Amazon](https://portal.amazonstudios.com/hc/en-us/articles/15986845319323-Asset-Technical-Specifications), [il cinema](https://puredcp.com/dcp-submission-checklist/), [YouTube](https://support.google.com/youtube/answer/1722171?hl=en), [chi fa suono, colore ed effetti](https://www.evanschiff.com/articles/feature-turnover-guide-part-1/); [la nota sul 2](https://en.wikipedia.org/wiki/2-pop).

**Voce, scambio, progetto**: Avid, [Audio Punch-In](https://cloud.wikis.utexas.edu/wiki/spaces/comm/pages/33423732/AVID+-+Record+Temporary+Narration+using+the+AVID+Audio+Punch+In+Tool), [l'AAF per Pro Tools](https://cloud.wikis.utexas.edu/wiki/spaces/comm/pages/33424920/AVID+-+Prep+and+Export+.AAF+and+QuickTime+Movie+to+ProTools), [la sessione di Pro Tools](https://www.avid.com/resource-center/whats-new-in-media-composer-2022-12), [la lista dei cambi](https://blog.frame.io/2023/07/05/insider-tips-compare-two-versions-of-an-edit-using-list-tool-to-create-a-changelist-in-media-composer/), [un progetto nuovo](https://www.provideocoalition.com/media-composer-in-depth-project-creation/), [«Choose for me»](https://www.avid.com/resource-center/whats-new-in-media-composer-2022-10), [i modelli](https://blog.frame.io/2024/06/26/insider-tips-use-avid-sequence-templates/); Premiere, [la voce sul tempo](https://www.premiumbeat.com/blog/sbt/record-voice-over-straight-in-premiere-pro-timeline/), [verso DaVinci](https://cloud.wikis.utexas.edu/wiki/spaces/comm/pages/33425037/Adobe+Premiere+Pro+-+Project+Export+to+DaVinci+Resolve), [andata e ritorno](https://digitalproduction.com/2023/09/09/what-about-roundtrips-premiere-pro-and-davinci-resolve/), [OTIO](https://community.adobe.com/announcements-732/now-released-otio-import-and-export-311699), [riprese diverse insieme](https://helpx.adobe.com/lv/premiere-pro/how-to/combine-video-clips.html); Final Cut, [la voce](https://support.apple.com/guide/final-cut-pro/verc1faa9c5/mac), [dalla camera](https://support.apple.com/guide/final-cut-pro/ver41814595/mac), [l'XML](https://support.apple.com/guide/final-cut-pro/verdbd66ae/mac), [il progetto nuovo](https://support.apple.com/en-au/guide/final-cut-pro/verdb79783e/mac), [le riprese in piedi](https://support.apple.com/guide/final-cut-pro/ver3363b44e/mac); DaVinci, [la voce](https://jayaretv.com/edit/davinci-resolve-voiceover-explained/), [aprire un XML](https://www.steakunderwater.com/VFXPedia/__man/Resolve18-6/DaVinciResolve18_Manual_files/part1375.htm), [mandare il montaggio](https://www.steakunderwater.com/VFXPedia/__man/Resolve18-6/DaVinciResolve18_Manual_files/part4005.htm), [le impostazioni](https://www.steakunderwater.com/VFXPedia/__man/Resolve18-6/DaVinciResolve18_Manual_files/part160.htm), [velocità mescolate](https://blog.frame.io/2019/09/30/mixed-rates-resolve-part-1/).

**Velocità, taglio fine, attrezzi**: Avid, [il Trim Tool](https://cloud.wikis.utexas.edu/wiki/x/NAf_AQ), [slip e slide](https://cloud.wikis.utexas.edu/wiki/spaces/comm/pages/33425204), [Timewarp](https://www.geniusdv.com/tutorials/?p=3931) e [il suo grafico](https://origin-www.lynda.com/Media-Composer-tutorials/Understanding-Timewarp-Speed-Graph/3128327/2384667-4.html), [Smart Tool](https://www.provideocoalition.com/a_tour_around_avid_media_composer_5.0s_interface_changes/), [punto contro punto](https://www.provideocoalition.com/some_avid_tools_you_might_not_use/); Premiere, [Trim Mode](https://helpx.adobe.com/premiere-pro-next/edit-project/trim-clips/about-trim-mode.html), [tagli diversi insieme](https://helpx.adobe.com/premiere-pro-next/edit-project/trim-clips/asymmetrical-trimming.html), [Generative Extend](https://www.adobe.com/ca/learn/premiere-pro/web/add-frames-generative-extend), [Time Remapping](https://helpx.adobe.com/premiere-pro-next/edit-project/change-clip-speed/use-time-remapping.html), [gli undici attrezzi](https://www.premiumbeat.com/blog/an-in-depth-look-at-the-adobe-premiere-pro-editing-tools/), [Scene Edit Detection](https://helpx.adobe.com/premiere-pro-next/edit-project/change-clip-sequence/detect-edit-points-using-scene-edit-detection.html), [le battute sul telefono](https://helpx.adobe.com/premiere/mobile/audio-editing/use-beat-detection-for-music-synced-edits.html); Final Cut, [la velocità](https://support.apple.com/guide/final-cut-pro/ver40b00150/mac), [a tratti](https://support.apple.com/guide/final-cut-pro/ver95783cbbc/mac), [fermo](https://support.apple.com/guide/final-cut-pro/ver4c2173c9/mac), [rivedi](https://support.apple.com/guide/final-cut-pro/create-instant-replays-ver40affee3/mac), [accorciare](https://support.apple.com/en-my/guide/final-cut-pro/ver9847ec25/mac), [l'onda da vicino](https://support.apple.com/guide/final-cut-pro/zoom-in-to-audio-waveforms-ver5c808beb/mac), [il tasto tenuto](https://www.provideocoalition.com/faster-editing-in-final-cut-pro-with-press-hold/), [le battute](https://support.apple.com/guide/final-cut-pro/ver65b55a2b7/mac); DaVinci, [la velocità](https://www.steakunderwater.com/VFXPedia/__man/Resolve18-6/DaVinciResolve18_Manual_files/part1271.htm), [Dynamic Trim](https://davinciresolve21.com/blog/davinci-resolve-dynamic-trim-mode-explained), [gli attrezzi](https://www.premiumbeat.com/blog/davinci-resolve-15-video-edit-tools/), [Scene Cut Detection](https://davinciresolveclub.com/davinci-resolve-scene-cut-detection/), [le battute](https://davinciresolveclub.com/davinci-resolve-beat-detection/); iMovie, [la velocità](https://support.apple.com/guide/imovie/mov6c442b2eb/mac).

**Gli altri**: Final Cut Pro, [indice della guida](https://support.apple.com/guide/final-cut-pro/toc) e [secondo schermo](https://support.apple.com/guide/final-cut-pro/verfa85dcd9e/mac); iMovie, [indice della guida](https://support.apple.com/en-lk/guide/imovie/toc); DaVinci Resolve, [le pagine](https://ltbits.github.io/davinci-resolve-manuals/DR18/DR18-RM01-DaVinciResolveInterface.pdf), [il colore](https://ltbits.github.io/davinci-resolve-manuals/DR18/DR18-RM10-Color.pdf), [novità della 20](https://documents.blackmagicdesign.com/SupportNotes/DaVinci_Resolve_20_New_Features_Guide.pdf), [Cut e Edit](https://www.davinciresolve21.com/blog/davinci-resolve-cut-page-vs-edit-page-differences), [dati sull'immagine](https://www.steakunderwater.com/VFXPedia/__man/Resolve18-6/DaVinciResolve18_Manual_files/part383.htm), [nodi](https://blog.frame.io/2023/05/22/davinci-resolve-most-important-nodes-serial-parallel-outside/). Crediti lisci: [GlideCrawl](https://digitalproduction.com/2026/12/14/glidecrawl-gives-end-credits-a-steady-roll).
