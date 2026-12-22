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
| Audio | WAV, AIFF, FLAC, MPEG audio, Ogg Vorbis / Ogg FLAC, AAC-LC | WAV, AIFF, FLAC; non encoder MP3/Opus/Vorbis |
| Video | H.264 (Baseline/Main/High 8 bit 4:2:0 progressivo), H.265 (Main 8 bit 4:2:0), VP9 (profilo 0), AV1 (8/10/12 bit, uscita a 8 bit 4:2:0), VP8, Motion JPEG/PNG, I420 a 8 bit, HKV | HKV; non H.264, HEVC, VP9, AV1 o ProRes |
| Contenitori | Ogg, AVI, MP4/MOV, Matroska/WebM, IVF, Y4M, MPEG-TS nei profili implementati | Remux supportato per più formati, con limiti per codec/contenitore. Remux non è transcodifica. |

Un file MP4 con MPEG-4 parte 2 può essere riconosciuto o rimultiplexato senza che
Prisma sappia decodificarne i fotogrammi o ricodificarlo. H.264 (progressivo, 8 bit 4:2:0), H.265 (Main 8 bit 4:2:0), AV1 e AAC-LC si decodificano,
confrontati con ffmpeg e dav1d; non si ricodificano. L'export HKV di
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

## Precisione da post-produzione e copertura verificata

Qui **32 bit** significa **32 bit float per canale**: una superficie RGBA32F
usa 16 byte/pixel e mantiene componenti RGB negative o sopra il bianco
nominale. Non è sinonimo di RGBA8 (32 bit totali per pixel) né di una
profondità dichiarata dal codec. **4:4:4** significa croma a piena
risoluzione; il quarto componente di **4:4:4:4** è l'alpha, che ha profondità
e interpretazione proprie.

| Percorso | Verificato | Non implica |
| --- | --- | --- |
| OpenEXR RGB(A) HALF/FLOAT | Lettura Rust di file single-part scanline non compressi, ZIPS e ZIP. Scrittura RGBA32F nelle tre modalità, con conversione verificata in entrambe le direzioni rispetto a FFmpeg. | EXR PIZ/DWA, tiled/deep, multilayer, header arbitrari o color management. |
| Planare YUVA | Superfici già decodificate, 4:2:0/4:2:2/4:4:4, campioni 8/10/12/14/16 bit in parole native, alpha indipendente a piena risoluzione. Matrice CPU, preserva headroom e transfer; niente arrotondamento a otto bit. | Decodifica, EOTF, chroma siting sofisticato o compatibilità con qualsiasi profilo hardware. |
| H.264 / H.265, ProRes 4444 | File sintetici decodificati da FFmpeg **fuori** da HaikuOS, rispettivamente planar 4:2:2 10 bit e YUVA 4:4:4 12 bit; ingestion e valori verificati nella libreria. FFV1 e MPEG-2 verificati allo stesso modo. | Codec installati su HaikuOS o validazione su una clip Sony XAVC. |
| RAW Bayer | Demosaic bilineare CPU di campioni già spacchettati per quattro pattern, con livelli di nero/bianco per fase, uscita RGB float in primarie camera senza clipping. | Apertura di DNG, ARW, CR3, NEF, BRAW, ProRes RAW o R3D. Neppure white balance o una pipeline RAW di produzione. |
| Compositing | Source-over RGBA32F lineare associato in Rust scalare e shader compute TGSI; QEMU virtio-vga-gl/Mesa llvmpipe verifica 67 pixel, incluse componenti negative e sopra 1, con CPU come riferimento. | Accelerazione nativa fisica, prova multi-GPU, benchmark, decode hardware o pass già collegato alle app. |

