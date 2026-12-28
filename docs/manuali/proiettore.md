# Proiettore — guardare, registrare e tagliare filmati

Proiettore è il lettore video di HaikuOS, pensato come QuickTime Player: finestra nera,
comandi sospesi che compaiono muovendo il mouse, taglio con le maniglie gialle e
registrazione dello schermo. Ogni filmato (`.mkv`, `.webm`, `.mp4`, `.avi`, `.ogv`, `.ts`…)
si apre qui; la musica resta in Musica.

## Guardare

La finestra non ha barra del titolo: l'immagine riempie tutto. Muovendo il mouse compaiono, sospesi sull'immagine, i semafori con il nome del file in alto e i comandi in basso; mentre il filmato gioca e il mouse sta fermo spariscono insieme (restano visibili in pausa e durante il taglio).

- **Spazio**: gioca e ferma. **← / →**: salta di 5 secondi. **Maiusc ← / →** oppure **, / .**:
  un fotogramma alla volta (esatto). **↑ / ↓**: volume. **M**: muto. **J / K / L**: indietro
  10 s, ferma, avanti 10 s. **Inizio / Fine**: primo e ultimo fotogramma.
- **Velocità**: la pillola «1×» passa da 0,25× a 4×. L'audio è l'orologio: se il computer è
  lento, Proiettore salta fotogrammi invece di andare fuori sincrono.
- **Sottotitoli**: se accanto al filmato c'è un `.srt` con lo stesso nome, si carica da solo;
  il tasto CC (Cmd L) li accende e li spegne.
- **Vista** (Cmd 1 e voci del menu): adatta, riempi, dimensione reale. **Cmd I**: informazioni
  (formato, durata, immagine, codec, fotogrammi mostrati e saltati).

## Tagliare e montare (senza perdere qualità)

1. **Cmd T** (o le forbici): compaiono le maniglie gialle sulla barra. Trascinale e premi **Taglia**.
2. Menu **Modifica**: dividi, elimina pezzo, sposta, ruota, specchia, **Annulla / Ripeti** (Cmd Z, Maiusc Cmd Z),
   aggiungi un altro filmato in coda. Il file originale non si tocca: le modifiche stanno in una lista
   che si può salvare e riprendere.
3. **Esporta** (Cmd E, o il tasto di condivisione):
   - **Originale**: copia i pacchetti senza ricodificare. Niente perdita, è istantaneo, e funziona
     **anche con i codec che Proiettore non sa guardare** (per esempio MPEG-4 parte 2, cioè DivX/Xvid). Il taglio parte
     dal fotogramma chiave precedente.
   - **1080p, 720p, 480p**: ricodifica in HKV dentro MKV, audio FLAC.
   - **FLAC, WAV**: solo audio.
   Il file nuovo si chiama «Nome (montato).ext», accanto all'originale.

## Registrare lo schermo

Dal benvenuto («Registra lo schermo»), da Cattura o dal menu File. Si registra a 10 fotogrammi al secondo,
al massimo 1280 pixel di larghezza, con un anello visibile a ogni click. La codifica è fatta mentre si
registra; si ferma da sé a 256 MiB. Alla fine il filmato `Registrazione schermo <data>.mkv` compare sul
desktop e si apre in Proiettore.

## Codec

| | Si guarda | Solo copia/taglio/unione |
|---|---|---|
| Video | **H.264** (Baseline/Main/High, 8 bit 4:2:0, CAVLC e CABAC, B-frame), **H.265/HEVC** (Main 8 bit 4:2:0), **VP9** (profilo 0, 8 bit 4:2:0), **AV1** (8, 10 e 12 bit, tutti i profili), VP8, HKV, MJPEG, PNG, I420 grezzo | MPEG-4 parte 2 (DivX/Xvid), MPEG-2, Theora e ogni altro |
| Audio | **AAC-LC** (fino a 7.1), **Apple Lossless**, **Opus** (mono/stereo), MP3, MP2, Vorbis, FLAC, PCM | AC-3 e ogni altro |
| Contenitori | MKV/WebM, MP4, AVI, Ogg, TS, IVF, Y4M | — |

## Strumenti MCP

`proiettore_open`, `_info`, `_timeline`, `_edit`, `_save_edit`, `_load_edit`, `_export`, `_presets`,
`_frame`, `_codecs` (server `suite-mcp`).

## Cosa manca

- **I codec più vecchi** (MPEG-4 parte 2, MPEG-2, Theora, AC-3): si ispezionano e si tagliano senza perdite, ma non
  si guardano o ascoltano. È la differenza più grande rispetto a VLC.
- **HDR**: l'AV1 a 10 bit si guarda, ma i colori PQ e HLG appaiono smorti perché manca la mappatura dei toni.
- **H.265 e VP9 a 10 bit (HDR), 4:2:2/4:4:4 e le estensioni RExt/SCC di H.265**: si riconoscono e si tagliano, non si guardano.
- **H.264 interlacciato (PAFF/MBAFF), 10 bit, 4:2:2/4:4:4, FMO**, e **AAC con SBR/PS** (HE-AAC: si sente il
  nucleo a bassa frequenza di campionamento): non coperti.

I codec non stanno in Proiettore: sono nel **registro dei codec di sistema** (`prisma::codec`). Un decoder
nuovo si aggiunge lì e Proiettore, Musica, Moviola e le altre app lo usano subito, senza aggiornamenti.
- **Microfono e fotocamera**: il registratore li accetta, ma la scrivania non li collega ancora.
- Riproduzione all'indietro, schermo intero, registrazione di una sola finestra con audio di sistema.
- **Nel sistema avviabile** (`desk/`) c'è il player, su x86-64: vedi sotto. Taglio, modifica, registrazione, velocità e
  sottotitoli stanno per ora solo nella scrivania di anteprima (`creative-desk/`).

## Nel sistema avviabile

- Un filmato (MP4, M4V, MOV, MKV, WebM, AVI, TS, OGV, IVF, Y4M) si apre da File o dalla ricerca. La prima volta Proiettore
  chiede di poter suonare; con «Non consentire» il film si vede muto.
- Si guarda da dov'è, anche su una chiavetta, e lungo quanto si vuole: il file si legge a pezzi, senza copiarlo. AVI, TS,
  OGV, IVF e Y4M invece si leggono interi, quindi solo se stanno in memoria.
- La finestra ha le proporzioni del video e nessuna barra del titolo: semafori, nome e tasti compaiono muovendo il
  puntatore, e se ne vanno dopo due secondi. Si sposta tirandola dall'alto.
- Spazio: pausa. ← →: cinque secondi. Ctrl ← →: filmato prima o dopo, fra quelli aperti. ↑ ↓: volume. M: muto. F o doppio
  clic: schermo intero, Esc per uscirne. In pausa, il punto va avanti di un fotogramma.
- Se parte la Musica il film si ferma, e viceversa.
- I filmati in `Movies`, nella casa di chi entra, stanno in Filmati.

L'app è `apps/proiettore`, isolata dal kernel: un file fatto male ferma al più lei. Decodifica con `prisma::film`.
Prova: `x86/scripts/test-proiettore.sh` (QEMU: immagine e suono insieme, pausa, salto), `desk/tests/proiettore.rs`.

Logica della versione completa: `suite/src/proiettore`. Finestra: `creative-desk/src/apps/proiettore.rs`.
Test: `cd suite && cargo test proiettore`; `cd creative-desk && cargo test --test proiettore`.
