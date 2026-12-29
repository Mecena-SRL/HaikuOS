# Audio: motore e driver

> Ordine di Ivan (22/12/2026): lo stesso lavoro delle GPU per il suono. Schede interne ed esterne, MIDI, ogni formato e frequenza, più canali, ingressi e uscite, sintetizzatori, la latenza più bassa possibile. Tutte le famiglie di schede, con fonti e licenze: [audio-famiglie.md](audio-famiglie.md).

## 1. Chi fa che cosa

| Pezzo | Dove | Ruolo |
|---|---|---|
| Contratto | `haudio/src/hal.rs` | `Card`: una scheda è un gruppo di porte; una porta aperta è un anello di fotogrammi e una posizione che cresce. Uguale per tutte. |
| Motore | `haudio/src/engine.rs` | Mescola, instrada, ricampiona, tiene il passo di ogni scheda, fa rispettare le quote. |
| Formati | `haudio/src/fmt.rs` | 8, 16, 24 e 32 bit, 32 e 64 in virgola mobile. |
| Ricampionamento | `haudio/src/rate.rs` | Da ogni frequenza a ogni frequenza. |
| Tubo | `haudio/src/pipe.rs` | Memoria condivisa tra chi suona e il motore, senza lucchetti. |
| Intel HDA | `haudio/src/hda.rs` | Le schede integrate dei PC dal 2004 e l'audio delle schede video: legge lo schema del codec e ne ricava porte e strade. |
| Portatili Intel dal 2018 | `haudio/src/{sof,ipc3,nhlt}.rs`, `firmware/sof` | Il processore audio dentro il controller HDA, dall'8ª generazione ai Core Ultra: lo accende, gli dà il firmware di Intel e ne prende i microfoni del coperchio (§5). |
| SoundWire | `haudio/src/{sdw,sdca}.rs` | Il bus a due fili che in molti di quei portatili porta altoparlanti, cuffie e microfoni: `sdw.rs` è il bus, `sdca.rs` i chip Realtek che ci stanno attaccati (§5). |
| Portatili AMD dal 2020 | `haudio/src/acp.rs` | I microfoni del coperchio dei Ryzen dal 4000 in poi: li raccoglie un dispositivo a parte, senza firmware (§5). |
| Mac prima del T2 | `Mac` in `haudio/src/hda.rs` | I codec Cirrus CS4206 e CS4208 (2009-2017): amplificatori accesi a parte, microfoni digitali ([audio-mac.md](audio-mac.md)). |
| AC97 | `haudio/src/ac97.rs` | PC dal 1999 al 2005 e macchine virtuali. |
| virtio-sound | `haudio/src/virtio.rs` | Macchine virtuali, su PCI o su indirizzi fissi (ARM): fino a 384 kHz e 32 bit. |
| USB Audio | `haudio/src/usb.rs`, `uac/` | Cuffie, DAC, microfoni e interfacce da studio, USB Audio 1 e 2. Non sa niente del controller: `usb::Host` è il tratto da realizzare. |
| Mac col T2 | `haudio/src/{t2,bce,speaker}.rs` | Altoparlanti, cuffie e microfoni dei MacBook dal 2018 al 2020, con un filtro per i sei altoparlanti del 16": [audio-t2.md](audio-t2.md). |
| USB nel kernel | `x86/kernel/src/usbsnd.rs` | Lo stesso tratto sui controller xHCI, con un anello di eventi tutto suo da leggere nell'interrupt. |
| Cuffie Bluetooth | `haudio/src/{blue,sbc}.rs`, `bt/src/{classic,voice}.rs`, `x86/kernel/src/btusb.rs` | Cuffie e casse senza fili: una scheda come le altre, codec AAC e SBC, collegamento, microfono, tasti e volume (§2 quater). |
| Nel kernel | `x86/kernel/src/snd.rs`, `sndhw.rs` | Lo stesso `snd.rs` per i PC e per ARM64: ognuno dei due kernel ha il suo `sndhw.rs`, con ciò che è solo suo e il modo di far dormire i core. Le schede sul PCI le trova `sndpci.rs`, in comune anche lui. Fa girare il motore nell'interrupt del timer, o su un core solo suo quando qualcuno suona dal vivo (§2 bis). `Out` è l'uscita di chi suona e disegna nello stesso ciclo (voce del lettore, Studio). |
| MIDI | `haudio/src/midi.rs` | I messaggi e i pacchetti USB MIDI. `Engine::listen` li dà a un'app (tubo) o a uno strumento del motore, `Engine::say` li manda. |
| Sintetizzatore | `haudio/src/synth.rs` | 16 canali General MIDI, 64 voci a campioni, riverbero. Suona dentro il giro, a interi. |
| Suoni | `haudio/src/gm.rs` (`gm`) | I 128 suoni General MIDI e cinque batterie, calcolati dal sistema: nessuna registrazione, quindi niente da scaricare e nessuna licenza. |
| File MIDI | `haudio/src/smf.rs` | Legge i `.mid` e li suona al fotogramma esatto (`Player`). |
| Sintetizzatore nel kernel | `x86/kernel/src/synth.rs` | Lo strumento di casa, e i suoni preparati quando servono su un core libero. |
| Scrittura MP3 | `prisma/src/audio/mp3/enc.rs` | A pezzi, da 128 a 320 kbit/s, 32, 44,1 e 48 kHz, con titolo, autore e copertina. La usa Diapason ([diapason.md](diapason.md) §12). |
| Lettura dei file | `prisma/src/audio/stream.rs` | WAV e AIFF da 8 a 32 bit (WAV anche a 32 e 64 in virgola mobile), FLAC, MP3, Vorbis, Opus: a pezzi, con tutti i bit del file, e salti esatti. |
| Player di sistema | `desk/src/suono.rs` | Suona ciò che Musica o l'anteprima rapida dicono di suonare, e il suono dei video nel Browser. `Nastro` tiene una voce al passo con chi mostra le immagini: l'orologio è quello della scheda. Nel kernel lo servono `snd::open` (campioni) e `synth::open` (note). |
| Brani d'esempio | `desk/src/brani.rs` | I dieci brani di Musica, composti dal sistema: ogni melodia è un haiku, versi di cinque, sette e cinque note. |
| Prova dei driver | `haudio/src/conform.rs`, `soft.rs` | La stessa prova per ogni driver; una scheda finta con l'orologio storto. |

## 2. Come funziona

