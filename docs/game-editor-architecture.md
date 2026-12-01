# Haiku Studio: architettura

> Editor di giochi nativo di HaikuOS, stile RPG Maker, con MCP integrato. Ricerca: [game-editor-research.md](game-editor-research.md).
> L'editor a tile esistente (`editor/`, formato `HGS2`) resta: Haiku Studio è un crate nuovo, `studio/`, che lo sostituirà per i giochi completi.

## 1. Decisioni

| Tema | Scelta | Perché |
|---|---|---|
| Linguaggio | Rust `no_std` + `alloc` | Coerente col progetto; `alloc` perché nomi, dialoghi e lore hanno lunghezza libera (il kernel x86 ha già l'heap) |
| Grafica | Solo vettoriale: rasterizzatore AA `haiku_engine::raster`, testo `haiku_gui::vfont` | Nessuna immagine bitmap: scala da 800×480 a 4K |
| Sorgente del gioco | Un file di testo `.hgame` | Leggibile da persone, IA e git; un solo file = niente progetti rotti |
| Logica | Eventi = liste di comandi, interruttori e variabili (come RPG Maker) | Semplice, nessun linguaggio di script esterno |
| Combattimento | Preset: `turni` (classico) e `atb` (tempo attivo) | Modulare: il resto del gioco non cambia |
| Finto 3D | Mode 7 (piano in prospettiva) + personaggi billboard | Costa una divisione per riga: gira anche su CPU lente |
| IA | Server MCP sull'host (`haiku-studio mcp`) | Comandi atomici + playtest automatico |
| Piattaforme | Host (CLI, screenshot PPM, MCP), kernel x86 nativo (F6) | Lo stesso codice `no_std` per entrambi |

## 2. Moduli (`studio/src/`)

```
model.rs    dati del progetto (mondo, mappe, database, storia, eventi, cutscene)
format.rs   lettura e scrittura del formato .hgame
presets.rs  tile, classi, oggetti, nemici, mappe modello, sistemi di battaglia
script.rs   macchina che esegue i comandi degli eventi e delle cutscene
play.rs     gioco in corso: movimento, collisioni, porte, dialoghi, menu, negozio, salvataggio
battle.rs   combattimento (preset turni e atb)
art.rs      disegno vettoriale di tile, personaggi, finestre; Mode 7
view.rs     schermo di gioco (2D o Mode 7) e interfaccia (dialoghi, menu, battaglia)
editor.rs   stato dell'editor: schede, selezione, pennello, annulla
ui.rs       disegno dell'editor
mcp.rs      (host) server MCP: JSON-RPC su stdin/stdout
main.rs     (host) CLI: new, check, play, shot, mcp
```

Dipendenze: `haiku-engine` (raster, nessuna dipendenza), `haiku-gui` (font vettoriale). Nessun crate esterno.

## 3. Formato `.hgame`

Testo UTF-8, una voce per riga, `#` commento. Blocchi chiusi da `end`.

```
game "Il Faro" start=villaggio:9,7 battle=turni gold=20 party=lia
tile ~ acqua solid           # tile personalizzate: simbolo, preset, solid
class guerriero hp=30 mp=4 atk=7 def=5 mag=1 spd=4 skills=colpo
actor lia "Lia" class=guerriero look=eroe
  bio "Figlia del guardiano del faro."
end
item pozione "Pozione" kind=heal power=25 price=10
skill fuoco "Fuoco" mp=4 power=14 kind=magic
enemy slime "Slime" hp=14 atk=5 def=1 spd=2 xp=4 gold=3 look=slime
troop slimes slime slime
lore faro "Il faro" "Costruito dai primi coloni..."
map villaggio "Villaggio" kind=citta parent=isola view=flat
  ................####
  ..TT....~~~.....#==#
end
npc villaggio 5 4 look=vecchio name="Anziano" event=anziano
door villaggio 18 1 -> casa:3,6
chest villaggio 2 2 item=pozione
zone foresta troop=slimes rate=12      # incontri casuali sulla mappa
event anziano
  say Anziano "Il faro si è spento."
  if sw luce
    say Anziano "Grazie!"
  else
    ask "Aiuterai?" "Sì" "No"
    if choice 0
      set luce on
    end
  end
end
cutscene intro
  view mode7
  cam 9 7
  say "" "Isola di Sale, anno 312."
end
```

Mappe: un carattere per tile. Legenda preset: `.` erba, `,` sentiero, `~` acqua, `#` muro, `=` pavimento, `T` albero, `^` montagna, `s` sabbia, `+` porta, `f` fiori, `b` ponte, `w` legno, `d` scrivania, `l` letto, `c` lava, `*` cristallo.
Ogni mappa ha `kind`: `mondo`, `regione`, `citta`, `dungeon`, `edificio`, `stanza`; `parent` costruisce la gerarchia "dalle macro agli appartamenti".

Comandi (eventi e cutscene): `say CHI "testo"`, `ask "domanda" "a" "b" ...`, `if sw|var|item|choice|gold ...` / `else` / `end`, `set SW on|off`, `var NOME = N` (`+=`, `-=`), `give ITEM [N]`, `take ITEM [N]`, `gold N`, `join ACTOR`, `battle TROOP`, `warp MAPPA X Y`, `heal`, `shop ITEM...`, `wait N`, `fade in|out`, `shake N`, `cam X Y`, `view flat|mode7`, `move NPC DIR N`, `hide`, `show`, `play CUTSCENE`, `win`.

## 4. Flusso

```
.hgame ──format::parse──▶ Project ──▶ Editor (ui.rs)     ◀─ mouse e tastiera
                              │   └──▶ Play (play.rs) ──▶ view.rs ──▶ framebuffer
                              └──format::write──▶ .hgame ◀─ MCP (IA)
```

Play parte dalla mappa che si sta modificando (F5) e ritorna all'editor con Esc, come RPG Maker.

## 5. MCP

`haiku-studio mcp gioco.hgame` parla JSON-RPC 2.0 (protocollo MCP, trasporto stdio). Strumenti:

| Strumento | Fa |
|---|---|
| `read` | testo del progetto o di una sola voce |
| `write` | sostituisce o aggiunge una voce (mappa, evento, attore...) |
| `remove` | toglie una voce |
| `paint` | cambia tile in un rettangolo |
| `check` | errori e riferimenti mancanti |
| `playtest` | esegue una sequenza di tasti, ritorna mappa, posizione, testo a schermo, vittoria |
| `presets` | elenco dei preset |
| `shot` | screenshot PPM |

Ogni scrittura passa da `check`: l'IA non può salvare un progetto che non si carica.

## 6. Limiti e passi successivi

- Il GBA non ha `alloc`: per lui servirà un esportatore binario (da fare).
- Musica: da collegare a `editor/src/music.rs` (da fare).
- Animazioni dei personaggi: due pose per direzione, vettoriali.
