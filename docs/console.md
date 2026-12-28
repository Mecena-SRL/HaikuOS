# Console d'epoca

Ivan (28/12/2026): giocare ai giochi delle console d'epoca aprendo i propri file.

- `apps/retro`: le macchine, scritte da noi (Rust `no_std`), senza BIOS né codice altrui.
- `apps/a32`: processore ARM7TDMI, riusabile dal traduttore ARM a 32 bit.
- `apps/console`: la finestra (app isolata a pixel). Salvataggi in `NOME.salvati` nella cartella dell'app.

| Console | Stato |
| --- | --- |
| Game Boy Advance (`.gba`, `.agb`) | gira |
| Game Boy, Game Boy Color | da fare (suono già pronto: `psg.rs`) |
| NES | da fare |
| SNES, Mega Drive, altre | da fare |

Le console con giochi cifrati restano fuori.

**Tasti:** frecce; A = X o Invio; B = Z o Spazio; Start = V o Esc; Select = C o Cancella; L = A; R = S.

**Manca nel GBA:** mosaico, orologio della cartuccia, cavo di collegamento, salvataggio di stato. I tempi del
processore sono approssimati.

**Prove:** `cargo test --release` in `apps/retro`; `examples/gira` salva l'immagine di un gioco dopo N fotogrammi.
Passate il 28/12: `arm`, `thumb`, `memory`, `save/*`, `unsafe` di jsmolka/gba-tests (non passano `bios` e `nes`,
casi limite) e 12 giochi liberi di gbadev-org/games, avviati e guardati per 700 fotogrammi. In QEMU: aperto un
gioco, comandi e immagine a posto. Il suono non è mai stato ascoltato.
