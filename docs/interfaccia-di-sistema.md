# L'interfaccia come parte del sistema

Ivan, 21/12/2026: *«l'interfaccia e l'aspetto grafico devono aggiornarsi da soli in tutte le app di sistema, senza riscriverle: fissiamo mattoni e comportamenti, il sistema reagisce a queste regole»*.

**Idea in una riga.** L'app dice *cosa* c'è (una barra laterale con queste righe, un ispettore con questi campi, un pulsante «Salva»); il sistema decide *come* si vede e come si comporta (misure, colori di Carta e luce, scelta, scorrimento, tasti, forma, accessibilità). Cambi la regola una volta e cambiano tutte le app che dichiarano.

## 0. Principio (Ivan, 21/12/2026 13:11)

Non si riscrive app per app a ogni modifica grafica. Si **fissa l'identità e il comportamento standard nel sistema**; le app di sistema lo ereditano da sole. Elementi scritti apposta per una singola app vengono dopo.

Regole di lavoro che ne seguono:
1. **Valori standard nel sistema** (`Theme`, `lato.rs`, `ui.rs`, `desk.rs`): misure, stili, barre, ispettore, ricerca, menu, tasti, fili. Cambiarli lì cambia tutte le app, senza toccarle.
2. **Migrazione una tantum e minima**: un'app passa alla libreria una volta (dichiara dati) e non si ritocca più per i cambi grafici. Le barre laterali di 5 app sono già passate; non si aggiungono altri passaggi per app finché i mattoni di base non sono tutti fissati.
3. **Dove il sistema può farlo da sé non si chiede nulla all'app**: la cornice (titolo, cerchi, isole, ricerca, barra unica, riga in fondo) è già di sistema e vale per ogni app, anche isolata, con i soli record di `Declare`.
4. **Le app isolate ereditano via protocollo**: i mattoni nuovi (barra laterale, ispettore) arrivano come record di `Declare` (§4.5), non con codice per app.
5. **Ordine**: prima i mattoni standard (ispettore, elenco a riquadro, barra strumenti, record per le isolate), poi una sola passata di migrazione.

**Valori standard: `desk/src/stile.rs`** (fatto). Un punto solo per isola (6), colonne (220, 280), soglia della barra a fianco (560, la stessa per tutte: prima 520, 560 e 600 sparsi nelle app), contenuto minimo accanto all'ispettore (320), margini, spazio tra righe, altezze di riga (una, due, fitta). `ui::ISOLA/LATO/ISPETTORE` ora ne sono alias; `lato.rs` e le app di sistema (Impostazioni, Server, Dischi, File, Caratteri) li leggono da lì. Le app isolate ereditano per ora la cornice; barra laterale e ispettore arriveranno come record di `Declare` (§4.5) con questi stessi valori.

## 1. Cosa è già del sistema (da non rifare)

| Parte | Come la dichiara l'app | Dove |
|---|---|---|
| Barra del titolo (3 cerchi), nome, fogli | `title`, `tile` | `desk.rs` |
| Verbi in testa | `App::head` (record 5) | `app.rs` |
| Tasti barra laterale / ispettore | `App::lati` | `app.rs` |
| Ricerca nel titolo | `App::cerca`, `App::cerca_ferma` se resta aperta mentre si scrive altrove (record 10) | `app.rs`, `iso.rs` |
| Barra unica (strumenti nel titolo) | `App::riga` (record 9) | `app.rs` |
| ☰, menu contestuale, scorciatoie | `menus`, `context`, `claims` | `app.rs` |
| Riga in fondo | `App::status` (record 4) | `app.rs` |
| Avvisi, Orizzonte, isole, Indice | `Req::Notify`, ecc. | `desk.rs` |

Le app a cuore (`apps/*core`) dichiarano già tutto questo con `Declare`.

## 2. Censimento: dove le app disegnano ancora da sé (21/12/2026)

Contato sul codice (`desk/src/apps/*.rs`).

| Cosa | Chi la disegna a mano | Stato |
|---|---|---|
| **Barra laterale** (isola, righe, scelta, scorrimento) | Impostazioni, Server, Dischi, File, Caratteri, Anteprima (pagine) | **fatta** per Impostazioni, Server, Dischi, File (Luoghi) e Caratteri (§4.1); restano Anteprima (miniature) e l'albero Cartelle di File |
| **Barra degli strumenti** | File (`toolbar`), Browser (`toolbar`, `draw_bar`) | solo la riga si sposta nel titolo (barra unica); il disegno è dell'app |
| **Ispettore** (etichetta sopra valore) | File, Foto, Anteprima | `ui::campo`/`ui::chiudi` comuni, ma l'impaginazione è a mano |
| **Pulsanti** | Tools ne ha uno suo; Server e Dischi ora danno a `ui::tasto` solo il peso | `ui::button` e `ui::tasto` |
| **Campi di testo** | Server (`field`), File, Griglia, Impostazioni | `ui::TextField` comune, il fondo e il filo no. Cursore, scelta, Copia, Taglia, Incolla, Annulla e Ripeti (`Storia`, a parole; le password no) li fa il sistema per la casella del titolo, per i campi in `App::campi` e per quelli delle app a comandi (`apps/caselle.rs`) |
| **Interruttori** | Impostazioni, Server, Installer, Browser | `ui::toggle` comune: bene |
| **Gruppi/elenchi a riquadro** | About, Dischi, Caratteri, Server, Impostazioni | **fatti**: `desk/src/gruppo.rs` (§4.3) |
| **Schede (tab)** | File, Browser, Terminale | `Req::Tab` + linguette del sistema; il contenuto è dell'app |
| **Avvisi nell'app** | 8 app | `ui::toast`/`notice` comuni: bene |
| **Scrollbar** | 9 app | `ui::scrollbar` comune: bene |

