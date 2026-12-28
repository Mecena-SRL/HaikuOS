# Musica: l'elenco (28/12/2026)

Riferimento: GNOME Musica, con uno sguardo a Apple Music, Elisa e VLC. Programma isolato `apps/musica`; il suono, il
player in fondo e le copertine sono del sistema (`desk/src/player.rs`, `suono.rs`). Prova: `x86/scripts/test-musica.sh`.

## C'è

- Viste Album, Artisti (tondi), Brani, Preferiti nel titolo (Alt+1..3, Alt+5); Video da ☰ › Vista (Alt+4).
- Scheda di album e artista con Riproduci e Casuale; colonne ordinabili.
- Cerca nel titolo (Ctrl+F): titolo, artista, album.
- Coda: «Riproduci dopo» (D) e «Aggiungi alla coda» (A), anche dal tasto destro. Casuale (S), ripeti (R).
- Preferiti (punto): restano col file.
- Tastiera: Spazio, N e P o Ctrl ← →, Ctrl ↑ ↓ volume, M muto, Invio, Esc. Rotella.
- Tasti multimediali (play, brano, volume, muto): valgono da qualunque app, anche a schermo bloccato.
- Riprende da vista, brano e punto in cui si era (in pausa). Ridotta, continua a passare i brani (permesso).
- Fino a 4096 brani. Si aprono anche i file fuori dalla cartella Musica.

## Manca

| Cosa | Perché ancora no |
|---|---|
| Tasti multimediali delle tastiere USB «consumer» | si leggono quelli PS/2 (portatili) e il volume della pagina tastiera; il resto spetta al driver USB |
| Playlist con un nome | serve salvare elenchi e una vista loro |
| Coda da vedere e riordinare | dopo le playlist, stessa vista |
| Barra di scorrimento | l'elenco scorre ma non dice dove si è |
| Accenti nella ricerca («citta» non trova «Città») | solo maiuscole e minuscole |
| Volume pari tra brani, brani senza pausa | motore audio (thread suo) |
| Cambiare titoli e copertine | raro |

## Scelto di no

- Equalizzatore e visualizzatore dentro l'app: il suono si regola nel sistema.
- Negozi, radio, scrobbling: non servono a chi ha i suoi file.
- Conversione dei formati: non è lavoro di un lettore.
