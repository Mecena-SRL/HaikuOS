# Diapason: scrivere, registrare e mixare musica

> Ivan, 22/12/2026: «deve essere sia un potente strumento e facile strumento per creare musica che per registrarla che per fare mix… garage band e pro tools allo stesso tempo». Disegni approvati: 73 schermi (`design/banco/`), censimento di dieci programmi in [studio/diapason-censimento.md](studio/diapason-censimento.md).

## 1. Chi fa che cosa

| Pezzo | Dove | Ruolo |
|---|---|---|
| Brano | `suite/src/diapason/mod.rs` | Tracce, pezzi, accordi, sezioni, ciclo. Un file di testo `.diapason`, leggibile, che si riapre anche con righe sconosciute. |
| Montaggio | `suite/src/diapason/monta.rs` | Tagliare, spostare, accorciare, copiare. Un pezzo accorciato tiene tutto il suo contenuto (`Region::skip`); chi arriva copre chi c'era e due pezzi non si sovrappongono mai. |
| Musicisti | `gen.rs`, `studio.rs` | Le note di un pezzo: scritte a mano, o suonate da batterista e musicisti seguendo gli accordi. |
| Motore | `sound.rs`, `plugin.rs` | Strumenti, effetti (`prisma::audio::fx`), mix. |
| Brano di prova | `vento.rs` | «Vento di mare», 36 battute, 8 tracce. `suite/examples/brano.rs` lo suona su file e pesa il motore. |
| Strumenti registrati | `suite/suoni/` | Dalle raccolte di pubblico dominio a un file solo, fuori dal kernel: §4. |
| Finestra | `desk/src/apps/diapason/mod.rs` | Gesti, tasti, menu, annulla, salvataggio. `vista.rs` disegna, `suona.rs` manda il suono alla scheda. |
| Banco | `desk/src/banco.rs` | Colori, fader, manopole, misuratori, M e S: gli stessi per Diapason e, quando ci sarà, per Moviola. |

Regole:

- **La testina è la scheda.** Il motore calcola 200 ms in anticipo e segna quale istante del brano sta in ogni blocco; la testina e i misuratori mostrano quello che si sente adesso. Senza scheda il tempo passa lo stesso, muto.
- **Ogni gesto si annulla** (60 passi) e si vede dove finirà prima di lasciare. Esc lo ferma.
- **Le note di un pezzo si disegnano una volta** e restano finché cambiano brano o ingrandimento: mentre suona si muovono solo testina e misuratori.
- **Un comando che non c'è ancora non si mostra**, nemmeno spento: Registra e Mixa arrivano con la loro tappa.
- Il volume è in dB, 0 all'84% della corsa, 12 dB ogni 28%.

## 2. La 0.1 in sei tappe

1. **Il brano vero**: aprire, suonare, montare. Fatta.
2. Note e strumenti che si suonano (anche da una tastiera MIDI). La griglia a 960 tick per movimento c'è; i brani salvati a 24 si aprono e suonano uguali.
3. Mixer ed effetti con le loro finestre.
4. Registrare, con le «prove».
5. Accordi, musicisti, Semplice.
6. Master e consegna.

## 3. Il formato degli effetti

Un cuore solo per effetto (`prisma::audio::fx`), che Diapason e Moviola chiamano direttamente. Fuori dal sistema lo stesso cuore si veste da **CLAP** (licenza MIT, contratto in C, valori con nome e unità), e da lì `clap-wrapper` ricava **Audio Unit** per Logic e **VST3** per gli altri. AAX (Pro Tools) no: chiede un accordo e una firma di Avid.

## 4. Strumenti registrati

Ivan al primo ascolto (22/12/2026): «si sente, molto midi». I suoni calcolati restano, perché non pesano niente; accanto ci sono registrazioni vere, tutte **CC0**: si possono usare, cambiare e ridistribuire senza condizioni.