Riferimenti controllati: in [Blender imbuf/OpenEXR](https://github.com/blender/blender/blob/main/source/blender/imbuf/intern/openexr/openexr_api.cpp)
HALF e FLOAT sono scelte distinte; il [color management](https://github.com/blender/blender/blob/main/source/blender/imbuf/intern/colormanagement.cc)
separa ingest, scena lineare e trasformazione di visione tramite OCIO.
In FFmpeg, [pixdesc](https://github.com/FFmpeg/FFmpeg/blob/master/libavutil/pixdesc.c)
descrive separatamente profondità, piano, ordine ed alpha;
[proresdec](https://github.com/FFmpeg/FFmpeg/blob/master/libavcodec/proresdec.c)
separa le varianti con alpha; [hwcontext](https://github.com/FFmpeg/FFmpeg/blob/master/libavutil/hwcontext.h)
separa dispositivi, pool, mapping e copie. Il reader usa il
[layout OpenEXR](https://openexr.com/en/latest/OpenEXRFileLayout.html), senza
importare codice dai progetti di riferimento.

Per fare il passo successivo nei workflow creativi:

1. Prima clip reale **Sony FX6 XAVC-I / H.264 4:2:2 10 bit**, con seek,
   side data, timeline e confronto colorimetrico con riferimento. Sul ramo
   foto: DNG non compresso, metadati camera e demosaic; su EXR:
   chromaticities, formati multistrato e altre compressioni. Tenere il decoder in un servizio sandboxato in userland.
2. Descrivere i backend di decode/encode per **codec, profilo, formato
   pixel, alpha, profondità e dimensione**. Usare l'engine video solo per
   capacità provate. Usare compute GPU per conversione, scale, grade,
   denoise e compositing quando conviene; fallback CPU senza abbassare
   silenziosamente la precisione. Misurare l'intera tratta incluse copie e
   sincronizzazione, e tenere gruppi di pass sul dispositivo che possiede
   già le superfici. Nessuna somma virtuale delle VRAM.
3. Per HDR e VFX: transfer e primarie espliciti, gestione ACES/OCIO o
   equivalenti validati, alpha dichiarato, attach/import di superfici e
   regolazione budget memoria. Esporre decode/compute senza assumerli
   automaticamente compatibili: separati da demux, audio e sincronizzazione.
4. Per codec e RAW proprietari, inventario separato per piattaforma e
   licenze prima della distribuzione. Un eventuale adattatore del
   [Blackmagic RAW SDK](https://www.blackmagicdesign.com/event/blackmagicrawinstaller)
   non renderebbe il binario vendor un decoder Rust o universalmente
   portabile. ProRes 4444 e ProRes RAW sono percorsi distinti. Priorità
   a FATE/confronti su vecchi MPEG, DV e archivi AVI più una matrice per
   AV1/VP9 e codec mezzanine, con decode/encode/remux disgiunti.

Riproduzione su host Linux, con FFmpeg che espone libx264/libx265 e i
codec di test. Non aggiunge FFmpeg come dipendenza di HaikuOS:

```sh
bash media-gpu/scripts/test-reference.sh
KERNEL_FEATURES=virgl-resize-test bash x86/scripts/build.sh
bash x86/scripts/test-virgl-resize.sh
```


### Compressione lossless OpenEXR

`Compression::Zips` lavora per riga, `Zip` per blocchi fino a 16 righe.
Entrambe riusano lo zlib di Prisma; i blocchi restano grezzi quando
comprimerli non conviene. `Effort::SmallestOfThree` confronta in modo
deterministico tre livelli per blocco, senza cambiare un solo bit di
colore o alpha; non garantisce il minimo matematico. Il riferimento
del filtro è [OpenEXR ZIP](https://github.com/AcademySoftwareFoundation/openexr/blob/main/src/lib/OpenEXRCore/internal_zip.c).
In lettura si controllano la lunghezza esatta attesa e l'Adler-32; la
chiamata restituisce errore su dati corrotti e l'output va scartato.
La compressione è CPU. Il compositing GPU è una fase separata.

Per distinguere miglioramenti futuri: archivi e master lossless devono
conservare i dati; per l'export lossy si può spendere più tempo per ottenere
miglior qualità a pari bitrate o un file più piccolo a pari qualità.
Denoise/deblocking/super-resolution sono pass di restauro opzionali: non
sono decodifica fedele e non ricostruiscono con certezza i dati perduti.

`haiku_media` riespone `rgba32` e `rgba32_hybrid` per far elaborare
superfici premoltiplicate già in luce lineare senza passare per 8 bit.
L'entry point ibrido è condiviso col servizio grafico interno x86,
non ancora un'ABI userland: su host e nelle app senza backend, il
percorso resta CPU. Dettagli e limiti in [API grafica](gpu-api.md).
