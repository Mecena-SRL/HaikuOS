# Come si programmavano i giochi, e cosa ne prendiamo

> Sintesi di studio. Fonti principali (da leggere per dettagli): [NESdev wiki](https://www.nesdev.org/wiki/PPU_programmer_reference), [pret/pokered](https://github.com/pret/pokered), [pandocs Game Boy OAM](https://gbdev.io/pandocs/OAM.html), [Fabien Sanglard, PS1 e SNES](https://fabiensanglard.net/doom_psx/), [SNES Mode 7](https://snes.nesdev.org/wiki/Mode_7_transform). Le note sotto sono riassunti da memoria tecnica: i numeri vanno ricontrollati sulle fonti prima di usarli in codice.

## 1. Come funzionavano (hardware e trucchi)

| Macchina | Idea centrale | Limite che ha generato il trucco |
|---|---|---|
| Game Boy (Pokémon Rosso/Blu/Giallo) | Mappa a **blocchi 2x2** (metatile) con tabella di collisione per blocco; sprite OAM 40 max; testo come tile | Poca RAM: la mappa è compressa in blocchi, non in pixel |
| NES | **Nametable** a tile 8x8 + **attribute table** (una palette ogni 16x16); **8 sprite per riga** (oltre sparisce); scroll per riga con trucchi di registro | Un solo schermo in RAM: scroll e sprite gestiti al volo |
| SNES | **Modi grafici** (BG a 2/4/8 bpp); **HDMA**: un registro cambiato a ogni riga (scroll per riga, effetti); **Mode 7**: una mappa 2D ruotata/scalata via matrice | Hardware dedicato a effetti per riga, non per pixel |
| PlayStation 1 | **GTE**: coprocessore con matematica in virgola fissa; texture **affini** (senza correzione prospettica, da cui il "tremolio"); **Z-buffer** a 16 bit; caricamento da CD in streaming | Niente FPU in virgola mobile utile; vertici interi e ordinamento "painter" |
| Oggi | **Tick fisso** + stato deterministico; ECS e dati; GPU con shader; ray/path tracing con denoise | Core lento, GPU veloce: separare simulazione e resa |

## 2. Cosa ne prendiamo nel motore (fatto o da fare)

| Lezione | Da dove | Stato in `engine/` |
|---|---|---|
| Tick fisso in fixed point, input registrato, replay | Modo moderno (netcode), Game Boy per i vincoli | Fatto: `replay.rs`, golden test |
| Mappa a blocchi 2x2 con attributi (solido, warp, erba) | Pokémon | Fatto: `blocks.rs` (test) |
| Collisione generica su un trait `Solid` | Modo moderno | Fatto: `Solid` in `lib.rs` |
| Scorrimento per riga (parallasse, onde) | SNES HDMA | Fatto: `Frame::draw_map_rows` (test) |
| Limite di sprite per riga (NES): come regola opzionale | NES | Da fare: modalità "retro" |
| Texture affini e vertici interi, z-buffer 16 bit | PS1 | Da fare: fase 3 |
| Mode 7 (piano ruotato) | SNES | Da fare: fase 3, come caso del renderer 3D |
| Caricamento a blocchi da file (streaming) | PS1 e oggi | Da fare: formato scena (fase 2) |

## 3. Decisione

Il motore resta semplice e deterministico: la resa "retro" (limiti, scorrimento per riga) è un'opzione, non un vincolo. La 3D di fase 3 parte dal modello PS1 (vertici interi, texture affini) perché è il più piccolo che regge Zelda e GTA a bassa risoluzione; la resa moderna (GPU, raytracing) viene dopo, con lo stesso stato.
