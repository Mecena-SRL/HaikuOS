# Diapason — il tuo studio di musica

Diapason è lo studio di registrazione di HaikuOS: tracce, strumenti, batterista virtuale,
musicisti di sessione, loop, plugin, mixer, mastering ed esportazione su disco. Assomiglia
a GarageBand con alcune cose di Logic (traccia accordi, Live Loops, partitura, assistente
di mastering): se li conosci, ti senti subito a casa.

## 1. Il primo progetto

1. Apri Diapason dal dock. Vedi **Scegli un progetto**.
2. Scegli un modello:
   - **Progetto vuoto**: una traccia strumento, pronta per suonare.
   - **Collezione tastiere**: piano elettrico, organo e synth in un giro pop.
   - **Amp**: chitarre negli amplificatori, basso e batteria rock.
   - **Voce**: una traccia voce con coro, piano e batteria.
   - **Hip hop**: batterista boom bap, basso sub, piano e synth.
   - **Elettronica**: cassa dritta, arpeggi, basso e pad che si apre (automazione).
   - **Songwriter**: chitarra acustica, basso, archi e batteria morbida.
3. Premi **Scegli** (o Invio). Il progetto nasce in `Musica/` come file `.diapason`
   e ogni modifica viene salvata da sola.

Per tornare qui: **Archivio ▸ Nuovo da modello…** (Cmd N). A sinistra trovi i progetti recenti.

## 2. La finestra

- **Barra in alto**: Libreria, Controlli rapidi, Editor; poi riavvolgi, suona, registra, ciclo;
  al centro il **display LCD** (battuta.battito, tempo, tonalità, metrica); a destra metronomo,
  conteggio, vista **tracce**, **Live Loops** (griglia) o **mixer**, browser dei loop.
- **Righello**: battute e battiti; sopra, i **marcatori** di sezione (Intro, Strofa…).
- **Tracce**: a sinistra le intestazioni (icona, nome, muto, solo, registrazione, volume);
  a destra le regioni. I colori sono quelli di GarageBand:
  **verde** = MIDI, **blu** = audio, **giallo** = batterista, **viola** = Session Player,
  **arancio** = sequencer a passi.
- **Traccia accordi**: il pulsante con la nota accanto a **+** la mostra sotto il righello.
- **Pannello in basso**: Controlli rapidi, Editor o Tastiera.

Diapason funziona anche su schermi piccoli (fino a 480×272): i pannelli si stringono e
librerie e loop si aprono sopra le tracce.

## 3. Suonare e muoversi

| Azione | Come |
|---|---|
| Suona / ferma | **Spazio** o ▶ |
| Torna all'inizio | **Invio** o ⏮ |
| Sposta la testina | clic sul righello, oppure trascina |
| Ciclo (ripete un tratto) | **C**; trascina sul righello per disegnarlo, trascina la banda gialla per spostarlo |
| Metronomo | **K** |
| Conteggio prima di registrare | menu **Registra ▸ Conteggio** |
| Tempo più veloce / lento | **+** / **−**, oppure clic sul tempo nel display (metà sinistra −1, destra +1) |
| Tonalità e metrica | clic sulla cella del display: cambiano a giro (4/4, 3/4, 6/8) |
| Zoom orizzontale | **Cmd →** / **Cmd ←** (menu **Vista**) |

## 4. Tracce e strumenti

1. Premi **+** sopra le tracce: scegli **Strumento**, **Audio**, **Batterista**,
   **Session Player** (un bassista che segue gli accordi) o **Passi** (sequencer a passi).
2. Apri la **Libreria** (**Y**): categorie (Pianoforti, Tastiere, Synth, Chitarre, Bassi,
   Archi, Fiati, Batteria, Voce, Amp) e 52 suoni. Un clic cambia il suono della traccia
   selezionata.

### La libreria dei suoni

I suoni sono **modelli fisici** calcolati, non registrazioni: la libreria pesa pochi
kilobyte e suona naturale.

- **Pianoforte a coda**: corde con parziali inarmoniche, coppie di corde che battono e
  doppio decadimento, martelletto che cambia colore con l'intensità; preparato alla prima
  nota (campioni ogni 5 semitoni, due strati di intensità) e tenuto in memoria.
- **Chitarre** acustica, classica ed elettrica, **arpa** e **pizzicato**: corda pizzicata
  (Karplus-Strong esteso con dispersione, punto di pizzico e cassa armonica).
