# Haiku Studio: architettura

> Haiku Studio è l'editor di giochi nativo di HaikuOS, nello stile di RPG Maker, con MCP integrato. Fa giochi di ruolo, avventure con creature da catturare, corse di kart in finto 3D e giochi di strategia e città in isometrico.
> Ricerca: [game-editor-research.md](game-editor-research.md).
> L'editor a tile esistente (`editor/`, formato `HGS2`) resta com'è. Haiku Studio è un crate separato, `studio/`.

## 1. Decisioni

| Tema | Scelta | Perché |
|---|---|---|
| Linguaggio | Rust `no_std` + `alloc` | Coerente col progetto. Serve `alloc` perché nomi, dialoghi e lore hanno lunghezza libera, e il kernel x86 ha già l'heap. |
| Grafica | Solo vettoriale: rasterizzatore AA `haiku_engine::raster`, testo `haiku_gui::vfont` | Nessuna immagine bitmap: la grafica scala da 160×144 a 4K. |
| Stili d'epoca | Il gioco si disegna in vettoriale a bassa risoluzione interna, poi passa per una palette ridotta e si ingrandisce a pixel interi (`style.rs`) | Stesso contenuto, look 8/16/32 bit, da console portatile o da CRPG, scelto con una sola riga. Ispirato alle epoche, mai a giochi precisi. |
| Sorgente del gioco | Un file di testo `.hgame` | Leggibile da persone, IA e git. Un solo file significa niente progetti rotti. |
| Logica | Eventi = liste di comandi, interruttori e variabili (come RPG Maker), più frasi in italiano (`nl.rs`) | Semplice, senza un linguaggio di script esterno. |
| Generi | Preset di battaglia `turni`, `atb`, `mostri`; modalità `race` (kart) e `sim` (strategia e città) | Modulari: il resto del gioco non cambia. |
| Finto 3D | Mode 7 (piano in prospettiva) con billboard, e vista isometrica | Costa poco: gira anche su CPU lente. |
| Audio | Sintetizzatore chiptune (`synth.rs`); nel kernel, driver AC97 | Nessun file audio: canzoni e effetti sono testo. |
| Personaggi | 10 mascotte originali di HaikuOS (`mascots.rs`) | Un cast pronto per ogni genere. |
| IA | Server MCP sull'host (`haiku-studio mcp`) | Comandi atomici e playtest automatico. |
| Piattaforme | Host (CLI, screenshot PPM, WAV, MCP) e kernel x86 nativo (F6, un guscio sottile sopra `shell::Shell`) | Lo stesso codice `no_std` per entrambi. Piano per la finestra e l'app isolata: `docs/studio-isolato.md`. |

## 2. Moduli (`studio/src/`)

**Nucleo**

```
model.rs    dati del progetto (mondo, mappe, database, storia, eventi, blocchi, audio, generi)
format.rs   lettura e scrittura del formato .hgame
presets.rs  tile, blocchi, aspetti, database, creature, audio, edifici, mappe modello, mascotte
check.rs    controllo: riferimenti mancanti, porte fuori mappa, mappe irraggiungibili, audio, generi
script.rs   macchina che esegue i comandi degli eventi e delle cutscene
bot.rs      giocatore automatico (percorsi, dialoghi, battaglie, corse, strategia) per test e MCP
```

**Gioco**

```
play.rs     gioco in corso: movimento, collisioni, porte, dialoghi, menu, negozio, salvataggio
battle.rs   combattimento (preset turni e atb)
monster.rs  preset mostri: squadra, elementi, cattura, evoluzione, allenatori
monview.rs  schermate del preset mostri
race.rs     corse di kart: fisica, IA, oggetti, giri, coppe
racedraw.rs disegno delle corse (Mode 7, cieli, HUD, classifiche)
sim.rs      strategia e città: risorse, edifici, unità, zone, ondate
simview.rs  interfaccia della strategia
synth.rs    sintetizzatore: canzoni a passi, effetti, mixer
```

**Disegno**

```
art.rs      tile, personaggi, finestre, Mode 7
art/auto.rs autotile (bordi raccordati) e tile animate
iso.rs      vista isometrica
mascots.rs  le 10 mascotte: pose, kart, ritratti con espressioni
style.rs    stili d'epoca: risoluzione interna, palette, retinatura, temi delle finestre
view.rs     schermo di gioco (2D, Mode 7 o iso) e interfaccia (dialoghi, menu, battaglia)
```

**Editor**

```
editor.rs   stato dell'editor: schede, selezione, pennello, annulla
layers.rs   livelli Terreno e Sopra, strumenti (matita, rettangolo, secchiello, contagocce, blocchi)
sounds.rs   pannello Suoni (lista e griglia tracker)
assist.rs   pannello Crea: procedure guidate e "Scrivi in italiano"
wizard.rs   le 18 procedure guidate
nl.rs       programmazione in italiano: dalle frasi al .hgame, e dai comandi a frasi semplici
ui.rs       disegno dell'editor: largo a tre colonne, stretto (sotto 64 unità) un pannello alla volta
shell.rs    sessione di Studio senza host: editor, gioco, audio, passo di ridisegno e cursore; l'host dà tasti, puntatore, orologio e pixel (`Out::{None,Quit,Save}`)
```