- **Un giro ogni millisecondo, dentro l'interrupt del timer.** Un disegno lento o un'app bloccata non fermano il suono.
- **Solo numeri interi**, anche ora che il kernel x86 ha la virgola mobile: il risultato è lo stesso su ogni macchina. Un campione è a 32 bit e le somme a 64: un suono fino a 32 bit interi esce identico, bit per bit, se è solo e a volume pieno.
- **Frequenza del suono.** Se suona una cosa sola, la scheda va alla sua frequenza e non si converte niente. Se sono di più, si ricampiona: errore a -138 dB o meno, piatto fino a 20 kHz anche a 44,1, ciò che non ci sta più ripiega a -141 dB (§4).
- **Ogni canale al suo posto.** L'ordine è quello dei file WAV: sinistra, destra, centro, bassi, dietro, lati, fino a 7.1. Se le casse sono meno dei canali, chi non ha la sua va nelle più vicine e la somma non satura mai. Se si collegano altre casse a suono partito, la porta si riapre coi canali giusti. Un'interfaccia da studio con le uscite solo numerate non è un impianto: ciò che non la riempie tutta va sulle prime due.
- **La rete non passa davanti.** Il lavoro della rete nello stesso interrupt gira con gli interrupt accesi: il giro del suono lo interrompe.
- **L'anticipo sulla scheda si regola da solo:** una volta e mezza il salto più lungo visto di recente. Se la macchina balbetta si allarga, poi torna stretto.
- **Un brano o un filmato ha 25 ms di scorta,** perché nessuno li suona dal vivo (`Engine::calm`): un ritardo della macchina non si sente. Appena sulla stessa uscita si suona dal vivo la scorta torna stretta.
- **La partenza è larga:** per il primo decimo di secondo l'anticipo è di 25 ms, perché c'è chi parte di corsa; poi si stringe da sé.
- **L'uscita segue le prese.** Un suono senza porta scelta (`To::Out`) va dove si sente: cuffie o USB se collegate, se no altoparlanti. Quando cambia, si sposta da solo.
- **Sospensione:** prima di dormire le schede smettono di toccare la RAM, al risveglio riprendono da dove erano.
- **Schede USB, l'orologio è il loro.** Una scheda da studio dice quanti fotogrammi vuole (endpoint di ritorno) e si manda quel numero; se non lo dice, si va al passo dei suoi ingressi. Le porte sullo stesso orologio vanno alla stessa frequenza.
- **Una nota suona nel giro in cui arriva.** Il giro legge prima i tasti e poi mescola: tra il tasto e lo strumento c'è al massimo un millesimo di secondo, più l'anticipo della scheda.
- **Una tastiera suona da sé.** Appena si collega risponde il pianoforte di casa (`Engine::house`). Se un'app comincia ad ascoltare la tastiera, i tasti vanno solo a lei.
- **I suoni si calcolano, non si caricano.** Ogni suono è fatto di 3-11 campioni (51 per una batteria), 0,1-2,3 MB, tenuti in memoria finché il computer è acceso. Si prepara solo quello che serve, una zona per volta dal centro della tastiera in fuori; intanto suona il più simile che c'è. Con meno di 24 MB liberi non se ne preparano altri.
- **I file suonano com'è scritto nel file.** Il player passa al motore la frequenza e i bit originali, e tiene pronto un secondo: una finestra lenta non lo interrompe. Il tempo vero è quello della scheda: se l'orologio dell'app se ne allontana di un decimo di secondo, si corregge l'app.
- **Pausa** (`Engine::hold`): il suono resta dov'è e riparte dal campione dopo; una porta con soli suoni fermi si chiude.
- **Il volume del computer** (`Engine::loud`) vale su ogni uscita, anche per il sintetizzatore. Sale al quadrato: a metà cursore il suono è a metà per l'orecchio, non per i numeri.
- **Collegare e staccare.** Una scheda staccata non ferma i suoni: vanno su quella che resta, e quando torna ci tornano. Le note rimaste giù si spengono.
- **Orologi diversi.** Due schede non vanno mai alla stessa velocità. L'ascolto diretto da una all'altra si rimette in pari un fotogramma per volta, sfumando (`Engine::monitor`, §2 bis).
- **Riduzione a 16 bit** con rumore triangolare, solo quando ci sono bit da perdere.
- **Chi calcola il suono da sé ha un core suo** (`Cosa::Fonte`, per Diapason): un core lascia le app (`cpumk::lend`), riempie il tubo da 40 ms e dorme; l'interrupt del suono lo sveglia quando il tubo è a metà, quindi il passo lo dà la scheda. Il disegno può fermarsi quanto vuole. Con un processore solo, o finché non se ne libera uno, il suono si calcola nel giro della finestra. In pausa il core torna alle app.
- **Quote** (`Engine::grant`): quanti suoni e quanta memoria per app, decisi dal monolite.

## 2 bis. Dal vivo: la latenza più bassa

Richiesta di Ivan (22/12/2026): nelle app professionali, in modalità dal vivo o di ascolto, la latenza minore possibile. L'idea è quella degli studi: **ciò che è già scritto si calcola in anticipo, ciò che si suona adesso no.**

- **Il brano resta 40 ms avanti** su un core suo (`Cosa::Fonte`): così può pesare quanto vuole. La testina tiene conto dell'anticipo, quindi chi suona sopra è a tempo.
- **La traccia che si suona o si canta ha un motore solo suo** che lavora dentro il giro della scheda (`Cosa::Viva`; in Diapason `Engine::direct`): stesso strumento, stessi effetti, stesse mandate, 12 fotogrammi per volta. Il suono non dipende da quanto è lungo il giro: esce identico, campione per campione.
- **Gli effetti che fanno aspettare si arrangiano o si saltano.** Compressore, porta, sibilanti e saturazione rinunciano a guardare avanti (`Effect::hurry`) e non ritardano più. L'ampli resta (0,7 ms). Limitatore, Intonazione e Pulizia ritardano da 1 a 60 ms per come sono fatti: dal vivo si saltano, nel brano ci sono, e `Remote::slow` dice quali.
- **Ciò che entra esce nello stesso giro.** Il giro legge prima i tasti, poi tutti gli ingressi, poi fa le uscite. L'ascolto (`Engine::monitor`) legge ciò che è appena arrivato (`Tap`), senza scorte fisse e senza filtri. Se manca qualcosa torna indietro di quel poco, se avanza salta avanti, sempre sfumando da un punto all'altro. Fra due schede con orologi diversi fa lo stesso, un fotogramma per volta. La registrazione non passa di lì: resta intatta.
- **Quattro giri per millesimo, su un core che fa solo quelli** (`snd::hand`), quando qualcuno suona dal vivo: il disegno, la rete e le app non gli passano davanti, e l'anticipo sulla scheda, che segue il giro, scende da 1,7 a 0,5 ms. Finito, il core torna alle app. Con uno o due processori i giri restano nell'interrupt, uno per millesimo: l'altro core serve al brano.
- **Niente fischi.** Dal microfono agli altoparlanti dello stesso computer l'ascolto tace (`Engine::howls`); con le cuffie si riaccende da solo.
- **Il ritardo è misurato, non promesso:** `Voce::ritardo` dà i milionesimi di secondo da ciò che entra (o dal tasto) alla scheda, adesso. I convertitori della scheda aggiungono di solito mezzo millesimo per verso, che il computer non vede.

