# Video

Motore unico dei video e delle immagini WebP: `hvideo/`, crate puro (`no_std` + alloc, nessuna dipendenza). Lo usano `prisma` (filmati e
WebP di ogni app) e, attraverso `prisma`, il Browser. Prima c'erano due decodificatori VP8 e uno VP9 diversi in `web` e `prisma`: sono stati tolti.

## Il contratto

| Pezzo | Dove | Cosa fa |
|---|---|---|
| `Decoder::{new, decode}` | `lib.rs` | Un pacchetto compresso dentro, `Option<Arc<Frame>>` fuori. VP8 (`vp8.rs`) e VP9 profilo 0 (`vp9/`). |
| `Frame`, `Yuv` | `lib.rs`, `color.rs` | Fotogramma YUV 4:2:0. Diventa pixel solo in `Yuv::paint(misura, parte, …)`: il costo segue i pixel che si vedono. |
| `Team` | `lib.rs` | Chi divide il lavoro fra i processori. Il kernel dà i suoi all'avvio (`hvideo::set_team`, `smp::Squadra`), chi non dice niente ne usa uno. |
| `share` | `lib.rs` | Divide una lista di pezzi fra i processori della squadra senza `unsafe` per chi la usa: tile e filtri di AV1. |
| `Hand` | `lib.rs` | Una consegna fra processori: uno la scrive una volta, gli altri la aspettano e la leggono. Le righe di H.264 passano così. |
| `V`, `simd.rs` | `simd.rs` | Vettori da 8 numeri a 16 bit: SSE2 sempre, AVX2 se c'è, NEON su ARM, numeri normali altrove. |
| `prisma::film::Film` | `prisma/src/film.rs` | Un file letto a pezzi: fotogrammi e suono in ordine di tempo, con salti. In memoria restano solo i prossimi istanti; lo usa `apps/proiettore`. |
| `prisma::video::{Movie, Shot}` | `prisma/src/video/mod.rs` | Un file (WebM, MP4, …) come fotogrammi per tempo, e il fotogramma dipinto nella misura che serve. |
| `prisma::codec` | `prisma/src/codec.rs` | Registro dei codec di sistema: dice cosa si decodifica e con quale decoder. Dietro ci sono anche AV1, H.264 e H.265 (`prisma/src/video/`). |
| `web::video::Player` | `web/src/video/mod.rs` | `<video>`: tempo e giro da capo. Il suono è una traccia (`audio`) che suona il sistema; `segui` porta le immagini dov'è lui (`docs/audio.md`). |
| `films()` | `apps/browser/src/view.rs` | Quando cambia solo il filmato si ridipinge solo il suo riquadro. |

Regole per chi ci lavora:

- **Stessi bit di libvpx**, su ogni processore. Un ciclo più veloce che cambia un pixel è un errore: le prove lo vedono.
- Il filmato arriva da internet: niente `unwrap` sui dati, ogni scrittura passa da `Planes::area` (controllata), mai oltre `max` pixel.
- Chi mostra un filmato chiede a `Shot::part` solo la parte e la misura visibili, e non tiene copie a grandezza piena.
- Lo stack dei processori secondari è 16 KB: i dati grandi stanno nell'heap (oggi VP9 ne usa 6,6, AV1 6, H.264 5 e H.265 4).
- La memoria si chiede prima di prenderla, e chi non ci sta sbaglia da solo (`Unsupported`, `TooLarge`): i contenitori con
  `demux_within`, ogni fotogramma con `Decoder::room` in `hvideo` e `Track::free` in `prisma` (`mem.rs`). Un flusso può dirsi più grande del
  suo contenitore, o mettere migliaia di immagini in un pacchetto: `video::toll` ne conta i pixel, al più 268 milioni a pacchetto.
- Un formato nuovo è una variante di `Codec` e `Decoder` con le sue clip in `testdata/`, oppure un `VideoDecoder` in `prisma::codec`; la decodifica fatta dalla scheda video starà dietro
  lo stesso `Decoder` (`Work::VIDEO` in `hgpu::hal`, ancora da scrivere).

## Quanto costa

Filmati veri a 24 fotogrammi al secondo, Xeon a 2,1 GHz con AVX2, millisecondi per fotogramma (a 24 al secondo ce ne sono 41):

| Filmato | Decodifica prima | 1 processore | 4 processori | Dentro la scrivania, prima | dopo |
|---|---|---|---|---|---|
| VP9 1080 righe | 109 | 6,0 | 3,5 | 93 | 7,1 |
| VP9 720 righe | 47 | 3,0 | 2,2 | 44 | 4,6 |
| VP9 360 righe | | 0,9 | 0,9 | 17 | 3,1 |
| VP8 720 righe | 28 | 2,6 | | 30 | 5,1 |

