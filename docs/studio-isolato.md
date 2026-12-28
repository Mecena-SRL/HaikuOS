# Studio come finestra e app isolata

Ivan, 21/12/2026: Studio (l'editor di giochi) deve vivere in una finestra della scrivania ed essere un'app isolata come Testo, Foto e Musica (scelta C). Oggi gira a schermo intero dentro il kernel (`x86/kernel/src/studiomode.rs`, F6). Qui il piano a gradini e i numeri misurati.

## Numeri misurati (sonda usa e getta, poi cancellata)

| | Studio come app | Limite (21/12) |
|---|---|---|
| codice (`opt-level="s"`) | 1,98 MB | 4 MB (`MAX_CODE` 1024 pagine; era 1 MB) |
| codice (`opt-level="z"`, LTO) | 1,60 MB + 61 KB di rilocazioni | 1 MB |
| bss (mucchio, tavolozza, mappe) | ~650 KB | heap 128 KB, 1 MB con `heap-big` |
| spazio totale dell'app | ~2,4 MB | 16 MB (`MAX_SPACE` 4096 pagine; era 1,9 MB) |

Le app isolate disegnano con una lista di comandi (record 10 `Paint`); Studio no: il suo disegno è a pixel (`Surface`, `art::Px`). Non si può riscrivere come comandi, quindi serve una superficie di pixel.

## Gradini

1. **Sessione indipendente dall'host** (fatto): `studio/src/shell.rs`. `Shell` tiene editor, gioco, audio, passo di ridisegno e cursore; l'host dà solo tasti, puntatore, orologio e il buffer di pixel. `Out::{None, Quit, Save(testo)}` dice all'host cosa fare. Il kernel è ora un guscio di ~160 righe; un'app isolata userà la stessa `Shell`. Prove: `studio/tests/shell.rs`.
2. **App grandi** (fatto su x86-64): `MAX_CODE` 1024 pagine (4 MB) e `MAX_SPACE` 4096 (16 MB). `paging::app_space` mette quante tabelle delle pagine servono (`PTS` = 9, 36 KB per app) e `aslr_base` lascia loro posto dentro il GB. Prova `apps/grande` (257 pagine di dati su due tabelle, ognuna col suo valore). Con il heap piccolo (2 MB, poca RAM) un'app grande non parte: per Studio serve il heap grande della scrivania nuova. ARM64 non ha ancora app isolate nella scrivania: ogni slot ha un pozzo statico (`arm64/src/user.rs`, `mmu::app_space`, `load_at` rifiuta ciò che non entra) e andrà reso dinamico quando serve. `MAX_APPS` 6 resta.
3. **Superficie di pixel**: l'app tiene due bitmap nel suo heap e dice al sistema quale è finita (`Call::Pixels`, `b[0]` 18, record `ptr`, `stride`, `sw`, `sh` all'inizio della pagina dati). Il kernel controlla il record e ricorda dove sta (`Monolith::front`); non copia e non alloca. La scrivania legge la bitmap finita sul posto col monolite bloccato (`user::iso_surface`, `iso_seq`): niente disegni a metà, perché l'app disegna solo nell'altra. Fatto il lato kernel (prova `apps/pixel`, `user::pixel_selftest`, `userland::tests::pixels_*`) e il lato scrivania (`Prog::pix` in `desk/src/apps/iso.rs`): la scrivania tiene una copia dell'ultima bitmap; misura dell'area e puntatore arrivano come `KEY_SYS | SYS_PTR` (con `SYS_AREA` per la misura), il puntatore aspetta che l'app abbia letto i tasti. Il record 4 `Draw` (pixel indicizzati, 64×32) resta il prototipo.
4. **Audio PCM** per le app isolate (fatto il 23/12/2026): `Call::Sound`, record 17, permesso `AUDIO` ([audio.md](audio.md) §2 ter). A Studio basta `Suono` di `apps/kit.rs` con un flusso stereo a 16 bit.
5. **`apps/studio`** (fatto il 28/12/2026): ELF che pilota `Shell`, in finestra; menu «Gioco» ed «Esempi»; Salva crea un `.hgame` in Documenti (poi salva da solo); Apri con. Il gioco gira nella finestra: lo schermo intero è quello del sistema (F11, Esc per uscire). Manca l'audio. Scrivania classica a heap piccolo e ARM64 restano a schermo intero nel kernel.
6. **Rifinitura**: tema chiaro/scuro col sistema, Nuovo/Apri/Salva con nome nel menu «Giochi», traduzioni in inglese.

Lo schermo intero in F6 resta solo per la scrivania classica.
