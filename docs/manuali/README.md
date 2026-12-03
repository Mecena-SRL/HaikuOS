# Manuali delle app della suite

Le app creative di HaikuOS dividono la logica (crate `suite/`, `no_std`) dal disegno
(`desk/src/apps/`). Lo stesso documento si modifica dalla finestra e, per gli agenti, dal
server MCP `suite-mcp`. Qui c'è solo quello che esiste davvero; ogni manuale chiude con
**Cosa manca**.

| App | Manuale | Finestra | Logica |
|---|---|---|---|
| Hikari (光), foto | [hikari.md](hikari.md) | `desk/src/apps/photos.rs` | `suite/src/hikari` |
| Kanade (奏), musica | [kanade.md](kanade.md) | `desk/src/apps/kanade.rs` | `suite/src/kanade` |
| Utsushi (映), video | [utsushi.md](utsushi.md) | `desk/src/apps/utsushi.rs` | `suite/src/utsushi` |
| Shiori (栞), libri | [shiori.md](shiori.md) | `desk/src/apps/shiori.rs` | `suite/src/shiori` |
| Musica, lettore | [musica.md](musica.md) | `desk/src/apps/music.rs` | — |
| Server MCP | [mcp.md](mcp.md) | — | `suite/src/mcp.rs` |

**Audio.** Kanade e Musica suonano sulla stessa uscita: il tratto `suite::audio::Sink`
(stereo i16) con l'unica implementazione della scrivania, `desk/src/audio.rs`. Il kernel x86
la svuota verso la scheda AC'97 (`Desk::audio_fill`). Suona una sola app per volta: quella
partita per ultima. Senza scheda le app restano mute e avanzano con l'orologio.

Codec: tutti da `nagare/` (immagini PNG, JPEG, GIF, WebP, BMP, QOI…; audio WAV, AIFF, FLAC).
