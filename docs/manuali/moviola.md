# Moviola — montaggio video

## Nella scrivania
Si apre con un file `.moviola` (esempio: `Filmati/Vacanze.moviola`).
- Anteprima 16:9 del fotogramma sotto la testina; tempo corrente e durata totale.
- Linea temporale: una clip per blocco, larga quanto la sua durata.
- **Clic** sulla linea: sposta la testina e seleziona la clip.
- **Cmd+← / Cmd+→**: sposta la clip selezionata. **Canc**: la toglie.
- Ogni modifica riscrive il file `.moviola`.

## Per gli agenti (MCP)
| Strumento | Cosa fa |
|---|---|
| `moviola_add {path, from?, to?}` | clip in fondo; senza `to` usa la durata letta da prisma |
| `moviola_trim {index, from?, to?}` | cambia inizio e fine (ms) |
| `moviola_move {index, to}` | cambia posizione |
| `moviola_remove {index}` | toglie la clip |
| `moviola_show` | sequenza e durata totale |

Formato `.moviola`: una riga per clip, `file⇥inizio_ms⇥fine_ms`.

## Cosa manca
Niente esportazione del filmato, transizioni, titoli, audio, ritaglio con il mouse.
Le clip trovano il file per nome nella cartella Inizio; l'anteprima mostra solo i filmati
di esempio (prisma riconosce i filmati e ne legge la durata, ma contenitori e codec video
non ci sono ancora).
