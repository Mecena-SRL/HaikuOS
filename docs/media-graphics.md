# SDK grafico e media: haiku-gpu, Fusion e Prisma

Il punto di accesso per le app è comune, la responsabilità no:
`haiku-gpu` registra e convalida i pass grafici e i lavori di calcolo;
`haiku-fusion` sceglie i dispositivi; `prisma` decodifica e codifica;
`haiku-media` collega Prisma e Fusion nello spazio applicativo.
Non si collegano il parser dei file, i codec o la suite al kernel. Una
GPU non riceve un MP4, ma un fotogramma, oppure pacchetti e superfici già
validati per il suo motore video dedicato quando esisterà quel backend.

## Cosa passa oggi

- In `haiku-gpu`: un pass di disegno validato prima dell'esecuzione, con buffer
  colore e profondità, texture e triangoli. Il backend di riferimento è
  software. Compute TGSI/virgl già provato separatamente nella #565.
- In `haiku-media`: PNG → resize → QOI; MJPEG in AVI → anteprima o resize ed
  export **HKV1 nativo** con rilettura; WAV ↔ FLAC. Il resize nearest conserva
  i pixel ARGB di Prisma senza riordinare i canali, ma non è una pipeline
  colore a 10 bit, RAW o HDR.
- Si accodano prima le fasce dei backend selezionati, poi si lavora sulla CPU
  mentre i ticket sono pendenti, quindi si raccolgono i risultati. Il collaudo
  per due dispositivi usa backend di test sull'interprete dello shader.
  Lo staging virgl verificato in #565 non è ancora un backend applicativo di
  questa crate. Nessuna dichiarazione su due GPU fisiche.
- Con un guasto si completa o si ritira ogni ticket e, solo se permessi e opzioni
  lo permettono, la CPU rigenera la fascia. L'output parziale non viene
  pubblicato. Una stima dei tempi non è una garanzia real-time.

## Inventario dei codec, non dei soli contenitori

| Area | Lettura nativa verificata o presente | Scrittura attuale |
|---|---|---|
| Immagini | PNG/APNG, GIF, JPEG, BMP, QOI, TGA, PNM, ICO e profili WebP supportati | PNG/APNG, GIF, JPEG, BMP, QOI, TGA, PNM, ICO; non WebP |
| Audio | WAV, AIFF, FLAC, MPEG audio, Ogg Vorbis / Ogg FLAC | WAV, AIFF, FLAC; non encoder MP3/Opus/Vorbis |
| Video | VP8, Motion JPEG/PNG, I420 a 8 bit, HKV | HKV; non H.264, HEVC, VP9, AV1 o ProRes |
| Contenitori | Ogg, AVI, MP4/MOV, Matroska/WebM, IVF, Y4M, MPEG-TS nei profili implementati | Remux supportato per più formati, con limiti per codec/contenitore. Remux non è transcodifica. |

Un file MP4 con H.264/AAC può essere riconosciuto o rimultiplexato senza che
Prisma sappia decodificarne i fotogrammi o ricodificarlo. L'export HKV di
questa integrazione usa un contenitore con firma HKV1, non dichiara di
produrre un MP4 interoperabile. L'export specifico delle app creative in #564
può invece mettere HKV in MP4 o MKV: l'estensione da sola non rende compatibile
il codec. Le app di #564 non sono state agganciate al desktop in questo ramo.

Prisma è importato invariato dalla #564: Rust `no_std` + `alloc`, senza
dipendenze Cargo di codec. FFmpeg, ffprobe e libvpx compaiono come strumenti
esterni di riferimento e nei test; non risultano librerie FFmpeg o VLC collegate
nelle build ispezionate. I riferimenti non certificano la provenienza di ogni
algoritmo o fixture. Prima di distribuire integrazioni esterne o asset nuovi
va tenuto un inventario di sorgenti e licenze. Vedi le note ufficiali di
[FFmpeg](https://ffmpeg.org/legal.html) e [libVLC](https://www.videolan.org/vlc/libvlc.html).
Nessun nuovo codec esterno viene importato in questa modifica.

## Percorso verso una API grafica completa

L'API nativa esplicita, in stile Metal/Vulkan, è il nucleo: dispositivi con
capacità dichiarate, texture/buffer e ownership, pass render/compute/copia,
code, fence, gestione errori e presentazione. OpenGL richiederebbe un
adattatore dello stato e degli shader; compatibilità Vulkan o DirectX
richiederebbe anche ABI, oggetti, formati, shader, sincronizzazione e una
convalida di conformità propria. Non sono sinonimi del pass CPU attuale.

Il prossimo collegamento è un backend applicativo con handle e quote per
buffer, accodamento virgl e confronto con la CPU; poi draw/presentazione su
GPU. Per il video professionale servono superfici a piani YUV, formati NV12 e
P010, timestamp e metadati colore; per decode/encode hardware contano codec,
profilo, bit depth e formato esposti dal driver. Anche
[Vulkan Video](https://docs.vulkan.org/spec/latest/chapters/videocoding.html)
usa capacità e sessioni distinte per questi percorsi. Case study iniziali:
export parallelo, anteprima sotto carico e confronto CPU/GPU comprensivo
di copie, code e latenza audio. Il supporto nativo va qualificato per
dispositivo, non per marca.

```sh
cargo test --locked --release --manifest-path hgpu/Cargo.toml
cargo test --locked --release --manifest-path media-gpu/Cargo.toml
cargo test --locked --release --manifest-path prisma/Cargo.toml
```

## Superfici 10 bit e compositing ad alta precisione

`haiku_media::yuv10` importa piani P010 (4:2:0) e P210 (4:2:2)
**già decodificati**, con due stride e formati espliciti. La matrice lavora
direttamente sui dieci bit del segnale, con coefficienti BT.601, BT.709 o
BT.2020 a luminanza non costante e range pieno o limitato. L'uscita R'G'B'
può mantenere valori con segno e oltre il bianco nominale, oppure essere
limitata esplicitamente a 16 bit. La scelta del transfer (es. PQ o HLG)
viene conservata, ma qui non si applicano EOTF, conversione di gamut,
tone mapping o ricostruzione avanzata del croma. Non usare l'uscita
codificata come se fosse già lineare per il compositing.

Il compositing in luce lineare definito in [haiku-gpu](gpu-api.md) è un pass
separato. Queste basi non aggiungono decoder XAVC/ProRes RAW, accelerazione
nativa nelle app o una pipeline grading HDR completa.

```sh
cargo test --locked --release --manifest-path hgpu/Cargo.toml
cargo test --locked --release --manifest-path media-gpu/Cargo.toml
cargo run --locked --release --manifest-path media-gpu/Cargo.toml --example precision_4k
```

Il benchmark misura CPU e buffer già allocati, non playback, codec, latenza
dell'applicazione o prestazioni della GPU. Un'esecuzione di riferimento
sul runner x86-64 (3840×2160): circa 47,7 ms per source-over scalare e
16,8 ms tramite il blit SSE2, con parità degli output verificata separatamente.
Il confronto numerico della matrice YUV copre 24.576 triplette nei sei
profili: al massimo una unità nel riferimento arrotondato a 16 bit.

Specifiche: [layout video a 10 bit](https://learn.microsoft.com/en-us/windows/win32/medfound/10-bit-and-16-bit-yuv-video-formats),
[ITU-R BT.709](https://www.itu.int/rec/R-REC-BT.709).