Dipingere il fotogramma a 1080 righe in 800×450 costa 1,6 ms. Le ultime due colonne sono il giro intero: decodifica e disegno della scrivania.

Nel kernel in QEMU **senza accelerazione** (tutto emulato, 4 processori, solo SSE2; prima e dopo, tempo di un giro della scrivania):

| Filmato | Prima | Dopo |
|---|---|---|
| VP9 360 righe | 356 ms | 33 ms (fluido) |
| VP9 720 righe | 1.350 ms | 69 ms (14 al secondo) |
| VP9 1080 righe | non si apre in 30 secondi | circa 225 ms (4-5 al secondo) |

Gli altri formati, stessa prova (4 processori emulati, letti dal contatore dentro il filmato): H.264, H.265 e AV1 a 360 righe scorrono a 24
al secondo; a 720 righe H.265 resta a 24, H.264 ne fa circa 23 e AV1 circa 10; a 1080 righe H.265 circa 14,
H.264 circa 11 e AV1 circa 6. Per misurare servono scatti fitti: chi resta indietro salta al fotogramma chiave, e due scatti soli contano il salto.

Su un computer vero, con questi numeri, 1080 righe dovrebbero bastare anche a un processore solo: **non ancora provato**.
Nel browser i filmati di una pagina si chiudono quando la si lascia e si riscaricano tornando, al punto in cui erano; una scheda nascosta spegne i decoder.
I decoder accesi, di tutte le schede insieme, stanno in 96 MB (un AV1 a 1080 righe ne prende 75): chi non ci sta aspetta fermo sull'ultimo fotogramma. Oltre
32 MB di file, o con meno di 64 MB liberi nel sistema (`Interp::free`), le schede nascoste lasciano anche quelli e un video nuovo mostra solo la locandina. Prima quattro filmati grandi di fila finivano i 160 MB dello heap e il kernel si fermava.
In un giro si decodificano al più 4 fotogrammi (`MOST`): a 1080 righe i 225 ms ne contengono 4. Un processore che non ce la fa resta indietro e salta al fotogramma chiave dopo, senza fermare la scrivania.
Un filmato che tiene fermo un giro più di 250 ms poi riposa altrettanto, e riprende da un fotogramma per volta.

## Scrivere H.264

`prisma::video::h264::enc`: Constrained Baseline (lo legge chiunque), I e P, intra 16×16 e 4×4, movimento a quarto di pixel, qualità
costante (`qp`) o peso voluto (`kbps`), fette in parallelo. Il riferimento è ciò che il nostro decodificatore rilegge: niente seconda copia
del filtro, e una prova confronta i pixel con quelli di ffmpeg. Per provarlo: `cargo run --release --example esporta -- film uscita.mp4`.

Contro x264 (720p, 3 s, scena mossa con grana, stessa PSNR, 4 processori): file 2-2,5 volte quello di x264 `medium` High, 1,2-1,6 volte
x264 `medium` Baseline, più piccolo di `ultrafast`; circa 70 fotogrammi al secondo (x264 `medium` circa 45 con la lettura). La distanza viene
da ciò che manca: CABAC, B-frame, blocchi 8×8, più riferimenti. Misura su materiale sintetico, non su riprese vere.

## Scrivere AAC

`prisma::audio::aac::enc`: AAC-LC, mono, stereo e 5.1. Lo leggono il nostro decodificatore e ffmpeg. Blocchi lunghi, e corti dove arriva un
colpo secco, così il rumore non lo anticipa; una riserva di bit per i colpi; niente TNS. Lo stesso codice manda la musica alle cuffie Bluetooth
([audio.md](audio.md) §2 quater). Quanta parte del rumore supera ciò che si sente, su 40 secondi di musica fatta dal nostro sintetizzatore e
su 20 di nacchere e triangoli finti, in finestre da 43 ms e da 5 ms:

| | bit | brano solo | quattro brani | colpi secchi |
|---|---|---|---|---|
| il nostro AAC | 225 kbit/s | 0,07% e 0,5% | 0,00% e 0,1% | 0,5% e 0,8% |
| AAC di ffmpeg | 232 | 3,9% e 6,3% | 1,0% e 2,1% | 0,9% e 2,0% |
| SBC di ffmpeg | 345 | 0,6% e 1,9% | 0,1% e 0,5% | 4,6% e 5,4% |

