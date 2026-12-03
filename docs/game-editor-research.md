# Ricerca: editor di videogiochi

> Scopo: capire cosa copiare e cosa evitare per **Haiku Studio**, l'editor di giochi nativo di HaikuOS (vedi [game-editor-architecture.md](game-editor-architecture.md)).
> Fonti: documentazione pubblica dei prodotti, articoli e talk noti. Dove una cosa è un'ipotesi è scritto **da verificare**.

## 1. Editor generalisti

| Editor | Punto forte da copiare | Da evitare |
|---|---|---|
| **Unreal** (Epic) | World Partition: il mondo è diviso in celle caricate a richiesta; Sequencer per cutscene a tracce; Blueprint (logica a nodi) | Peso enorme, migliaia di concetti, editor che richiede una GPU seria |
| **Unity** | Prefab (un oggetto modello, molte copie che ereditano le modifiche); Inspector generico che mostra i campi di qualunque componente; Timeline | Progetti fragili, troppe impostazioni, file scena difficili da confrontare in git |
| **Godot** | Tutto è una scena (nodi annidati), formato testo `.tscn` leggibile e diffabile; editor scritto con lo stesso motore del gioco; TileMap con terreni automatici | Ancora generale: per un RPG semplice serve molto lavoro |
| **RAGE / editor interni** (Rockstar, Bethesda Creation Kit, Valve Hammer, Nintendo) | Strumenti specializzati per un genere: celle di mondo esterni/interni separati (Creation Kit), "porte" che collegano interno ed esterno, Hammer per stanze a blocchi, record dati in tabelle | Strumenti interni = poca usabilità, serve un team per mantenerli |

## 2. Editor di genere (i più vicini all'obiettivo)

| Editor | Punto forte da copiare | Da evitare |
|---|---|---|
| **RPG Maker** (MZ, Unite, U2U HD-2D annunciato nel 2026) | Database a schede (eroi, classi, abilità, oggetti, nemici, gruppi), **eventi** come lista di comandi (Mostra testo, Scelta, Cambia oggetti, Battaglia, Trasferisci), interruttori e variabili, Play con un tasto. U2U: mappe 2D con resa "finto 3D" (HD-2D) | Comandi a finestre lente, plugin JavaScript come unica via per estendere, sistema di battaglia rigido |
| **Wolf RPG Editor**, **Smile Game Builder** | Database totalmente personalizzabile (Wolf); mappe a blocchi 3D con camera fissa (Smile) | Interfacce dense, solo Windows |
| **GB Studio 4** | Gira su hardware vecchio (Game Boy); scena = sfondo + attori + trigger; script a blocchi; esporta ROM vera | Limiti stretti di colori e tile, eventi visivi lenti per progetti lunghi |
| **Ren'Py**, **Ink**, **Yarn Spinner**, **Twine** | Scrittura come testo puro con salti e scelte; il dialogo è un file leggibile da uno scrittore | Nessun mondo da esplorare |
| **articy:draft** | Bibbia dei personaggi e lore collegate ai dialoghi; grafo della trama | Costoso, separato dal motore |
| **Tiled**, **LDtk** | Livelli di tile, livelli di entità con campi tipizzati, "mondo" che mette insieme più mappe (LDtk), regole di auto-tile | Sono solo editor di mappe, non giocano |
| **PICO-8**, **Bitsy** | Tutto in una finestra, limiti chiari che rendono facile finire un gioco | Troppo limitati per un RPG con inventario e combattimento |
| **Mario Maker**, **Dreams**, **Roblox Studio** | Costruire giocando: Play e modifica a un tasto di distanza, preset ovunque | Sistemi chiusi |

## 3. Finto 3D

- **Mode 7** (SNES, F-Zero, mappa del mondo di Final Fantasy VI): un piano a tile proiettato in prospettiva, una divisione per riga. Costa poco ed è adatto al GBA.
- **Raycasting** (Wolfenstein 3D): pareti dalla griglia, una colonna per raggio.
- **Billboard / HD-2D** (Octopath Traveler, RPG Maker U2U): sprite piatti in un mondo inclinato.
- **Parallasse a strati** per le cutscene 2D.

## 4. MCP negli editor (2025-2026)

Unity, Godot e altri hanno server MCP (Model Context Protocol) che espongono all'IA comandi come "crea oggetto", "leggi scena", "avvia gioco". Lezione: l'IA lavora bene quando il progetto è **testo semplice** e i comandi sono **pochi e atomici**, con un controllo che dice se il gioco è ancora finibile.

## 5. Cosa prendiamo (sintesi)

1. **Database a schede** di RPG Maker, ma tutto in un solo file di testo leggibile (come Godot `.tscn`).
2. **Eventi = lista di comandi** (RPG Maker/GB Studio), con interruttori e variabili.
3. **Mondo gerarchico** (Creation Kit, LDtk): mondo → regione → città → edificio → stanza, collegati da porte.
4. **Preset ovunque** (Mario Maker): tile, mappe modello, classi, nemici, oggetti, sistemi di combattimento.
5. **Play a un tasto** (F5) e ritorno all'editor nello stesso punto.
6. **Bibbia di personaggi e lore** accanto ai dialoghi (articy:draft), nello stesso file.
7. **Finto 3D** con Mode 7 e billboard: economico, gira anche su GBA.
8. **MCP**: comandi atomici sul file di progetto + un "giocatore automatico" che verifica che il gioco si possa finire.

Da evitare: plugin in un linguaggio di scripting esterno, editor che pesano più del gioco, formati binari non diffabili per il sorgente.

## Fonti

- [RPG Maker MZ](https://rpgmakerweb.com/products/rpg-maker-mz), [RPG Maker U2U HD-2D](https://80.lv/articles/interview-rpg-maker-u2u-lets-you-build-hd-2d-worlds-without-learning-3d)
- [GB Studio 4](https://gamefromscratch.com/gb-studio-4-released/)
- [MCP nello sviluppo di giochi (Unity)](https://unity.com/blog/mcp-servers-game-development), [Godot MCP](https://mcpservers.org/de/servers/ivanmurzak/godot-mcp)
