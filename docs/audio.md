# Audio: motore e driver

> Ordine di Ivan (22/12/2026): lo stesso lavoro delle GPU per il suono. Schede interne ed esterne, MIDI, ogni formato e frequenza, più canali, ingressi e uscite, sintetizzatori, la latenza più bassa possibile. Tutte le famiglie di schede, con fonti e licenze: [audio-famiglie.md](audio-famiglie.md).

## 1. Chi fa che cosa

| Pezzo | Dove | Ruolo |
|---|---|---|
| Contratto | `haudio/src/hal.rs` | `Card`: una scheda è un gruppo di porte; una porta aperta è un anello di fotogrammi e una posizione che cresce. Uguale per tutte. |
| Motore | `haudio/src/engine.rs` | Mescola, instrada, ricampiona, tiene il passo di ogni scheda, fa rispettare le quote. |
| Formati | `haudio/src/fmt.rs` | 8, 16, 24 e 32 bit, 32 e 64 in virgola mobile. |
| Ricampionamento | `haudio/src/rate.rs` | Da ogni frequenza a ogni frequenza, anche inseguendo un altro orologio. |
| Tubo | `haudio/src/pipe.rs` | Memoria condivisa tra chi suona e il motore, senza lucchetti. |
| Intel HDA | `haudio/src/hda.rs` | Le schede integrate dei PC dal 2004 e l'audio delle schede video: legge lo schema del codec e ne ricava porte e strade. |
| AC97 | `haudio/src/ac97.rs` | PC dal 1999 al 2005 e macchine virtuali. |
| Nel kernel | `x86/kernel/src/snd.rs` | Trova le schede sul PCI, fa girare il motore nell'interrupt del timer. `Out` è l'uscita di chi suona e disegna nello stesso ciclo (voce del lettore, Studio). |
| Prova dei driver | `haudio/src/conform.rs`, `soft.rs` | La stessa prova per ogni driver; una scheda finta con l'orologio storto. |

## 2. Come funziona

- **Un giro ogni millisecondo, dentro l'interrupt del timer.** Un disegno lento o un'app bloccata non fermano il suono.
- **Solo numeri interi.** Il kernel non usa la virgola mobile. Un campione è a 32 bit e le somme a 64: un suono fino a 32 bit interi esce identico, bit per bit, se è solo e a volume pieno.
- **Frequenza del suono.** Se suona una cosa sola, la scheda va alla sua frequenza e non si converte niente. Se sono di più, si ricampiona (errore a -100 dB, banda fino a 20 kHz a 44,1).
- **La rete non passa davanti.** Il lavoro della rete nello stesso interrupt gira con gli interrupt accesi: il giro del suono lo interrompe.
- **L'anticipo sulla scheda si regola da solo:** una volta e mezza il salto più lungo visto di recente. Se la macchina balbetta si allarga, poi torna stretto.
- **La partenza è larga:** per il primo decimo di secondo l'anticipo è di 25 ms, perché c'è chi parte di corsa; poi si stringe da sé.
- **L'uscita segue le prese.** Un suono senza porta scelta (`To::Out`) va dove si sente: cuffie o USB se collegate, se no altoparlanti. Quando cambia, si sposta da solo.
- **Sospensione:** prima di dormire le schede smettono di toccare la RAM, al risveglio riprendono da dove erano.
- **Orologi diversi.** Due schede non vanno mai alla stessa velocità. L'ascolto diretto da una all'altra corregge di continuo (`Engine::monitor`).
- **Riduzione a 16 bit** con rumore triangolare, solo quando ci sono bit da perdere.
- **Quote** (`Engine::grant`): quanti suoni e quanta memoria per app, decisi dal monolite.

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
| | ascolto diretto tra due schede con orologi diversi, senza perdere un campione | 2,3 ms più il filtro |
| Un core a 2,1 GHz | costo del giro, un suono alla frequenza della scheda | 0,3 µs |
| | costo del giro, un suono ricampionato | circa 10 µs |
| QEMU (`x86/scripts/test-audio.sh`) | dal motore alla scheda | 7-10 ms |

In QEMU il numero lo fa l'emulatore: le sue schede avanzano a scatti di 2-5 ms, e l'anticipo li copre. Su una scheda vera la posizione avanza di pochi fotogrammi per volta e ci si aspetta il valore della scheda finta. **Da verificare su un PC vero**: la prova è la stessa (`KERNEL_FEATURES=audio-test`), i numeri escono sulla seriale.

## 5. Stato dei driver

| Driver | Che cosa fa | Provato |
|---|---|---|
| Scheda finta | tutto | host |
| Intel HDA | uscite e ingressi, fino a 8 canali e 192 kHz, 16-32 bit, prese che si collegano e si tolgono | codec finto tipo Realtek ALC892 sull'host, QEMU (`hda-output`, `hda-micro`); mai su un PC vero |
| AC97 | un'uscita e un ingresso stereo a 16 bit | QEMU; mai su un PC vero |
| virtio-sound ARM64 (`arm64/src/vsound.rs`) | solo un tono, da portare sul contratto | QEMU |
| USB Audio 1 e 2, USB MIDI | descrittori letti (`uac/`), flussi da scrivere | |

**HDMI:** la parte audio delle schede video è la stessa Intel HDA e si vede, ma il suono sul cavo parte solo quando la scheda video lo accende: serve il driver della GPU.
