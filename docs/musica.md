# Musica: l'elenco (28/12/2026)

**Elenco chiuso il 28/12/2026.** Riferimento: GNOME Musica, con uno sguardo a Apple Music, Elisa e VLC. Programma isolato `apps/musica`; il suono, il
player in fondo e le copertine sono del sistema (`desk/src/player.rs`, `suono.rs`). Prova: `x86/scripts/test-musica.sh`.

## C'è

- Viste Album, Artisti (tondi), Brani, Playlist nel titolo (Alt+1..3, Alt+5); Video da ☰ › Vista (Alt+4).
- Scheda di album e artista con Riproduci e Casuale; colonne ordinabili.
- Cerca nel titolo (Ctrl+F): titolo, artista, album.
- Coda: «Riproduci dopo» (D) e «Aggiungi alla coda» (A), anche dal tasto destro. Casuale (S), ripeti (R).
- Preferiti (punto): restano col file.
- Playlist con un nome (fino a 16): «Aggiungi a playlist…» (L), anche un album o un artista intero; F2 rinomina,
  Canc elimina (con «Annulla»). Restano nella cartella dell'app.
- Coda da vedere («In coda», nella vista Playlist). In coda e nelle playlist: Alt ↑ ↓ riordina, Canc toglie.
- M3U: «Esporta come M3U» scrive in Documenti con percorsi relativi; aprendo un `.m3u` diventa una playlist
  (entrano solo i brani che sono nella raccolta).
- Tastiera: Spazio, N e P o Ctrl ← →, Ctrl ↑ ↓ volume, M muto, Invio, Esc. Rotella.
- Tasti multimediali (play, brano, volume, muto), PS/2 e USB: valgono da qualunque app, anche a schermo bloccato.
- Brani uno dietro l'altro senza pausa, al campione esatto, se hanno la stessa frequenza e gli stessi canali (come in un album);
  se no un respiro. Volume pari fra i brani, dentro un album restano le differenze; si spegne in Impostazioni › Suono.
- Riprende da vista, brano e punto in cui si era (in pausa). Ridotta, continua a passare i brani (permesso).
- Fino a 4096 brani. Si aprono anche i file fuori dalla cartella Musica.

## Manca

| Cosa | Perché ancora no |
|---|---|
| Tasti multimediali dei ricevitori USB senza fili con tastiera e mouse insieme | servono tre canali, il driver ne tiene due |
| Barra di scorrimento | l'elenco scorre ma non dice dove si è |
| Accenti nella ricerca («citta» non trova «Città») | solo maiuscole e minuscole |
| Cambiare titoli e copertine | raro |

## Scelto di no

- Equalizzatore e visualizzatore dentro l'app: il suono si regola nel sistema.
- Negozi, radio, scrobbling: non servono a chi ha i suoi file.
- Conversione dei formati: non è lavoro di un lettore.
