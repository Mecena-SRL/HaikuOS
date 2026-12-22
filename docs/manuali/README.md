# Manuali delle app della suite

Le app creative di HaikuOS dividono la logica (crate `suite/`, `no_std`) dal disegno
(`desk/src/apps/`). Lo stesso documento si modifica dalla finestra e, per gli agenti, dal
server MCP `suite-mcp`. Qui c'è solo quello che esiste davvero; ogni manuale chiude con
**Cosa manca**.

| App | Manuale | Finestra | Logica |
|---|---|---|---|
| Kairos, album foto | [kairos.md](kairos.md) | `desk/src/apps/photos.rs` | `suite/src/kairos` |
| Lumen, sviluppo foto | [lumen.md](lumen.md) | `desk/src/apps/lumen.rs` | `suite/src/lumen` |
| Diapason, musica | [diapason.md](diapason.md) | `desk/src/apps/diapason.rs` | `suite/src/diapason` |
| Moviola, video | [moviola.md](moviola.md) | `desk/src/apps/moviola.rs` | `suite/src/moviola` |
| Proiettore, lettore e registrazione schermo | [proiettore.md](proiettore.md) | `creative-desk/src/apps/proiettore.rs` | `suite/src/proiettore` |
| Biblioteca, libri e manuali | [biblioteca.md](biblioteca.md) | `desk/src/apps/biblioteca.rs` | `suite/src/biblioteca` |
| Musica, libreria e lettore | [musica.md](musica.md) | `desk/src/apps/music.rs` | `suite/src/musica` |
| Server MCP | [mcp.md](mcp.md) | — | `suite/src/mcp.rs` |
| HaikuOS, primi passi | [haikuos.md](haikuos.md) | `desk/` | — |
| prisma, formati e comando | [prisma.md](prisma.md) | — | `prisma/` |

**Audio.** Diapason e Musica suonano sulla stessa uscita: il tratto `suite::audio::Sink`
(stereo i16) con l'unica implementazione della scrivania, `desk/src/audio.rs`. Il kernel x86
la svuota verso la scheda AC'97 (`Desk::audio_fill`). Suona una sola app per volta: quella
partita per ultima. Senza scheda le app restano mute e avanzano con l'orologio.

Codec: tutti da `prisma/` (immagini PNG, JPEG, GIF, WebP, BMP, QOI…; audio WAV, AIFF, FLAC, MP3, Ogg Vorbis; video MKV/WebM, MP4, AVI).
