# Console d'epoca

Ivan (28/12/2026): giocare ai giochi delle console d'epoca aprendo i propri file.

- `apps/retro`: le macchine, scritte da noi (Rust `no_std`), senza BIOS né codice altrui.
- `apps/a32`: processore ARM7TDMI, riusabile dal traduttore ARM a 32 bit.
- `apps/console`: la finestra (app isolata a pixel). Salvataggi in `NOME.salvati` nella cartella dell'app.

| Console | Stato |
| --- | --- |
| Game Boy Advance (`.gba`, `.agb`) | gira |
| Game Boy, Game Boy Color (`.gb`, `.gbc`) | gira (MBC1, 2, 3, 5) |
| NES (`.nes`) | gira (schede 0, 1, 2, 3, 4, 7, 11, 66) |
| Master System, Game Gear (`.sms`, `.gg`) | gira (mapper Sega) |
| Mega Drive (`.gen`, `.bin`) | gira (NTSC, controller a tre tasti) |
| Super Nintendo (`.sfc`, `.smc`) | gira (senza chip aggiuntivi) |
| Altre | da fare |

Le console con giochi cifrati restano fuori.

**Tasti:** frecce; A = X o Invio; B = Z o Spazio; Start = V o Esc; Select = C o Cancella; L = A; R = S; SNES X = F, Y = D.

**Manca:** orologio di MBC3, cavo, Game Boy sul GBA; sul NES i casi limite dei tempi (prove `ppu_vbl_nmi`,
`apu_test`, `mmc3_test` e istruzioni non ufficiali immediate non passano).

**Manca nel GBA:** mosaico, orologio della cartuccia, cavo di collegamento, salvataggio di stato. I tempi del
processore sono approssimati.

**Mega Drive:** Start = V o Esc, A = C o Cancella, B = Z, C = X. Mancano LFO, detune e SSG-EG del suono FM,
interlacciato, controller a sei tasti, schede con banchi oltre i 4 MB.

**SNES:** mancano i chip nelle cartucce (SuperFX, SA-1, DSP-1), l'eco del suono, lo scorrimento per casella
(modi 2, 4, 6), interlacciato e colore diretto; l'alta risoluzione mostra un punto su due.

**Prove:** `cargo test --release` in `apps/retro`; `examples/gira` salva l'immagine di un gioco dopo N fotogrammi.
Passate il 28/12: `arm`, `thumb`, `memory`, `save/*`, `unsafe` di jsmolka/gba-tests (non passano `bios` e `nes`,
casi limite) e 12 giochi liberi di gbadev-org/games, avviati e guardati per 700 fotogrammi. In QEMU: aperto un
gioco, comandi e immagine a posto. Il suono non è mai stato ascoltato.
Game Boy (28/12): `cpu_instrs`, `instr_timing`, `halt_bug`, `dmg-acid2` e 16 giochi liberi di gbdev/database.
NES (28/12): `nestest`, `official_only`, `cpu_timing_test6`, `sprite_hit basics` e demo libere di nes-test-roms.
Master System (29/12): `zexdoc` (Z80) e giochi liberi di retrobrews/sms-games. Game Gear mai provato con un gioco vero.
Mega Drive (29/12): 68000 sui vettori SingleStepTests/680x0 (restano i flag di ASR con spostamenti lunghi e BCD non validi;
errori di indirizzo non emulati) e 59 giochi liberi di retrobrews/md-games: tre restano neri.
SNES (29/12): 65816 (nativo) e SPC700 su tutti i vettori SingleStepTests; 13 giochi liberi di retrobrews/snes-games
partono e suonano (uno chiede un chip). Il ROM di avvio del suono non c'è: il suo protocollo è in `snes/mod.rs`.