Lettura: i *pezzi piccoli* (pulsante, interruttore, scrollbar, avviso) sono già comuni. Quello che le app ripetono e che si scosta è la **composizione**: barra laterale, ispettore, riga di elenco con segno/testo/stato, gruppo con filo. Lì conviene lo strato dichiarativo.

## 3. Le tre regole dello strato

1. **L'app dichiara dati, non pixel.** Righe, gruppi, campi, verbi: strutture (`Vec<El>`), mai coordinate.
2. **Il sistema tiene lo stato di vista**: scorrimento, larghezza, scelta, zone di clic, fuoco. L'app riceve solo «è stato scelto *id*» (lo stesso `u16` dei menu: `menu(id)`).
3. **La forma la decide il sistema**: la stessa dichiarazione fa un'isola sulla scrivania, un elenco a tutta pagina sul telefono, righe da 44 al tocco, una colonna di testo nel terminale. Le soglie (520 punti per la barra a fianco, 220 e 280 le colonne) sono costanti del sistema, non dell'app.

## 4. I mattoni

### 4.1 Barra laterale dichiarata — **fatta** (`desk/src/lato.rs`)

```rust
let l = self.lato.isola(p, col, &th);                 // isola del sistema
let els = [El::Occhiello("Dispositivi".into()),
           El::Voce(Voce::new(id, Segno::Tessera(Sym::Disk, rgb), "Samsung", on).sotto("1 TB".into(), false)),
           El::Filo,
           El::Voce(Voce::new(id2, Segno::Sym(Sym::Back), "Tutte", false).punto(Some(th.green)))];
self.lato.righe(cx, p, l.y + 12, &els);                // righe, scelta, scorrimento
// down:  self.lato.hit(x, y) → id        wheel: self.lato.wheel(x, y, d)
```

Il sistema decide: isola a 6 dai bordi con angoli concentrici; riga alta `row_h + 2` (a due righe: `fs·5/2 + 14`), passo 2; scelta a pillola d'accento; **segno** nudo o **tessera tonda piena** col segno bianco (concentrica alla pillola); **punto di stato** a destra (in riga scelta prende l'inchiostro, così non sparisce sull'accento); occhielli e fili; rotella e zone di clic.

Il mattone ha anche i **comportamenti dell'app** (Ivan: le app possono personalizzare, ma sopra la libreria): `righe_con` prende un predicato «caldo» (passaggio o trascinamento, i Luoghi di File), un gancio che disegna i `Segno::Altro` (icone vere dei file, etichette colorate), `fino(b)` per lasciare posto a un altro pannello (Cartelle), `Voce::barra` (spazio usato), `fitta` (elenchi lunghi), `carattere` (nome nel suo carattere), `mostra` (porta in vista una riga con le frecce) e id generico (`Lato<Id>` per File).

Migrate: Impostazioni (pixel identico, salvo il punto di stato), Server, Dischi (le tessere dei dischi da quadrate a tonde, come in tutto il resto), File (Luoghi, con rotella) e Caratteri. Tolte ~120 righe di disegno a mano.

### 4.2 Ispettore dichiarato — *regola fatta, dichiarazione prossima*

**Regola (Ivan 21/12/2026, scelta «sopra il contenuto»)**: lo stesso comportamento della barra laterale. Se l'ispettore non ci sta a fianco (foglio sotto `ISPETTORE + CONTENUTO_MIN`), il suo tasto lo apre sopra il contenuto, da destra, con velo e ombra; Esc o un clic fuori lo chiudono; il tasto c'è sempre. Fatta in File (`info_sopra`, prova `l_ispettore_stretto_si_apre_sopra_il_contenuto`); le altre app la erediteranno con la dichiarazione.

Stessa forma: `Ispettore { titolo, campi: [(etichetta, valore)], azioni }`; il sistema mette la × (`ui::chiudi`), l'etichetta piccola sopra il valore, il margine, lo scorrimento, e sulle forme strette lo porta sopra il contenuto. Primi: File (Proprietà), Foto, Anteprima.

