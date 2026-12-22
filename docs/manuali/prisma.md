# Prisma — formati e comando

**Prisma** è il motore dei formati di HaikuOS: legge e scrive immagini, suoni e filmati in
Rust puro, senza librerie esterne. Lo usano Kairos, Lumen, Musica, Moviola, Diapason e
Biblioteca; sull'host c'è anche il comando `prisma`, un piccolo ffmpeg.

## Immagini

| Formato | Legge | Scrive | Note |
|---|---|---|---|
| PNG | sì | sì | anche animato (APNG), 1–16 bit, trasparenza |
| JPEG | sì | sì | baseline e progressivo; dati EXIF e orientamento |
| GIF | sì | sì | animazioni, tavolozza ottimizzata |
| WebP | sì | no | solo senza perdita (anche animato); il WebP con perdita no |
| BMP, QOI, TGA, ICO | sì | sì | |
| PPM, PGM, PAM | sì | sì | |

Sulle foto prisma sa anche ritagliare, ruotare, raddrizzare, ridimensionare (Lanczos),
regolare esposizione, contrasto, luci, ombre, saturazione e temperatura, applicare curve,
livelli, nitidezza, sfocature, vignettatura e dieci stili pronti (Mono, Noir, Seppia…).

## Suoni

| Formato | Legge | Scrive | Note |
|---|---|---|---|
| WAV | sì | sì | 8–32 bit e virgola mobile |
| AIFF | sì | sì | |
| FLAC | sì | sì | |
| MP3 (e MP1, MP2) | sì | no | anche a flusso, con salto alla posizione |
| Ogg Vorbis | sì | no | anche a flusso, salto esatto |

I **tag** ID3 e Vorbis danno titolo, artista, album, anno, traccia, genere e copertina.
Per la musica ci sono anche ricampionamento, equalizzatori, compressore, riverbero, chorus,
amplificatori, misura del volume (LUFS) e strumenti virtuali per Diapason.

## Filmati

| Contenitore | Legge | Scrive |
|---|---|---|
| MP4 e MOV | sì | sì |
| Matroska (MKV) e WebM | sì | sì |
| AVI | sì | sì |
| Ogg | sì | sì |
| IVF, Y4M | sì | sì |
| MPEG-TS | sì | no |

Le immagini dei filmati si decodificano se sono **VP8**, **Motion-JPEG**, **PNG**, **I420**
grezzo, **H.264**, **H.265** (Main 8 bit 4:2:0), **VP9** (profilo 0, 8 bit 4:2:0), **AV1** (profili 0, 1 e 2:
8, 10 e 12 bit, 4:2:0/4:2:2/4:4:4 e monocromo, con la grana di pellicola) o **HKV**, il codec di HaikuOS.
Oltre gli 8 bit e il 4:2:0 l'immagine si riduce a 8 bit 4:2:0 alla fine. L'audio **AAC-LC** (fino a 7.1), **Apple Lossless** e **Opus** (mono/stereo) si decodifica a 32 bit.

I decoder stanno nel **registro dei codec di sistema** (`prisma::codec`): `video::Movie` e
`audio::Stream` scelgono da lì, quindi ogni app che apre un filmato ottiene i nuovi codec senza
modifiche. Il registro dice anche, per ogni codec, cosa copre (`codec::DECODERS`).

## Il comando `prisma`

Si compila nella cartella `prisma` del sorgente:

```
cargo run --release --bin prisma -- info foto.jpg
```

Quattro comandi:

1. **info** — formato, dimensioni, durata, tracce e tag di uno o più file:
   `prisma info brano.flac film.mkv`
2. **convert** — cambia formato; l'uscita si sceglie dall'estensione. Immagini in
   immagini, audio in `wav`, `flac` o `aiff`, filmati rimpacchettati in `mkv`, `webm`,
   `mp4`, `mov`, `avi`, `ogg`, `ivf` o `y4m` senza ricodifica:
   `prisma convert foto.png foto.jpg -q 85`
3. **transcode** — ricodifica il video (VP8, MJPEG, PNG o I420) in HKV e copia l'audio:
   `prisma transcode vacanze.webm vacanze.mkv -q 80`
4. **frame** — salva un fotogramma come immagine, al secondo indicato:
   `prisma frame film.mp4 locandina.png -t 12.5`

L'opzione `-q` va da 1 a 100 (qualità JPEG o HKV; 90 di solito, 80 per HKV).

## In Biblioteca

Biblioteca non passa da prisma per il testo, ma ne usa il decompressore per aprire gli
**EPUB** (sono archivi zip) e i flussi compressi dei **PDF**, e il decodificatore di
immagini per copertine e illustrazioni.

## Cosa manca

- WebP con perdita (lettura) e scrittura di WebP, MP3 e Ogg Vorbis.
- VP9 a 10/12 bit e 4:2:2/4:4:4 (profili 1-3); Opus multicanale; H.264 interlacciato e oltre 8 bit; H.265 a 10 bit e con estensioni RExt/SCC; AAC con SBR/PS.
- AV1: i colori HDR (PQ, HLG) si mostrano senza mappatura dei toni; dei flussi a strati si vede il punto di lavoro 0. Moto globale affine generico, scelta breve dei riferimenti e riferimenti perduti sono scritti secondo la norma ma non provati con flussi veri.
- H.265: tile, segmenti di fetta dipendenti, PCM e riferimenti a lungo termine sono scritti secondo la norma ma non provati con flussi veri (x265 non li produce); tutto il resto è confrontato bit per bit con ffmpeg.
- Il comando gira solo sull'host (Linux, macOS, Windows), non ancora dentro HaikuOS.
