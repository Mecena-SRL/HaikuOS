# Diapason — musica

## Nella scrivania
Si apre con un file `.diapason` (esempio: `Musica/Prima.diapason`) o dal dock.
- Rullo di pianoforte: due ottave dalla nota più bassa del brano, griglia di sedicesimi,
  battute ogni 16.
- **Clic** su una casella vuota: nota di un ottavo; clic su una nota: la toglie.
- **Spazio** o il tasto ▶: suona/ferma, con la testina rossa. **+ / −**: tempo ±5 bpm.
- Ogni modifica riscrive il file `.diapason`.
- Il suono: sintetizzatore a onda triangolare (`Song::render`) verso l'uscita audio comune.

## Per gli agenti (MCP)
| Strumento | Cosa fa |
|---|---|
| `diapason_tempo {bpm}` | tempo (20–400) |
| `diapason_note {at, len, key, vel?}` | nota: inizio e durata in sedicesimi, altezza MIDI (60 = Do4), intensità 1–127 |
| `diapason_show` | elenco delle note con i nomi italiani (Do4, La4…) |
| `diapason_clear` | cancella le note |
| `diapason_export {out}` | suona il brano e lo scrive in WAV 44,1 kHz |

Formato `.diapason`: `bpm N`, poi una riga per nota `inizio durata altezza intensità`.

## Cosa manca
Una sola traccia e un solo timbro; niente registrazione, strumenti, mixer, MIDI.
