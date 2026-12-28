# App media e lettura

> Le app e i flussi creativi qui descritti si provano in `creative-desk/`
> sull'host. Non fanno parte del desktop dell'immagine x86 standard.
> Vedi [Integrazione](integration-main.md).

> Piano e prototipo host. Ogni misura non provata è segnata **da verificare**.
> Base: [base-programs.md](base-programs.md) (regola: un processo, una superficie), [resource-microkernels.md](resource-microkernels.md) (audio, GPU, storage).

## Regola comune

- Nessun accesso diretto all'hardware: audio, grafica e file passano dai microkernel con quota.
- Ogni app regge il rifiuto di una quota (`Denied`) senza bloccarsi.
- Prima la logica pura (testabile sull'host), poi la superficie.

## Elenco

| # | App | Scopo | Microkernel | Formati | Sul GBA | Stato |
|---|---|---|---|---|---|---|
| 1 | Scacchi | Partita locale, mosse legali, matto e stallo | nessuno (logica pura), superficie | n/a | Sì: 8×8 su una superficie, mosse con keypad (**da verificare** lo spazio in RAM) | Prototipo: `sim/src/chess.rs`. App completa: `games/chess` ([chess.md](chess.md)) |
| 2 | Ebook (testo) | Lettura paginata di testo semplice | storage (lettura), superficie | TXT, UTF-8 | Sì per TXT corto; file grandi no (**da verificare**: 8 KB nello store) | Prototipo: `sim/src/ebook.rs` |
| 3 | Lettore audio | Riproduzione di PCM grezzo | audio (mixer, canale), storage | PCM i16 mono (WAV senza compressione) | Forse: solo campioni brevi in SRAM/ROM (**da verificare**) | Logica: `gba/src/apps/player_audio.rs` (test host); prototipo `sim/src/player.rs` |
| 3b | Meteo | Previsioni 3 giorni con cache offline | rete (da fare), storage | dati già decodificati | Sì: poche decine di byte | Logica e cache: `gba/src/apps/meteo.rs` (test host). Rete: **da fare** (nessuno stack di rete) |
| 4 | Libreria musicale | Elenco e riproduzione di brani | audio, storage | come 3 | Solo lista | Da fare, dopo 3 |
| 5 | Visualizzatore immagini | Mostra immagini | GPU/video, storage | 15 bit grezzo; PNG/JPG da fare | Sì per 15 bit piccoli (vedi `docs/base-programs.md`) | Da fare |
| 6 | Lettore foto e documenti | Anteprime di foto e documenti | GPU/video, storage | come 5, più PDF | Solo anteprime piccole | Da fare |
| 7 | Libreria fotografica | Indice e miniature delle foto | storage, GPU/video | come 5 | No (miniature e indice troppo grandi) | Da fare |
| 8 | Lettore video | Riproduzione video | GPU/video, audio, storage | da definire | **No** | Logica linea temporale: `gba/src/apps/player_video.rs` (test host). Decoder da fare, solo ARM64/x86 |
| 9 | Memo vocali | Registrazione e riproduzione | audio (ingresso e uscita), storage | PCM | **No** (microfono assente sul GBA: **da verificare**) | Da fare |

## Prototipi (sull'host)

1. **Scacchi** (`sim/src/chess.rs`): mosse pseudo-legali e legali, scacco, matto, stallo, promozione automatica a donna. Arrocco ed en passant **da fare** nel prototipo; l'app completa con tutte le regole è `games/chess` ([chess.md](chess.md)). Test perft: 400, 8902, 197 281 alla profondità 2, 3, 4 (`sim/tests/media.rs`).
2. **Ebook** (`sim/src/ebook.rs`): a capo per parola, parole lunghe spezzate, pagine, avanti e indietro. Conta i caratteri, così gli accenti pesano uno.
3. **Lettore audio** (`sim/src/player.rs`): carica PCM nel canale del mixer a blocchi, in pausa non accoda. Mixer con `free()` aggiunto in `sim/src/audio.rs`.

Test: `cd sim && cargo test --test media` (15 test, tutti passati; circa 35 s in debug per il perft a profondità 4).

## Scelte

- **Scacchi:** niente arrocco ed en passant nel prototipo per tenerlo corto. Promozione sempre a donna. Su hardware la logica va portata a `no_std` + array fisso (oggi usa `Vec`).
- **Ebook:** solo testo semplice. Niente EPUB (zip e XML sono troppo grandi per il GBA). EPUB su ARM64/x86 **da verificare**.
- **Audio:** niente decodifica (mp3, ogg, flac). Il decodificatore è un passo successivo, da scegliere fuori dal GBA. Canali del mixer: massimo 4, come da `resource-microkernels.md`.

## Da verificare

- Quanta RAM serve per una partita di scacchi con storico mosse sul GBA.
- Dimensione massima di un file ebook nello store (oggi 8 KB totali).
- Latenza del mixer: 64 campioni per canale bastano per non avere scatti? (`docs/resource-microkernels.md`).
- Registrazione vocale sul GBA: microfono assente, quindi memo vocali solo su ARM64/x86.

## Prossimi passi

1. Superficie per scacchi e ebook (disegno su buffer, senza logica nuova).
2. Decodifica WAV nel lettore audio.
3. Libreria musicale come elenco di file WAV.

## Kairos (libreria fotografica)

**Unita in Foto (20/12/2026): l'app è una sola**, `desk/src/apps/photos.rs`; la finestra Kairos di `creative-desk/` non c'è più. Resta il motore, logica pura in `suite/src/kairos/` (test sull'host) e i suoi strumenti MCP. Manuale: [manuali/kairos.md](manuali/kairos.md).

- **Viste:** Libreria per anni, mesi, giorni e tutte; Ricordi (film con Ken Burns e musica); Persone e animali (nomi a mano, niente riconoscimento dei volti); Luoghi su mappa dai GPS EXIF; Preferite, Recenti, Video, Importazioni, Nascoste, Eliminate di recente (30 giorni, ripristino); album, album smart con regole, Condivisi (segnaposto).
- **Visore:** zoom e spostamento, striscia di miniature, pannello info (EXIF e istogramma), ritocchi rapidi (esposizione, saturazione, calore, rotazione, ritaglio, 11 filtri, auto), stelle, parole chiave, didascalie, "Modifica in Lumen".
- **Importa, esporta, presentazione** con tre transizioni. Annulla (Cmd Z) per eliminazione e nascondi.
- **Dati:** `/Sistema/kairos.libreria`, testo `kairos 2` (`Library::to_text`/`from_text`); le modifiche sono non distruttive.
- **MCP:** 18 strumenti `kairos_*` in `suite/src/kairos/tools.rs` (con `kairos_memory_style`).
- **Importa** per cartelle, a passi con la barra d'avanzamento; **filtri** = i preset di Lumen; **Esporta** con nome e cartella; ogni ricordo ha transizione (Ken Burns, Dissolvenza, Scorrimento, Zoom) e musica.
- **Schermo piccolo:** a 480×272 la barra laterale diventa un menu a comparsa.
- **Da fare:** riconoscimento dei volti, condivisione vera, decodifica video, mappa oltre l'Italia (dizionario di 40 luoghi).

## Lumen (sviluppo fotografico)

Sviluppo non distruttivo sul modello di Aperture e Lightroom. Manuale:
[manuali/lumen.md](manuali/lumen.md).

- **Dove:**
  - logica (ricetta, versioni, cronologia, istantanee, preset, esportazione, strumenti MCP
    `lumen_*`) in `suite/src/lumen/`;
  - finestra in `desk/src/apps/lumen.rs`;
  - operazioni d'immagine in `prisma/src/image/ops.rs`.
- **Documento:** un file di testo nascosto accanto alla foto, `.<nome>.lumen`. Contiene le
  versioni (copie virtuali); ognuna ha fino a 60 passi di cronologia, la posizione e le
  istantanee. L'originale non si scrive mai.
- **Regolazioni:**
  - base (esposizione, contrasto, luci, ombre, bianchi, neri, brillantezza);
  - presenza (chiarezza, vividezza, saturazione);
  - bilanciamento del bianco con contagocce;
  - curve RGB e per canale;
  - miscelatore HSL a 8 tinte e viraggio diviso;
  - nitidezza, riduzione del rumore (luminanza e colore), vignettatura, grana;
  - correzioni dell'obiettivo (distorsione, vignettatura);
  - ritocchi locali (scheda Ritocca): maschere radiali, lineari e a pennello con sei
    regolazioni ciascuna; correttivo «ripara» e «clona» a punti;
  - bianco e nero con filtri;
  - ritaglio con proporzioni, raddrizzamento, rotazioni e riflessi.
- **Preset:** 14 preset (colore, pellicola, bianco e nero), con anteprime vive.
- **Viste:** libreria a griglia, lente con pellicola, confronto prima/dopo a tendina o affiancato.
- **Esporta:** nome e cartella modificabili, oppure tutte le foto modificate in serie.
- **Ispettore:** istogramma RGB dal vivo.
- **Anteprima e esportazione:** la lente sviluppa una riduzione alla misura della finestra.
  La geometria e lo sviluppo sono in cache separate, così uno slider non ricalcola il
  ritaglio. L'esportazione funziona così:
  1. applica la geometria all'originale;
  2. riduce al lato lungo scelto con Lanczos3;
  3. sviluppa;
  4. aggiunge, se richiesta, la nitidezza per lo schermo;
  5. codifica in JPEG o PNG con prisma.
- **Schermi piccoli:** sotto 760×420 punti spariscono la barra laterale e la pellicola,
  e l'ispettore si stringe. Provato a 480×272.
- **Test:**
  - `cd suite && cargo test lumen`: ricetta, documento, sviluppo, esportazione, strumenti MCP;
  - `cd prisma && cargo test ops`: le nuove operazioni;
  - `cd desk && cargo test --test lumen`: tastiera, mouse, documento, esportazione, viste
    compatte.
- **Anteprime:** `cd desk && cargo run --release --example preview 1280 800 <cartella> lumen`.
  Scene: `lumen-libreria`, `-regola`, `-colore`, `-curva`, `-confronto`, `-preset`,
  `-ritaglio`, `-esporta`, `-vuota`, `-scuro`, `-ritocca`, `-pennello`, `-affiancata`, `-obiettivo`.
- **Manca:** maschere automatiche (cielo, soggetto), RAW, zoom 1:1, selezione multipla, preset personali.

## Musica (libreria e lettore, sulla scrivania)

Musica unisce una libreria come quella di Apple Music e un lettore come VLC. Sostituisce i
punti 4 e 8 della tabella sulla scrivania (ARM64/x86); non gira sul GBA.
Manuale: [manuali/musica.md](manuali/musica.md).

Sulla scrivania di oggi Musica è il programma isolato `apps/musica`: cosa fa e cosa manca è in [musica.md](musica.md).
Quanto segue descrive la versione interna (`desk/src/apps/music.rs`), usata solo dove le app isolate non ci sono.

- **Logica** `suite/src/musica/` (`no_std` + `alloc`, test sull'host):
  - `mod.rs`: brani letti da probe, tag e contenitore, libreria con album, artisti,
    generi, compositori, recenti e più ascoltati. Ha le playlist e le playlist smart
    (regole, ordine, limite) e salva su file di testo (`musica 1`). Contiene anche la coda
    con casuale reversibile e ripeti, le opzioni (EQ, dissolvenza, Sound Check, velocità,
    A-B, timer), il lettore SRT e LRC (testi sincronizzati) e la conversione. I brani hanno
    numero di traccia e di disco (album in più dischi).
  - `engine.rs`: motore di ascolto, a flusso con `prisma::audio::Stream`. Ricampiona
    all'uscita e fa la dissolvenza incrociata a potenza costante. Passa al brano dopo
    senza pause, campione per campione. Applica l'EQ a 10 bande e il time-stretch
    (`prisma::audio::dsp`) e calcola la loudness per Sound Check (−16 LUFS). Tiene un anello
    di campioni per il visualizzatore (Goertzel su bande logaritmiche). Per i filmati
    estrae l'audio dal contenitore. Sintetizza anche i brani d'esempio con
    `prisma::audio::synth`.
  - `tools.rs`: 18 strumenti MCP:
    - libreria e file: `musica_open`, `musica_save`, `musica_import`, `musica_list`,
      `musica_search`, `musica_edit`, `musica_info`;
    - ascolto: `musica_play`, `musica_control`, `musica_queue`, `musica_options`,
      `musica_eq`, `musica_status`;
    - playlist: `musica_playlist`, `musica_smart`;
    - utilità: `musica_convert`, `musica_subtitles`, `musica_loudness`.
- **Vista** `desk/src/apps/music.rs`:
  - barra laterale, griglia degli album con le copertine vere dei tag (o generate),
    elenchi, In riproduzione con visualizzatore, Prossimi modificabile, testo e
    sottotitoli;
  - lettore video con i comandi a scomparsa, mini player e i fogli equalizzatore,
    opzioni, converti e playlist smart;
  - a 480×272 la barra laterale diventa una fila di pulsanti.
- **A/V**: l'immagine segue la posizione dell'audio. Se l'audio finisce prima, segue
  l'orologio.
- **Uscita**: la stessa di Diapason (`suite::audio::Sink`). Il motore riempie 250 ms in
  anticipo; la posizione mostrata toglie la latenza dell'uscita.
- **Anteprime**: `cargo run --release --example preview 1280 800 <dir> musica` (anche
  `480 272`). Le scene sono `musica-<vista>`.
- **Test**:
  - `cd suite && cargo test musica` (logica, motore, strumenti);
  - `cd desk && cargo test music` (un MP3 vero suona, il video avanza, la FLAC viene
    creata).
- **Manca**: video H.265 e VP9 a 10 bit, modifica delle
  copertine. Suono reale in QEMU **da verificare**.

## Diapason (studio musicale)

Studio alla GarageBand per la scrivania. Manuale: [manuali/diapason.md](manuali/diapason.md).

- **Logica** in `suite/src/diapason/` (nessuna interfaccia):
  - `mod.rs`: modello del brano (tracce, regioni MIDI, audio e batterista, marcatori, automazione, effetti, master) e formato testo `.diapason` (`diapason 2`; i vecchi file `bpm N` si leggono ancora).
  - `sound.rs`: libreria di 30 suoni in 8 categorie e motore unico per l'ascolto in tempo reale e per il mixdown. Usa `prisma::audio::{synth, mix, dsp}`: mandate a riverbero ed eco, EQ, compressore, Amp Designer, limitatore sul master, metronomo e conteggio.
  - `gen.rs`: 6 batteristi (pad XY, pezzi, rullate, swing), 60 loop generati (6 generi × 7 strumenti, adattati a tempo e tonalità) e 7 modelli di progetto.
  - `tools.rs`: 23 strumenti MCP `diapason_*`, che coprono tutto quello che fa l'utente.
  - `plugin.rs`: plugin nativi (23: effetti, pedali, MIDI, campionatore), catene, formato `.dpreset`.
  - `studio.rs`: accordi, Session Player, sequencer a passi, campionatori, gruppi, Live Loops, assistente di mastering, suoneria; altri 14 strumenti MCP in `tools.rs`.
  - Suoni: `prisma/src/audio/phys.rs` (modelli fisici, pianoforte e batterie generate), `sf2.rs`, `sfz.rs`, `tune.rs` (intonazione, tempo, loop).
- **Interfaccia** in `desk/src/apps/diapason.rs`: scelta del progetto, tracce e regioni colorate (MIDI verde, audio blu, batterista giallo), righello con ciclo e testina, display LCD, libreria, browser dei loop, piano roll, editor della forma d'onda, Smart Drummer, Smart Controls (EQ con curva, effetti), tastiera e tastiera musicale, automazione, master, marcatori, mixer, esportazione in WAV, FLAC o AIFF. Funziona da 480×272.
- **Suono**: `render_song(&Song) -> Pcm` offline a 44,1 kHz. I test controllano che non sia muto, che non saturi e che sia deterministico. Il tempo reale va verso `desk/src/audio.rs` circa 1/8 s avanti.
- **Test**: `cd suite && cargo test diapason`. Anteprime: `cd desk && cargo run --release --example preview 1280 800 /tmp diapason-<vista>`, con vista = chooser, tracks, library, loops, editor, drummer, audio, smart, eq, fx, mixer, keys, automation, master, export newtrack, plugins, manager, live, session, steps, score, chords o mastering.
- **Limiti**: niente ingresso microfono (le tracce audio usano i loop) e niente MIDI esterno. Il desk non manda il rilascio dei tasti, quindi le note suonate dalla tastiera durano 400 ms.

## Proiettore

Lettore video e registratore dello schermo alla maniera di QuickTime Player
(`creative-desk/src/apps/proiettore.rs`, logica in `suite/src/proiettore/`). Manuale:
[manuali/proiettore.md](manuali/proiettore.md).

| Parte | File | Cosa fa |
|---|---|---|
| Info | `info.rs` | `inspect`, tabella codec (si guarda / solo copia) |
| Lettore | `player.rs` | orologio sull'audio, salto fotogrammi, passo esatto, velocità, sottotitoli |
| Modifiche | `edit.rs` | lista non distruttiva: taglia, dividi, sposta, ruota, specchia, annulla/ripeti |
| Esporta | `export.rs` | «Originale» senza ricodifica (anche H.264/AAC), 1080p/720p/480p HKV+FLAC, FLAC, WAV |
| Registra | `record.rs` | schermo/fotocamera/audio → MKV (HKV+FLAC) al volo, anelli dei click |
| MCP | `tools.rs` | 10 strumenti `proiettore_*` |

Decoder di sistema (`prisma::codec`): H.264, H.265 (Main 8 bit), VP9 (profilo 0, 8 bit), AV1 (8, 10 e 12 bit) AAC-LC e Apple Lossless si guardano/ascoltano; limiti: HDR senza mappatura dei toni; Opus mono/stereo, H.265 solo 8 bit 4:2:0 (tile provate solo con filmati fatti da un generatore nostro); microfono e fotocamera non collegati nella scrivania.

## Moviola

> La Moviola nuova, in tre modalità, è un programma a sé fuori dal kernel: [moviola.md](moviola.md). Qui c'è il motore di prima, che resta a
> `creative-desk` e agli agenti.

Montaggio video alla maniera di iMovie, nella vecchia scrivania creativa (`creative-desk/src/apps/moviola.rs`) e per
gli agenti (MCP). Il modello sta in `suite/src/moviola/` e lo usano tutti e due, così
finestra, server MCP ed esportazione danno lo stesso fotogramma. Manuale:
[manuali/moviola.md](manuali/moviola.md).

| Parte | File | Cosa fa |
|---|---|---|
| Modello | `suite/src/moviola/mod.rs` | trama magnetica, elementi collegati a una clip (titoli, video, suoni), musica con abbassamento, annulla/ripeti, testo `.moviola 2` (legge anche il formato vecchio) |
| Disegno | `render.rs` | `frame(p, t, w, h)` esatto al millisecondo: velocità, al contrario, fermo immagine, Ken Burns, colore e filtri (`prisma::image::ops`), 7 transizioni centrate sul taglio, 6 modi dei video collegati (anche chiave verde/blu), 10 stili di titolo; `audio(p)` è il mixer (dissolvenze, abbassamento, limitatore morbido) |
| Generati | `gen.rs`, `font.rs` | clip e sfondi, 8 effetti sonori, 4 musiche, segnaposto delle inquadrature; carattere a tratti per i titoli (no_std, senza file) |
| Trailer | `trailer.rs` | 6 modelli (cartelli animati, inquadrature, musica), schema a 5 campi |
| Esportazione | `export.rs` | video HKV (`prisma::video::HkvEncoder`) in MKV o MP4, audio FLAC o PCM, a passi (barra d'avanzamento); test di andata e ritorno con `demux` |
| Pro | `pro.rs`, `grade.rs`, `mixer.rs` | fotogrammi chiave con curve, marcatori, catalogo dei media, codice di tempo, ripple/roll/slip/slide, montaggio a tre e quattro punti, clip composte, multicamera, tracce (blocco, muto, solo); nodi colore (ruote, curva, qualificatore HSL, LUT `.cube` 3D) e strumenti di misura; mixer a bus con EQ, compressore, gate, LUFS (`prisma::audio::dsp`); testo `moviola 3` |
| Pro sulla scrivania | `creative-desk/src/apps/moviola/pro.rs` | modalità Pro scura con le pagine Media, Montaggio, Colore, Audio, Esporta (coda di lavori) |
| MCP | `tools.rs` | 36 strumenti `moviola_*` |

Scelte:

- **Una sola fonte del fotogramma.** La finestra passa i suoi media con il tratto `Media`
  (filmati finti della scrivania, foto di Kairos, brani di Diapason); il server MCP usa
  `Library`, che legge i file veri con prisma.
- **Elementi collegati per id di clip, non per tempo.** Se la trama si sposta, titoli e
  suoni la seguono. Nel file si scrive l'indice della clip, che è leggibile.
- **Annulla a istantanee di testo.** È corto e sicuro; un progetto pesa pochi KB.

Da verificare: velocità d'esportazione a 720p e 1080p sul ferro.

## Biblioteca (scrivania)

Lettore di libri come Libri del Mac: `desk/src/apps/biblioteca.rs` (finestra) e
`suite/src/biblioteca/` (documento, formati, MCP). Manuale: [biblioteca.md](manuali/biblioteca.md).

- **Formati.** `doc.rs`: Markdown → blocchi (titoli con ancore, elenchi, tabelle, codice,
  citazioni, immagini). `epub.rs`: zip, OPF, spina, indice nav/NCX, copertina, XHTML →
  blocchi. `pdf.rs`: oggetti anche in /ObjStm, ToUnicode, testo per pagina, titoli dal corpo.
  Decompressione e immagini da prisma.
- **Posizioni.** Un numero di carattere globale (`Doc::at`): segnalibri, sottolineature e
  avanzamento non dipendono dall'impaginazione, che si rifà a ogni cambio di corpo o finestra.
- **Raccolte.** Manuali di HaikuOS (tutti i `docs/manuali/*.md` con `include_str!`; un test
  verifica che l'elenco sia completo), Libri, PDF, Da leggere, Finiti e quelle dell'utente.
- **Lettura.** Due pagine affiancate oltre 860 punti, pagina scorsa o arricciata, 7 temi,
  2 caratteri, 7 corpi, 3 spaziature, indice, segnalibri, sottolineature in 5 colori con nota,
  ricerca, tempo che resta. Funziona fino a 480×272.
- **Stato.** `Shelf::to_text`/`from_text`, salvato in `~/.biblioteca`.
- **MCP.** 12 strumenti `biblioteca_*` (elenco nel manuale).
- **Esempi.** `demo/pinocchio.epub` e `demo/cantico.pdf`, incorporati.
- **Scene.** `cargo run --release --example preview -- 1280 800 DIR biblioteca`.

Limiti: niente caratteri con grazie né corsivo vero (inclinato a mano), PDF solo testo.