- **Bassi**: dita, plettro e **slap**.
- **Archi** e **ensemble** con l'arco, **ottoni** (tromba, trombone, corno, sax) che si
  schiariscono col fiato, **flauto** e **clarinetto** a guida d'onda, **coro** (aah, ooh)
  a formanti, organi e synth.
- **Batterie** Studio, Spazzole, Elettronica, 808 e 909: ogni colpo ha più varianti
  (nessun colpo è uguale al precedente) e strati di intensità; il charleston chiuso
  zittisce quello aperto. Generate alla prima riproduzione e tenute.
3. Nell'intestazione: **muto**, **solo** (cuffie), **registrazione** (cerchio) e il cursore del volume.
4. Tasto destro su una traccia: nuova traccia, elimina, automazione.

## 5. Regioni

- **Doppio clic** su una corsia vuota: nuova regione di 4 battute (MIDI o batterista).
- **Trascina** una regione per spostarla (anche su un'altra traccia); trascina il **bordo destro**
  per allungarla.
- **Cmd D** duplica la regione subito dopo; **Canc** la elimina.
- **Cmd Z** annulla, **Maiusc Cmd Z** ripete.

## 6. Editor (E)

Seleziona una regione e premi **E**.

- **Regione MIDI (verde) — piano roll**: clic su uno spazio vuoto per una nota,
  trascina per spostarla, trascina la fine per allungarla, doppio clic per toglierla.
  Sotto, le barre dell'**intensità** (velocity): trascinale.
  In alto: **griglia** (1/4, 1/8, 1/16, 1/32, terzine), **Q** quantizza, **+12 / −12** traspone.
  Con le note selezionate: **↑ / ↓** di un semitono, con **Maiusc** di un'ottava.
- **Regione audio (blu) — forma d'onda**: guadagno, trasposizione (−1 / +1 semitono),
  dissolvenze in entrata e in uscita trascinando gli angoli.
- **Regione batterista (gialla) — Smart Drummer**: vedi il punto 7.
- **Partitura**: nelle regioni MIDI il pulsante **Partitura** mostra le note su due
  pentagrammi (chiave di violino e di basso), con gambi, tagli e diesis. **Scala** porta
  tutte le note nella scala del brano (niente note stonate).
- Nel piano roll i nomi delle note (Do4, Fa#3…) compaiono dentro le note abbastanza larghe.
- **Session Player (viola)**: a sinistra lo stile (per il basso Tonico, Groove, Walking,
  Funk; per tastiere e chitarra anche Accordi, Ballata, Arpeggio, Pennata, Power, Reggae),
  al centro il pad XY (semplice ↔ complesso, piano ↔ forte), in basso la **striscia degli
  accordi** della tonalità: un tocco scrive l'accordo nella battuta della testina.
- **Passi (arancio)**: una riga per suono (cassa, rullante, charleston…), un quadrato per
  passo. Un clic accende forte, il secondo piano, il terzo spegne. In alto 8, 16 o 32 passi.

## 7. Il batterista

1. Aggiungi una traccia **Batterista**, poi apri l'Editor su una regione gialla.
2. A sinistra scegli fra 12 batteristi: **Luca** (pop rock), **Giada** (cantautore),
   **Marco** (rock alternativo), **Nina** (hip hop), **Theo** (elettronica), **Sara** (soul),
   **Bruno** (jazz, con il ride e le spazzole), **Kai** (trap), **Elena** (house),
   **Tony** (funk), **Rosa** (mediterranea, con il tamburello) e **Leo** (lo-fi).
3. Muovi il pallino nel **pad XY**: sinistra = semplice, destra = complesso;
   in basso = piano, in alto = forte.
4. Accendi o spegni i pezzi: percussioni, charleston e piatti, cassa e rullante, tom.
5. Manopole **Rullate** (quante e quanto ricche) e **Swing**.

## 8. Loop

1. Apri il browser dei loop (**O**). Ci sono oltre 300 loop generati con regole musicali,
   in 8 generi (Hip hop, Elettronica, Pop, Rock, Jazz, Cinematico, Lo-fi, Mediterranea),
   ognuno con tonalità, tempo e carattere.
2. Filtra con i pulsanti come in GarageBand: generi, strumenti (Batteria, Basso, Piano,
   Synth, Chitarra, Archi, Coro, Fiati, Percussioni) e le coppie di descrittori
   (Acustico/Elettrico, Pulito/Distorto, Rilassato/Intenso, Allegro/Cupo,
   Melodico/Ritmico). Oppure scrivi nella ricerca.
3. ▶ ascolta l'anteprima; **+** aggiunge il loop alla testina, oppure trascinalo sulle tracce.
   I loop si adattano a tempo e tonalità del brano.

## 9. Controlli rapidi (B)

- **Controlli**: quattro manopole per strumento (per esempio Tono, Tremolo, Chorus, Ambiente).
- **EQ**: curva visiva a quattro bande (Bassi, Medio-bassi, Medio-alti, Alti); trascina i
  punti colorati in su e in giù. «EQ attivo» la accende e la spegne.
- **Effetti**: Compressore, Riverbero, Eco e **Amp Designer** (modelli Pulito, Crunch,
  Solista, Basso; manopole Gain, Bassi, Medi, Alti, Presenza, Master).
- **Plugin**: la catena di plugin della traccia, da sinistra a destra. I pedali (overdrive,
  fuzz, chorus, wah…) sono disegnati come pedali, gli altri come moduli da rack. Tocca un
  plugin per vederne le manopole sotto; il pulsante accende/spegne, la × lo toglie.
  **+ Plugin** apre il gestore.

### Il gestore dei plugin

Diapason ha 27 plugin propri:

- **Effetti**: EQ di canale, Compressore, Limitatore, Noise gate, Riverbero, Eco stereo,
  Transitori, Intonazione, Sibilanti, Pulizia, Bitcrusher, Amp Designer, AutoFilter,
  Pitch shifter, Stereo e guadagno.
- **Pedali**: Chorus, Flanger, Phaser, Tremolo, Auto-wah, Overdrive, Fuzz.
- **MIDI** (cambiano le note prima dello strumento): **Arpeggiatore** (su, giù, su e giù,
  casuale, accordo; 1/4…1/16, ottave), **Quantizza scala**, **Accordi da una nota**,
  **Umanizza**.
- **Campionatore**: SoundFont 2 (`.sf2`), SFZ (`.sfz`) e **Quick Sampler** (un file audio
  diventa uno strumento: Diapason trova da solo la nota e un punto di loop). Metti i file
  nella cartella **Musica** e sceglili in fondo al gestore: vanno sulla traccia
  selezionata. Strati di intensità, round robin, loop e inviluppi dei file vengono letti.

**Preset**: in mezzo al gestore ci sono i preset di fabbrica (Voce radio, Voce calda,
Chitarra ambient, Chitarra rock, Basso funk, Lo-fi, Pad che respira, Arpeggio sedicesimi).
**Salva la catena…** scrive un file `.dpreset` accanto al progetto:

```
dpreset 1
nome Chitarra rock
tipo effetti
plugin drive on drive=55 tone=60 level=0
plugin amp on model=2 gain=70 bass=55 mid=60 treble=60 presence=55 master=60
```

**VST e AU**: sono programmi per macOS e Windows e non possono girare su HaikuOS. Al loro
posto Diapason legge i formati aperti di strumenti (SF2, SFZ) e ha i suoi plugin.
In futuro: CLAP e LV2 (formati aperti, compilabili per HaikuOS).

## 9b. Traccia accordi

Il pulsante con la nota (accanto a **+** sopra le tracce) mostra la **traccia accordi**:
un nome a ogni cambio, colorato per grado. Un clic su una battuta passa all'accordo
seguente della tonalità. Senza accordi scritti vale il giro I–V–vi–IV (in grigio).
I **Session Player** e i loop seguono questi accordi.

## 9c. Live Loops

Il secondo pulsante della vista (griglia) apre **Live Loops**: una riga per traccia, una
colonna per scena (all'inizio una per sezione del brano).

- Tocca una cella per farla partire (o fermarla); tocca l'intestazione di una scena per
  lanciarla tutta. Le celle partono al confine scelto in basso: **Battuta**, **Battito**
  o **Subito**. Una cella in attesa lampeggia; quella che suona mostra l'anello di
  avanzamento.
- Una cella vuota prende la regione selezionata della traccia.
- **Ferma tutto** ferma; **Scene nell'arrangiamento** scrive le scene una dopo l'altra
  (4 battute ciascuna) come regioni e sezioni del brano.

## 9d. Mastering e suoneria

Dal foglio **Esporta** il pulsante **Mastering…** apre l'assistente: scegli il carattere
(**Bilanciato**, **Caldo**, **Brillante**, **Potente**) e premi **Analizza e applica**.
Diapason misura la loudness (LUFS) e l'equilibrio fra gravi, medi e acuti, poi mette sul
master EQ, compressore e limitatore (mai sopra −1 dB) fino all'obiettivo. Vedi prima e
dopo. **Suoneria (30 s)** salva 30 secondi dal ritornello, con dissolvenze, in AIFF.

## 10. Suonare dalla tastiera (Cmd K)

Apri la **Tastiera**: puoi cliccare i tasti oppure usare la **tastiera musicale**:

| Tasti | Note |
|---|---|
| A S D F G H J K | Do Re Mi Fa Sol La Si Do |
| W E T Y U | i tasti neri |
| Z / X | ottava giù / su |
| C / V | intensità più bassa / più alta |

## 11. Registrare

1. Arma la traccia (cerchio nell'intestazione) o selezionala.
2. Se vuoi, accendi **metronomo** e **conteggio**.
3. Premi **R** (o il pulsante rosso) e suona con la tastiera musicale.
4. **Spazio** ferma: le note finiscono in una regione verde (o in quella sotto la testina).

## 12. Automazione, master e marcatori

- **A** mostra l'automazione della traccia selezionata: scegli **Volume** o **Pan**,
  clic sulla linea per aggiungere un punto, trascinalo, doppio clic per toglierlo.
- **Traccia ▸ Mostra traccia master**: volume, eco ed effetti dell'uscita principale.
- **Marcatori**: trascinali per spostare la sezione (le regioni dentro la seguono);
  doppio clic cambia il nome; **+** in fondo aggiunge una sezione.

## 13. Mixer (X)

Una striscia per traccia: EQ, Comp, Amp, mandate a Riverbero ed Eco, pan, fader con
indicatori di livello, muto e solo. A destra la striscia **Master**.

## 14. Condividere

**Archivio ▸ Esporta brano su disco…** (Cmd E): scegli **WAV**, **FLAC** o **AIFF**
(44,1 kHz, 16 bit, stereo). Il file nasce accanto al progetto e arriva una notifica.
Il mixdown usa anche i campionatori e i file audio del progetto.

## Prestazioni

Un brano di 4 tracce e 8 battute con effetti si calcola 23–40 volte più veloce del tempo
reale su un core (dal 2,5 al 4,4 % di un core mentre suona). Il motore non alloca memoria
mentre suona.

## Scorciatoie

| Tasto | Cosa fa |
|---|---|
| Spazio | suona / ferma |
| R | registra |
| Invio | inizio |
| C | ciclo |
| K | metronomo |
| + / − | tempo |
| Y | libreria |
| B | Controlli rapidi |
| E | editor |
| O | loop |
| X | mixer |
| A | automazione |
| Cmd K | tastiera musicale |
| Cmd N | nuovo progetto |
| Cmd E | esporta |
| Cmd D | duplica regione |
| Canc | elimina |
| Cmd Z / Maiusc Cmd Z | annulla / ripeti |
| Cmd ← / Cmd → | zoom |

## Il file `.diapason`

Testo semplice, una riga per cosa:

```
diapason 2
tempo 96
tonalita 9 min
metrica 4 4
ciclo 4 8 on
marcatore 0 4 Intro
traccia inst Piano_elettrico 80 0 - Piano
effetti ...
regione 0 384 0 0 0 0 midi | Intro
n 0 12 60 100
```

Righe in più per le funzioni dello studio: `plugin id on k=v…` (catena della traccia),
`strumento nome` (campionatore della traccia), `campionatore preset radice loop | percorso | nome`,
`accordo tick radice qualità`, `gruppo id aperto volume nome` e `nel_gruppo id` (gruppi di
tracce), `live quant scene` e `cella traccia scena` (la regione dopo va nella griglia),
regioni `sessione`, `passi` (con le righe `riga nota intensità-esadecimali`) e `audio`
(con `file percorso`).

I vecchi file (`bpm N` e una nota per riga) si aprono ancora.

## Per gli agenti (MCP)

Tutto quello che fai con il mouse si può fare anche con gli strumenti di `suite::diapason::tools()`.
Le tracce si contano da 0; la traccia **−1** è il master.

| Strumento | Cosa fa |
|---|---|
| `diapason_new {template}` | nuovo brano da un modello |
| `diapason_show` | brano, tracce, regioni, marcatori |
| `diapason_song {bpm, key, mode, beats, unit, cycle_from, cycle_to, cycle, click, count_in, master_vol, echo_time}` | impostazioni del brano |
| `diapason_track_add {kind, patch, name}` | nuova traccia (strumento, batterista, audio) |
| `diapason_track_set {track, name, patch, vol, pan, mute, solo, arm}` | modifica una traccia |
| `diapason_track_remove {track}` | elimina una traccia |
| `diapason_knob {track, knob, value}` | manopole Controlli rapidi |
| `diapason_fx {track, eq_on, eq, comp, reverb, echo, amp, gain, bass, mid, treble, presence, master}` | EQ, compressore, riverbero, eco, Amp Designer |
| `diapason_automation {track, what, points}` | automazione volume o pan |
| `diapason_region_add {track, at, bars, type, loop, name}` | nuova regione MIDI, batterista o loop |
| `diapason_region_set {track, region, at, bars, name, gain, fade_in, fade_out}` | modifica una regione |
| `diapason_region_remove {track, region}` | elimina una regione |
| `diapason_notes {track, region, notes, replace}` | note del piano roll (`[inizio, durata, altezza, intensità]`, 960 tick = 1/4) |
| `diapason_quantize {track, region, grid, strength}` | quantizza |
| `diapason_transpose {track, region, semitones}` | trasponi |
| `diapason_drummer {track, region, who, x, y, fill, swing, parts}` | batterista |
| `diapason_library {what}` | suoni, batteristi o modelli |
| `diapason_loops {query}` | cerca nei loop |
| `diapason_loop_add {loop, at, bars, track}` | mette un loop nel brano |
| `diapason_marker {action, marker, at, bars, name}` | marcatori: add, move, remove, rename |
| `diapason_export {out, format}` | esporta WAV, FLAC o AIFF |
| `diapason_save {out}` / `diapason_open {path}` | salva e apre il file `.diapason` |
| `diapason_plugins` | elenco dei plugin con i parametri e dei preset di fabbrica |
| `diapason_plugin {track, action, plugin, slot, to, params}` | catena: add, set, on, off, remove, move |
| `diapason_preset {track, action, path, name, out, instrument}` | carica (file o fabbrica) o salva un `.dpreset` |
| `diapason_sampler {path, name, preset, root, loop, track}` | SF2, SFZ o Quick Sampler su una traccia |
| `diapason_chords {chords}` | traccia accordi ("Do Lam Fa Sol" o "1:Do 3:Fa") e striscia della tonalità |
| `diapason_session {player, track, region, style, x, y}` | Session Player |
| `diapason_steps {track, region, rows, grid, len}` | sequencer a passi (`[[36, "X...x..."]]`) |
| `diapason_live {action, track, scene, region, quant, order}` | Live Loops: show, fill, cell, quant, perform |
| `diapason_stack {tracks, name, stack, vol}` | gruppi di tracce |
| `diapason_audio_add {path, at, track, bpm, flex, tune}` | importa un file audio: Smart Tempo, Flex, correzione d'intonazione |
| `diapason_scale_quantize {track, region}` | note nella scala del brano |
| `diapason_master {style}` | assistente di mastering |
| `diapason_ringtone {out}` | suoneria di 30 secondi |

## Cosa manca

- Ingresso microfono vero: le tracce audio usano i loop blu (non c'è ancora una scheda di ingresso).
- Plugin VST e AU (impossibili su HaikuOS); CLAP e LV2 sono in programma.
- MIDI esterno.
- Importare un file audio come regione (con Smart Tempo, Flex e correzione d'intonazione)
  si fa per ora con lo strumento MCP `diapason_audio_add` o scrivendo la riga nel file;
  nella finestra si vede e suona, ma manca il pulsante per importarlo.
- Gruppi di tracce (Track Stack): ci sono nel file, nel motore e per gli agenti, non
  ancora nelle intestazioni delle tracce.
- Comping delle riprese e automazione dei parametri dei plugin.
- Tasti rilasciati: il desk non manda l'evento, quindi una nota suonata da tastiera dura 400 ms.