### 4.3 Elenco a riquadro — *fatto* (`desk/src/gruppo.rs`)

Impostazioni, Server, Dischi, Informazioni, Caratteri e Installa danno le righe, il sistema le disegna e dice dove si toccano:

```rust
let v = [Riga::new("Foto di famiglia", "/dischi/dati").segno(Segno::Tessera(Sym::Folder, blu)).fine(Fine::Freccia).scelta(true)];
let y = gruppo::titolo(p, x, y, w, "Condivisioni", th);
let (zone, y) = gruppo::righe(p, icone, (x, y, w), &v, th); // per ogni riga: dove si tocca, il posto in fondo
let y = gruppo::nota(p, x, y, w, "Che cosa comporta.", th);
```

- **Titolo**: l'occhiello di luce. **Segno**: tessera tonda, sigla, segno nudo o punto. **In fondo**: dato, pillole, freccia, o il posto per il controllo dell'app (`Fine::Posto`).
- **Altezza**: una sola per gruppo, `row_h + 18` con note, segni o controlli, `row_h + 8` per i soli dati. Margine 14, fili da margine a margine.
- **Dove è stretto** decide il sistema: il dato che non sta accanto al nome passa sotto; la nota lunga usa tutta la riga e il dato sale accanto al nome; le pillole passano nella nota, per tutte le righe insieme.
- **Scelta**: `ui::scelta` (velo e filo di luce); la capsula piena resta alla barra laterale e ai menu. I fili accanto alla riga scelta spariscono.
- L'app che disegna le righe a una a una (Impostazioni, che le ricorda per le frecce) usa `riquadro` e `riga`. Gli elenchi lunghi e le tabelle restano di `elenco.rs`.
- **Le parole di altri** (titoli di pagine, reti, file) non si traducono: `Riga::vera`, e `MenuItem::vera` nei menu.
- Il Browser lo usa per Protezione, cronologia, segnalibri e scaricati (22/12/2026).

### 4.4 Barra degli strumenti — *poi*