| Dal microfono all'uscita, stessa scheda (scheda finta) | Prima | Adesso |
|---|---|---|
| un giro per millesimo | 6,4 ms | 1,9 ms |
| quattro giri per millesimo | 5,5 ms | 0,85 ms |

Un musicista comincia a sentire il ritardo verso i 10 ms, chi canta in cuffia verso i 3-5. Una traccia dal vivo, strumento ed effetti compresi, costa circa l'1% di un core a 2,1 GHz. **Mai provato su una scheda vera.** In QEMU si vede solo che il giro passa al core giusto e torna indietro (3.900 giri al secondo su 4.000): i 5-20 ms che escono sono dell'emulatore.

**Un'altra app** apre `Cosa::Viva(frequenza, chi suona, vero se vuole l'ingresso)`: chi suona è un `haudio::engine::Play`, che riceve pochi fotogrammi già pieni di ciò che entra e li cambia sul posto, senza chiedere memoria.

## 2 ter. Le app isolate

Un'app nella sua sandbox suona, registra e ascolta le tastiere con una chiamata sola, `Call::Sound` ([app-sandbox.md](app-sandbox.md) §4). Così le tre parti si parlano:

- **L'app** (`apps/kit.rs`, `Suono`) dà o prende campioni dalla sua pagina dati, nel formato e alla frequenza che vuole. Non vede schede né porte.
- **Il monolite** controlla permesso e misure prima di tutto: `AUDIO` per suonare, `MIC` per ascoltare un ingresso. Quota fissa per app: 4 suoni aperti e 1 MB in tutto.
- **Il motore** ha i tubi, che sono del kernel: la memoria di un'app può stare fuori dalla RAM, e l'interrupt del suono non la tocca mai. L'app, da qualunque core, scrive solo nel suo tubo; al motore lo attacca il ciclo principale (`x86/kernel/src/usersnd.rs`).
- **L'app dorme finché serve.** L'interrupt la sveglia quando il tubo è mezzo vuoto, o ha qualcosa per lei. Con un processore solo lo divide con la scrivania. Un'app che non risponde non si chiama due volte.
- **Tolto il permesso, il suono si chiude** al fotogramma dopo; un'app in sottofondo senza `BACKGROUND` tace e riprende da dove era.
- **Il microfono acceso si vede.** Se qualcuno ascolta un ingresso (oggi le app isolate e Diapason), nella barra compare il segno ambra accanto a quello della fotocamera: lo dice il motore (`Engine::recording`), non l'app.

Prova: `apps/suono` in QEMU (`test-audio.sh`), un secondo di nota da un tubo di 20 ms su un altro core, senza un vuoto. Manca: ARM64, dove Musica suona ma la chiamata delle app isolate risponde ancora di no.

## 2 quater. Cuffie e casse Bluetooth

Si abbinano da Impostazioni › Bluetooth (o `bluetooth abbina NOME`). Da lì in poi sono una scheda come le altre: appena ci sono, il suono si sposta su di loro.

- **Il suono non passa dalla scrivania.** Il giro del motore codifica in AAC o SBC e scrive pacchetti già pronti in un tubo (`blue.rs`); a mandarli è ancora il giro (`btusb::kick`). Se il ciclo principale si ferma per un secondo, alle cuffie non manca niente.
- **Il codec lo scelgono le cuffie:** AAC se lo leggono (gli AirPods e molte altre), se no SBC, che è obbligatorio per tutte. Se rifiutano l'AAC si passa a SBC da soli. aptX e LDAC non ci sono ancora.
- **AAC** (`prisma::audio::aac::enc`, lo stesso dei filmati): in media 225 kbit/s a 44,1 kHz, così un blocco sta in una trasmissione sola; un colpo secco può prendersi più posto. Un blocco (23 ms di musica) costa 0,07 ms di processore, divisi in una decina di pezzetti, uno per giro, e senza prendere memoria. Viaggia in LATM (RFC 6416), che anche ffmpeg legge.
- **SBC** al massimo che le cuffie accettano, di solito 328 kbit/s. È nostro, a interi, e a parità di bit è un po' più fedele di quello di ffmpeg.
- **Il ritardo c'è e si sa:** 0,2 secondi circa (0,05 in più con l'AAC), tra la scorta in aria e ciò che le cuffie dicono di tenersi (`Card::after`). Musica e video ne tengono conto, quindi le labbra vanno a tempo. Per suonare dal vivo servono cuffie col filo.
- **Il volume è uno solo:** se le cuffie sanno regolarsi, il cursore del computer muove il loro e i loro tasti muovono il cursore (`Card::own_volume`). Quando se ne vanno torna il volume di prima.
- **I tasti** (suona, pausa, avanti, indietro, muto) comandano ciò che si sente.
- **Riposo:** tre secondi dopo l'ultimo suono la radio smette di trasmettere, e al prossimo le cuffie si svegliano.
- **Il Bluetooth dei portatili** vuole un programma del produttore a ogni accensione: Intel dal 2013 al Wi-Fi 7, Realtek, MediaTek e Qualcomm lo ricevono dalla sandbox dei firmware in circa un secondo ([rete-driver-linux.md](rete-driver-linux.md) §8).
- **Tornano da sole** quando si accendono, dopo un riavvio o uno stacco. Chi non chiama da sé si va a prendere con «Collega».

**Il microfono** (`bt/src/voice.rs`, profilo HFP: per le cuffie il computer è un telefono, e la voce è una telefonata).

- **Una scheda sola.** Quando qualcuno apre il microfono le cuffie passano dalla musica alla voce, e quando nessuno ascolta più tornano indietro, in circa tre decimi di secondo. Chi suona e chi registra non se ne accorgono: i loro tubi restano come sono.
- **Intanto la musica si sente come al telefono:** 16 kHz e un canale solo (mSBC, il codec lo fa il computer) o 8 kHz con le cuffie più vecchie (CVSD, lo fa il controller). È un limite del Bluetooth classico, uguale su ogni sistema. Perciò, se il computer ha un altro microfono collegato, è quello che si usa (`Engine::default_port`).
- **Il passo lo dà la radio.** Per ogni pezzo di voce che arriva ne parte uno uguale, e l'orologio dell'uscita insegue quello delle cuffie: nessun vuoto e nessun ritardo che cresce. Un pezzo perso si copre con quello prima.
- **Sul filo USB** la voce ha due pipe isocrone sue: il pezzo intero in un pacchetto se il controller lo permette (63 byte), se no a pezzetti da 9. Accese solo finché qualcuno ascolta.
- **La batteria** delle cuffie arriva da qui, e si legge in Impostazioni › Bluetooth.

Manca: le cuffie con la sola voce (senza musica), le telefonate vere, aptX e LDAC, due cuffie insieme, il passaggio automatico fra computer e telefono, Bluetooth LE Audio.

## 2 quinquies. Quale uscita e quale microfono

Il motore sceglie da sé: per suonare Bluetooth, USB e cuffie prima degli altoparlanti; per ascoltare il Bluetooth per ultimo. Chi vuole altro lo dice in Impostazioni › Suono (`desk/src/porte.rs`, che chiama `Engine::choose`).

- **La scelta vale subito**, anche per ciò che sta già suonando o registrando: il suono si sposta senza fermarsi.
- **Vale finché il dispositivo c'è.** Se si stacca si torna alla regola di prima, e quando si riattacca riprende il suo posto.
- **Vale per chi chiede «l'uscita» o «il microfono»** (`To::Out`, `To::In`): tutte le app. Chi ha scelto una porta precisa (`To::Port`) se la tiene.
- **È del computer, non della persona:** sta in `/Library/Sound`, col nome della scheda e il numero della porta. Due schede con lo stesso nome non si distinguono: vince la prima.

## 3. Regole per un driver

1. Codice puro in `haudio/`, registri dietro un tratto, provato sull'host con una scheda finta.
2. `pos`, `ring` e `commit` si chiamano dall'interrupt: poche letture, niente attese, niente memoria.
3. La posizione non torna indietro. Ciò che la scheda si porta avanti oltre la posizione si dichiara in `Port::fifo`.
4. Passare `conform::run` su ogni porta.
5. Licenze: il codice GPL di Linux (ALSA) si legge per i fatti e non si copia; BSD e MIT si possono portare citando la fonte.

## 4. Misure

| Dove | Che cosa | Quanto |
|---|---|---|
| Scheda finta, tempo finto (`cargo test --manifest-path haudio/Cargo.toml`) | dal tubo dell'app alla scheda | 1,7 ms |
| | dal microfono all'uscita, stessa scheda, con quattro giri per millesimo | 0,85 ms (1,9 con uno) |
| | dal microfono all'uscita di un'altra scheda con pacchetti da un millesimo e l'orologio storto, senza un vuoto | 2,8 ms |
| Un core a 2,1 GHz | 64 voci del sintetizzatore insieme | 25 µs per millisecondo di suono |
| | intonazione del sintetizzatore su tutta la tastiera | entro 0,2 centesimi di semitono |
| | i 128 suoni, tutti | intonati entro 30 centesimi (vibrato compreso), stesso volume entro 10 dB |
| QEMU (`x86/scripts/test-audio.sh`) | dal motore alla scheda | 7-10 ms |
| | dal tasto della tastiera USB al pianoforte che esce dalla scheda USB | 6 ms di solito |
| | dalla tastiera collegata al pianoforte tutto pronto | 1,4 s (l'emulatore è molto più lento di un PC) |
| | costo del giro con quattro ingressi e quattro uscite USB aperti | 0,15 ms |

Costo del motore per ogni millesimo di suono, in milionesimi di secondo di un core a 2,1 GHz (10 = 1%), il 23/12/2026 prima e dopo l'ottimizzazione. Mediana di 25 giri alternati; si rifà con `cargo run --release --example misure` in `haudio/`:

| Che cosa suona | Prima | Dopo |
|---|---|---|
| uno stereo alla frequenza della scheda | 0,38 | 0,24 |
| otto stereo a 16 bit col volume abbassato | 1,90 | 1,15 |
| uno da 44,1 a 48 kHz | 5,65 | 2,04 |
| otto da 44,1 a 48 kHz | 43,8 | 14,8 |
| uno da 96 a 48 kHz | 14,8 | 2,9 |
| un 7.1 da 44,1 kHz su otto casse | 19,7 | 6,1 |
| 32 canali a 96 kHz, in uscita | 9,4 | 5,3 |
| 32 canali a 96 kHz, registrati | 8,5 | 5,4 |

| Cambio di frequenza | Prima | Dopo |
|---|---|---|
| errore su una nota da 997 Hz | da -103 a -111 dB | da -139 a -147 dB |
| errore sugli acuti | da -93 a -96 dB | da -138 a -145 dB |
| livello a 20 kHz, da 44,1 a 48 | -0,62 dB | 0,00 dB |
| ciò che ripiega, da 96 a 48 | -97 dB | -141,6 dB |
| attesa | 0,7 ms | 1,0-1,1 ms (l'ascolto dal vivo non passa di qui) |

I lettori dei file, un minuto di musica stereo su un core, quante volte più svelti del tempo reale: MP3 327, AAC 338, FLAC 431, Vorbis 291, Opus 208, Apple Lossless 291, Dolby Digital 462, Digital Plus 485. ffmpeg sulla stessa macchina va da 194 a 417.

In QEMU il numero lo fa l'emulatore: le sue schede avanzano a scatti di 2-5 ms, e l'anticipo li copre. Su una scheda vera la posizione avanza di pochi fotogrammi per volta e ci si aspetta il valore della scheda finta. **Da verificare su un PC vero**: la prova è la stessa (`KERNEL_FEATURES=audio-test`), i numeri escono sulla seriale.

## 5. Stato dei driver

| Driver | Che cosa fa | Provato |
|---|---|---|
| Scheda finta | tutto | host |
| Intel HDA | uscite e ingressi, fino a 8 canali e 192 kHz, 16-32 bit, prese che si collegano e si tolgono | codec finto tipo Realtek ALC892 sull'host, QEMU, sui PC e su ARM64 (`hda-output`, `hda-micro`, `hda-duplex`); mai su un PC vero |
| Intel HDA dei Mac | altoparlanti, cuffie, ottica, microfoni coi codec CS4206 e CS4208 | codec finti fatti coi registri di due MacBook Pro; mai su un Mac vero |
| Processore audio Intel | microfoni interni digitali, 2 o 4, a 48 kHz e 16 o 32 bit, anche dopo la sospensione | processore finto e severo sull'host, per quattro generazioni; in QEMU non esiste e il collegamento nel kernel è solo compilato; mai su un portatile vero |
| SoundWire | altoparlanti, cuffie, microfono delle cuffie e del coperchio, a 48 kHz e 24 bit, con le cuffie che si infilano e si tolgono; anche dopo la sospensione | bus e chip finti e severi sull'host (ogni bit del fotogramma, ogni registro), per quattro generazioni e sette chip, con 76 guasti messi apposta nel driver; nel kernel solo compilato; mai su un portatile vero |
| Microfoni AMD | microfoni interni digitali, 2, a 48 kHz e 32 bit, anche dopo la sospensione | controller finto e severo sull'host per otto revisioni, con 70 guasti messi apposta nel driver; in QEMU non esiste e nel kernel è solo compilato; mai su un portatile vero |
| AC97 | un'uscita e un ingresso stereo a 16 bit | QEMU; mai su un PC vero |
| virtio-sound | uscite e ingressi, fino a 384 kHz e 32 bit, anche dopo la sospensione | dispositivo finto e severo sull'host (PCI e indirizzi fissi); in QEMU sul PC e su ARM64 (`arm64/scripts/test-audio.sh`: nota, ascolto, un brano calcolato da un altro core, dal vivo, Musica con un M4A, tutto senza vuoti anche mentre la scrivania disegna) |
| USB Audio 1 e 2 | uscite e ingressi, fino a 32 canali, 8-32 bit, ogni frequenza della scheda | cuffia e interfaccia da studio finte sull'host; in QEMU `usb-audio` (1.0, anche dietro un hub) e `x86/scripts/usb-finta.py` (2.0, 4 ingressi e 4 uscite, 96 kHz); mai su una scheda vera |
| Apple T2 | altoparlanti, cuffie, microfoni | T2 finto e severo sull'host; mai su un Mac vero |
| USB MIDI 1.0 | ingressi e uscite, 16 cavi per porta, anche nelle interfacce audio | tastiera finta sull'host, `usb-finta.py` in QEMU; mai con una vera |
| Cuffie Bluetooth | AAC e SBC, stereo o un canale, a 44,1 o 48 kHz, volume e tasti; microfono e voce a 16 e 8 kHz | cuffie finte sull'host e in QEMU (`x86/scripts/test-usb-radio.sh`: una nota intera, campione per campione, nei due sensi e col ciclo principale fermo); mai con cuffie vere |

**Processore audio Intel** (`haudio/src/sof.rs`): dal 2018 i microfoni di molti portatili Intel, e dal 2020 di quasi tutti, non passano dal codec ma da un processore dentro il controller.

- *Quando si accende:* solo se la tabella ACPI «NHLT» (`nhlt.rs`) dice che ci sono microfoni collegati a lui, o se il firmware del computer dichiara chip su SoundWire. Dalla NHLT viene anche il blocco di regolazioni di quel portatile, che si passa intatto.
- *Avvio in due tempi:* fino alla consegna del firmware subito; il resto lo fa `poll`, senza fermare la scrivania. Il microfono compare come non collegato e si collega quando il firmware si presenta. Se qualcosa non risponde il processore si spegne e restano le porte del codec.
- *I codec HDA non lo attraversano:* i loro altoparlanti e cuffie restano come prima, senza ritardo in più. Il processore usa un flusso per verso, due con SoundWire, che ai codec non si danno.
- *Suonare e registrare:* due moduli copiatori in fila, uno dalla parte del computer e uno dalla parte del collegamento, costruiti quando qualcuno usa la porta e tolti dopo. Il ritardo dichiarato è 4 ms, non misurato.
- *Il suono:* quei microfoni sono deboli e con un fondo fisso. Il motore (`Card::raw_mic`) toglie sotto i 40 Hz e alza di 20 dB, i valori che Intel dà ai suoi.
- *Prima dell'11ª generazione* (`ipc3.rs`: Whiskey, Coffee, Comet, Ice e Jasper Lake) il firmware parla un'altra lingua e si usano solo i microfoni, a coppie e a 32 bit. La catena è una sola: microfoni, serbatoio di 2 ms, flusso. I filtri li calcola il firmware: dalla NHLT serve solo quanti microfoni ci sono. Coi soli chip SoundWire il processore resta spento.
- *Mancano:* Skylake, Kaby Lake e Gemini Lake (6ª, 7ª e parte dell'8ª generazione, Pentium e Celeron fino al 2020). Per i primi due Intel non firma un firmware aperto; per i Gemini Lake c'è, ma i portatili che lo accettano sono quasi solo Chromebook.

**SoundWire** (`haudio/src/{sdw,sdca}.rs`): un controller per collegamento, fino a quattro, dentro quel processore; i chip si presentano da soli.

- *Quali collegamenti:* li dice il firmware (`_DSD` del dispositivo con `_ADR` 0x40000000, norma MIPI DisCo), con orologi e tempi. Li legge `Aml::soundwire` (`aml/`), che esegue anche la sua `_INI`: alcuni computer si correggono la descrizione all'avvio. Chi dichiara il controller ma nessun chip resta senza, e il processore spento.
- *Il fotogramma:* uno per campione, di solito 50 righe per 4 colonne. La prima colonna porta un comando, le ultime i suoni uno dietro l'altro, 48 bit l'uno. Chi parla e dove sta scritto in due banchi uguali su chip e controller: si prepara quello fermo e un comando solo lo mette in uso ovunque, anche su più collegamenti insieme.
- *I chip:* Realtek ALC711, 712, 713, 718, 721 e 722 (presa, microfoni, spesso altoparlanti), con gli amplificatori ALC1316 e 1318, anche in coppia su due collegamenti. Ognuno ha una tabella d'avvio di 46-163 passi con le tarature, fatta a pezzetti da `poll`; suonare è uguale per tutti (norma SDCA). Un chip che non si conosce si vede nel registro: `[avviso] SoundWire 0: chip 025d:…: manca il driver`.
- *Se qualcosa va storto:* un chip che perde il passo si ripresenta e si ricomincia, al massimo tre volte, e chi suonava riprende; un bus che tace si spegne.
- *Il ritardo* dichiarato è 8 ms in uscita, non misurato.
- *Mancano:* Cirrus (CS42L43, CS35L56) e Maxim, ALC1320 (vuole una toppa di firmware), ALC714 e 715 (i microfoni di molti Dell con l'ALC711), ALC700, 1308; gli equalizzatori di fabbrica degli altoparlanti; SoundWire sui portatili AMD.

**Microfoni dei portatili AMD** (`haudio/src/acp.rs`): altoparlanti, cuffie e prese passano da un controller HDA normale; i microfoni del coperchio da un altro dispositivo PCI, 1022:15E2.

- *Quali:* Ryzen 4000 e 5000 (revisione 01), 6000 e seguenti (60, 62, 6F), 7040 e 8040 (63), AI 300 (70-72). Le altre revisioni non si toccano.
- *Se ci sono:* lo dice il firmware (`Aml::amd_mics`: il metodo `_WOV`, e `AcpDmicConnected` o `acp-audio-device-type` nella `_DSD`), insieme al registro che dice a che cosa servono i piedini. I portatili del 2022 spesso non lo dicono: Linux tiene un elenco di oltre cento modelli, noi ascoltiamo 150 ms dopo l'avvio e il microfono compare se il segnale sale e scende. È un'idea nostra, da provare su un portatile vero.
- *Il suono:* il dispositivo scrive da solo in un anello di 42 ms, attraverso una tabella di pagine sua. Si pulisce e si alza come per gli Intel. È acceso solo mentre qualcuno registra.
- *Mancano:* gli altoparlanti collegati direttamente a quel dispositivo (alcuni Chromebook e Steam Deck), SoundWire, quattro microfoni.

**Per sentire il sintetizzatore senza avviare niente:** `cargo run --release --example ascolta -- brano.mid brano.wav` dentro `haudio/`.

**Sintetizzatore, che cosa manca:** SoundFont e SFZ (`prisma` li legge già), chorus, le variazioni GS e XG, la scelta del suono dalla scrivania.

**Musica, che cosa apre:** MP3, FLAC, WAV, AIFF, Ogg (Vorbis, Opus, FLAC), M4A con AAC o Apple Lossless, MKA, AAC con ADTS e MIDI, coi titoli e la copertina. AAC (`prisma/src/audio/aac.rs`) è solo Low Complexity, fino a 7.1: confrontato con ffmpeg su 26 file da 8 a 96 kHz, la differenza più grande è un cinquantesimo di gradino a 16 bit. Di un file HE-AAC suona la base, senza gli acuti ricostruiti. Apple Lossless (`alac.rs`, 16-32 bit) esce identico bit per bit, provato a 16 e 24 bit fino a 7 canali. I codec a pacchetti (AAC, Apple Lossless, Opus, Vorbis nei filmati) stanno nel registro di sistema `prisma::codec`, escono a 32 bit e li usano tutte le app; `audio::Stream::open` apre un brano o il suono di un filmato. Non provati: gli impulsi di AAC, la finestra Kaiser-Bessel sui blocchi corti, ALAC a 20 e 32 bit (nessun codificatore a portata li scrive).

**Dolby Digital e Digital Plus** (`prisma/src/audio/ac3/`): brani `.ac3`, `.eac3`, `.ec3` e il suono dei filmati MKV, MP4 e TS, fino a 7.1, ogni canale al suo posto. Un film in Atmos per lo streaming è un Digital Plus con in più gli oggetti: si sente tutta la base a 5.1 o 7.1, gli oggetti no ([TS 103 420](https://www.etsi.org/deliver/etsi_TS/103400_103499/103420/01.02.01_60/ts_103420v010201p.pdf); i brevetti sono probabilmente validi, da verificare). I brevetti dei due formati di base risultano scaduti ([2017](https://gigazine.net/gsc_news/en/20170321-ac-3-patent-expired), [gennaio 2026](https://www.phoronix.com/news/Dolby-Digital-Plus-E-AC3-2026)), ma non è un parere legale; «Dolby» resta un marchio e non si usa come nome di una funzione del sistema. Scritto dallo standard pubblico [A/52:2018](https://www.atsc.org/wp-content/uploads/2015/03/A52-2018.pdf); una parte delle tabelle viene da `oxideav` (MIT, licenza accanto). Mancano «enhanced coupling» e la correzione prima dei colpi; e poi TrueHD, DTS e il passaggio diretto al sintoamplificatore.

**Un brano dietro l'altro** (`desk/src/suono.rs`): l'app dice anche che brano verrà (`Media::poi`; per Musica gli ultimi due byte di `File` op 14). Quando quello di adesso è tutto nella voce, circa un secondo prima della fine, si lascia il suo file, si legge quello dopo e lo si scrive subito dietro: nessun campione in mezzo. Serve la stessa frequenza e gli stessi canali; se no il file resta pronto e la voce si riapre. Un salto indietro, un'altra coda o Casuale all'ultimo secondo tolgono ciò che era in coda. I file finiscono al campione giusto: MP3 (LAME), FLAC, WAV, Ogg, Apple Lossless, Opus e AAC in M4A (lista dei montaggi, o `iTunSMPB` di iTunes); un `.aac` nudo non dice quanto silenzio ha in testa e in coda. In QEMU una nota tagliata in due file si sente intera (`x86/scripts/test-musica.sh`).

**Volume pari** (`desk/src/pari.rs`): ogni brano è portato a -16 LUFS (ITU BS.1770). La misura è su venti pezzetti di 0,4 s sparsi nel file: 28 ms di conto per tre minuti di MP3, entro 0,5 dB dalla misura intera su tre brani. Si alza al massimo di 9 dB, e mai tanto da togliere più di 3 dB ai picchi misurati; dove un picco passerebbe -1 dB il guadagno scende prima, un pezzo in anticipo. Fra due brani dello stesso album il guadagno resta quello, se non si allontana di più di 3 dB. Spento in Impostazioni › Suono, i campioni sono quelli del file.

**Musica, che cosa manca:** MP3 e Ogg Vorbis a più di 16 bit, le etichette ReplayGain già scritte nei file (il volume si misura sempre). Con 128 MB di RAM non c'è posto per i suoni: i brani d'esempio e i file MIDI restano muti, gli altri file no.

**Video nel Browser:** un clic fa partire il filmato col suono, un altro lo ferma. Il suono esce alla frequenza del file, da WebM, MP4, MKV, AVI e MOV (`prisma::audio::Stream::track`), e le immagini lo seguono: se restano indietro lo raggiungono, se sono avanti lo aspettano. Misurato in QEMU con `x86/scripts/test-film.sh`: scarto fra immagine e suono da 1 a 39 ms. Se nella pagina ne suonano più d'uno si sente il primo. Gli MP4 con immagini H.264, H.265 o AV1 e suono AAC si aprono dal 22/12/2026; se la pagina offre anche il WebM si prende quello. In QEMU è provato solo il WebM.

**Webcam:** il microfono è una scheda USB come le altre, anche a Fotocamera spenta. Una webcam è un dispositivo solo con immagine e voce, e lo usano in due: la Fotocamera (`uvc.rs`, dal ciclo principale) e il motore (`usbsnd.rs`, anche dall'interrupt). Ognuno ha i suoi flussi; le richieste passano da una fila sola, e se la webcam ne rifiuta una (molte rifiutano la scelta della frequenza) quelle dietro ripartono da dove erano. Provato in QEMU con una webcam finta (`x86/scripts/usb-webcam-finta.py`): immagine e voce insieme, una alla volta, staccata con tutti e due accesi e riattaccata, senza un'immagine a pezzi né un campione storto. Mai con una vera.

**USB, che cosa manca:** USB Audio 3, MIDI 2.0, il mixer interno delle interfacce da studio.

**Monitor e TV (HDMI, DisplayPort):** la parte audio delle schede video è la stessa Intel HDA, ma il suono sul cavo parte solo se la scheda video lo accende. Lavorano in due, ognuna sui suoi registri:

1. *La scheda video, una volta all'avvio* (`gpudrv/src/sound.rs`, più un `sound.rs` per marca). Lo schermo resta come l'ha acceso il firmware. Si cercano le uscite accese in HDMI o DisplayPort, si legge la tabella del monitor (EDID, dai due fili dell'HDMI o dal canale di servizio del DisplayPort), se ne ricava quella per la scheda audio (ELD), si scrive nei registri e si accendono i pacchetti del suono. Sulle AMD va anche data alla parte audio la sua velocità: si misura quanti punti al secondo manda lo schermo e se ne ricavano 24 MHz.
2. *La scheda audio* (`haudio/src/{hda,eld}.rs`). Vede comparire il monitor, legge la tabella e restringe la porta a ciò che il monitor accetta: da due canali a 7.1, da 32 a 192 kHz, 16 o 24 bit. All'apertura mette ogni canale al suo posto nel cavo e manda l'avviso di quali casse servono. Le AMD fanno le stesse cose con comandi loro. Se la tabella non arriva, due canali a 48 kHz.

| Schede | Provato su |
|---|---|
| NVIDIA da Kepler ad Ampere (GTX 650 - RTX 3090 Ti), anche quelle che non calcolano | scheda finta `gpudrv/tests/sound/nvidia.rs` |
| Intel dai Core di 3ª generazione alla 14ª, anche Haswell dei MacBook Pro 13" 2013 | scheda finta `gpudrv/tests/sound/intel.rs`, 13 computer |

Mai provato su un monitor vero. Limiti: vale per i monitor accesi dal firmware all'avvio (uno attaccato dopo non si accende nemmeno come schermo), non per quelli accesi in DVI (tranne sulle AMD, dove si passa a HDMI), né in catena su un DisplayPort solo; dopo la sospensione i monitor esterni tacciono. Con due HDMI accesi insieme e i fili scambiati dal costruttore, su Intel e AMD si scambiano le tabelle. Mancano le RTX 40 e 50 (Linux le accende solo col programma chiuso di NVIDIA), le RX 9000 e i Ryzen AI, i suoni compressi mandati così come sono al sintoamplificatore.

## 6. Gli effetti di sistema

Un cuore di calcolo per effetto in `prisma/src/audio/fx/`, senza finestra né sistema attorno: Diapason e Moviola danno blocchi di suono e una fila di valori. Comandi e disegno: [diapason-censimento.md](studio/diapason-censimento.md), «Gli effetti di sistema».

- **Come si usa:** `Fx::new(find("compressore").unwrap(), 48_000.0)`, `set(info.index("soglia").unwrap(), -20.0)`, `process(l, r, altra_traccia, tempo)`. La coda di un luogo vero (Riverbero) e la risposta di una cassa vera (Ampli) si danno con `sound(l, r)`. I punti e le bande si chiamano `2.soglia` (la terza).
- **Che cosa dice di sé:** comandi con nome, unità e limiti (`Info::params`, `each`), ritardo (`delay`, uguale acceso o spento), quanto stringe adesso (`gain`; il Movimento dice a che punto del giro è), la curva da disegnare (`curve`), livelli (`meter`), colpi sentiti (`hits`).
- **La cornice è una per tutti:** quanto effetto, Prima e Dopo (`hear`), Differenza, volume pari a orecchio. Il suono diretto è sempre in pari con quello lavorato.
- **Per ascoltarli senza avviare niente:** `cargo run --release --example effetti -- entra.wav esce.wav "compressore soglia=-30" "riverbero tipo=1 mix=0.3"` dentro `prisma/`; senza argomenti elenca effetti e comandi.
- **Dentro un mixer** (`audio::mix`): `fx::ready("compressore", 48_000.0, bpm, 1.0, &[("soglia", -20.0)])` è già un `dsp::Effect`. Montati gli effetti si chiama `Mixer::align()`: mette in pari le tracce i cui effetti guardano avanti e dice di quanto arriva tardi il mix. Chi tace da un pezzo non viene calcolato.
- **Girare mentre suona:** `knobs()` dice i valori di un effetto, `turn(&altri)` li cambia scivolando in 20 ms, senza scrocchi e senza chiedere memoria; le code restano. Le scelte che cambiano il giro del suono (`gear` in `Info`: il tipo di riverbero, la testata dell'ampli) non si girano: l'effetto si sostituisce.
- **Un brano che suona non si rimonta:** `suite::diapason::Engine::update(&brano, dal_vivo, &mut banca)` trova che cosa è cambiato e prepara solo quello (`Change`); chi suona (`Deck`, in `deck.rs`) scambia i pezzi fra un blocco e l'altro, abbassando per 3 ms solo le tracce a cui cambiano le note, lo strumento o il giro degli effetti. Solo un altro tempo o un'altra metrica rimontano tutto. `Engine::split` divide il motore: `Remote` resta alla finestra e manda le modifiche, `Stage` va al core che suona e rimanda indietro che cosa c'è in ogni pezzo (tick, livelli) e la memoria da buttare: non ne chiede e non ne libera. Chi arriva a metà di una nota tenuta la sente.
- **Chi li usa:** Diapason (tracce, mandate, master: `suite/src/diapason/plugin.rs` traduce i comandi di prima, brani e preset vecchi si aprono), Moviola (bus e master), Musica (il limitatore dei brani d'esempio).
- **Un effetto nuovo** è un file con la sua `Info` e il tratto `Core`, più una riga in `EFFECTS`; le prove comuni (`prisma/tests/fx.rs`) lo prendono da sole.

| Effetto | Come lavora | Misurato |
|---|---|---|
| Equalizzatore | 16 punti; filtri con la curva analogica fino in cima (Vicanek); «solo dove fischia» lavora sulle righe dello spettro | la curva disegnata è quella che si sente entro 0,05 dB; un fischio scende di 12-20 dB e il rumore attorno cambia meno di un decimo; ritardo 0, o 43 ms se un punto cerca i fischi |
| Compressore | sei caratteri, quattro bande che sommate ridanno il suono, ascolta da un'altra traccia, guarda avanti | soglia e rapporto entro 0,3 dB, attacco e ritorno entro il 10% circa |
| Limitatore | picco vero a quattro punti per campione, guarda avanti 1-6 ms, bit finali sfumati | tetto rispettato; col rumore fino a 20 kHz sfugge meno di 0,1 dB |
| Porta | due soglie, abbassa piano piano, fa posto a un'altra traccia, impara i colpi | apre entro 1 ms dal colpo, un colpo dà una nota sola |
| Eco | due ritardi in anello: dondolo e passaggio da una parte all'altra sono lo stesso giro; nastro, pedale, pulito, al contrario | cade sulla griglia del brano; tenuto non cala in dieci secondi |
| Riverbero | riflessioni dalla geometria della stanza, coda a sedici ritardi intrecciati con una durata per altezza; piastra; molla; luogo vero per convoluzione senza ritardo | dura quanto dice entro il 16%, da 40 a 10.000 m³; congelato resta com'è per venti secondi; la convoluzione è quella fatta a mano |
| Movimento | otto moti, liberi o agganciati alla battuta | la fase è quella del brano; il vibrato arriva a un semitono |
| Larghezza | centro e lati, ventaglio che gira, due lati da una traccia sola | in una cassa sola non cambia niente |
| Saturazione | cinque tipi a quattro volte la frequenza | le armoniche fuori posto stanno sotto i -72 dB; spingere non cambia quanto è forte (entro 1,5 dB; il trasformatore 4,5) |
| Transitori | guarda di quanto il suono sale, non quanto è forte | un colpo piano e uno forte cambiano uguale entro 1 dB |
| Sibilanti | quanto pesano gli acuti sul resto della voce | una vocale non cambia, una esse scende di quanto si chiede |
| Ampli | valvole in fila, circuito dei toni calcolato dai componenti, cinque casse, tre microfoni, stanza | i toni sono quelli del circuito risolto nodo per nodo, entro 0,05 dB |
| Intonazione | trova la nota, taglia la voce onda per onda e la ricuce (PSOLA): cambia la nota, non chi canta; sette scale, vibrato, robot | con una voce finta: nota giusta entro 3 centesimi, timbro fermo entro 0,8 dB spostando di sette semitoni; sulla voce del lettore di schermo la nota va dove si chiede entro 3 centesimi da -7 a +12 semitoni, con 1-2 dB in meno verso l'acuto; consonanti e respiri passano identici; ritardo 42 ms (26 per la voce acuta) |
| Pulizia | per ogni altezza stima quanto è sporco e quanto è voce; impara lo sporco da un silenzio (anche con `sound`); ronzio trovato da solo, a 50 o 60 Hz anche un po' storti: ne impara forza e fase e lo sottrae, così la voce resta intera; colpetti rifatti da ciò che hanno accanto | con una voce finta, nelle pause: fruscio -17 dB, ronzio -29, stanza -12, vento -32; un colpetto torna silenzioso in 68 posti su 70 dell'onda, nei 2 dove copre proprio il colpo di voce si dimezza soltanto; una voce già pulita non cambia (-62 dB di differenza); sulla voce del lettore di schermo il ronzio passa da 17 a 31 dB sotto la voce; ritardo 43 ms, 63 con i colpetti |
| Misure (`Measures`) | LUFS, picco vero, tono, fase, accordatore | `bands` dà anche quanto sta ai lati per altezza; accordatore entro 1,5 centesimi da 31 a 1046 Hz |

Costo su un core a 2,1 GHz a 48 kHz: quasi tutti fra 0,1% e 1,5%; il Riverbero 1-2%, l'Ampli fino a 5%, la Pulizia 4%. Mentre suonano non chiedono memoria. Un brano intero a quattro tracce, strumenti compresi, a 44,1 kHz: dal 2,6 al 5,8% di un processore, 10% con tre amplificatori per chitarra; coi vecchi effetti, più semplici, era fra il 2 e il 4%.

### Negli altri programmi

`effetti/` porta gli stessi quattordici effetti in Logic, GarageBand, Cubase, Reaper, Bitwig e gli altri: ogni effetto è un plugin CLAP e `clap-wrapper` (MIT/Apache, dentro c'è il VST3 di Steinberg, MIT) ne fa VST3 e Audio Unit. Per AAX (Pro Tools) serve un contratto con Avid: non c'è.

- **Dove si prende:** la release `effetti-N`. Sul Mac è un installatore solo (Intel e Apple, da macOS 10.13); su Windows `Diapason.vst3` va in `C:\Program Files\Common Files\VST3`, `Diapason.clap` in `…\Common Files\CLAP`; su Linux in `~/.vst3` e `~/.clap`. Non è firmato: la prima volta il Mac lo blocca e si apre da Impostazioni › Privacy e sicurezza.
- **Un comando si riconosce dal nome** (`soglia`, `2.soglia`, `cornice.quanto`): il numero che vede il programma è l'impronta del nome, e il progetto salvato è una riga per comando. Cambiare il nome di un comando rompe i progetti; aggiungerne uno no. Le frequenze e i tempi si girano a ottave.
- **Chi suona non chiede memoria.** I comandi che allungano il giro del suono (`pesa` in `comandi.rs`, che la prova confronta coi cuori) li prepara il filo della finestra; il nuovo effetto si riempie in silenzio ed entra in dissolvenza. Se cambia il ritardo si chiede al programma di ripartire. Finché lavora i numeri minuscoli valgono zero: costano dieci volte tanto.
- **La finestra** è quella di Diapason: `Finestra` in `desk/src/apps/diapason/finestra.rs` disegna e capisce la mano senza sapere di chi è l'effetto; `effetti/src/vista.rs` le porta valori e misure e dice al programma ciò che la mano muove (comincia, vale, finisce); `effetti/src/vetro/` è il pezzo di ogni sistema, che sa solo mostrare pixel: una vista su macOS, una finestra su Windows e su X11. Si allarga, è sempre scura come chi la ospita, e quando c'è silenzio non ridisegna. Con tutto dentro il file è di 2 MB. Una cosa cambiata in Diapason arriva anche qui; I modelli pronti (`prisma/src/audio/fx/models.rs`, una riga per modello) si scorrono con le frecce nella testata, qui e in Diapason; la prova `i_modelli_suonano` controlla che nessuno suoni molto più forte o muto. `Vede::sola` dice che non c'è il sistema intorno (niente ×, i menu li fa lei).
- **Audio Unit** tiene quattro effetti per file: cinque file, uno per famiglia. Il programma dentro è lo stesso: quale famiglia mostrare lo capisce dalla cartella in cui sta («Diapason Voce.component»), che quindi non va rinominata.
- **Si prova** con `effetti/pacchi.sh && effetti/prova.sh`: controllo ufficiale di CLAP, di Steinberg per VST3 (Linux), di Apple per Audio Unit (Mac); `pluginval` apre le finestre mentre suona, `examples/ospite.rs` ci tira un cursore come una mano e lascia una foto in `target/foto`. Il workflow `effetti` lo fa sui tre sistemi a ogni PR che tocca la cartella; alzando `effetti/VERSIONE` esce la release.
- **Manca:** la firma di Apple; i modelli non si vedono nell'elenco del programma ospite, solo nella nostra finestra.

**Che cosa manca:** «Somiglia a…» dell'Equalizzatore; Intonazione e Pulizia sono provate sulla voce del lettore di schermo (pezzi di parlato), non ancora su una persona che canta o parla in una stanza. All'ascolto prima e dopo (22/12/2026) per Ivan vanno tutti bene; il giudizio vero lo dà nel sistema, su registrazioni e non su note. I luoghi veri e le casse vere vanno portati da chi suona: nel sistema non ce ne sono.