È un conto con un modello semplice dell'orecchio, non un ascolto; e non ci sono ancora voci né strumenti veri. Per rifarlo su un file:
`cargo run --release --example aac -- in.wav fuori.wav 225 895`.

## Come si prova

```sh
cd hvideo && cargo test                                   # 17 clip, dati rovinati, tile su più processori, colori
GIRI=250 cargo test --release dati_guasti                 # molti più dati rovinati
cargo run --release --example misura -- film.ivf 4        # tempi; SSE2=1 come una CPU vecchia, MISURA=800x450 dipinge anche
cd ../x86 && GITHUB_FINTO=8099 bash scripts/test-web.sh http://github.prova/film.html 30 film   # nel kernel
```

Per l'ultima serve una pagina `film.html` con un `<video autoplay muted>` in una cartella servita da `python3 -m http.server 8099`.
Le stesse prove girano su i686, ARM a 64 e a 32 bit con `qemu-user`: l'impronta dei colori deve essere la stessa ovunque.
Oltre alle clip nel repo il motore è stato confrontato con libvpx su più di 2.000 filmati fatti a caso e le WebP con libwebp su 750 immagini.

## Cosa manca

- AV1, H.264 e H.265 si decodificano (in `prisma`), ma senza i vettori di `hvideo`.
  H.264 e H.265 leggono i simboli su un processore, che consegna ogni riga appena pronta (`Hand`), mentre gli altri ricostruiscono e filtrano dietro di
  lui: a 1080 righe con 4 processori, secondo il peso del filmato, H.264 fa da 45 a 90 fotogrammi al secondo e H.265 da 57 a 135.
  Le tile di H.265 sono provate con filmati fatti da un generatore nostro: ffmpeg 6.1 sbaglia qualche pixel del SAO accanto ai blocchi PCM,
  e lì il confronto è con le formule della norma.
  AV1 divide fra i processori i tile e i filtri finali: con 4 processori va 2 volte più veloce se il filmato ha più tile, 1,3 se ne ha uno solo.
  Per fare meglio con un tile solo bisogna separare la lettura dei simboli dalla ricostruzione. H.264 e H.265 hanno brevetti: si è scelto di
  tenerli attivi (22/12/2026, PR #999); per toglierli basta levare la loro riga da `prisma::codec`.
- VP9 a 10 bit (profilo 2) e 4:4:4.
- Decodifica fatta dalla scheda video, e colori come programma `hgpu` quando gli strati li comporrà lei.
- Filmati veri in Musica e Moviola: oggi le loro scene di prova sono disegnate, manca il tipo di file nella scrivania.

## Scrivere DNxHR

`prisma::video::dnx::DnxEncoder` scrive DNxHR (VC-3, norma [SMPTE ST 2019-1](https://pub.smpte.org/doc/st2019-1/)) nei
profili a 8 bit 4:2:2: LB, SQ e HQ, a qualunque risoluzione, in MOV (`container::mp4::mov`, fourcc `AVdh`). Il colore
4:2:0 di prisma è alzato a 4:2:2 ripetendo le righe. Non ci sono HQX (10/12 bit), 444, l'alfa, né la lettura.

Prova (`cargo test --lib dnx`): ffmpeg apre il file senza errori. A 1080p con rumore, stessa dimensione e PSNR del
suo codificatore `dnxhd`: LB 35,6 dB (ffmpeg 35,5), SQ 38,6 (38,4), HQ 41,7 (41,5). Con 4 processori: 24-53
fotogrammi al secondo (HQ-LB). Non ancora provato dentro Avid, Resolve o Premiere veri.

`container::mxf::mux` mette lo stesso video in **MXF OP1a** (SMPTE ST 377-1 e ST 2019-4) con suono PCM a 24 bit,
timecode e indice, anche a 29,97. La prova (`cargo test --lib mxf`) rilegge con ffmpeg immagine e suono byte per byte.
Non c'è l'OP-Atom dei media di Avid, né la lettura. Il suono resta alla frequenza di partenza: per la televisione
serve 48 kHz.

Prova a mano: `cargo run --release --example esporta -- entrata.mp4 uscita.mov hq` (o `uscita.mxf`).

## Leggere ProRes

`prisma::video::prores` legge ProRes 422 e 4444, anche interlacciato, dalla norma
[SMPTE RDD 36](https://pub.smpte.org/pub/rdd36/rdd36-2022.pdf), in MOV e MKV, su più processori. Esce a 8 bit 4:2:0
come ogni decoder di prisma: i 10 bit e l'alfa del file si perdono. Confronto con ffmpeg (`cargo test --lib prores`):
differenza massima di 1 su 255. Scriverlo richiede il permesso di Apple e non c'è.
