# DOS e vecchi Windows: cosa parte e cosa no (29/12/2026)

Macchina nostra: interprete `apps/x86cpu`, PC finto `apps/dos`, tutto fuori dal kernel, nessun file di Microsoft.
Il programma (`.com`, `.exe`, `.zip`, `.iso`) si apre in una finestra isolata; i salvataggi restano.

## Parte
| Cosa | Note |
| --- | --- |
| Giochi e programmi DOS veri | VGA, VESA, mouse, XMS, DPMI (32 bit), coprocessore |
| Suono DOS | AdLib, Sound Blaster, altoparlante del PC |
| CD | come `D:`, con il programma installato su `C:` |
| Programmi Windows 3.1 | finestre, menu, finestre di dialogo, librerie DLL, file `.INI`, DDE col Program Manager |
| Installatori a 16 bit | provato BOXES III (1996): in macchina si installa fino in fondo e chiede tre icone |
| Suono Windows 3.1 | `.WAV` PCM (`sndPlaySound`), `MessageBeep` |
| Caratteri | proporzionali, grassetto, corsivo, sottolineato, a passo fisso |

## Non parte o è parziale
- Windows 95/98: non si emulano. I loro programmi a 32 bit vanno nello strato Windows (`docs/compat-layer.md`).
- Setup a 16 bit che lanciano un programma a 32 bit: il nome arriva (`Pc::launched`), l'aggancio con lo strato Windows manca.
- Giochi in Visual Basic e controlli `.VBX`: mai provati. Se manca una funzione il programma si ferma e la nomina (`Manca MODULO.n`).
- Windows 3.1: stampa, caselle di riepilogo, tasti rapidi, MIDI, `waveOut`, file `.GRP`, riapertura dell'installato (`resume`).
- DOS: Shift, Ctrl e Alt da soli, tasto destro, joystick, EMS, `EXEC`, `.cue/.bin`, più dischi.
- Uno `.zip` con dentro un setup si installa, ma non riparte da solo dal programma installato.
- Il suono è provato contando i campioni, mai ascoltato su una macchina vera.
- Nel sistema avviato in emulatore la copia di un'installazione grande è lenta.

## Prove
`cargo test --release` in `apps/dos` e `apps/x86cpu`; `apps/dos/examples/gira.rs`; `x86/scripts/test-win-app.sh`.