| Strumento | Raccolta | Che cosa ne prendiamo |
|---|---|---|
| Pianoforte Steinway B | VCSL (Versilian Studios) | 21 note, 3 forze |
| Violini, viole, violoncelli; flauto | VSCO 2 Community Edition | 18 e 10 note tenute, chiuse ad anello |
| Chitarra acustica | Shinyguitar (Karoryfer) | 17 note, 4 forze, 2 colpi |
| Basso elettrico | Black and Blue Basses (Karoryfer) | 21 note, 2 forze, 2 colpi |
| Batteria, quattro microfoni mescolati | Virtuosity Drums (Versilian Studios) | 10 pezzi, fino a 9 forze e 4 colpi |
| Mani, shaker, tamburello, campanaccio (nella batteria) | VCSL | 2-8 colpi |

- `suite/suoni/raccolte.sh` scarica, `fai.py` sceglie, taglia, accorda e scrive `<strumento>.sfz` coi campioni in Opus: 27 MB in tutto. Una voce registrata libera non l'abbiamo trovata.
- **Nel sistema** sono un file solo, `strumenti.tar`, nella release `suoni-N` (workflow «suoni», quando cambia `suite/suoni/VERSIONE`). Lo si scarica una volta, da «Scarica quello vero» sotto il suono della traccia (`desk/src/apps/diapason/suoni.rs`): a tratti che non fermano la scrivania, si riprende dopo un'interruzione, e l'ultimo tratto si scrive solo se l'impronta è quella scritta nel codice. Sta in `/Library/Audio`, uguale per tutti gli utenti. Cambiati i suoni: si alza VERSIONE e si aggiornano indirizzo, `NOME` e `FILE`.
- **Prendono il posto del suono calcolato** (`Patch::recorded`): nel brano non si scrive niente, quindi lo stesso brano suona anche dove il file non c'è. Uno strumento entra quando ha tutti i suoi campioni, anche mentre si suona.
- **Si apre solo ciò che si suona**: la mappa dello strumento, poi un campione per passo della scrivania (`Bank::record`, `Bank::step`). Ogni campione si apre lungo quanto la nota più lunga che lo suona, e con un canale solo se i due sono uguali: «Vento di mare» ne apre 145, 49 MB in memoria. Con meno di 48 MB liberi resta il suono calcolato e il pannello lo dice («Poca memoria. Riprova»); uno strumento che il brano non usa più lascia la memoria.
- **La mano**: gli accordi di chitarra e pianoforte entrano una corda dopo l'altra (`gen::sfasa`, 8 ms) e le tracce hanno «Umanizza», poco per chi tiene il tempo.
- L'ascolto si fa con `SUONI=cartella suite/target/release/examples/brano file.wav`.

## 5. Provare

- `cd desk && cargo test --release --lib diapason`; `cd suite && cargo test --release --features host diapason`.
- Immagini: `HAIKU_HOUR=21 desk/target/release/examples/preview 1680 1050 DIR diapason`.
- Nel kernel, in QEMU con una scheda HDA: `x86/scripts/test-diapason.sh`; gli strumenti registrati, dallo scaricamento all'ascolto dopo un riavvio: `x86/scripts/test-suoni.sh strumenti.tar`.

## 6. Che cosa manca, detto chiaro

- Il brano si calcola su un altro processore (`Engine::split`, [audio.md](audio.md) §6). «Vento di mare» prende circa un decimo di un core dell'host; in QEMU senza KVM i conti con la virgola sono molto più lenti, va a circa un quarto della velocità giusta e il suono è a pezzi.
- Una traccia si può suonare o cantare dal vivo con la latenza più bassa che c'è ([audio.md](audio.md) §2 bis): `Motore::vivo(&brano, Some(traccia))` la accende, `None` la spegne; `segui` va chiamata a ogni passo, anche da fermi; `nota` suona un tasto della finestra (le tastiere MIDI arrivano da sole); `ritardo` dà la latenza misurata, `dal_vivo` il livello e gli effetti saltati. Funziona anche col brano fermo. Mancano i comandi nella finestra.
- Cambiare il tempo mentre suona si sente quando si lascia il valore; volumi, panorami e tutto il resto subito.
- I campioni aperti restano in memoria interi finché la finestra è aperta: per una macchina con poca memoria vanno letti dal disco mentre suonano.
- Provato in QEMU, mai su un PC vero.
- Diapason gira dentro la scrivania, non isolato come le app piccole: va spostato fuori prima di aprire plugin di altri.