**Solo host**

```
json.rs     JSON minimo, senza dipendenze
mcp.rs      server MCP: JSON-RPC su stdin/stdout
main.rs     CLI: new, check, fmt, play, shot, edit-shot, wav, mcp, presets
```

Dipendenze: `haiku-engine` (raster, nessuna dipendenza) e `haiku-gui` (font vettoriale). Nessun crate esterno.

## 3. Formato `.hgame`

Testo UTF-8, una voce per riga, `#` per i commenti. I blocchi si chiudono con `end`. La guida completa è lo strumento MCP `guide` (anche `haiku-studio presets`).

```
game "Il Faro" start=villaggio:9,7 battle=turni gold=20 party=lia style=16bit battlemusic=battaglia
tile ~ acqua solid auto anim     # simbolo, preset, solid|walk, autotile, animata
block casa "Casa"                # blocco: pezzo di mappa da posare col pennello
  |rrrr
  |h+hh
  :rrrr|                         # righe ':' = livello sopra (tetti, chiome)
end
class guerriero hp=30 mp=4 atk=7 def=5 mag=1 spd=4 skills=colpo
actor lia "Lia" class=guerriero look=eroe
  bio "Figlia del guardiano del faro."
end
item pozione "Pozione" kind=heal power=25 price=10
enemy slime "Slime" hp=14 atk=5 def=1 spd=2 xp=4 gold=3 look=slime
troop slimes slime slime
sound passo wave=noise freq=200 to=80 ms=40 vol=6
song villaggio "Villaggio" bpm=110
  track square vol=9 "C4 E4 G4 - A4 . G4 -"
  track noise vol=4 "C2 . G5 ."
end
map villaggio "Villaggio" kind=citta parent=isola view=flat music=villaggio
  |................####
  |..TT....~~~.....#==#
  :..TT                |
  npc 5 4 look=furu name="Furu" event=anziano
  door 18 1 -> casa:3,6
  chest 2 2 item=pozione
end
event anziano
  say "Furu:felice" "Il faro si è spento."
  if sw luce
    say Furu "Grazie!"
  else
    ask "Aiuterai?" "Sì" "No"
    if choice 0
      set luce on
    end
  end
end
```

