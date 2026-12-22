# Audio: motore e driver

> Ordine di Ivan (22/12/2026): lo stesso lavoro delle GPU per il suono. Schede interne ed esterne, MIDI, ogni formato e frequenza, più canali, ingressi e uscite, sintetizzatori, la latenza più bassa possibile.

## 1. Chi fa che cosa

| Pezzo | Dove | Ruolo |
|---|---|---|
| Contratto | `haudio/src/hal.rs` | `Card`: una scheda è un gruppo di porte; una porta aperta è un anello di fotogrammi e una posizione che cresce. Uguale per tutte. |
| Motore | `haudio/src/engine.rs` | Mescola, instrada, ricampiona, tiene il passo di ogni scheda, fa rispettare le quote. |
| Formati | `haudio/src/fmt.rs` | 8, 16, 24 e 32 bit, 32 e 64 in virgola mobile. |
| Ricampionamento | `haudio/src/rate.rs` | Da ogni frequenza a ogni frequenza, anche inseguendo un altro orologio. |
| Tubo | `haudio/src/pipe.rs` | Memoria condivisa tra chi suona e il motore, senza lucchetti. |
| Prova dei driver | `haudio/src/conform.rs`, `soft.rs` | La stessa prova per ogni driver; una scheda finta con l'orologio storto. |

## 2. Come funziona

- **Un giro ogni millisecondo, dentro l'interrupt del timer.** Un disegno lento o un'app bloccata non fermano il suono.
- **Solo numeri interi.** Il kernel non usa la virgola mobile. Un campione è a 32 bit e le somme a 64: un suono fino a 32 bit interi esce identico, bit per bit, se è solo e a volume pieno.
- **Frequenza del suono.** Se suona una cosa sola, la scheda va alla sua frequenza e non si converte niente. Se sono di più, si ricampiona (errore a -100 dB, banda fino a 20 kHz a 44,1).
- **L'anticipo sulla scheda si regola da solo:** una volta e mezza il salto più lungo visto di recente. Se la macchina balbetta si allarga, poi torna stretto.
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

Scheda finta, tempo finto (`cargo test --manifest-path haudio/Cargo.toml`): dal tubo dell'app alla scheda 1,7 ms; ascolto diretto tra due schede con orologi diversi 2,3 ms più il filtro, senza perdere un campione. Costo su un core a 2,1 GHz: 0,3 µs a giro per un suono alla frequenza della scheda, circa 10 µs se va ricampionato.

## 5. Stato dei driver

| Driver | Contratto | Provato |
|---|---|---|
| Scheda finta | tutto | host |
| AC97 (`x86/kernel/src/ac97.rs`) | da portare | QEMU |
| virtio-sound ARM64 (`arm64/src/vsound.rs`) | da portare | QEMU |
| Intel HDA | da scrivere | |
| USB Audio 1 e 2, USB MIDI | descrittori letti (`uac/`), flussi da scrivere | |