`Strumenti { voci: [(segno, parola, tasto, id)] }` al posto del disegno di File e Browser: il sistema mette capsula, cartellino, e la sale nel titolo da sé (la barra unica oggi chiede all'app le misure della riga).

### 4.5 Per le app isolate

**Barra laterale: fatta** (22/12/2026). Il cuore dell'app usa `haiku_testo::draw::Lato` (`largo`, `isola`, `occhiello`, `filo`, `voce`), che scrive il comando di disegno 14; la scrivania lo disegna con `lato::Voce::disegna`, lo stesso pezzo di File e Impostazioni. Usato da Telefono, Posta, Appunti, Password, Gestionale, Officina e Calendario; Contatti e Messaggi hanno l'isola con le persone dentro. Le misure arrivano da `Metrics::misura`, col dito comprese.

**Riga scelta negli elenchi del contenuto**: `ui::scelta` (velo e filo di luce, curva 8, passaggio del puntatore), per i cuori `draw::scelta`. La capsula piena resta a barre laterali e menu.

**I due posti: fatti** (22/12/2026, `haiku_testo::Posti`, `apps/testocore/src/posti.rs`). Il cuore tiene un `Posti` (`default` = barra laterale e ispettore, `lato()` = solo la prima), gli passa ogni tasto e chiede `larghi` (le colonne a fianco), `opera` (l'isola in mezzo), `sopra` (il posto aperto sopra, dove a fianco non ci sta). F9, Ctrl+Alt+I, la ×, Esc, il clic fuori e i tasti nel titolo (record 14 → `App::lati`) sono già fatti; sul telefono i due tasti stanno nella riga del titolo, anche per File. L'isola dell'ispettore è `draw::aspetto`. Li usano Officina, Gestionale, Telefono, Posta, Appunti, Password e Calendario: `Posti::lato(da)` dice da che larghezza la barra sta a fianco, `se(c)` la toglie dove una pagina prende tutto (telefono, Focus). La barra si scrive fra `barra` e `fine` e, se è più lunga dell'isola, scorre (la rotella porta la colonna: `iso::rotella`). Sul foglio stretto le pagine sono `draw::pagina`: ‹ nel titolo e il loro nome.

**Il bordo si trascina** (22/12/2026, `ui::posto`/`ui::bordo`, `Drag::Bordo` in `desk.rs`). Nel vuoto fra il posto e l'opera il puntatore diventa la freccia doppia e compare una maniglia, di luce mentre si tira; due clic rimettono la misura di partenza. La larghezza la tiene il sistema, app per app (riga `posti` dei tavoli salvati): barra 160-400, ispettore 220-480, all'opera sempre 320 (`haiku_testo::posti::larghezze`, una regola per tutti). Le app interne la chiedono con `ui::larghi(p, w, su)`; quelle a cuore la ricevono come `K_SYS | SYS_LATI | l << 12 | r` e `Posti` fa il resto.

**Il posto sotto** (22/12/2026, `ui::sotto`, prima app il terminale di File). Un'isola uguale agli altri posti, dalla barra laterale al bordo destro: nome in occhiello, × e il suo tasto nel titolo (`pannello-sotto`) prima di quello dell'ispettore. Parte da un terzo dell'opera (al più 260), il bordo la tira da 120 in su, due clic sulla testa la portano a tutta altezza e la rimettono com'era. `ui::alto(p, h)` dà l'altezza scelta, `ui::sotto(p, ic, col, nome, th)` disegna e dà il dentro e la ×, `ui::sopra(p, r, k, th)` è la barra o l'ispettore che passa sopra l'opera dove non ci stanno.

**Chi ha un posto lo dichiara**: `App::lati` = barra, ispettore, sotto, ognuno col verbo di menu che lo apre e se è aperto. Da lì il sistema fa i tasti nel titolo, F9 e Ctrl+Alt+I, anche nelle app che non li ascoltano (Impostazioni, Server, Caratteri).

**Pezzi senza parole** (comando 14, `Cmds::pezzo` in `apps/kit.rs`): 3 fondo di una riga, 4 isola dell'ispettore, 6 cursore (`ui::slider_foc`), 7 anello attorno a una figura scelta (`ui::anello`). Li usano Foto e Musica, che non hanno un cuore: i ritocchi e le Proprietà di Foto sono l'ispettore di tutti, e i cursori si tirano.

**Zona che scorre** (comando 15, `draw::scorre` … `scorsa`): ritaglio, spostamento e barra di scorrimento li fa il sistema, i clic tornano al loro posto. La usano la barra laterale e le righe del Gestionale.

**Un numero nel tempo** (comando 27, `ui::andamento`, `draw::andamento`): linea di 2 punti, velo sotto, il punto di adesso; con la griglia un filo a ogni quarto. Dove il valore manca la linea si interrompe. Prima app il Monitor attività.

**Cartellino** (comando 28, `draw::cartellino`): fermandosi su un riquadro il sistema dice che cos'è, anche dentro il contenuto di un'app isolata.

**Domande**: `draw::domanda` (velo, foglietto con curva 14), poi `campo` e i due pulsanti, «Annulla» a sinistra e il verbo a destra.

## 5. Come si migra un'app

1. Sostituisci il disegno della barra con `Lato::isola` + `righe` (§4.1); il clic con `hit`.
2. Ricorda `togli()` se la barra può sparire (finestra stretta, F9), così non restano zone di clic.
3. Confronta prima e dopo con `desk/examples/preview` (stessa scena, `HAIKU_HOUR=12`) e prova i test (`cargo test --release`). Per vedere l'effetto di un mattone su più app insieme c'è il **banco di prova** (Ivan 21/12/2026): `design/banco/fai.sh` rifà File, Carta, Officina, Musica e Moviola (dalla vecchia scrivania creativa) di giorno, di sera, strette e sul telefono, in una tavola (scena `banco` di `preview`).
4. Se una regola dell'app contraddice quella del sistema, vince il sistema; se la regola nuova è meglio, si cambia `lato.rs` e si aggiorna il manuale (§7).

## 6. Ordine delle app (rivisto: vedi §0, nessuna riscrittura per app a ogni cambio)

Banco di prova (Ivan): File, Anteprima, Carta, Testo, Terminale, Griglia. Poi le altre con le barre a mano. Prima i mattoni 4.1-4.2 su Impostazioni, Server, Dischi (fatto) e File, Caratteri, Anteprima; poi 4.3 su Server e Dischi; poi 4.4 su File e Browser.

## 7. Coordinamento

I thread «Ridisegnare barra del titolo e chiusura» e «Rivedere le app una per una» toccano `desk.rs` e le stesse app: il nuovo codice sta in un file a parte (`lato.rs`) e nelle app cambia solo la funzione che disegna la barra, per non litigare.

## 8. Menu (Ivan 21/12/2026: coerenza profonda di misure e curve)

Ogni menu (tasto destro, isola dell'app, ☰, «Apri con», popup delle sottocartelle di File) è carta con la **curva delle isole** (`Theme::radius`), `MARGINE_MENU` (6) di margine, righe `stile::riga`, la voce sotto il puntatore in una **capsula** di luce piena con parole bianche, il tasto a destra in inchiostro 3. Fatto in `paint_menu`, `paint_accanto` e nel popup di File. Resta: popup del Browser (select) e i menu di File per rilascio/path sul menu di sistema vero (oggi un disegno a parte con le stesse misure).

**Un menu solo** (22/12/2026): un'app che vuole una tendina non la disegna, la chiede: `App::chiede` torna `Chiede::Menu(voci, x, y)`, il sistema apre il suo menu (tastiera, scorrimento, bordi dello schermo) e la voce scelta arriva a `App::menu`. Così le sottocartelle di File e i campi a scelta delle pagine web. Ciò che non è un menu ma sta sopra il foglio (Protezione, i suggerimenti dell'indirizzo, le domande di Dischi) è un `ui::foglietto`: ombra, carta e filo. Quanto manca o quanto è pieno è `ui::avanza`.

## 9. Testi (Ivan 21/12/2026: «coerenza profonda di dimensione, grassetti, colori»)

Una scala sola, in `stile.rs`: **`corpo`** (`Theme::fs`) per tutto ciò che si legge come contenuto o nome: nome della finestra, testo della ricerca, nomi dei file (griglia e albero), righe della barra laterale, briciole del percorso, voci dei menu; **`nota`** (`fs_small`) per ciò che accompagna: occhielli, stati, seconde righe, tasti. I titoli di pagina (`fs_title`) solo dentro il contenuto. Il nome è in grassetto; la parola dell'app e le note in inchiostro 2 o 3. Prima il nome della finestra era il 110% del corpo e i nomi dei file e le briciole erano `nota`. Nuove app e nuovi pezzi usano `stile::corpo/nota`, mai un numero.

## 10. Ricerca del titolo: la lente si allarga sul posto

Se la ricerca è solo lente (poco spazio o barra unica) il clic la **allarga in casella nello stesso punto**, verso sinistra, e gli elementi accanto (verbi, strumenti) si spostano o si ritirano; un clic fuori o Esc la riportano lente. Se c'è spazio resta casella. Scena di prova: `preview … lente`.

## 11. Il pallino del titolo racconta il documento

Fra il nome e l'app nel titolo (`Nome · App`) il punto è un pallino con stato (`App::stato`, `app::Stato`). Scelta di Ivan 21/12/2026: **quieto, si accende solo se serve**. Salvato: il punto di sempre, inchiostro 3; verde per un secondo dopo ogni salvataggio. Da salvare: **anello** ambra. Cambiato altrove (il file sul disco è più nuovo): **mezzo pieno**, in luce. Non si riesce a salvare: **pieno** corallo. Colore e forma insieme (rosso e verde si confondono). Solo dove c'è un documento. Fatto per Testo, Carta, Griglia e Scena (`dirty`); le altre app lo ereditano dichiarando `stato()`. Superato ed errore sono pronti ma nessuna app li emette ancora; manca il lettore di schermo che dice lo stato a parole. Scena `pallino`.

## 12. Curve

Tutto ciò che sta su una riga (`ui::button`, `icon_button`, `segmented`, `search_field`, `TextField`) è una **capsula** (angolo = metà altezza, margine interno `h/3`); i contenitori sono concentrici: foglio 20, isole e menu 14, riquadri nelle isole 8 (`stile::CURVA_RIQUADRO`). Restano da portare i controlli disegnati a mano nelle app (`button` di Server e Dischi, i campi del percorso di File).

## 13. Barra del titolo e barra sotto personalizzabili (primo giro fatto: verbi e righe sotto)

Ivan (21/12/2026): come le app del Mac: la barra del titolo e la barra sotto la finestra personalizzabili in cosa mostrare e come, con elementi contestuali; una o due righe di schede nel titolo, anche schede fisse; sotto la finestra nessuna barra, una o due con più informazioni (il Finder).

**Idea.** L'app non disegna: dichiara. Il sistema tiene le preferenze per persona e per app.
- **Titolo**: `App::elementi() -> Vec<Elemento>` (voci che l'app offre: verbi, viste, ricerca, ispettore, percorso, scheda…). La persona sceglie quali mostrare e in che ordine (menu «Personalizza la barra…», trascinando, come il Finder); il sistema le salva (`Config`) e adatta alla forma. Default = quello di oggi.
- **Righe di schede**: `Fogli` (già `Req::Tab`) ottiene fino a 2 righe sotto il titolo; **schede fisse** (a sinistra, solo segno) separate da un filo dalle altre; le schede possono stare nel titolo (come oggi) o in una riga propria.
- **Barra sotto**: `App::stato_barra() -> Vec<Info>` (conteggi, percorso, dimensione, zoom…); la persona sceglie 0, 1 o 2 righe e quali informazioni; la riga in fondo di oggi è il caso «1 riga, stato».
- **Chi**: il sistema disegna e ricorda; le app dichiarano solo gli elementi. Prima in File e Testo (banco di prova), poi le altre ereditano.

**Passi.** 1) modello dati (`Elemento`, `Info`, preferenze in `Config`); 2) «Personalizza la barra» (foglio con elementi disponibili e trascinamento); 3) righe di schede e schede fisse; 4) barra sotto a 0/1/2 righe; 5) record di protocollo per le app isolate. Tocca `desk/fogli.rs`: da fare con il thread della barra del titolo.