- **Mappe:** un carattere per tile. `view` vale `flat`, `mode7` o `iso`. `kind` vale `mondo`, `regione`, `citta`, `dungeon`, `edificio` o `stanza`, e `parent` costruisce la gerarchia "dalle macro agli appartamenti".
- **Stili:** `vettoriale`, `8bit`, `gb`, `gbc`, `16bit`, `gba`, `32bit`, `crpg`.
- **Comandi:**
  - **Dialoghi e scelte:** `say CHI "testo"` (`CHI:felice|triste|arrabbiato` per l'espressione del ritratto), `ask`, `if … else … end`.
  - **Interruttori, variabili, oggetti e monete:** `set`, `var`, `give`, `take`, `gold`.
  - **Gruppo e battaglie:** `join`, `leave`, `battle`, `heal`, `shop`.
  - **Movimento:** `warp`, `move`, `hide`, `show`.
  - **Effetti, camera e audio:** `wait`, `fade`, `shake`, `cam`, `view flat|mode7|iso`, `music ID|stop`, `sound ID`.
  - **Generi:** `trainer`, `givemon`, `box` (creature), `race COPPA|PISTA` (kart), `sim ID` (strategia).
  - **Altro:** `play CUTSCENE`, `win`, `lose`.

Generi:

| Genere | Voci | Comando |
|---|---|---|
| Creature (`battle=mostri`) | `element`, `creature`, `trainer`; skill con `element=` e `pp=`; item `kind=catch` o `cure`; mappa `wild=`; tile `"` (erba alta) | `trainer ID`, `givemon C LV`, `box`, `if mon C`, `if caught N` |
| Kart | `kart`; `track … map= laps= sky=` con righe `start`/`check`; `cup … tracks=`; tile `a F > J ? i B e` | `race ID`, poi `var posizione` e `var punti` |
| Strategia e città | `building`, `unit`, `sim … map= goal=` con righe `res`, `place`, `unit`, `spawn`, `wave`; mappe `view=iso` | `sim ID`, alla vittoria interruttore `sim_ID` |

## 4. Flusso

```
.hgame ──format::parse──▶ Project ──▶ Editor (ui.rs)     ◀─ mouse, tastiera, italiano (nl.rs), procedure (wizard.rs)
                              │   └──▶ Play (play.rs) ──▶ view.rs ──▶ style.rs ──▶ framebuffer
                              │                      └──▶ synth.rs ──▶ AC97 / WAV
                              └──format::write──▶ .hgame ◀─ MCP (IA)
```

Play parte dalla mappa che si sta modificando (F5) e torna all'editor, come RPG Maker.

## 5. MCP

`haiku-studio mcp gioco.hgame` parla JSON-RPC 2.0 (MCP, trasporto stdio, versione 2025-06-18). Strumenti:

| Strumento | Cosa fa |
|---|---|
| `guide` | Guida al formato, alle tile, ai comandi e ai generi. L'IA la legge per prima. |
| `read`, `list` | Restituisce il testo del progetto o di una voce, gli id per tipo e l'albero del mondo. |
| `write`, `remove` | Aggiunge, sostituisce o toglie voci. |
| `paint`, `rows` | Dipinge un rettangolo o riscrive righe di mappa (`layer` = `ground` o `over`). |
| `stamp` | Posa un blocco. |
| `place`, `unplace` | Posa o toglie un oggetto di mappa. |
| `new_map`, `presets` | Crea mappe da modello ed elenca i preset. |
| `add_presets` | Aggiunge database pronti: `database`, `mostri`, `audio`, `mascotte`, `sim`. |
| `natural` | Traduce frasi in italiano in testo `.hgame`; con `apply=true` le applica. |
| `wizards` | Elenca le procedure guidate (domande, scelte, valori predefiniti) e le esegue. |
| `listen` | Genera una canzone o un effetto, li descrive e scrive il WAV. |
| `check` | Restituisce errori e avvisi. |
| `playtest` | Gioca davvero con il giocatore automatico e restituisce lo stato. Passi: `goto`, `talk`, `key`, `wait`, `settle`, `wild`, `drive`, `race`, `startsim`, `sim`, `simcur`. |

Ogni modifica si applica prima a una copia: se il file non si rilegge o compaiono errori nuovi, la modifica viene rifiutata.

Registrazione in Claude Code: `claude mcp add haiku-studio -- /percorso/studio/target/release/haiku-studio mcp /percorso/gioco.hgame`.

## 6. Come si usa

- **Host** (dalla cartella `studio`):
  - `cargo run --release -- shot games/kart.hgame out.ppm 1280x800 "settle"` fotografa il gioco;
  - `play` gioca dal terminale;
  - `check` controlla il progetto;
  - `edit-shot` fotografa l'editor;
  - `wav` scrive l'audio.
- **HaikuOS (x86):**
  - **Studio:** F6 lo apre e lo chiude; Ctrl+O passa alla demo seguente (Faro, Vallebruna, Turbo Valle, Terre del Fiume; `shots-studio.py` le prova tutte).
  - **Editor:**
    - Ctrl+1…8 (o F1-F8, tranne F5) cambiano scheda; F5 o il pulsante Gioca giocano dal cursore.
    - Ctrl+G o il pulsante "+ Crea" aprono le procedure guidate; Ctrl+L apre "Scrivi in italiano"; Ctrl+U o il pulsante Suoni aprono i Suoni.
    - Ctrl+S salva in `/documenti/NOME.hgame` su Kintsugi (senza disco: sulla seriale); Ctrl+Z e Ctrl+Y annullano e ripetono.
    - Nella scheda Mappa: B passa ai blocchi, L cambia livello, I mostra l'anteprima isometrica.
    - **Schermi stretti** (PSP 480×272, telefono 390×844): un pannello alla volta (Elenco, Pagina, il terzo col nome della scheda) scelto dalla riga di tre pulsanti sopra la barra di stato o con Tab; «‹ ›» in alto cambiano scheda (nel kernel anche L e R delle console); F10 apre i Suoni. Toccare una riga dell'elenco porta alla pagina, tranne nella Mappa.
  - **In gioco:** frecce per muoversi; Invio = Ok; Backspace = Annulla; Esc = menu; F4 torna all'editor.
  - **Prove:** gli script `x86/scripts/shots-studio.py` (con `--audio OUT.wav`) e `run-qemu.sh` (`AUDIO_WAV=`, `AUDIO=`).
- **Test:** `cd studio && cargo test`. Il giocatore automatico vince tutte le demo, con e senza incontri casuali.

## 7. Limiti e passi successivi

- **Scrivania:** con 512 MB o più Studio è un'app della scrivania (dock, Attività, ricerca "studio"); F6 torna alla scrivania. Il kernel ha 1 MB di stack: con 256 KB scrivania + Studio lo superavano (`x86/scripts/shots-desk-studio.py`).
- **F9 dal kernel:** la tastiera PS/2 del kernel non manda F9 né il rilascio dei tasti. Le corse simulano la tenuta dei tasti con un timeout.
- **Velocità in QEMU:** senza KVM, a 4K un fotogramma costa circa 1 s. Va misurata su hardware reale.
- **GBA:** il GBA non ha `alloc`, quindi servirà un esportatore binario.
- **Cutscene:** sono ancora liste di comandi, senza una timeline grafica.
- **Dimensione del kernel:** è circa 3,3 MB e il limite dell'immagine è 3,5 MB. Lo studio è compilato con `opt-level = "z"`.