**«Personalizza la barra…»** (`desk/src/desk/barra.rs`, bibbia §7; tasto destro sul titolo o menu Finestra). Sotto l'intestazione scende un cassetto con quello che l'app sa già fare: i pezzi della sua riga (`App::pezzi`), i verbi (`App::head`) e le voci dei menu che hanno un segno, loro o preso dal tasto (`SEGNI`: Ctrl+C è sempre Copia). Le app non dichiarano nulla di nuovo, quindi vale anche per quelle isolate.
- **Gesti**: un clic mette o toglie; trascinando si mette dove serve, si cambia ordine, si porta fuori. «Filo» separa due gruppi. Coi tasti: frecce o Tab, Invio, Maiusc+←→ per l'ordine, Esc chiude. «Come all'inizio» rimette tutto. Senza cassetto: tasto destro su un verbo › «Togli dal titolo»; tasto destro sulla barra in fondo riapre il cassetto.
- **Mostra** segni, o segni e parole (`PAROLE` fra i `nascosti`). **Barra in fondo**: nessuna, una riga, due righe (`sotto_app`).
- **Pezzi**: indietro e avanti, vista, dividi e percorso di File si tolgono ma tengono il loro posto; `App::senza` dice all'app quali, `App::pezzo_in` quale c'è sotto il puntatore.
- **Dove si ricorda**: per app, nei tavoli: righe `titolo` (i verbi in ordine, 0 = filo), `barra` (tolti e parole), `sotto`.
- Il Browser ha la riga dell'indirizzo sua: si sceglie solo la barra in fondo. Sulla console i soli segni col nome in alto; sul telefono non c'è.

**Schede fissate (Ivan 21/12/2026: la seconda riga tiene le fissate).** Fatto: «Fissa la scheda» / «Libera la scheda» nel menu del titolo dei fascicoli (`Win::fissa`), le fissate stanno prime, Ctrl+W e «Chiudi» non le chiudono, si ricordano nei tavoli (bit 29 del campo del fascicolo).

**Righe delle schede** (`desk/src/desk/schede.rs`, bibbia §7). Una scheda è un foglio del fascicolo: l'app non sa di averne, chiede solo `Req::Tab` (con dentro cosa riaprire, `App::restore`) o ha la voce «Nuova scheda». Il sistema decide dove vanno: nel titolo come una capsula di parole finché ci stanno e gli strumenti non salgono, se no in una riga propria (36, capsule 28; a tocco 44); le fissate su incavo in una riga sotto (32, capsule 24, segno e nome). `Desk::righe_h` è la loro altezza, animata in 200 ms, e il contenuto dell'app parte da lì.
- **Gesti**: × al passaggio, «+» in fondo, tasto destro (fissa, separa, chiudi), rotella per scorrere; trascinando: di lato cambia ordine (`Win::ord`), giù si fissa, su si libera, lontano diventa un foglio a sé. «Riga delle schede» nel menu del titolo la vuole sempre.
- **Tasti**: Ctrl+T, Ctrl+W (non le fissate), Ctrl+Tab e Ctrl+PagSu/PagGiù girano (Ctrl+Tab resta all'app se è una sua voce di menu, come la vista divisa del Terminale), Ctrl+Maiusc+T riapre le ultime 16 (`Req::Riapri`).
- **App**: `App::segno` dà il segno della scheda, `App::qui` la cartella o il file da ritrovare nei tavoli. File non ha più schede proprie. Nell'isola in basso un fascicolo è una voce sola, quella davanti.
- Su telefono, console e menu a tasti restano le linguette nel titolo con «+N». Il Browser tiene le pillole accanto all'indirizzo; le sue fissate vanno nella riga.

**Portare col puntatore** (`desk/src/desk/porta.rs`, bibbia §7). L'app dice cosa porta (`App::carried`: i file e il riquadro da cui vengono), lo disegna sollevato (`paint_carried`), dice in che cartella cadrebbe (`posa`) e lo riceve (`riceve`). Il sistema fa figura, gettone, numero, anello, cartellino, Ctrl, Esc, le soste di 0,8 s, lo scorrimento ai bordi e «Annulla». Oggi lo dichiara File; restano le schede di Appunti e Gestionale, che si portano ancora da sé, e il menu col tasto destro.

**Passaggio e pressione** (`Painter::tocco`). Un controllo del sistema (`ui::button`, `icon_button`, `segmented`, `segmenti`, `riga`) chiede al pittore se il puntatore è sopra o premuto: 0, 1, 2. Il pittore segna anche dov'è il controllo (`caldi`), così la scrivania mostra la freccia anche dentro una pagina che si scrive; a ridipingerlo quando si accende pensa da sé (`docs/render-cache.md` §4). L'app non fa nulla: chi usa i mattoni ha già tutto. Nel foglio dietro gli strumenti ricevono un tema grigio (`paint_foglio`) e la scelta è un velo (`Painter::dietro`).

**Anteprima rapida e tasti sopra il video** (`desk/src/desk/rapida.rs`, `player::Velo`). L'anteprima è un foglio con la sua testa (cerchio corallo, «Apri con», nome); brani e video suonano coi tasti del player. `Velo` è il pezzo per chi mostra un video: tiene zone, trascinamento, il volume che si apre sul posto e i tasti che se ne vanno dopo 2 s; le misure nuove sono `Misura::Sopra` e `Misura::Scheda`. In Musica un video riempie il foglio allo stesso modo: è `player::Visione` (disegno, clic, tasti), usata dalla Musica della scrivania e dalle app isolate che dichiarano il record 13. Sul telefono la riga è `Misura::Dito`; chi vuole il riproduttore intero mette `Striscia::sale`, e toccando il brano sale `Misura::Intero` (`intero`, `chiudi`, `muove`).

**Fogli al buio** (`App::buio`). L'app dice che il foglio sta al buio e il sistema lo disegna tutto, testa compresa, coi colori della sera a ogni ora. Con `App::bare` a schermo intero resta solo il contenuto, e il puntatore fermo da 2 s se ne va.

**Campi e pulsanti** (`ui::tasto`, `ui::Peso`, `ui::tendina`, `TextField::campo`). Il pulsante ha un peso: normale, principale, grave (rosso, per ciò che non si annulla), quieto, spento, e i due dei tastierini (cifra, incavato); col fuoco ha l'anello staccato di 2. Le app a comandi usano le stesse cose da `haiku_testo::draw`: `campo`, `campo_con` (comando 12), `button`, `tasto` (comando 3), `VELO` sotto una domanda. Un campo dà da sé la barra a I (`Painter::scrivibile`). Anche in un'app a comandi la casella la tiene il sistema (`desk/src/apps/caselle.rs`): cursore in mezzo, scelta col puntatore e coi tasti, doppio clic, Copia, Taglia, Incolla, Annulla. Il cuore continua a scrivere e cancellare solo in fondo: il sistema gli manda i soli tasti che portano allo stesso testo, e se una lettera non la vuole la toglie anche lui. Restano al cuore le frecce ai due capi e i testi oltre 250 byte. I cuori non cambiano. Un testo a più righe (il messaggio di Posta) è `haiku_testo::draw::riquadro` (comando 17), disegnato da `TextField::riquadro`: a capo per parole, frecce su e giù, triplo clic per il paragrafo, rotella. Il cuore passa i tasti a `haiku_testo::scrivi`, e il sistema gli dice dove scrivere (`SYS_TESTO`) e quanto togliere (`SYS_VIA`): così si corregge in cima a un testo lungo con due tasti. Oltre 15.000 byte lo mostra il cuore. Scena `riquadro` di preview. Un testo solo si può vedere in due posti, ognuno con la sua `Vista`: la cella di Griglia e la riga in alto; il cursore sta dove si è toccato. Le viste di un'app isolata sono i segmenti del sistema: `segmenti` in `haiku_testo::draw`, `Cmds::segments` in `apps/kit.rs` (comando 13). «Annulla» sta a sinistra, il verbo a destra.

## 14. Una ricerca sola e l'Indice aperto (Ivan 21/12/2026)

La ricerca del sistema è **una**: l'Indice. I vecchi pannelli Spotlight e Launchpad non ci sono più; Super, Super+Spazio, la lente in alto e le lettere scritte in Visualizzazione attività o sulla scrivania senza fogli davanti portano tutte lì. I risultati stanno in tre gruppi (App, File, Comandi e impostazioni), con le lettere trovate in grassetto (`ui::trovato`).

**Indice aperto** (`desk/src/desk/indice.rs`): una pagina a tutto schermo; aperta, la scrivania sotto non si disegna. Le app stanno su **scaffali** col nome; trascinando si riordinano, una sull'altra fa una cartella, sull'Orizzonte si fissa, in fondo nasce uno scaffale nuovo. Lo stesso si fa coi tasti («Sposta», frecce, Invio) e dal menu; tutto si annulla (Ctrl+Z o «Annulla»). L'ordine si salva coi tavoli, solo se diverso da quello di partenza: righe `scaffale Nome|File|Ufficio:Carta,Griglia` e `fisse …`. Un'app nuova del sistema va da sola nello scaffale della sua famiglia.

*Come si apre* (`desk/src/desk/apertura.rs`, Ivan 21/12/2026). Un tempo solo, `ia_ms` da 0 a 420, con gli stessi numeri di `APERTURA` in `design/banco/indice-aperto.js`: le tre isole crescono fino alla loro colonna e si saldano, i fogli (una foto ciascuno, `Painter::foto`) tornano nel loro nome in basso, righe e tessere compaiono dove la carta è già arrivata (`Apre::inchiostro`). `pagina()` dice se è aperta, `ia_vista()` se si vede ancora mentre si chiude; `ia_gira` riparte da dov'è, così a metà si torna indietro senza scatti. Un fotogramma costa meno di uno della scrivania con tre fogli.

*Il vetro*. Con le isole trasparenti lo sfondo della pagina è quello della scrivania sfocato (`Painter::sfoca`, 9 passate) sotto il velo della carta, 55% di giorno e 65% di sera: `vetro_pronto` lo rifà solo quando cambiano sfondo o luce, aprendo si copia. Sul vetro si scrive solo d'inchiostro (`ia_tema`). Col contrasto alto resta la carta.

*I colori delle isole* (`desk/src/desk/isole.rs`). `Tinta` dice con che cosa si scrive su un'isola: voci, contrario, velo di chi sta davanti, velo al passaggio. Di carta sono i colori del tema; trasparenti, `tinte` misura la luce media sotto ognuna delle sei isole e sceglie voci scure o chiare. Dietro il nome del foglio davanti c'è un velo solo (`velo_ora`): cambiando foglio scorre fino al nome nuovo in 200 ms e si ridisegna solo l'isola al centro.

*Tante app*. La colonna delle app non scorre: `ia_el` mette gli scaffali interi, uno dopo l'altro, in più pagine, e i pallini dei tavoli diventano quelli delle pagine (`ia_pallini`). Si volta con la rotella (una per gesto), i pallini, trascinando, PagSu e PagGiù, le frecce oltre l'ultima riga; un'app tenuta 0,8 s sul bordo della colonna o su un pallino volta pagina.

Non ancora: il punto di luce sulle app appena installate e il campo `famiglia` nel `.hpk`, perché le app installate non compaiono ancora nell'Indice. Scena di prova: `preview … indice`.

**Cartellini**: `paint_tip` è d'inchiostro con le parole color carta, ovunque.

## 15. Il player e i controlli a parole

**Player** (`desk/src/player.rs`): uno solo. Chi suona scrive in `Media` (titolo, autore, posizione, durata, casuale, ripeti); il sistema disegna copertina, tasti, tempo e volume con `player::draw` in tre misure (`Barra`, `Riga`, `Corta`) e traduce i clic con `player::premi` in `Media::cmd` (1 play/pausa, 2 successivo, 3 precedente, 4 casuale, 5 ripeti) e `Media::vai` (punto del brano). Lo usano le Regolazioni, lo schermo bloccato e, in fondo al foglio, `player::Striscia`: la Musica della scrivania e quella isolata (`apps/musica`), che dichiara il record 12 e non disegna più niente del player (docs/app-sandbox.md).

**Cursore**: `ui::slider_num` aggiunge al cursore il segno a sinistra (un clic: muto, o la luce al minimo) e il valore in numeri a destra; `ui::slider_zone` dà le stesse zone per i clic. **Selettore a parole**: `ui::segmenti` (posto proporzionato alle parole) e `ui::segmenti_in` (zone già decise). Usati in Impostazioni, Proprietà e nell'Indice piccolo.

## 16. Il Foglio del giorno e lo schermo bloccato

**Foglio del giorno** (`desk/src/desk/giorno.rs`; clic sull'ora o Super+N). A sinistra gli avvisi, uno per app («e un altro da Luca»), con la × al passaggio, Silenzio e «Cancella tutti»; a destra il giorno, il mese (‹ ›, o PagSu e PagGiù; un clic su un giorno ne mostra il programma, un clic sulla data torna a oggi), quel che c'è in programma e la prossima sveglia. Senza avvisi resta solo il giorno; in piedi (telefono) gli avvisi stanno sopra. `giorno_layout` e `giorno_pezzi` danno le misure al disegno, ai clic e alle frecce.

**Il programma lo dichiarano le app**, con gli avvisi a tempo che già c'erano (record 7, `Req::Alarms`, «Titolo: resto»): Orologio le sveglie, Telefono i promemoria e ora il **Calendario** i prossimi 32 eventi (`Cal::in_arrivo`). Così il sistema li mostra anche a Calendario chiuso e avvisa quando un evento comincia. Un evento del Calendario alle 0:00 dura tutto il giorno: non suona e resta fino a sera. Limite: i giorni passati non hanno il puntino, perché l'app dichiara solo quel che deve venire.

**Schermo bloccato** (`desk/src/desk/blocco.rs`): lo sfondo con un velo d'inchiostro e senza le finestre, data e ora in `Face::Ora` (Inter 200, solo cifre, 3 KB), gli ultimi due biglietti e il player (`Misura::Corta`) di carta, in fondo avatar e password in una capsula. Il tondo di luce entra come Invio, anche col dito; un clic sull'avatar passa all'utente dopo. Niente più vetro.

Scene di prova: `preview … giorno` e `preview … blocco`.

**Tasto destro nelle app isolate:** un menu dichiarato senza nome (`d.menu(b"")`) non va nel ☰: è quello del tasto destro.
All'app arriva prima un clic con `KEY_SHIFT | 1 << 25`, per scegliere la voce lì sotto (`apps/musica`).
