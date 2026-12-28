# Carta e luce: identità e concetti della scrivania

> Regole vincolanti per `desk/` (x86, ARM64, telefono), decise con Ivan il 12/12/2026.
> Ricerca, alternative scartate e bozze: Doc «HaikuOS: aspetto grafico e personalizzazione»
> (<https://claude.ai/artifact/BcmRSoC3eFbFNqhHbvCqgq>). Il GBA resta su [graphic-bible.md](graphic-bible.md).
> Il 14/12/2026 Ivan ha approvato le otto scelte sui concetti della scrivania (comandi, tasto destro,
> Orizzonte, tavoli, sera, assistente, tasti nei giochi, comodità), già scritte in §2-§5. Ricerca su
> 60 anni di interfacce: Doc «HaikuOS: concetti della scrivania» (<https://claude.ai/artifact/FqQsymXFnvhnBoMhdrP1cu>).
> Valori, icone, componenti e schermate di ogni forma: [manuale-design.md](manuale-design.md) (17/12/2026).
> Seguito del 14/12/2026 su intestazione, barre, menu, avvisi e ritagli: Doc «HaikuOS: barre, menu, avvisi e
> ritagli» (<https://claude.ai/artifact/3iwjnPFadEHevNsCFR4FjM>). Lo stesso giorno Ivan ha approvato le sue sei
> scelte: terracotta solo per l'attenzione, intestazione ibrida, chiudere = chiude e sigilla, app solo dichiarate,
> quiete con appuntamenti alle 9, 16 e 19, parole con pochi segni. Sono scritte in §1, §2, §4 e §5.

## 1. Regole

1. **Non una copia di macOS.** Niente pallini rosso-giallo-verde, dock che si ingrandisce, vetro, nomi Apple (Spotlight, Launchpad, Mission Control).
2. **Familiare, ma un livello sopra.** Il gesto resta quello che conosci, cambia quello che succede. Ogni gesto nuovo ha sempre anche quello classico.
3. **Leggero.** Ogni disegno si calcola una volta e si richiama dalla cache ([render-cache.md](render-cache.md)); niente trasparenze continue.
4. **Il sistema disegna, le app dichiarano.** Ogni app dichiara in un solo elenco i suoi verbi, le categorie dei suoi avvisi e i suoi ritagli, fatti solo di dati. Intestazione, barre, menu, avvisi, ritagli, Cerca e lettore di schermo li disegna il sistema: lì il codice dell'app non gira. Nessun comando sta in un solo posto; nei posti fissi un verbo che non si può usare si spegne e dice perché.
5. **Parole con pochi segni.** Nelle barre icona e parola, nei menu quasi solo parole. I nomi sono di carta (ritaglio, biglietto, cartellino, penna, Foglio del giorno, Pannello rapido), e Cerca capisce anche quelli comuni (widget, notifiche, non disturbare).

![Carta e luce alle quattro ore](../design/screens/identity/carta-e-luce.png)

## 2. Aspetto

Fogli di carta su un tavolo: carta, inchiostro e sigillo sono fissi; la luce cambia con l'ora.

| Elemento | Regola |
|---|---|
| Luce | 4 tavolozze (sotto); dissolvenza di qualche minuto tra due ore. La sera la carta si attenua e si scalda; il tema scuro (tavolozza Notte) è una scelta o un'opzione di accessibilità. Si può fissare una luce |
| Colore forte | Il terracotta del sigillo, solo per ciò che chiede attenzione (sensore acceso, allarme, app bloccata). Fuoco, selezione e accento di base sono d'inchiostro; il terracotta resta sceglibile come accento. I colori pieni delle app solo per icone e giochi |
| Angoli | 6 px; il sigillo è tondo |
| Ombre | Nessuna: alone morbido del colore dell'ora, calcolato una volta |
| Caratteri | Titoli Source Serif 4, testo Atkinson Hyperlegible, codice JetBrains Mono (tutti in `fonts/`) |
| Densità | Ariosa; compatta sotto 400 px di altezza |
| Movimento | Quasi fermo; solo la finestra cresce dall'icona, con un piccolo rimbalzo (manuale §5) |
| Suoni | Pochi e discreti (carta, legno), disattivabili |
| Icone | Tratto d'inchiostro a due tinte su carta; giochi a colori pieni |

| Ora | Cielo (alto → basso) | Carta | Inchiostro | Sigillo |
|---|---|---|---|---|
| Alba 6-9 | `#B8A1D9` → `#F6C7A8` | `#FFF8F4` | `#1E2547` | `#DE7B63` |
| Giorno 9-16 | `#BFDDEE` → `#EEF2EA` | `#FFFDF8` | `#102139` | `#DE7B63` |
| Tramonto 16-19 | `#6B4E8C` → `#F29E6B` | `#FFF6EC` | `#102139` | `#D9654A` |
| Sera 19-6 | cielo di notte | `#F0E2CE` | `#102139` | `#D9654A` |
| Notte (tema scuro, a scelta) | `#0B1426` → `#1B2A4A` | `#1A2D4F` | `#F7EFE7` | `#E88A6F` |

La sera la carta si attenua e si scalda (`Luce::Sera`); la notte scura c'è solo con il tema scuro.

## 3. Personalizzazione

- **Libero:** luce automatica o fissa, accento (6-8 colori provati per contrasto, o preso dallo sfondo), sfondo, testo 100-200%, densità, carattere dei documenti, movimento e suoni, accessibilità, **Atmosfere** (pacchetti di sfondo, accento, titoli e suoni, scambiabili come file).
- **Comodità:** lato della barra di sistema sui grandi schermi, mano destra o sinistra, profilo dei tasti («PC classico», «HaikuOS», «console»).
- **Fisso:** forma di finestre e pulsanti, posizione dei comandi, logo, sigillo, nomi, griglia, contrasto minimo del testo (il sistema rifiuta combinazioni illeggibili).
- Il configuratore passa da 104 voci a circa 10 scelte più «Avanzate». Tolte le varianti «come macOS, GNOME, KDE».

## 4. Concetti

**Cardine: un solo elenco di verbi.** Ogni app dichiara una volta cosa sa fare (estende `Menu`/`MenuItem` di `desk/src/app.rs` con una riga di spiegazione, sinonimi e il permesso). Da lì nascono menu dell'app, menu del tasto destro, Cerca, riga dei tasti, scorciatoie, aiuto «Che cos'è?», script e assistente (solo con permesso), lettore di schermo, voce.

**Grammatica unica, dal GBA al PC:** frecce, **Conferma** e **Indietro**. Tenere Conferma apre il menu dell'oggetto, tenere Indietro apre l'Indice. Sul PC sono Invio, Esc, clic destro e Super; su GBA e PSP in basso c'è sempre la **riga dei tasti**.

![Menu del tasto destro](../design/screens/identity/menu.png)

| Gesto classico | Cosa succede |
|---|---|
| Menu dell'app | Nella finestra: barra dei menu per le app complesse, ☰ per le semplici |
| Tasto destro | Come in Windows 11 (Ivan, 14/12; niente ventaglio): in cima una **fila di segni** per i verbi comuni dell'oggetto, sempre nello stesso ordine (Taglia, Copia, Incolla, Rinomina, Invia a, Sposta nel Cestino; il nome e il tasto compaiono passandoci sopra), sotto una **lista** di parole con «Apri» in cima e in grassetto (è il doppio clic) e «Proprietà» (o Informazioni, prima Togli o Chiudi) in fondo. La fila c'è solo nel menu di un oggetto e con almeno due verbi; il ☰ resta una lista. Al massimo 12 voci, un solo livello di sottomenu, niente «Altro…»; il tasto Menu e Maiusc+F10 aprono lo stesso menu |
| Barra degli strumenti | Una vista dell'elenco dei verbi: icona e parola, a destra la zona dei verbi della selezione. Il ☰ ha in cima al massimo 4 **frequenti**, fissi per la sessione, poi «Tutti i comandi» e «Cerca un comando». Clic destro su un verbo: «Metti nella barra» |
| Barra di stato | **Riga in fondo** in tre zone: i tasti, l'**eco** del verbo appena usato dal menu («Grassetto · Ctrl+B», 3 s), lo stato dell'app. Su GBA e PSP i tasti si vedono sempre fuori dai giochi |
| Aiuto | **«Che cos'è?»** (Maiusc+F1 o il verbo Info): si indica un elemento e il sistema lo spiega. Super tenuto mostra i tasti sopra i verbi visibili |
| Ctrl+S | Il lavoro è già salvato da solo; Ctrl+S **sigilla** una versione (istantanea Kintsugi) |
| Ctrl+Alt+M (Carta, Griglia, Scena) | Un **commento** sulla scelta o sulla parola; in Griglia sulla cella |
| Ctrl+Alt+D (Testo, Carta, Griglia) | **Divide** il foglio in due metà, o le riunisce; F6 passa all'altra metà |
| Ctrl+Maiusc+P (Testo) | **Piega** la parte di codice intorno al cursore, o la riapre |
| F5 (Testo, programmi JavaScript) | **Esegue** il programma, o continua se è fermo; Ctrl+B mette un punto di sosta, F10 la prossima riga, F11 e Maiusc+F11 dentro e fuori dalla funzione, Maiusc+F5 lo ferma |
| Ctrl+Maiusc+S | Le sue **versioni** sul filo del tempo: com'era, che cosa cambia, tornare lì (manuale-design.md, «Versioni sul filo del tempo») |
| Ctrl+Z | Nell'app come sempre; sulla scrivania annulla dal **diario** anche file, installazioni, impostazioni, permessi |
| × in alto a destra | È il **sigillo**: × al passaggio; un clic chiude **e sigilla** (il lavoro è salvato e la versione resta nel diario), e per 8 s «Foglio chiuso · Annulla» lo riapre com'era. Tenuto premuto 0,4 s apre il **menu del foglio**. Se l'app non risponde offre «Aspetta» o «Termina». L'**angolo piegato** in alto a sinistra posa il foglio sull'Orizzonte |
| Doppio clic sul titolo | Ingrandisce |
| Tasto Super | **Indice** (pagina a tutto schermo dal 21/12/2026): app su scaffali, fogli recenti, comandi, impostazioni, con ricerca. «Nuovo foglio» parte dal documento. Super+Tab mostra i Tavoli, Super+Ctrl+←/→ cambia tavolo |
| Ricerca | **Cerca** (una sola, nell'Indice) trova app, file e comandi, anche per sinonimi; per un comando mostra il tasto e dove sta nel menu, per un file dove si trova |
| Barra delle app | **Orizzonte**: una linguetta di carta per ogni foglio aperto nel tavolo, con nome e piccola icona dell'app; a sinistra i pochi preferiti fissati. Niente ingrandimento, rimbalzi o pallini; uno per schermo. Le app si aprono dall'Indice |
| Stamp | Verbo **Cattura**: schermo, finestra o zona |
| Finestra trascinata | Al bordo affianca; su un'altra finestra crea un fascicolo a schede |
| Copia e incolla | Il **vassoio** mostra le ultime cose copiate; un'app lo legge solo con permesso |
| Scrivanie virtuali | **Tavoli** con nome, ritrovati dopo lo spegnimento. Un tavolo copre tutti gli schermi e uno schermo si può fissare; tavoli per schermo tra le Avanzate |
| File sulla scrivania | Ammessi; la scrivania è il tavolo dei lavori in corso. Dopo 7 giorni **propone** di archiviare: si conferma e si può annullare |
| Notifiche | **Carta quieta**, tre livelli scelti dal sistema dalle categorie dichiarate. **Allarme**: del sistema; un'app solo con un permesso esplicito, all'inizio nessuna. **Persone**: subito, un **biglietto** sotto la barra a destra per 9 s, senza suono. **Tutto il resto**: alla prima pausa dopo gli appuntamenti delle 9, delle 16 e delle 19. Una raffica (3 in un minuto) diventa un biglietto solo e la fonte tace 2 minuti; una valanga (10 in 10 minuti) una riga sola. Il **Silenzio** trattiene e non cancella mai; **Rimanda**; tutto nel diario |
| Widget | **Ritagli**: solo dati, 8 modelli, 4 taglie, al massimo un aggiornamento ogni 30 minuti, 4 KB (256 byte sul GBA). Stanno nel **Foglio del giorno** (orologio o Super+N) e, se la persona vuole, sul tavolo; non girano mai da soli |
| Centro di controllo | **Pannello rapido** (Super+A o la zona di stato): Silenzio, comandi del sistema, cartellini, app in sottofondo, chi ha usato cosa nelle ultime 24 ore |
| Attività in corso | Copie, installazioni ed esportazioni: l'isola delle **attività** nella barra in alto (manuale-design §7, 22/12/2026). **Cartellini**: i timer che la persona ha avviato, pendono dalla barra di sistema, al massimo 8 ore; in cima l'ultimo avviato |
| Ctrl+Alt+Canc | Schermata di sistema: fogli aperti, Termina, Blocca, Cambia persona. Super arriva sempre al sistema |
| Assistente | Un solo ingresso, in Cerca, spento all'inizio. Usa solo i verbi dichiarati, chiede il permesso verbo per verbo, mostra il comando prima di eseguirlo e scrive tutto nel diario |

Inoltre:
- **Intestazione del foglio (ibrida):** la disegna il sistema. Barra intera e sottile; il foglio attivo ha una linguetta di carta con il glifo dell'app e il titolo con le grazie, nel fascicolo una fila di linguette (al massimo 6, poi «+N»). Al centro la **zona libera dichiarata** dall'app: fino a 3 verbi, oppure le schede, oppure Cerca, oppure il ☰. A destra il sigillo, a sinistra l'angolo piegato. Il glifo è la maniglia del documento (si trascina il file; un clic mostra nome, posto e sigilli). I segni di microfono, fotocamera, rete o cuscinetto (Linux, Windows) compaiono solo quando c'è qualcosa di insolito, sempre con la parola.
- **Terracotta:** solo per ciò che chiede la persona (Allarme, microfono o fotocamera accesi, la **penna** di uno script o dell'assistente, un valore fuori dalla sua fascia, un'app che non risponde). Mai solo colore: sempre forma più parola.
- **Barra in alto del sistema:** le app non ci disegnano; password e permessi si chiedono solo lì.
- **Frecce e due tasti:** ogni schermata si usa con frecce, Conferma e Indietro (GBA, PSP, telefono, telecomando).
- **Giochi sul GBA:** fuori dai giochi Start è del sistema e Select dei verbi; dentro un gioco ogni tasto è del gioco e il sistema si apre con L+R+Start. Solo un Allarme interrompe un gioco, e prima lo mette in pausa.
- **GBA:** barra di sistema e titolo in **una sola riga di 12 px** (glifo e titolo, segni, ora); titolo attivo d'inchiostro con testo chiaro; menu dell'oggetto con A tenuto o Select; colonna «Oggi» nell'Indice (Start, poi L) con Pannello rapido, avvisi, cartellini e ritagli.
- **Tasti tolti perché del Mac:** Ctrl+←/→ e Ctrl+1…9 per le scrivanie (ora Super+Ctrl+←/→), F3 panoramica (ora Super+Tab), F4 Applicazioni (ora Indice), Cmd+Maiusc+3/4/5 (ora Stamp). Ctrl e i tasti F tornano alle app.
- **Accessibilità:** ogni elemento disegnato ha nome e verbo dall'elenco.
- **Nomi:** Spotlight → Cerca, Launchpad → Indice, dock → Orizzonte, Mission Control → Tavoli, Centro di controllo → Pannello rapido, Cmd → tasto Super.

## 5. Piano

Una PR per fase, con schermate a 480×272 e 1920×1080 e tempi a freddo e a caldo sul profilo PSP.

1. Colori e caratteri: `theme.rs` con le 4 luci e il sigillo; via i colori Apple da `config.rs`. **Fatta:** luce `Luce` (alba 6-9, giorno 9-16, tramonto 16-19, notte 19-6), alone al posto dell'ombra nera, niente vetro, cielo nuovo, cartelle color sabbia, Atkinson come font di sistema (anche in `haiku-gui`, via Inter: kernel 552 KB più leggero), Source Serif 4 per i titoli (`Face::Title`). PR #654.
2. Elenco dei verbi (prima dell'Indice, che ne ha bisogno): spiegazione e sinonimi per ogni comando, Cerca trova i comandi dell'app attiva; via i tasti del Mac. **Fatta:** `desk/src/verbs.rs` (tabella unica per etichetta o prima parola, `MenuItem::hint`/`also`), Cerca con i comandi dell'app e del sistema (tasto · menu, spiegazione nell'anteprima), Super al sistema e Ctrl/F alle app, Stamp = Cattura (anche da PS/2 e USB). Schermate `design/screens/identity/cerca-*.png`.
3. Orizzonte a linguette, Indice, Tavoli, Cerca al posto di dock, Launchpad, Mission Control, Spotlight. **Orizzonte fatto:** `DockPos::Horizon` (predefinito), una linguetta per foglio aperto del tavolo (`DockItem::Sheet`), Indice e preferiti a sinistra, Cestino a destra; clic = porta davanti o posa, clic destro = menu della finestra; nessun ingrandimento. Ridisegno completo con un'app aperta sulla PSP simulata: 707 ms per 9 app (prima 853). Schermate `design/screens/identity/orizzonte*.png`. **Indice e Tavoli fatti:** l'Indice (`Overlay::Launcher`, predefinito) ha le categorie in fila come l'XMB e le voci in colonna, frecce + Invio + Esc, e scrivendo usa `search_results` di Cerca (una porta sola, anche per i pannelli delle Impostazioni); i Tavoli hanno un nome (barra alta, F2 o doppio clic nella panoramica), non sono più dinamici di base e tornano dopo lo spegnimento con i fogli aperti (`Desk::tables_text`/`load_tables`, `~/Library/Tables` nella casa cifrata dell'utente). Prova nel kernel: `x86/scripts/test-tavoli.sh` (rinomina, foglio aperto, riavvio, tutto torna). Schermate `design/screens/identity/indice*.png`, `tavoli*.png`. PSP simulata: ridisegno 714 ms per 9 app, come con l'Orizzonte.
4. Finestra: intestazione, sigillo, angolo piegato, angoli 6 px, alone; sera attenuata e calda. **Fatta:** `ButtonStyle::Seal` (predefinito): intestazione del sistema alta `Theme::head_h` con linguetta, glifo, titolo, ☰ e sigillo; barra degli strumenti dell'app sotto (`Desk::top_h`); le app che avevano solo il titolo nella barra non ne hanno più una. Sigillo: clic chiude, il foglio resta 8 s in `Desk::closed` e «Foglio chiuso · Annulla» lo riapre (`reopen_closed`), tenuto 0,4 s apre il menu della finestra (`Drag::Seal`). Angolo piegato disegnato a interi (`Painter::fold`, sotto si vede quel che c'è davvero). `Luce::Sera` 19-6 (carta `#F0E2CE`), accento di base d'inchiostro, `Theme::seal` per l'attenzione (registrazione dello schermo). Il menu della finestra usa i nomi dei tavoli. PSP simulata alle 12: ridisegno 712 ms per 9 app (prima 693). Schermate `design/screens/identity/finestra*.png`, `sera-notte.png`. Restano per le fasi 5-7: zona libera dichiarata dall'app (max 3 verbi, schede o Cerca), menu del foglio dal sigillo, «Termina», Ctrl+Alt+Canc, sigillo come istantanea Kintsugi.
5. Menu del tasto destro, «Che cos'è?», riga in fondo con tasti, eco e stato, ☰ con i frequenti; «Termina» e Ctrl+Alt+Canc. **Prima parte fatta (#664, poi corretta):** il ventaglio e la bussola a croce di #664 sono tolti (Ivan, 14/12: «il ventaglio è orrendo, meglio il menù contestuale, sistemalo»). Il clic destro apre subito la lista: solo parole (regola 5), righe più ariose, «Apri» in cima e in grassetto, «Sposta nel Cestino» e «Proprietà» in fondo (`MenuItem::dir` da `verbs::dir`), al massimo 12 voci; sugli schermi bassi righe strette e lista sempre dentro lo schermo. Sigillo tenuto 0,4 s: il menu del foglio (forma, tavoli, Informazioni, Chiudi, Termina per ultimo). Tasto Menu e Maiusc+F10 sull'oggetto scelto (`App::anchor`), Alt+Spazio sul foglio. «Termina» chiude senza «Annulla»; Ctrl+Alt+Canc apre la schermata del sistema, prima di ogni app (blocca, cambia persona, termina un foglio, riavvia, spegni). In File: «Invia a…» (altra vista e luoghi di casa). Poi (Ivan, 14/12: «a me non dispiace il menù contestuale dei nuovi windows») la fila di segni in cima come in Windows 11: `verbs::dir` 1-6 (Taglia, Copia, Incolla, Rinomina, Invia a, Cestino), `Desk::menu_row` acceso solo dal tasto destro, `ROW` coi segni nuovi `Sym::Cut`/`Copy`/`Paste`/`Rename`, nome e tasto sopra il menu al passaggio. Schermate `design/screens/identity/menu*.png`. **Seconda parte fatta:** riga in fondo disegnata dal sistema (`desk/src/desk/aiuto.rs`, `App::status`): a sinistra i tasti dei verbi usati dal menu o da Cerca in questa sessione (all'inizio Maiusc+F1 e Maiusc+F10; con un menu aperto ↑↓, Invio, Esc), al centro l'eco «Copia · Ctrl C» per 3 s, a destra lo stato dell'app; c'è in File (al posto della sua barra di stato, del cursore dello zoom, ora «Zoom avanti/indietro» in Vista, e dello spazio libero finto) e in Testo; senza riga l'eco è un cartellino in fondo al foglio. Ogni voce passa da `Desk::run`, che conta gli usi; i conti stanno nei tavoli (righe `usato`) e all'accesso danno al ☰ fino a 4 **frequenti**, fermi per la sessione, poi «Cerca un comando…» (Indice, Comandi). «Che cos'è?» (Maiusc+F1, ☰, menu Aiuto): il clic dopo non agisce ma spiega, con un biglietto, una voce di menu (elenco dei verbi), una parte del sistema (barra, sigillo, angolo piegato, ☰, intestazione, barra dei comandi, riga in fondo, Indice) o un oggetto (nome, tipo e i primi verbi col tasto). Schermate `design/screens/identity/aiuto*.png`.
6. Salvataggio continuo, sigilli (chiudere sigilla), «Nuovo foglio»; zona libera dichiarata nell'intestazione e fascicoli. **Prima parte fatta:** `desk/src/desk/fogli.rs`. L'app dice solo il suo documento (`App::autosave`: Testo, Documenti, Griglia e Scena); il sistema lo salva dopo 1,5 s di pausa dall'ultimo tasto o clic, quando si passa a un altro foglio, alla chiusura, prima di bloccare, spegnere o riavviare. Niente «Salva» e niente «modificato» nel titolo; «Nuovo foglio» (Indice, Ctrl+N) diventa un file di Documenti alla prima pausa, un foglio chiuso vuoto non lascia file. Ctrl+S e la chiusura sigillano una versione (`Fs::seals`, al massimo 8 per documento, solo se è cambiato; l'eco dice «Sigillato alle 12:45»). Il clic sul glifo, o «Informazioni» nel menu del foglio, apre il foglietto: nome, posto (apre File), «Torna a un sigillo» (com'era prima resta sigillato), «Sigilla una versione», permessi dell'app. Nel kernel i `.txt` di Documenti vanno su disco come i documenti di Carta e il foglio torna dopo lo spegnimento (`x86/scripts/test-fogli.sh`); al cambio di persona sparisce ciò che è nato nella sessione di prima e gli esempi tornano com'erano. I sigilli per ora restano nella sessione: su disco con le istantanee di Kintsugi più avanti. Schermate `design/screens/identity/fogli*.png`. **Seconda parte fatta:** l'intestazione la disegna tutta il sistema (`Desk::paint_head`). Zona libera: l'app dichiara al massimo 3 verbi (`App::head`), al centro dell'intestazione con segno e parola, solo il segno se non c'è posto (la parola e il tasto nel cartellino); un clic fa come la voce del ☰ (eco, frequenti) e «Che cos'è?» li spiega. Prima app: Anteprima (Ruota a sinistra, Zoom indietro, Zoom avanti), che perde la sua barra: zoom e posizione nella riga in fondo, «Mostra nella cartella» nel ☰. Fascicoli: un foglio trascinato con l'intestazione su quella di un altro si unisce a lui (bordo d'accento prima del rilascio) e ne prende il posto; da tastiera Alt+Spazio › «Unisci al foglio dietro»; una linguetta per foglio (al massimo 6, poi «+N» con l'elenco), il clic porta davanti quel foglio nella stessa cornice, gli altri restano posati sull'Orizzonte. Chiudere quello davanti mostra il prossimo; con un foglio solo il fascicolo si scioglie; «Separa dal fascicolo» nel menu del foglio. I tavoli ricordano i fascicoli. Schermate `design/screens/identity/fascicolo*.png`.
7. Diario annullabile, vassoio, carta quieta (tre livelli, appuntamenti 9/16/19, Silenzio, Rimanda, biglietti), Foglio del giorno con i ritagli, Pannello rapido, cartellini, scrivania come tavolo, assistente con la penna. **Fatti** (docs/analisi-ui-ux.md F5, F12, F14, G6): diario, vassoio, carta quieta, Foglio del giorno, cartellini (per ora i timer di Orologio: in cima quello che finisce prima, perché il sistema sa quando finisce, non quando è partito). Restano: scrivania come tavolo, assistente con la penna.
8. Barra di sistema protetta, frecce ovunque, lettore di schermo; Impostazioni: circa 10 scelte, comodità, Avanzate, Atmosfere. GBA: riga unica di 12 px, colonna «Oggi»; `graphic-bible.md` riscritta. **Impostazioni fatte** (§6, «Impostazioni come KDE»): Scelte rapide con le 4 Atmosfere e 8 scelte, mano sinistra, Avanzate col configuratore, nessuna variante «come macOS, GNOME, KDE»; le scelte stanno nei tavoli della persona. **Frecce ovunque e lettore di schermo fatti** (docs/analisi-ui-ux.md F13 e F16: icone della scrivania, Orizzonte con Super+T, Tavoli e Avvisi con frecce, Invio ed Esc; il lettore dice la scelta). **Barra di sistema protetta fatta** (docs/analisi-ui-ux.md F17: la password pende dalla barra, che ricompare anche sopra lo schermo intero; entrando a schermo intero «Esc o F11 per uscire», F11 del sistema; l'intestazione vera accende la sua linguetta nell'Orizzonte). Restano: GBA, `graphic-bible.md`.

Ogni fase vale per tutte le forme (scrivania, tablet, telefono, console, terminale): regole e passi in
`docs/forme.md` (Ivan, 14/12/2026).

## 6. App per app

Ivan (12/12/2026): «è ancora molto macOS». Si rivede un programma alla volta guardando KDE e GNOME: funzionamento, funzioni, aspetto, personalizzazione. Regole valide per tutte le app:

- **Menu nella finestra (☰)**, non in cima allo schermo. La barra in alto è del sistema: Tavoli a sinistra, ora al centro, stato a destra.
- **Intestazione del sistema** (fase 4): linguetta col titolo, ☰ e sigillo a destra, angolo piegato a sinistra; gli strumenti dell'app nella barra sotto. Niente semaforo.
- **Tasti:** Super è del sistema; Ctrl e i tasti F sono dell'app attiva, che li chiede con `App::claims` prima delle scorciatoie del sistema.
- **Invio apre, F2 rinomina, Canc cestina, Ctrl+Z annulla**, con avviso «Annulla» per 8 s.

### File come Dolphin (KDE), PR #655 e #657

Ivan: «il file manager di KDE è eccezionale». Funzioni e disposizione di Dolphin 26, con i colori di Carta e luce.

| | Prima (Finder) | Ora (Dolphin) |
|---|---|---|
| Barra | Titolo e strumenti sopra la barra laterale | Da bordo a bordo: indietro, avanti, viste, Dividi, percorso, Cerca, ☰; i pannelli sotto |
| Luoghi | Preferiti, Posizioni, 7 etichette fisse | Luoghi, Recenti (file e posizioni), Cerca (documenti, immagini, audio, video), Dispositivi con spazio usato, Etichette in uso; aggiungi e togli; F9 |
| Pannelli | Nessuno | Cartelle ad albero (F7), Informazioni (F11) con etichette, valutazione a stelle e commento, Terminale (F4) nel posto sotto, col bordo che si tira |
| Viste | Icone, Elenco, Colonne, Galleria | Icone, Compatta, Dettagli ad albero (Ctrl+1…3), Colonne (Ctrl+4); ricordate per cartella; gruppi per nome, tipo, data, dimensione |
| Schede e vista divisa | Schede semplici | Schede del sistema in una riga propria (×, «+», trascinare per ordinare, fissare o staccare), Ctrl+Maiusc+T riapre; F3 divide con un percorso per riquadro; Maiusc+F5/F6 copia o sposta nell'altra vista |
| Percorso | Briciole | Briciole con freccia che apre le sottocartelle; F6 o Ctrl+L per scrivere |
| Trascinare | Sposta sempre | Menu al rilascio: Sposta qui, Copia qui, Annulla |
| Annulla | Un passo | Annulla e Ripeti a più livelli (Ctrl+Z, Ctrl+Maiusc+Z) per cestino, copie, spostamenti, nomi |
| Rinomina | Un file | F2 su più file: «#» diventa 1, 2, 3 |
| Ricerca | Solo nome | Barra con Nome o Contenuto, Da qui o Ovunque, tipo di file |
| Selezione | Pillola blu | Velo e filo del sigillo; passaggio del mouse con «+» per aggiungere |
| File nascosti | Mai | Ctrl+H o Alt+., come in KDE e GNOME |

Schermate: `design/screens/identity/file-*.png` (`file-dolphin*.png` per Dolphin). Il passaggio del mouse ridisegna solo la finestra (`Desk::tick`). Restano anche i tasti del Finder (Ctrl+Maiusc+D/H/O/A/G).

**Tasti di ogni giorno** (28/12/2026, come Dolphin, Esplora file e Finder): F2 sceglie il nome senza estensione; Inizio, Fine, Pag↑ e Pag↓; Maiusc allarga e restringe l'intervallo; scrivendo si salta al nome che si vede; Maiusc+Canc, o Canc nel Cestino, elimina per sempre dopo il biglietto «Elimina». Se copiando o spostando un nome c'è già, si tengono entrambi («nome 2») e il biglietto offre «Sostituisci»: il vecchio va nel Cestino (Ctrl+Z due volte rimette tutto). Niente domande che fermano. La ricerca nei testi si fa una volta per parola (e di nuovo solo se i file cambiano); la Vista ha «Ordine inverso» per ogni ordinamento.

### Testo come Kate (KDE)

Ivan (14/12/2026): «vai con A», le app una per una. Testo segue Kate (le app di lavoro guardano KDE, quelle per guardare GNOME). Prima c'erano due Testo diversi e minimi (app isolata e app della scrivania); ora c'è un cuore solo, `apps/testocore` (`haiku-testo`, no_std + alloc), usato da tutti e due: lo stesso disegno a comandi, lo stesso ☰, gli stessi tasti.

| | Prima | Ora (Kate) |
|---|---|---|
| Carattere | Proporzionale, spaziatura fissa a scelta | Sempre a spaziatura fissa, misurato dalla scrivania (`KEY_SYS`) |
| Margine | Niente | Numeri di riga (F11), riga del cursore evidenziata |
| Colori | Niente | Parole chiave in grassetto, stringhe verdi, numeri rossi, commenti grigi; Markdown, configurazioni, Rust, C e simili, Python, Shell, JSON dal nome del file |
| Selezione | Niente | Maiusc+frecce, Maiusc+clic, trascinare, Ctrl+A; Ctrl+frecce per parole; Home al primo carattere, poi a inizio riga |
| Annulla | Niente | Ctrl+Z, Ctrl+Maiusc+Z (o Ctrl+Y); le lettere di fila sono un passo solo; verbi Annulla, Ripeti, Cerca nella zona libera |
| Appunti | Niente | Taglia, Copia, Incolla (dentro Testo, per ora) |
| Cerca | Niente | Nel titolo: Ctrl+F cerca mentre scrivi con «2 di 7», F3, maiuscole nel ☰; l'occorrenza dove sei è ambra piena. Ctrl+R fa scendere sotto il titolo la riga Sostituisci (Ivan, 21/12/2026), e la Cerca resta aperta: Sostituisci e Tutti (Ctrl+Invio, un passo solo da annullare); Ctrl+G vai alla riga |
| Righe | Niente | Invio tiene il rientro; Tab e Maiusc+Tab rientrano il blocco; Ctrl+D commenta e scommenta |
| A capo | Mai | Automatico per testo e Markdown, spento per il codice (☰ › Visualizza) |
| Terminale | Testo senza cursore | Cursore a cella con la lettera al rovescio; campo della barra col cursore |

Ctrl+S sigilla, Ctrl+N apre un foglio nuovo, Ctrl+W chiude: restano al sistema. Schermate: `design/screens/identity/testo-kate-*.png`.

### Documenti come Writer (LibreOffice)

Documenti (l'app «Carta») segue LibreOffice Writer. Cuore nuovo `apps/cartacore` (`haiku-carta`, no_std + alloc) costruito su quello di Testo: selezione, annulla, appunti e cerca vengono da `haiku-testo`, e gli stili seguono ogni modifica (`Side`), anche annulla, incolla e «Tutti». Disegna a comandi come Testo; le larghezze delle lettere le dà la scrivania una volta (`Fonts::adv64`, senza disegnarle). Per ora solo nella scrivania; l'app isolata userà lo stesso cuore.

| | Prima | Ora (Writer) |
|---|---|---|
| Pagina | A4 rimpicciolita, testo a 9 punti | A4 vera al 100%, pagine una sotto l'altra; se non entra, zoom a misura (Ctrl + e Ctrl −, 50-300%). Sotto i 600 punti (telefono, PSP) e nel terminale il testo scorre senza pagine (☰ › Visualizza › Pagine) |
| Barra | «Salva», stili e interruzioni in menu | Come Writer: stile del paragrafo, B I U, quattro allineamenti, elenco puntato e numerato, Struttura. Niente «Salva»: si salva da solo |
| Stili | Grassetto e corsivo per paragrafo | Testo normale e Titoli 1-3 (Ctrl+0..3, titoli con le grazie); grassetto, corsivo, sottolineato sulle parole (Ctrl+B, I, U: sulla scelta, sulla parola del cursore o su quello che si scrive dopo); Ctrl+M toglie tutto |
| Allineamento | Pulsanti | Anche Ctrl+L, E, R, J; il giustificato allarga gli spazi |
| Elenchi | Niente | «- » o «* » diventano «• »; F12 numerato, Maiusc+F12 puntato; Invio continua, Invio sulla voce vuota chiude; numeri rifatti da soli; rientro sospeso |
| Struttura | Ispettore | F5: i titoli in un pannello a sinistra, il clic porta lì, acceso quello dove sei |
| Interruzioni | Solo menu | Ctrl+Invio pagina, Ctrl+Maiusc+Invio sezione; Backspace a inizio paragrafo toglie l'interruzione |
| Cerca | Niente | La barra di Testo: Ctrl+F, Ctrl+H sostituisci come Writer; sostituire tiene gli stili |
| Riga in fondo | Dentro l'app | Del sistema: «Pagina 2 di 5 · 312 parole · 12 scelti · Titolo 1 · 100%» |
| Word e ODT | Stili per paragrafo | Anche grassetto, corsivo e sottolineato sulle parole, andata e ritorno (letti anche dai file di LibreOffice) |
| Terminale | Pagina disegnata | Testo che scorre; titoli sottolineati con ═ e ─ come in Markdown; nella barra stile e B I U, il resto nel ☰ |

Formato `.hdoc`: come prima (una riga per paragrafo, primo carattere = stile) più i segni U+E000+k che cambiano grassetto, corsivo e sottolineato; i file vecchi si aprono uguali. Per tutte le app a comandi: Super non arriva mai come lettera (prima Super+S con il disco guasto scriveva una «s»); il campo di ricerca aperto con una parola scelta è tutto scelto, il primo tasto lo sostituisce (Testo compreso). Schermate: `design/screens/identity/documenti-writer-*.png`.

### Foto come GNOME Foto e Loupe

App da guardare: modello GNOME (Foto per la raccolta, Loupe per il visore). Niente barra laterale né barra degli strumenti: le viste stanno nell'intestazione, il resto nel ☰.

| | Prima | Ora (GNOME) |
|---|---|---|
| Viste | Barra laterale: Libreria, Preferiti, Recenti, Video, cartelle | Nell'intestazione Foto, Album, Preferiti (Alt+1..3), la vista accesa ha lo sfondo; sul telefono in fondo, sotto il pollice |
| Foto | Griglia per mese, doppio clic apre | Uguale, mesi coi titoli con le grazie; un clic apre; miniature più piccole sugli schermi stretti (4 colonne sulla PSP) |
| Album | Voci della barra laterale | Copertine (la foto più recente), nome e numero di foto; un clic apre l'album, Esc torna agli album |
| Visore | Barra con sei pulsanti | Nell'intestazione Indietro, Preferito, Proprietà (F9); frecce ai lati; Ctrl+R ruota a destra, Ctrl+Maiusc+R a sinistra; F5 presentazione; tasto destro = comandi della foto |
| Proprietà | Nome, data e una fotocamera finta | Come Loupe: etichetta piccola sopra il valore (dimensioni o durata, formato, dimensione del file, cartella, data), poi «Regola» con esposizione, saturazione, calore. Sotto i 560 punti un foglio alla volta: le proprietà al posto della foto, Esc torna alla foto |
| Cestino | Niente | Canc manda la foto nel Cestino e mostra la seguente; avviso «Annulla» per 8 s, Ctrl+Z la rimette |
| Tastiera | Solo nel visore | Anche nella griglia: la prima freccia mostra il fuoco, Invio apre (console e PSP senza puntatore) |
| Riga in fondo | Niente | «30 foto», «2 album», nel visore «6 / 30» |

### Musica come GNOME Musica

| | Prima | Ora (GNOME) |
|---|---|---|
| Viste | Barra laterale: Brani, Album, Artisti, Video | Nell'intestazione Album, Artisti, Brani (Alt+1..3); Video dal ☰ › Vai (Alt+4). Si apre sugli album |
| Album | Copertine con l'ombra | Copertine con gli angoli di 6 px (niente ombra: alone e interi, come vuole il kernel), titolo e artista |
| Scheda dell'album | Elenco filtrato | Copertina, titolo con le grazie, artista, «3 brani · 12 min», «Riproduci»; brani numerati; nell'intestazione solo Indietro (Esc) |
| Artisti | Elenco ordinato | Brani sotto il nome di ogni artista |
| Brani | Doppio clic suona | Un clic (o Invio) suona con la vista come coda; Indietro ricomincia il brano se è partito da più di 3 s |
| Barra di riproduzione | Fissa | Sugli schermi stretti copertina, titolo e tre comandi, l'avanzamento a filo sopra; casuale e ripeti restano nel ☰ |
| Comandi esterni | Letti al disegno | Centro di controllo e file aperti letti nel `tick`: funzionano anche a finestra ridotta, intestazione giusta dal primo fotogramma |

Parti comuni nuove: `ui::toast` (avviso con «Annulla», anche File), `ui::focus` (fuoco da tastiera su griglie ed elenchi), `lang::say` (frasi composte nelle due lingue), il verbo acceso dell'intestazione (`MenuItem::on` → sfondo `sel_soft`). Schermate: `design/screens/identity/foto-gnome-*.png`, `musica-gnome-*.png`.

### Terminale come Konsole

| | Prima | Ora (Konsole) |
|---|---|---|
| Schede | Una finestra per shell | Ctrl+Maiusc+T: un foglio nuovo nello stesso fascicolo (linguette nell'intestazione); Ctrl+PagSu e PagGiù passano da una all'altra in ogni fascicolo; Ctrl+Maiusc+W la chiude |
| Vista divisa | No | Ctrl+( a sinistra e destra, Ctrl+) in alto e in basso: una seconda shell nella stessa cartella; Ctrl+Tab cambia vista, Ctrl+Maiusc+X la chiude |
| Righe lunghe | Tagliate | Vanno a capo alla larghezza della vista (PSP e viste divise comprese) |
| Scelta e appunti | No | Trascinare sceglie, due clic la parola, tre la riga; Ctrl+Maiusc+C e V con gli appunti del sistema, anche tra schede |
| Cerca | No | Ctrl+Maiusc+F: barra in fondo, parole evidenziate, Invio più su, Maiusc+Invio più giù, F3 e Maiusc+F3 |
| Testo | Fisso | Ctrl + e − più grande e più piccolo, Ctrl+0 normale; carattere misurato in 64esimi di punto (niente deriva tra righe e cursore) |
| Intestazione | Solo il titolo | «Cartella — Terminale»; verbi Nuova scheda, Dividi (acceso se divisa), Cerca |
| Clic destro | Niente | Copia e Incolla, Apri la cartella, Cerca, Dividi, Pulisci |
| Comandi | 18, senza catene | Oltre 90 in Rust (`apps/sh.rs`: grep, sed, awk, find, sort, tar, gzip...), uguali su ogni macchina; `\|`, `>`, `>>`, `<`, `2>`, `&&`, `\|\|`, `;`, `$(...)`, `$((...))`, `* ? [a-z]`, alias, script in fila (senza `if` e `for`). Un'opzione che manca dà errore; `rm` va nel Cestino; `help` e `man` li elencano |
| Pannello di File (F4) | Lo stesso terminale | Niente schede né finestre nuove |

Ctrl e una lettera restano alla shell e ai suoi programmi (Ctrl+C, Ctrl+L), come in Konsole. La riga che si scrive è un campo del sistema: un clic ci mette il cursore, quel che si sceglie si sostituisce scrivendo, Ctrl+A ed E vanno ai capi, Ctrl+W, U e K tolgono la parola, l'inizio e la fine, Ctrl+Z annulla; prompt e `whoami` col nome della persona. Parti comuni nuove: `Req::Tab` (foglio nuovo nel fascicolo di chi lo chiede) e `Ctx::clip` (appunti di testo del sistema). Schermate: `design/screens/identity/konsole*.png`.

### Anteprima come Okular

| | Prima | Ora (Okular) |
|---|---|---|
| Documenti | Testo grezzo in una colonna | Pagine A4 su fondo grigio (`apps/pagine.rs`): PDF, Carta (.hdoc), Word, ODT, testo e codice; titoli col carattere dei titoli, salti pagina, impaginazione rifatta solo se cambiano larghezza o corpo |
| PDF | Solo lettura del testo | Una pagina per flusso; `pdf::write_text` scrive PDF veri (Helvetica, una pagina per foglio): il manuale `manuale.pdf` in Download, letto anche da poppler e pypdf |
| Pannello (F7) | No | Linguette Miniature (la pagina in scala, righe come tratti), Sommario (titoli rientrati, quello in corso acceso), Segnalibri; scorre da solo con la pagina e con la rotella |
| Segnalibri | No | Ctrl+B segna la pagina: nastro sulla pagina e sulla miniatura |
| Cerca | No | Ctrl+F: barra in fondo, parole evidenziate, «k di n», Invio e Maiusc+Invio, F3 e Maiusc+F3 |
| Zoom | Uno | Ctrl + e −, Ctrl+0 adatta alla larghezza; trascinare sposta la pagina |
| Presentazione | No | Ctrl+Maiusc+P: schermo intero su nero, una pagina, frecce, spazio, clic e rotella sfogliano, Esc torna dove si era |
| Copia | No | Ctrl+C copia il testo della pagina (detto nella riga in fondo) |
| Intestazione | Rotazione e zoom | Verbi Pannello, Segnalibro, Cerca; ☰ con Vai, Modifica, Vista |

Telefono e PSP: il pannello prende tutto il foglio e Cerca lo chiude (un foglio alla volta), miniature intere e a griglia, testo mai sotto il corpo del sistema; in presentazione la pagina in scala se si legge, se no il testo va a capo. F7 è dell'app che lo usa (File, Anteprima): il tasto del kernel per Dischi vale solo se l'app davanti non lo chiede (`Desk::claims`, anche per F12). Parte comune nuova: `Req::Full` (schermo intero per il foglio davanti). Schermate: `design/screens/identity/okular*.png`.

### Posta come KMail

| | Prima | Ora (KMail) |
|---|---|---|
| Finestra | Tre colonne strette: Arrivo e In uscita, elenco, testo | Tre riquadri: Cartelle locali (Arrivo, In uscita, Bozze, Cestino, coi da leggere), elenco sopra con colonne Oggetto, Mittente o Destinatario, Data, messaggio sotto |
| Discussioni | No | I messaggi con lo stesso oggetto (senza Re:, R:, Fwd:, I:) stanno insieme, risposte rientrate, l'ultima discussione in cima |
| Da leggere | No | Punto e grassetto; si segna letto aprendolo, M lo cambia |
| Importante | No | S o ☰: nastro a sinistra della riga |
| Lettura | Testo | Fascia con oggetto, data, Da e A; citazioni (righe con >) più tenui; spazio scorre |
| Scrivere | Un modulo | Ctrl+N nuovo, R risponde, A a tutti, F inoltra; la risposta cita il messaggio («data, nome ha scritto:») e si scrive sotto, come in KMail; Tab tra A, Oggetto e testo |
| Spedire | In uscita | Ctrl+Invio mette in uscita (serve una @): partirà quando ci sarà un account; Esc tiene nelle Bozze, Invio su una bozza la riprende |
| Cestino | No | Canc sposta nel Cestino (dal Cestino cancella), Ctrl+Z rimette a posto, ☰ «Svuota il cestino» |
| Cerca | No | Ctrl+F: campo sopra l'elenco, filtra la cartella per oggetto, persone e testo |
| Intestazione | Titolo; ☰ con Nuovo e Invia | Verbi Scrivi, Rispondi, Cestino; scrivendo Metti in uscita e Bozze; ☰ Messaggio e Cartella; Alt+1..4 le cartelle |

Un solo cuore `apps/postacore` per l'app isolata e per la scrivania; tutto si salva nella cartella dell'app (resta dopo il riavvio). Telefono e PSP: un foglio alla volta, l'elenco e il messaggio («‹» nel titolo torna all'elenco), le cartelle nella barra laterale che si apre sopra; scrivendo il titolo dice Rispondi, Inoltra o Nuovo messaggio. Parti comuni nuove nel protocollo: testo tagliato coi puntini (stile 8), citazioni tenui nel comando 5, segni dei verbi più, indietro, cestino, stella, avanti, foglio. Schermate: `design/screens/identity/kmail*.png`.

### Calendario come Merkuro

| | Prima | Ora (Merkuro e KOrganizer) |
|---|---|---|
| Viste | Mese | Mese, Settimana, Giorno, Agenda (Alt+1..4 o i pulsanti in alto); ‹ Oggi › e PagSu/PagGiù cambiano periodo, Ctrl+T torna a oggi |
| Fianco | Promemoria del giorno | Mese piccolo (in grassetto i giorni con eventi) e Calendari Personale, Lavoro, Famiglia coi loro colori, da mostrare o nascondere |
| Eventi | Una riga di testo per giorno | Titolo, luogo, giorno, tutto il giorno, dalle, alle, calendario, ripeti (ogni giorno, settimana, mese, anno); in Settimana e Giorno blocchi colorati affiancati se si sovrappongono e la riga rossa di adesso |
| Nuovo | Scrivere nel giorno | Ctrl+N o secondo clic su un giorno o un'ora: cassetto a destra (sul piccolo un foglio intero con «← Annulla» e «Fatto»); Tab tra i campi, frecce cambiano i valori, Invio salva |
| Cestino | No | Canc elimina, Ctrl+Z lo rimette |
| Cerca | No | Ctrl+F: l'Agenda filtra per titolo e luogo, un anno avanti e indietro |
| File | Promemoria in un formato nostro | `calendario.ics` (iCalendar, come KOrganizer) nella cartella dell'app; un `.ics` aperto da File o dall'Indice si importa (lo stesso UID prende il posto dell'evento) |
| Intestazione | Titolo; ☰ Vai | Verbi Nuovo, Oggi, Cerca (nell'evento Fatto ed Elimina); ☰ Evento, Vista, Calendari; riga in fondo «Adesso:» o «Prossimo:» |

Un solo cuore `apps/calendariocore` per l'app isolata e per la scrivania. Delle ripetizioni si legge solo la frequenza (FREQ; niente INTERVAL, BYDAY, COUNT, UNTIL né fusi orari). Le cose da fare (VTODO) non ci sono ancora. Parti comuni nuove: segni dei verbi orologio e spunta. Schermate: `design/screens/identity/merkuro*.png`. Prossima: Impostazioni con la fase 8.

### Impostazioni come le Impostazioni di sistema di KDE

| | Prima | Ora (KDE, con le caselle scelte da Ivan) |
|---|---|---|
| Apertura | 10 pannelli in colonna, scheda dell'utente, «Disposizione» come macOS, GNOME o KDE | Cerca in alto e caselle con segno, nome e contenuto (sulla PSP piccole, due colonne); frecce, Invio apre, scrivere cerca |
| Scelte rapide | No | Prima casella, come le Impostazioni rapide di KDE: 4 Atmosfere (Carta, Tramonto, Mare, Notte) e 8 scelte: luce, accento, sfondo, testo, movimento, mano, forma, lingua |
| Pannello | Elenco a sinistra coi nomi di macOS | Fianco come KDE con «Tutte le impostazioni»; righe in gruppi di carta; ↑↓ tra le righe con un controllo, ← → cambiano il valore, Invio o Spazio, Esc torna all'apertura |
| Cerca | Apriva il pannello | Porta alla voce: il pannello si apre con quella riga a fuoco (anche dall'Indice) |
| Modifiche | No | «Evidenzia le modifiche» (KDE): segno del sigillo sulle righe e sui pannelli diversi dai predefiniti; «Predefiniti» rimette quelle del pannello; riga in fondo «Diverse dai predefiniti: N» |
| Comodità | No | Mano sinistra: i tasti del mouse si scambiano. Lato della barra e profilo dei tasti più avanti |
| Nomi | Mission Control, Dock, scrivanie, semafori, «Come su Mac» | Tavoli, Orizzonte, Fogli, Tasti, Persone, Sistema; pulsanti Sigillo, Simboli o Riquadri |
| Memoria | Le scelte si perdevano allo spegnimento | Nei tavoli della persona (`~/Library/Tables`, righe `scelta campo numero`), solo quelle diverse dai predefiniti: tornano al suo accesso, un'altra persona parte dalle sue |
| Intestazione | Titolo | Verbi Indietro, Predefiniti, Cerca (nell'apertura Evidenzia le modifiche); ☰ Vista |
| Primo avvio | Testo con «Apri» verso il pannello (#699) | Cinque passi con la scelta vera: Lingua, Luce, Mano, Atmosfera, Password (apre Persone); «Salta» e «Avanti» sono i verbi dell'intestazione come nel primo avvio di GNOME; ← → cambiano, Invio va avanti, Esc salta; il segno resta in `/Library/Setup` |

Codice: `desk/src/apps/settings.rs` (`PANES`, `ATMOSFERE`, tabella `voci!` → `VOCI`, `diverse`, `predefiniti`), `Config::text`/`read` (tutti i campi, controllato dal compilatore), `Ctx::def` (scelte di partenza). PSP simulata: la pagina delle caselle 98 ms all'apertura e 77 alla riapertura; nel giro le Impostazioni aprono il primo avvio (77 e 60 ms): giro 978/758 e 578 ms (prima 993/772 e 591). Schermate: `design/screens/identity/impostazioni*.png`.

### Griglia come Calc (LibreOffice)

| | Prima | Ora (LibreOffice Calc) |
|---|---|---|
| Barra della formula | Casella col contenuto e due pulsanti «XLSX» e «CSV» | Casella del nome (cella o area, es. B3:B6), Σ della somma automatica e riga d'immissione. La cella che si scrive è un campo del sistema, qui e nella tabella: il clic mette il cursore, doppio clic la parola, Copia, Incolla e Annulla nel testo |
| Selezione | Una cella | Aree col mouse o con Maiusc+frecce, colonne e righe dalle intestazioni, Ctrl+A, Ctrl+Spazio la colonna, Maiusc+Spazio la riga, Ctrl+frecce al bordo dei dati; PagSu e PagGiù |
| Celle | Numeri a sinistra col punto | Come Calc: Invio torna alla colonna da cui è partito il Tab; il testo lungo entra nelle celle vuote a destra; numeri a destra con la virgola, «###» se non entrano, errori in rosso |
| Formule | In inglese col punto: =SUM(A1:A3) | In italiano: =SOMMA(B3:B6), MEDIA, CONTA.NUMERI, SE, con «;» e la virgola (nel file restano in inglese, come in Excel); riferimenti colorati mentre si scrive, un clic o un trascinamento su una cella li aggiunge dov'è il cursore, anche in mezzo; `$` per i riferimenti fissi |
| Riempire | No | Maniglia nell'angolo della cella: in basso o a destra copia spostando i riferimenti o continua la serie (1, 2 → 3, 4, 5); Ctrl+D e Ctrl+R |
| Somma automatica | No | Alt+= o Σ: la colonna sopra o la riga a sinistra; con un'area scelta i totali sotto ogni colonna |
| Modifica | Canc svuota | Taglia, Copia, Incolla (riferimenti spostati; da altre app come testo a tabulazioni), Annulla e Ripeti fino a 100 passi, menu del tasto destro con la fila di segni |
| Ordina e Cerca | No | Ordina crescente o decrescente (la riga dei titoli e i totali restano al loro posto, numeri prima del testo); Ctrl+F con «1 di 3», F3 e Maiusc+F3 |
| Riga in fondo | Suggerimento fisso | Somma, Media e Conteggio dell'area come la barra di stato di Calc; errori di formula spiegati in parole |
| Salvare | Copie XLSX o CSV coi pulsanti | Salvataggio continuo in `.xlsx` nei Documenti come Testo e Documenti; un `.csv` resta `.csv` finché non ha commenti, che un CSV non tiene (allora nasce «Nome.xlsx» accanto); un file d'altri resta com'era: nasce «Nome 2.xlsx»; Ctrl+S sigilla; ☰ «Esporta come» l'altro formato |
| Intestazione | Pulsanti XLSX e CSV | Verbi Somma, Ordina, Cerca; ☰ Archivio, Modifica, Dati |

Dal 28/12/2026 il foglio sta in `apps/grigliacore` e la vista in `desk/src/apps/griglia.rs`: un milione di righe e 16 mila colonne, più fogli (linguette in basso, «+», doppio clic rinomina, Alt+PagSu/PagGiù), formati (grassetto, corsivo, sottolineato, allineamento, euro, percentuale, decimali, date, colori, bordi) dalla barra strumenti che sale nel titolo, righe e colonne da inserire, togliere, bloccare e allargare (i numeri che non stanno allargano la colonna, come Excel), Ctrl+H per sostituire, file `.xlsx`, `.ods` e `.csv`. Schede: menu Archivio, Modifica, Formato, Foglio, Dati; voci da 1200. Grafici a colonne, barre, linee e torta (tasto nella barra o menu «Grafico»), da spostare e allargare, salvati nell'xlsx e letti anche da LibreOffice; disegno in `apps/grafici`, comune a Carta e Scena (`desk/src/grafico.rs`).

### Scena come Impress (LibreOffice)

| | Prima | Ora (LibreOffice Impress) |
|---|---|---|
| Finestra | Titolo e testo in due caselle, una diapositiva alla volta | Pannello delle diapositive con le miniature a sinistra, la diapositiva al centro modificabile sul posto, segnaposto «Fai clic per aggiungere un titolo» e «…il testo»; sotto i 600 punti (telefono, PSP) solo la diapositiva |
| Diapositive | Cmd+Invio ne aggiunge una, al massimo 8 (con 7 il salvataggio si bloccava) | Ctrl+M o Ctrl+Invio (Invio nel pannello) ne aggiunge una; Duplica; Canc elimina con «Annulla» per 8 s; Ctrl+Maiusc+frecce o il trascinamento la spostano; Taglia, Copia, Incolla di diapositive; fino a 40 |
| Testo | Casella semplice | Titolo e punti che vanno a capo come in presentazione; cursore, scelta col mouse o con Maiusc, doppio clic sulla parola; il testo lungo rimpicciolisce per stare nella diapositiva |
| Ordine diapositive | No | Griglia come in Impress («Ordine» o ☰ Vista): frecce, Invio apre, trascinamento sposta; sulla PSP una diapositiva per riga |
| Presentazione | Dentro la finestra | Tutto lo schermo senza intestazione, barra né dock; F5 dall'inizio, Maiusc+F5 da qui; avanti con → PagGiù Spazio Invio clic, indietro con ← PagSu Backspace clic destro; numero e Invio salta, B o «.» nero, W o «,» bianco, Esc o «-» esce; dopo l'ultima «Fine della presentazione»; la freccia sparisce coi tasti e torna col mouse |
| Note di chi presenta (22/12/2026) | Nessuna | Un campo sotto la diapositiva, salvato nel `.pptx`; con un altro schermo, o con «Prova con le note» (Alt+F5), chi presenta vede adesso, la prossima, le note e il tempo, gli altri solo la diapositiva |
| File | Copia `.pptx` di solo testo con Ctrl+S | 16:9 coi colori e i caratteri di Carta e luce (carta, filo e punti color sigillo, titoli Source Serif 4 poggiati sul filo), la prima è la copertina; salvataggio continuo al suo posto nei Documenti (un `.pptx` d'altri resta com'era: nasce «Nome 2.pptx»); Ctrl+S sigilla; ☰ «Esporta come PDF». LibreOffice lo apre uguale |
| Annulla | No | Ctrl+Z e Ctrl+Y fino a 50 passi |
| Riga in fondo | Suggerimento fisso | «Diapositiva 2 di 4 · Titolo, contenuto» come la barra di stato di Impress |
| Intestazione | Pulsanti | Verbi Nuova, Presenta, Ordine; ☰ Archivio, Modifica, Diapositiva, Vista, Presentazione |

Codice: `desk/src/apps/scena.rs` (scrittura `office/src/slides.rs`). Nuovo per tutte le app: `App::bare` (a schermo intero l'app prende tutto lo schermo: niente intestazione, riga in fondo, barra o dock, anche sulla PSP) e `Painter::stops` (dove cade ogni lettera, per cursore e a capo). Le voci del menu stanno da 1300 a 1318: prima erano 1-4 e chiudevano o spegnevano il sistema. Limiti: solo titolo e testo (niente immagini, forme, note, animazioni o transizioni), 4 KB per diapositiva; un `.pptx` d'altri si apre come testo. PSP simulata: giro 978/758 e 578 ms, uguali. Schermate: `design/screens/identity/impress*.png`. Prossima: Browser come GNOME Web e Falkon.

### Browser come GNOME Web e Falkon

| | Prima | Ora (GNOME Web, con qualcosa di Falkon) |
|---|---|---|
| Finestra | Barra delle schede e degli indirizzi disegnata dal browser, minuscola, titolo vuoto | Intestazione del sistema col titolo della pagina e i verbi Indietro, Avanti, Ricarica; sotto la barra degli indirizzi Carta e luce, larga al massimo 760 punti e al centro |
| Barra degli indirizzi | Testo semplice | Il sito in evidenza e il resto più chiaro; lucchetto per https, segno rosso e «Non sicuro» in fondo per http; stella dei segnalibri a destra; Ctrl+L, Alt+D o F6 la scelgono tutta, la prima lettera la sostituisce, Ctrl+C/X/V, clic per il cursore; mentre si scrive i suggerimenti da segnalibri e pagine più visitate (↑↓ e Invio); le parole si cercano con DuckDuckGo senza JavaScript |
| Schede | Schede proprie dentro la finestra | Ogni scheda è un foglio dello stesso fascicolo (Ctrl+T, «Apri in una nuova scheda», Ctrl+clic), con le linguette del sistema; Ctrl+N una finestra nuova, Ctrl+W chiude |
| Nuova scheda | Pagina HTML coi segnalibri | Panoramica: i segnalibri e i siti più visitati in caselle con l'iniziale del sito nei colori di Carta e luce (frecce e Invio anche senza mouse); scrivendo si va nella barra |
| Pagina | Zoom fisso legato allo schermo | Lo zoom segue la grandezza del testo del sistema (come GNOME) e Ctrl++, Ctrl+-, Ctrl+0 (50-200%); la pagina si ridisegna solo se cambia; barra di scorrimento sottile; tasti di GNOME Web: Alt+←/→, Alt+Home, Ctrl+R/F5, Spazio e Maiusc+Spazio |
| Trova | No | Ctrl+F: tutte le occorrenze in sabbia, quella scelta in terracotta, Invio e Maiusc+Invio, Ctrl+G e F3; «2 di 3» in fondo |
| Segnalibri e Cronologia | Elenco HTML, persi alla chiusura | Ctrl+D aggiunge o toglie (anche con la stella), Ctrl+Alt+D e Ctrl+H li mostrano con filtro, data e ↑↓; Canc toglie una riga e «Cancella la cronologia» tutto, con «Annulla» e Ctrl+Z; comuni a tutte le finestre e salvati per persona; gli ultimi anche nel ☰, come in Falkon |
| Menu | No | Tasto destro su un collegamento: Apri, Apri in una nuova scheda, Copia l'indirizzo; sulla pagina: Indietro, Avanti, Ricarica, segnalibro, Trova, Copia l'indirizzo; ☰ Pagina, Vista, Segnalibri, Cronologia |
| Riga in fondo | No | L'indirizzo del collegamento sotto il puntatore, «Caricamento di …», le occorrenze, «Sicuro» o «Non sicuro» e lo zoom |
| Rete | La scrivania si fermava senza dirlo | Prima si disegna l'attesa (barretta e riga in fondo), poi si carica; Esc la annulla; dopo il riavvio ogni foglio ritrova la sua pagina e la carica quando si vede |

Codice: `desk/src/apps/web.rs` (motore `web`, disegno della pagina `haiku-browser`). Nuovo per tutte le app: `Ctx::memo`, il promemoria della persona a righe col nome dell'app davanti (qui `web*` per i segnalibri e `web~` per le visite), salvato nei tavoli con le righe `memo`; `App::keep`, lo stato di un foglio senza documento che torna dopo il riavvio (nei tavoli dopo «@»); `Req::Tab` porta un testo per il foglio nuovo. Le voci del menu stanno da 1400 a 1479. Prova nel kernel con la rete di QEMU: una pagina servita dal computer che ospita (http, «Non sicuro»), Trova, nuova scheda, Cronologia, riavvio col fascicolo che torna. Limiti: niente JavaScript, moduli, scaricamenti o scelta del testo nella pagina; la rete ferma ancora la scrivania mentre carica (si vede prima l'attesa). PSP simulata: giro 978/758 e 578 ms, uguali. Schermate: `design/screens/identity/web*.png`. Prossima: Contatti.

### Contatti come GNOME Contatti

| | Prima | Ora (GNOME Contatti, con qualcosa di Merkuro) |
|---|---|---|
| Finestra | Elenco e due campi (nome, numero) affiancati | Elenco a sinistra e scheda della persona a destra; su telefono e PSP un foglio alla volta, con «← Contatti» e «← Annulla» in alto |
| Elenco | Nomi in ordine | Iniziali in un cerchio coi colori di Carta e luce (sempre gli stessi per lo stesso nome), sotto il numero o l'email; Preferiti in cima, poi le lettere; ordine per nome o per cognome (☰ Vista, resta dopo il riavvio) |
| Cerca | Campo da scegliere | Si scrive e cerca subito, come in GNOME: nome, azienda, email o cifre del numero; Esc pulisce, Ctrl+F |
| Scheda | No | Nome grande col carattere dei titoli, azienda, «Preferito», poi Telefono (a gruppi: +39 333 123 4567), Email, Indirizzo, Compleanno con gli anni, Sito web e Note |
| Modifica | Nome e un numero | Invio, «Modifica» o Ctrl+N: Nome, Azienda, fino a 4 numeri e 4 email (la riga dopo compare mentre si scrive), Indirizzo, Compleanno (giorno/mese/anno, l'anno si può lasciare), Sito web, Note; Tab e frecce tra i campi, Invio salva, Esc annulla, l'errore lo dice la riga in fondo |
| Preferiti e Cestino | No | Ctrl+D o «Preferito»; Canc elimina, Ctrl+Z lo rimette |
| File | Righe nostre (nome e numero) | vCard come GNOME e Merkuro: `rubrica.vcf` nella cartella dell'app; un `.vcf` aperto da File si importa (chi c'è già non si raddoppia); «Esporta in Documenti» scrive `Contatti.vcf` |
| Intestazione | Titolo | Verbi Nuovo, Modifica, Preferito (modificando Fatto ed Elimina); ☰ Contatto e Vista; riga in fondo col prossimo compleanno entro 30 giorni, se no quanti sono |

Un solo cuore `apps/contatticore` (`haiku-contatti`) per l'app isolata e per la scrivania, sopra la rubrica del telefono (`haiku-phonecore`, ora con azienda, indirizzo, compleanno, sito, note e preferito, e la vCard in `vcard.rs`), la stessa di Chiamate e SMS. Nuovo per tutte le app isolate: testo col carattere dei titoli (stile 16), colori fissi 15-18 (inchiostro, sigillo, sabbia, carta), segno della matita per i verbi (11); il testo dell'utente non passa più dal dizionario nemmeno nel disegno. Come il Calendario, la finestra resta «Contatti» anche aprendo un `.vcf`. Prova: «Amici.vcf» in Scaricati. Limiti: niente foto, gruppi o più rubriche, niente unione dei doppioni; al più 128 persone; la rubrica vecchia (righe nome e numero) non si legge più. PSP simulata: giro 978/758 e 578 ms, uguali. Schermate: `design/screens/identity/contatti*.png`. Prossima: Orologio.

### Orologio come GNOME Orologi

| | Prima | Ora (GNOME Orologi, con qualcosa di KClock) |
|---|---|---|
| Finestra | Ora grande, cronometro e un timer in una pagina | Quattro viste come GNOME: Mondo, Sveglie, Cronometro, Timer; pulsanti in alto, Alt+1…4 e ☰ Vista |
| Mondo | No | L'ora di qui grande col carattere dei titoli e la data; le città con sole o luna, «Oggi», «Domani» o «Ieri» e la differenza («6 ore indietro»), ognuna con la sua ora legale (regole UE, USA, Australia, Nuova Zelanda); si scrive il nome (o il paese) e Invio la aggiunge, Canc toglie, Ctrl+Z rimette; un Orologio nuovo ha Londra, New York e Tokyo |
| Sveglie | No | Ora grande, nome e giorni («Una volta», «Dal lunedì al venerdì», «Sabato e domenica», «lun, mer, ven») e l'interruttore (Spazio); «Nuova» o Ctrl+N, Invio modifica: Ora, Ripeti (7 giorni), Nome, Rimanda (5-30 minuti); Tab e frecce tra i campi |
| Quando suona | Il timer diventava rosso | Tutta la finestra: «Sveglia» o «Timer finito», l'ora che lampeggia color sigillo, Rimanda o Ricomincia (Spazio) e Ferma (Invio); la sveglia d'una volta poi si spegne |
| Cronometro | Avvia, Ferma, Azzera | Decimi a cifre ferme, giri con tempo del giro e totale, il più veloce nella riga in fondo; Spazio avvia e ferma, Invio segna il giro, Canc azzera |
| Timer | Uno, minuti con + e − | Più timer con nome, barra che scende, Pausa, Riprendi, Azzera; nuovo timer con 9 durate pronte (1 minuto - 1 ora) o scritta («7» minuti, «1:30») |
| Avvisi | Solo a Orologio aperto | Li tiene il sistema: sveglie e timer avvisano anche a Orologio chiuso, dopo un riavvio e con «Non disturbare» |
| Intestazione | Titolo | Verbi per vista (Aggiungi città; Nuova e Modifica; Nuovo timer; Ferma e Rimanda quando suona); riga in fondo con ora solare o legale, prossima sveglia, giri, quando finisce il prossimo timer |

Un solo cuore `apps/orologiocore` (`haiku-orologio`) per l'app isolata e per la scrivania (qui i dati stanno nel promemoria della persona, righe `oro`). Le ore grandi hanno una casella fissa per cifra, così il tempo che corre non balla. Nuovo per tutte le app isolate: il record 7 della dichiarazione, un avviso a tempo (secondi e testo); la scrivania lo tiene (`Req::Alarms`, righe `avviso` nei tavoli) e lo mostra all'ora giusta anche ad app chiusa, senza permesso di fondo: l'app dichiara, il sistema fa. Corretto per tutti: un toast ridisegna lo schermo intero per un secondo (con fotogrammi lenti ne restava un pezzo mentre scivolava). Limiti: niente suono (la scrivania non ha ancora suoni di sistema), 40 città fisse e niente mappa, l'ora di sistema è quella di Roma, il sistema conosce le sveglie dei prossimi 8 giorni (aprire Orologio le rinnova). PSP simulata: giro 978/758 e 578 ms, uguali. Kernel 8,00 MB (+192 KB, app isolata e scrivania). Schermate: `design/screens/identity/orologio*.png`. Prossima: Calcolatrice.

### Calcolatrice come GNOME Calcolatrice (con la tastiera di KCalc)

Ivan (21/12/2026): «prosegui». Il primo giro (#919, come KCalc) aveva solo il tastierino; ora c'è un cuore vero, `apps/calcolatricecore` (`haiku-calcolatrice`, 15 prove), per l'app isolata (`apps/calc`), per la scrivania (`desk/src/apps/calc.rs`, solo un involucro) e per Cerca. Un'app di lavoro: si scrive il conto intero, si vede il risultato mentre si scrive, niente da imparare.

| | Prima | Ora (GNOME Calcolatrice, con la parte scientifica di KCalc) |
|---|---|---|
| Conto | Un'operazione per volta | Si scrive l'espressione («200+10%», «2^10», «5!», «√(16)», «2π», «7 mod 3»): precedenze, parentesi, moltiplicazione implicita, ² ³ ! %; sotto il conto il risultato in anteprima, Invio calcola; dopo «=» un operatore continua da `Ans` |
| Numeri | Virgola fissa a 4 decimali | 12 cifre significative, virgola, punto delle migliaia (si toglie dal ☰), decimali fissi 0/2/4/6, notazione scientifica («1,5E20») per i molto grandi o piccoli, il «−» vero; errori in parole («Divisione per zero», «Valore fuori dal campo della funzione», «Numero troppo grande») |
| Cronologia | No | Le ultime 40 operazioni sopra il conto, scorrono con PagSu/PagGiù; clic a sinistra riprende l'espressione, a destra inserisce il risultato; Su e Giù richiamano, Ctrl+L la svuota; resta alla persona (promemoria nella scrivania, file `calcolatrice` nell'app isolata) |
| Memoria | No | MC MR M+ M− (tasti, ☰, Ctrl+R, Ctrl+M, Ctrl+Maiusc+M), «M» nella riga in fondo |
| Scientifica | No | Ctrl+2 o ☰ Vista: sin cos tan ln log √ x² xʸ n! π e, Inv (asin acos atan, eˣ, 10ˣ, ∛, x³), Gradi/Radianti; accanto al tastierino con la finestra larga (≥ 440), sotto se stretta |
| Conversioni | No | «5 km in mi», «20 °C in °F»: 32 unità (lunghezze, pesi, volumi, tempi, temperature, velocità, dati) |
| Cerca | Solo conti semplici | Super+Spazio calcola le stesse espressioni e conversioni, non i numeri soli |
| Annulla | No | Ctrl+Z, Ctrl+Maiusc+Z o Ctrl+Y (100 passi) e i verbi Annulla/Ripeti dell'intestazione |
| Forme | Una finestra 300×400 | 360×500 sulla scrivania; il tastierino si stringe: 240×320 del telefono e 480×272 della PSP mostrano tutto, Base e Scientifica |

Tastiera: cifre, + − * / : ^ ( ) ! %, virgola o punto, Invio o =, Esc cancella, Backspace toglie anche «sin(» intero, le frecce sinistra e destra, Inizio e Fine e il clic spostano il cursore nel conto, la rotella scorre la cronologia. Nuovo per tutte le app isolate: il colore di disegno 34 = testo sull'accento (bianco di giorno, scuro sul ciano della sera: il «=» bianco sul ciano non si leggeva). Limiti: niente copia e incolla (le app isolate non hanno ancora una chiamata per gli appunti), niente modi Programmatore e Finanza né valute, niente funzioni iperboliche, la finestra non chiede di ingrandirsi da sola. Con la Scientifica a finestra stretta la cronologia non ha posto (si vede in Base o con la finestra larga). Provata nel kernel x86 (QEMU 1280×800 e 480×272, due avvii: cronologia, memoria e scelte tornano dopo il riavvio; test-qemu 32, tavoli 3, impostazioni 1) e nell'anteprima. PSP simulata: la Calcolatrice si apre in 76 ms e si riapre in 55 ms (le altre app 63-90 ms); giro 1237/871 ms e riapertura 543 ms (il 15/12 erano 978/758 e 578: da allora sono arrivate funzioni e app). Kernel x86 10,85 MB: l'ELF della Calcolatrice passa da 15 a 136 KB (110 KB di codice: numeri in virgola mobile senza std e formattazione), ARM64 da 19 a 119 KB. Schermate: `design/screens/identity/calcolatrice-*.png`. Prossime: Strumenti, Server, Dischi, Informazioni, Caratteri.

### Dizionario come GNOME (Dizionario)

Dizionario (da guardare e consultare) segue GNOME: un pulsante largo in alto con la direzione («Italiano → Inglese») che si preme per invertirla (Tab fa lo stesso), il campo sotto e le voci in grande con la traduzione sotto. Nuovo: **il clic su una voce cerca la sua traduzione** nell'altra direzione (acqua → water → di nuovo acqua), «Scrivi una parola» al posto del testo di aiuto con i tasti, finestra con più respiro. Stessi dati (`desk/src/apps/dict.txt`, 362 voci), ricerca per inizio parola in italiano e per parte in inglese, al massimo 5 voci. Provato nel kernel x86 in QEMU (ricerca, clic su una voce, clic sul pulsante). Non fatto: cronologia, preferiti, pronuncia. Schermata: `design/screens/identity/dizionario-gnome.png`.

### Informazioni come GNOME Informazioni e KDE Info Center

Ivan (21/12/2026): «prosegui». Messa prima di Strumenti, che ha bisogno di sensori (GPS, radio, bussola) che il PC e QEMU non hanno. Informazioni era una pagina di 50 righe con testi fissi e anche sbagliati («x86-64» pure su ARM, versione 0.4 mentre il sistema dice 0.1.0). Ora dice che macchina è davvero, come la pagina Informazioni delle Impostazioni di GNOME e il Centro informazioni di KDE.

| | Prima | Ora |
|---|---|---|
| Intestazione | Logo, nome e versione scritti a mano | Logo, «HaikuOS», «Versione 0.1.0 · build 1» (versione e build vere, da `updates`), «Cinque sette cinque»; con la finestra bassa (< 400 punti) il logo va a sinistra |
| Questo computer | Testi fissi | Processore (il nome che il chip dichiara, senza marchi e frequenza: «Intel Core i7-1165G7 · 8 core»; sotto, in piccolo, livello x86-64, vettoriale migliore e cache), Memoria («15,5 GB»), Grafica (una riga per scheda: costruttore e id PCI), Schermo («1280 × 800 punti · Scrivania») |
| Sistema | Testi fissi | Kernel (l'architettura vera: x86-64 o ARM64), Copia in uso (A o B, se il disco ha le due copie degli aggiornamenti), Ambiente, Lingua, In funzione da («meno di un minuto», «2 h 5 min») |
| Verbi | Nessuno | «Copia i dettagli» (Ctrl+C, intestazione, ☰ e in fondo) mette tutto negli appunti come testo, per chi deve segnalare un problema; «Aggiornamenti…» (☰ e in fondo) apre Impostazioni › Sistema |
| Forme | Una finestra | 440×580 sulla scrivania; a 240×320 e 480×272 le righe si impilano e la pagina scorre (frecce, PagSu/PagGiù, Inizio/Fine, rotella) |

I dati vengono dal kernel, non sono inventati. `desk/src/sysinfo.rs` fa come `net::set_stato`: il kernel registra una funzione che descrive la macchina e l'app la chiede una volta, all'apertura (la «copia in uso» legge il disco, e non va fatto a ogni fotogramma). x86: `profile::sysinfo` (nome dal CPUID 0x80000002-4, ripulito da `sysinfo::tidy`; core, RAM, cache e schede grafiche del bus da `haiku-profile`). ARM64: il core dal registro MIDR, core e RAM dal DTB. Nel simulatore restano schermo e sistema. Nuovo per tutte le app: `ui::notice` (avviso senza «Annulla», per ciò che non si disfa) e `Settings::go` (`Req::To(Impostazioni, "sistema")` apre una pagina precisa). Trappola: gli id di menu 1-52 e 900-999 sono del sistema (l'1 apre Informazioni, il 2 le Impostazioni): i miei primi erano 1 e 2 e il ☰ apriva un'altra finestra; ora 1500-1501. Con due verbi nell'intestazione il titolo non entra a 240 punti: ne ha uno solo.

Limiti: la grafica ha solo costruttore e id PCI (i nomi dei chip chiedono un elenco grande); niente dischi, batteria e rete (stanno nelle Impostazioni); niente temperatura né frequenza (nessun sensore letto); su ARM64 il processore è il nome del core («Cortex-A72»), non del chip; la memoria è quella usabile, qualche MB meno di quella montata (511 si legge 512). Provata nel kernel x86 in QEMU (1280×800 e 480×272: i dati veri, Ctrl+C e il testo nel vassoio Super+V, clic su «Copia i dettagli» e su «Aggiornamenti…» fino a Impostazioni › Sistema; test-qemu 32, tavoli 3, impostazioni 1). PSP simulata: giro 1261/895 ms, riapertura 527 (prima 1237/871 e 543). Informazioni pesa 10 KB nel kernel (ora 12,19 MB con le novità di main). Schermate: `design/screens/identity/informazioni-gnome-{pc,kernel,psp,telefono}.png`.

### Caratteri come GNOME Caratteri e KDE Visualizzatore di font

Ivan (21/12/2026): «prosegui». Caratteri non diceva il vero: elencava 13 famiglie «installate» (Noto, Source Sans, Space Mono…) con i pulsanti Attiva, Rimuovi e Di sistema che cambiavano solo una lista dentro l'app, mentre il sistema ne ha sette incorporate e le altre sei si vedevano scritte con un altro carattere (più Atkinson, che compariva in Inter). Ora mostra solo i caratteri veri, ognuno scritto col suo disegno, come GNOME Caratteri e il Visualizzatore di font di KDE. Non c'è niente da gestire: quelli di sistema sono nel kernel.

| | Prima | Ora |
|---|---|---|
| Elenco | 13 famiglie «installate», 7 disegnate con un altro carattere (4 in Inter, 3 in JetBrains Mono) | I 7 veri: Inter (Interfaccia), Atkinson Hyperlegible (Leggibilità), Source Serif 4 (Titoli), JetBrains Mono (Codice), Courier Prime (Macchina da scrivere), Comic Neue (Fumetto), Caveat (A mano); ogni nome è scritto nel suo carattere, il ruolo sotto |
| Prova | Due righe fisse | Si scrive e il testo cambia (fino a 160 lettere, Backspace toglie, Esc cancella); A− e A+ (o Ctrl + e Ctrl −, Ctrl 0 torna normale) da 12 a 96 px; senza testo la frase «Quel fez sghembo copre davanti.» |
| Alfabeto e Misure | No | Maiuscole, minuscole, cifre e segni; la stessa frase a 12, 18, 24 e 36 px |
| Informazioni | «Font di sistema», «Attivo», «Installato, non attivo»: stati della lista dell'app, non del sistema | «Si usa per» (dove il sistema usa quel carattere), «Contiene» (Latino, Greco, Cirillico, Euro, Frecce: controllato sul disegno vero, `Fonts::covers`), Licenza (SIL OFL 1.1) |
| Verbi | Cinque pulsanti (Attiva, Di sistema, Rimuovi, A−, A+) | «Copia il nome» (Ctrl+C, intestazione e ☰ Carattere) lo mette negli appunti; Più grande, Più piccola, Misura predefinita e Cancella la prova stanno nel ☰ |
| Forme | Una finestra 640×420 | 760×580 sulla scrivania con l'elenco a sinistra (Su e Giù cambiano carattere); sotto i 520 punti (PSP, telefono) niente elenco: una barra con le frecce e il nome (Sinistra, Destra, Tab), la pagina scorre con Su, Giù, PagSu, PagGiù, Inizio, Fine e la rotella |

Nuovo per tutte le app: `Face::Hyper` (Atkinson, quello di `haiku-gui`, ora usabile come carattere del disegno) e `Fonts::covers(face, c)`. Id di menu 1510-1514, fuori da 1-52 e 900-999 del sistema. Cerca (Super+Spazio) ora trova anche Caratteri e Informazioni (l'Indice li aveva già, `search_results` guardava solo `ALL_APPS`: digitando «caratteri» non usciva niente). Limiti: non si possono aprire né installare file di caratteri (`haiku_gui::ttf::Font` tiene byte `'static`: servirebbe tenerli per sempre in memoria), gli altri sette del cartello `fonts/` (Noto, Source Sans, Source Code, Space Mono…) non sono incorporati (pesano 1,9 MB nel kernel), Courier Prime, Comic Neue e Caveat non li usa ancora nessuna app, nessun peso oltre al Semigrassetto di Inter; `apps/fonts.rs` (`Library`, l'elenco finto) resta con le sue prove ma nessuna vista lo usa. Provata nel kernel x86 in QEMU (1280×800 e 480×272: Cerca → «caratteri», scrittura, Ctrl+ e Ctrl −, Ctrl+C e il nome nel vassoio Super+V, Esc, cambio di carattere con Giù e con Destra; test-qemu 32, tavoli 3, impostazioni 1) e nell'anteprima (PC, PSP, telefono). PSP simulata: giro 1261/895 ms e riapertura 527 (invariati: Caratteri non è nel giro). Nessun carattere nuovo nel kernel (12,23 MB con le novità di main). Schermate: `design/screens/identity/caratteri-gnome-{pc,kernel,psp,telefono}.png`. Prossime: Strumenti (sensori), Server, Dischi, Studio.

### Server come Cockpit, Synology e le Impostazioni di GNOME

Ivan (21/12/2026): «prosegui». Server era una finestra fissa 820×560 con la barra dei pannelli sempre disegnata: sulla PSP e sul telefono la barra mangiava lo schermo e la pagina non scorreva; si usava solo col mouse; diceva un nome host scritto a mano («haiku-server.local»), aveva una «i» che non faceva niente, e «Elimina» e «Rimuovi condivisione» cancellavano subito. Ora segue la grammatica del sistema (frecce, Invio, Indietro) e dice cose vere: la Panoramica come Cockpit (indirizzo e memoria della macchina), la scheda del servizio come il pannello Servizi di Synology (porta e chi lo può usare), elenco e poi pagina nelle finestre strette come le Impostazioni di GNOME.

| | Prima | Ora |
|---|---|---|
| Forme | 820×560 con barra fissa di 210 punti, niente scorrimento | Da 520 punti in su la barra a sinistra e la pagina; sotto (PSP, telefono) l'elenco dei pannelli, poi la pagina con «‹ Server» in cima (Esc torna). La pagina scorre: rotella, barra, PagSu/PagGiù, Inizio/Fine |
| Tastiera | Solo Tab e Invio dentro i campi | Larga: Su e Giù cambiano pannello, Tab entra nella pagina, frecce e Invio valgono un clic; stretta: le frecce partono subito. Nei campi Tab va al seguente, Invio conferma, Esc esce; la porta accetta solo cifre. Ctrl+N: nuovo utente o nuova condivisione |
| Panoramica | Tre numeri, i servizi accesi e un nome host finto | Tre numeri; «Attivi ora» (un clic va al pannello del servizio); «Questo server»: l'indirizzo vero di ogni scheda di rete, la memoria, da quanto è acceso; l'avviso «L'amministratore non ha password» porta a Utenti e gruppi col campo pronto |
| Servizi | Riga con interruttore, la «i» morta | Scheda del servizio (clic sulla riga o sulla «i»): la descrizione intera e, per SFTP e WebDAV, la porta con «Cambia» e «Predefinita (N)» (1-65535; una già usata da un altro servizio si rifiuta). Firewall, DHCP, hotspot e VPN dicono «Non ancora collegato: questo interruttore non accende il servizio»; i servizi non scritti, «Non ancora disponibile» |
| Cose che non si disfano | «Elimina» e «Rimuovi condivisione» subito | Due pressioni: la prima chiede «Premi di nuovo per confermare: non si può disfare» e il pulsante diventa rosso |
| Verbi | Nota nella barra degli strumenti | Intestazione: «Nuova condivisione» (Condivisioni) o «Nuovo utente» (Utenti e gruppi); ☰ «Server»: Nuovo utente (Ctrl N), Nuova condivisione, Copia l'indirizzo, i nove pannelli. Le note («Porta cambiata») sono avvisi `ui::notice` |

Dati veri: `net::schede()` (le schede e il loro IPv4, riletti ogni 2 s), `sysinfo::get()` (memoria) e `about::since` (tempo acceso); nessun nome host inventato. Scoperto lavorando: il kernel legge il registro dei servizi solo in `x86/kernel/src/nasd.rs`, per accendere WebDAV e SFTP e per la loro porta. Nessuno controlla `Registry::only`/`may_use` (chi può usare un servizio) e firewall, DHCP, hotspot e VPN, «pronti» nel catalogo, non guardano l'interruttore. Perciò la scheda NON ha «chi può usare» (la prima versione lo aveva e prometteva una protezione che non c'è: tolto) e la porta si cambia solo per SFTP e WebDAV (`live()` nell'app). `nasd::reload` ora chiude gli ascolti quando una porta cambia e `poll` li riapre sulla nuova: prima il cambio valeva solo allo spegnimento e riaccensione. Provato in QEMU con un gancio provvisorio nel kernel NAS (non tenuto): WebDAV da 443 a 444, poi la 8444 dell'host risponde e la 8443 no, e SFTP (paramiko) funziona ancora. Nuovi per la scrivania: nessuno (usa `ui::focus`, `ui::scrollbar`, `ui::notice`, `Hits`); id di menu 1600-1608 (vai al pannello), 1620 (nuovo utente), 1621 (nuova condivisione), 1622 (copia l'indirizzo). Trappole: l'intestazione si disegna PRIMA di `draw`, quindi `head()` non può dipendere dalla larghezza vista in `draw` (il verbo «Indietro» non compariva: ora la riga «‹ Server» sta nella pagina); i `Hits` non sono tagliati alla vista, così le celle fuori schermo restano raggiungibili con la tastiera e `ui::focus` scorre fino a loro; `Hits::at` dà l'ultimo che contiene il punto, quindi la riga del servizio va registrata prima del suo interruttore.

Limiti: «chi può usare un servizio» c'è nel modello ma nessun servizio lo controlla (`webdav::handle` e `GateBackend` non ricevono il registro): l'app lo mostrerà quando sarà vero; firewall, DHCP, hotspot e VPN non sono collegati all'interruttore (solo SFTP e WebDAV lo sono, 2 dei 6 «pronti»); i gruppi non si vedono (il pannello si chiama «Utenti e gruppi», ma `Who::Group` non è in vista); il file è raddoppiato (589 → 1171 righe) per le forme strette, la tastiera, la scheda del servizio e la Panoramica vera. Provata nel kernel x86 in QEMU (1280×800 e 480×272: Panoramica con 10.0.2.15 e 512 MB, schede di SFTP e del VPN, Utenti e gruppi, elenco → pagina → Esc, frecce e Invio; test-qemu 32, tavoli 3, impostazioni 1), tre prove nuove nella scrivania (`server_stretto_con_la_tastiera`, `server_larga_conferma_prima_di_eliminare`, `server_porta`: desk 55+107+4) e nell'anteprima (PC, PSP, telefono, anche in fondo alla pagina). PSP simulata: giro 1262/896 ms, riapertura 527 (invariati: Server non è nel giro). Kernel 12,25 MB (12,23 prima). Schermate: `design/screens/identity/server-gnome-{pc,kernel,psp,telefono}.png`. Prossime: Strumenti (sensori), Dischi, Studio.

### Strumenti come i Sensori di KDE e la Posizione di GNOME

Ivan (21/12/2026): «prosegui». Strumenti (posizione, radio, bussola, dati mobili) non riceveva niente da nessuna macchina: sul PC, in QEMU e sulla PSP simulata nessun driver gli dava un fix, una stazione o un campo magnetico, e l'app mostrava solo attese («In attesa dei satelliti...», «Radio non collegata», «Sensore non collegato», «Spenta») sotto quattro linguette per pagine che non potevano mai riempirsi. Era disegnata due volte (scrivania e app isolata) con una tabella fissa di 460 punti che sulla PSP e sul telefono usciva dalla finestra. Solo il Pi (`rpi`) la riempie, sullo schermo grezzo del telefono (`disegna`, invariato).

| | Prima | Ora |
|---|---|---|
| Disegno | Due copie (`tools.rs`, `strumenti-iso`), tabella fissa 460×400 | Una sola vista nel cuore (`apps/strumenti/src/vista.rs`, trait `Pen`): la scrivania la disegna col pittore, l'app isolata coi comandi; le due non possono più differire |
| Cosa si vede | Quattro linguette sempre | Solo gli strumenti che la macchina ha (`Strumenti::pagine`: GPS se c'è un ricevitore o un fix, radio, bussola se c'è il sensore, dati mobili se c'è un APN o una connessione); con uno solo il nome in titolo, senza linguette |
| Senza strumenti | Messaggi d'attesa | «Nessuno strumento»: i quattro che la vista sa mostrare, tutti «Non presente», «Compaiono quando la macchina li ha.» e «Mostra un esempio» |
| Dati di prova | Non c'erano | Una passeggiata, una radio con quattro stazioni, una bussola, la rete accesa: sempre con «Dati di prova» e «Fine esempio» in fondo. Si offrono solo dove non c'è niente di vero (sostituirebbero lo stato) |
| Forme | 460 punti fissi | Largo: linguette; stretto (< 380 punti, telefono): «‹ nome ›»; basso (PSP): margini sottili e, su Posizione e Radio, due colonne (letture a sinistra, mappa o stazioni a destra) |
| Tastiera | Tab, Ctrl+1..4 nell'app isolata; niente nella scrivania | Sinistra, Destra, Tab (Maiusc+Tab indietro), Ctrl+1..4; ☰ «Vai» con gli strumenti che ci sono e i dati di prova (id 1520-1524) |
| Mappa e bussola | Gradi di longitudine e latitudine sulla stessa scala | La mappa tiene conto di cos(latitudine): i percorsi hanno la forma vera; il quadrante è in alto, a fianco delle letture, con le righe «Rotta», «Inclinazione», «Giroscopio» |

L'app isolata non usa più `alloc`: niente heap da 128 KB (il segmento dati passa da 135 KB a 4 KB), l'ELF ARM64 si compila senza `-Zbuild-std`; il codice cresce di 9 KB (ELF 26,6 → 35,2 KB, kernel x86 12,25 → 12,30 MB). Chiede le misure alla scrivania col record 6 (`kit::Cmds::sys`) e disegna in punti assoluti. Prove: 13 prove nuove del cuore (stato vuoto, presenza, tocchi su ogni pulsante disegnato, niente fuori dall'area a 11 misure e 3 corpi), una della scrivania (clic sul pulsante, frecce, Ctrl+3, linguetta, «Fine esempio»), schermate nel kernel PC e PSP (clic con il puntatore, Destra, Ctrl+3). Limiti: nessun driver collega ancora i dati veri (servono chiamate del kernel come `net::set_stato`/`sysinfo`); la radio non ha comandi nella scrivania (sintonia e scansione esistono solo nel telefono a schermo grezzo); copiare le coordinate negli appunti non c'è (l'app isolata non ha appunti).

### Dischi come GNOME Dischi e KDE Partition Manager

Ivan (21/12/2026): «prosegui». Dischi nel kernel era un programma a parte: a schermo intero, fuori dalla scrivania (`x86/kernel/src/diskmode.rs`), senza finestra, senza barra del titolo, senza menu, senza traduzioni, con un disegno suo a piena risoluzione che sulla PSP e sul telefono non si adattava; F7 o Esc per tornare. Ora è una finestra come le altre: il modello (`apps/disks`, tabelle GPT, operazioni validate prima di toccare il disco, primo soccorso, pool Kintsugi) è lo stesso, la vista è nuova (`desk/src/apps/dischi.rs`) e segue GNOME Dischi (i dispositivi a sinistra, del disco scelto la mappa, l'elenco, i dettagli) e KDE Partition Manager (le modifiche si accodano e partono solo con «Applica»).

| | Prima | Ora |
|---|---|---|
| Forma | Schermo intero del kernel, senza finestra | Finestra 860×580 (minima 300×240) con l'intestazione del sistema, una sola alla volta; F7 la apre ancora, Ctrl+W la chiude. Resta la conferma dell'amministratore all'apertura |
| Larga e stretta | Un disegno solo | Da 560 punti: l'isola dei dispositivi a sinistra (dischi, poi «Pool Kintsugi») e la pagina. Sotto (PSP, telefono): l'elenco dei dispositivi, poi la pagina con «‹ Dischi» in cima (Esc torna). F9 e il tondo dell'intestazione mostrano e nascondono la barra (stretta: elenco e pagina) |
| Disco | Mappa e lista disegnate a mano | Titolo, bus e stato; i pulsanti (Nuova partizione, Elimina, Ridimensiona, Formatta, Primo soccorso, Inizializza; i non possibili sono spenti); la mappa a segmenti col colore del formato; l'elenco (nome, file system, dimensione, occupato, tipo); i dettagli della riga scelta; «Operazioni in coda (n)» con «Annulla l'ultima». In intestazione il verbo «Applica (n)» ✓ |
| Pool | Vista a parte | Pagina «Pool Kintsugi»: salute, dischi del pool (sano o guasto), volumi con protezione (Nessuna, Copia doppia o tripla, Parità 1-3), capacità e usato; «Nuovo volume»; un volume bloccato si sblocca con la passphrase. «Parità N» e i nomi si traducono |
| Tastiera | Frecce, Tab, Invio | Su e Giù scelgono la partizione, Tab il disco, Ctrl+N nuova, Canc elimina, Ctrl+Z annulla l'ultima, Ctrl+Invio applica; ☰ «Dischi» con tutti i comandi (id 1700-1709) |
| Finestre di dialogo | Disegnate a parte | Nuova partizione, Formatta, Ridimensiona, Nuovo volume, Sblocca, Applicare le modifiche?, Inizializzare il disco?: frecce ovunque (Su, Giù e Tab tra le righe, Sinistra e Destra cambiano taglia o scelta, Home e Fine ±64, Invio conferma, Esc annulla). Sulla PSP i pulsanti salgono in cima e l'elenco lungo si accorcia («… +k») |

Dati veri: `kfs::disks()` (IDE, AHCI, NVMe con modello e bus), `kfs::pool_info`, `kfs::create_volume`, `kfs::unlock_volume`; il kernel li dà alla finestra con `dischi::set_host` all'avvio della scrivania, senza host la finestra lo dice. Il crate ha ora un `demo` (`disks()`, `pool()`: un NVMe con EFI, sistema e Windows, un disco da 4 TB, una chiavetta, un pool di quattro dischi con uno guasto) per le anteprime e le prove: nel kernel si vede solo il disco di prova («QEMU HARDDISK», in uso per intero dal pool di sistema, pulsanti spenti).

Il vecchio schermo intero resta dov'è utile: nella scrivania classica a heap piccolo (`main.rs`), nell'installer grafico (`wizard.rs`, `installmode.rs` usano `diskmode::disk_list`) e su ARM64 (Disks va in `take_external` come prima, `desk` senza la feature `disks`). Nel kernel x86 con la nuova scrivania F7 apre la finestra (`d.open(AppKind::Disks, None)`); `test-accounts.sh` chiude Dischi con Ctrl+W invece di F7.

Limiti: i testi del modello (stato, errori, «In coda: …», le righe della coda, il rapporto del primo soccorso) restano in italiano (il crate non ha traduzioni); non ci sono montaggio e smontaggio, SMART né immagini disco; i dischi si rileggono quando si riapre la finestra (niente aggiornamento al volo per chiavette inserite); Ctrl+N su un disco «in uso» dice «usa Inizializza» anche se Inizializza è spento per quel disco; le dimensioni usano la virgola decimale. Provata nel kernel x86 in QEMU (1280×800 e 480×272: elenco, Tab, Ctrl+N, Esc, Giù, pool; F7 apre, Ctrl+W chiude e riapre; test-qemu 32, tavoli 3, impostazioni 1), tre prove nuove nella scrivania (`dischi_tastiera_coda_e_applica`, `dischi_pool_nuovo_volume_e_sblocco`, `dischi_stretto_elenco_pagina_e_dialogo`: desk 56+120+4) e una nell'app (`la_mappa_riempie_la_larghezza`); `apps/disks` 27 prove; ARM64 compila; PSP simulata giro 809/807 ms, riapertura 505 ms (Dischi non è nel giro); kernel x86 12,83 MB. Anteprime: `preview 1280 800 DIR dischi` (+ `_coda`, `_nuova`, `_pool`, `_sblocca`, `_pagina`, `_vuoto`).

### Studio sugli schermi stretti (l'editor di giochi)

Ivan (21/12/2026): «prosegui». Studio (`studio/`, l'editor di giochi con le sue demo, il suo disegno vettoriale e il tema scuro) è l'ultima app della revisione e la più grande: nel kernel è a schermo intero (F6, `x86/kernel/src/studiomode.rs`), senza finestra e senza intestazione del sistema. Guardata dalla PSP e dal telefono non reggeva: sotto gli 800 punti la barra in alto sovrapponeva le otto linguette ai pulsanti e le tre colonne (elenco, pagina, proprietà) si stringevano fino a non leggersi più. Questo giro cambia solo come si disegna sulle misure strette; dove abita (finestra della scrivania o app isolata) resta da decidere, vedi i limiti.

| | Prima | Ora |
|---|---|---|
| Quando | Una sola forma | Stretto sotto 64 unità di larghezza (unità = min(altezza/56, larghezza/88), almeno 10: sotto 640 punti con l'unità minima): PSP 480×272, telefono 390×844, finestre piccole. 800×480 e 1280×800 restano larghi, identici byte per byte a prima |
| Colonne | Tre sempre | Un pannello alla volta: Elenco, Pagina e il terzo col nome della scheda (Oggetti, Proprietà, Comandi...). Una riga di tre pulsanti sopra la barra di stato li cambia; Tab fa lo stesso dalla tastiera e la barra di stato dice sempre i tasti del pannello visibile |
| Barra in alto | Otto linguette + pulsanti con le scritte | «‹ Scheda ›»: due pulsanti scorrono le otto schede in giro e il nome sta in mezzo; Suoni, Crea, Salva e Gioca restano come segni, senza scritte |
| Dall'elenco alla pagina | - | Toccare una riga porta alla pagina; nella Mappa l'elenco sono gli strumenti e si resta lì. Invio porta avanti come prima (Mondo apre la mappa, Storia ed Eventi vanno al testo, le altre schede alle proprietà) |
| Mappa | Camera e zoom sul riquadro centrale | Invariati: i pannelli nascosti non cambiano le misure, solo non si disegnano e non si toccano |
| Suoni e Crea | Misure fisse da schermo grande | Suoni: lista a due quinti della larghezza al massimo e pannello tagliato al corpo (non sale più sulla riga dei pannelli); Crea disegna dentro il corpo |
| Suggerimenti tasti | Sempre | Nascosti sul telefono (sotto 40 unità), restano sulla PSP |
| Tastiera nel kernel | Tab e F10 non arrivavano all'editor (il suggerimento «Tab pannello» non funzionava) e le schede si cambiavano solo col puntatore | Tab gira tra i pannelli, F10 apre i Suoni, L e R delle console scorrono le schede (`Editor::step_tab`, come «‹ ›») |

Provato: 6 prove nuove (`studio/tests/stretto.rs`: soglia e largo invariato; ogni scheda e pannello a 480×272, 390×844 e 800×480 disegna e tiene i controlli dentro lo schermo; solo i controlli del pannello visibile esistono; i tre segmenti e ‹ › cambiano pannello e scheda a giro; toccare una riga salta alla pagina tranne nella Mappa; Suoni e Crea stretti) e le 13 schermate larghe ridisegnate: uguali a prima byte per byte. Tavole `design/screens/identity/studio-stretto-{psp,telefono,kernel-pc,kernel-psp}.png`. Anteprime: `cargo run --release --example editor_shots -- DIR` (`SHOT_4K=1` per i 4K) dà per ogni scheda anche `_elenco_`, `_pagina_` e `_proprieta_` a 480×272 e 390×844.

Limiti, da decidere con Ivan prima di andare oltre: dove abita Studio (finestra della scrivania con i `.hgame` aperti da File e salvataggio continuo, app isolata come Foto e Musica quando le app avranno l'audio, o schermo intero com'è); le funzioni del menu «Giochi» (Nuovo, Apri, Salva con nome: oggi apre solo le quattro demo e salva in `/documenti/`); il tema chiaro o scuro che segue il sistema (oggi è sempre scuro); le traduzioni in inglese; il gioco vero e proprio (F5) a 480×272 e 390×844 si vede com'è, non è stato toccato.

## Barra del titolo, seconda edizione (Ivan, 20/12/2026)

Scelta «B · Sigillo corallo», senza testo sui verbi. Sigillo = cerchio corallo (`Theme::red`) con ×
bianca, sempre visibile (spento sui fogli dietro, vivo al passaggio). L'angolo piegato non c'è più.
Glifo dell'app più grande (6/10 dell'intestazione). Verbi dell'app: solo segni, in una capsula; la
parola compare nel cartellino al passaggio.

Seconda passata (Ivan, 20/12 sera): la linguetta di carta c'è solo se il fascicolo ha più fogli,
altrimenti glifo e titolo semplici; a destra in fila capsula dei verbi, ☰, – (riduci), □ (schermo
intero) e sigillo; presa a puntini in basso a destra (16 punti) per ridimensionare. La finestra
ingrandita resta com'è (Ivan non vuole il titolo nella barra di sistema).
Angoli puliti (Ivan, 21/12/2026: «spuntoni agli angoli», «elementi in basso approssimativi»): il
contenuto del foglio è rettangolare, quindi prima di disegnarlo si copia quel che c'è sotto i quattro
angoli (`sotto_angoli`) e dopo lo si rimette fuori dalla curva (`angoli`, stessa copertura di
`rrect`). Prima si rimetteva lo sfondo: sopra un altro foglio si vedeva un triangolo di cielo e
mancava l'alone. La presa è di sei puntini tondi, il primo sulla diagonale a 6 dalla curva
(`presa_o`); lo stato della riga in fondo finisce dopo la presa, i tasti cominciano a 20.
Col poco spazio (telefono a tasti 240×320) il titolo diventava «…» e restava «· Appunti»: ora un
foglio solo dà al titolo fino al 40% della larghezza, il nome dell'app compare solo se il titolo
ci sta intero accanto, e gli strumenti tengono quelli che entrano nel resto (`paint_head`).
Telefono e tasti: stessa grammatica (× corallo 44 pt, Indietro), nei passi successivi.

Barra di sistema (Ivan, 20/12/2026 sera): trasparente (velo di carta sullo sfondo, come Mac e GNOME);
a sinistra i menu dell'app davanti come il Mac (nome dell'app = tutti i comandi coi frequenti, poi
File, Modifica, Visualizza…), solo in forma scrivania: tablet, telefono, console e terminale tengono
il ☰ nel foglio (`Desk::menu_alto`); al centro data e ora che aprono gli avvisi; a destra Cerca e la
pillola dei segni con la batteria, percentuale a scelta (Impostazioni › Aspetto, `Config::batt_pct`).
I tavoli non si vedono nella barra, come sul Mac (Super+Tab, Super+Ctrl+frecce).

**Isole** (Ivan 20/12/2026, sostituisce la barra tipo Mac): niente barra in alto, tre ovali di carta sullo
sfondo. Sinistra: l'app davanti (tessera, nome, ⌄; clic = tutti i comandi coi frequenti, come il ☰).
Centro: data e ora, pallino corallo se ci sono avvisi; clic = avvisi. Destra: Cerca e i segni di stato
(percentuale della batteria a scelta). Solo forma scrivania; le altre forme tengono il ☰ nel foglio.

**L'isola si allunga** (Ivan 20/12/2026, «la A»): clic sull'isola dell'app = l'ovale si allunga verso destra
con le sezioni (Archivio, Modifica, Formato, Visualizza…), come una barra degli strumenti che compare solo
quando serve. Clic su una sezione = i suoi comandi sotto, la sezione aperta diventa una pastiglia
d'inchiostro; passando sulle altre si cambia sezione. Esc o clic fuori = l'isola torna piccola. L'ora si
sposta a destra se l'isola lunga la toccherebbe. Alt da solo apre ancora l'elenco completo (☰).

**Isola dello stato e Orizzonte a isola** (20/12/2026, idee delle isole): a destra Cerca, Silenzio (solo se
acceso), rete, audio, batteria e in fondo Spegni (apre la schermata di sistema). Mentre la fotocamera o la
registrazione dello schermo sono accese compare a sinistra una capsula ambra col nome («Fotocamera»,
«Registra»). In basso l'Orizzonte diventa un ovale al centro: Indice, app fisse col puntino se hanno un
foglio aperto, i fogli aperti come piccole carte col nome (quella davanti bordata di luce), il Cestino.
Solo forma scrivania; le altre forme tengono la striscia intera.

**Pulizia** (Ivan 20/12/2026, «un po' caotico», spunti Mac, GNOME, KDE, HarmonyOS): l'Orizzonte a isola ha
solo tessere, come il Dock. Ogni app fissa tiene il suo posto e, se ha fogli aperti, mostra una tessera per
foglio con un trattino sotto (lungo e di luce per quello davanti; il nome compare al passaggio). Le altre app
aperte vengono dopo un filo, poi il Cestino. Il bottone rosso della registrazione non galleggia più: la
capsula ambra «Registra» dell'isola dello stato la ferma con un clic.

**Comandi a sinistra** (Ivan 20/12/2026, sera): nell'intestazione i comandi del foglio stanno a sinistra in
una capsula leggera (sigillo corallo con la ×, –, □), gli strumenti dell'app al centro, il nome del foglio e
la sua tessera a destra. A tutto schermo il foglio comincia sotto le isole e i suoi comandi entrano
nell'isola dell'app, prima del nome (come iPadOS); la freccia dell'isola ora punta a destra. Impostazioni ›
Aspetto: barra in alto a isole, unica o trasparente; nascondi la barra; barra visibile a tutto schermo.

**Tavoli e tutto schermo vero** (Ivan 20/12/2026, card e messaggio): accanto all'ora un puntino per tavolo,
pieno quello dove sei, solo se ce n'è più d'uno; un clic apre la panoramica. Un'app a tutto schermo prende
tutto lo schermo (come Mac e GNOME): la barra sparisce e ricompare portando il puntatore sul bordo in alto,
intera, del colore dell'intestazione dell'app, coprendola; i comandi del foglio stanno nella sua isola.
«Barra a tutto schermo» in Impostazioni › Aspetto la lascia sempre visibile.

**Titolo senza icona** (Ivan 20/12/2026, notte): di base niente tessera dell'app, né nell'isola in alto né
nell'intestazione. Il titolo dice il documento in grassetto e, dopo un punto, l'app in grigio («Senza titolo ·
Carta»); se l'app non ha un documento, solo il suo nome. Un clic sul titolo apre il foglietto (posto e
sigilli), come il titolo delle finestre del Mac. Impostazioni › Fogli › «Icona dell'app» la rimette.

**Corallo, ambra, luce** (Ivan 21/12/2026, dopo le prove «Pieno, mezzo, vuoto», quadrati e isola): i comandi
del foglio sono tre cerchi pieni da 20 punti, a 5 punti l'uno dall'altro, senza capsula. Il primo ha il
centro a 20 punti dall'angolo e l'angolo del foglio ha raggio 20: cerchio e curva sono concentrici, 10 punti
di carta tutt'intorno (`Desk::win_rad`; il cursore «Raggio degli angoli» lo cambia). Colori fissi, di giorno e
di sera (`CTL_COL`): corallo `#E8482B` con la × bianca chiude, ambra `#FFC61A` con una riga scura al centro
riduce (giallo = gira ma non lo vedi), luce `#2E6CF6` con due angoli bianchi ingrandisce; niente verde.
Al passaggio, in 150 ms avanti e indietro (`Desk::ctl`), il colore si fa più profondo e il segno si muove: la
× si apre, la riga scende verso la riga delle app, gli angoli si allargano. Premuto più scuro; sui fogli
dietro grigi col segno color carta. A tutto schermo gli stessi cerchi stanno nell'isola dell'app e gli angoli
puntano verso dentro (escono da tutto schermo). I segni sono disegnati solo con numeri interi
(`Painter::seg`), il kernel non ha la virgola mobile. Prove: `design/screens/identity/cerchi*.png`
(anteprima `cerchi`).

**Isola dello stato, Regolazioni e freccia dell'isola** (Ivan 21/12/2026). Isola dello stato: i segni in più

(Silenzio, Contrasto, Lente, Lettore) compaiono solo se accesi; oltre due stanno dietro una freccia ‹ e l'isola
si allunga verso sinistra al clic (Esc o clic fuori la richiude). Con il pannello aperto l'isola diventa una
pillola d'inchiostro. La capsula ambra mostra il segno di chi guarda o registra (fotocamera, registrazione), non
la parola. **Regolazioni** («Cinque, sette, cinque», non i riquadri del Mac): un foglio unico con angolo 34
(12 di margine + 22, concentrico), cinque cerchi da 44 (Wi-Fi, Bluetooth, Aereo, Silenzio, Luce di sera), due
cursori sottili col pomello pieno (luce e volume; trascinando mostra il numero, un clic sul pomello del volume
lo azzera), la musica in evidenza se suona (copertina 48, ‹‹ ❚❚ ››, riga del tempo), altri cinque cerchi
(Contrasto, Lente, Registra, Blocca, Impostazioni) e la batteria in fondo. Frecce, Invio e Spazio lo usano da
tastiera; il foglio scende di 10 punti in 220 ms. I puntini dei tavoli accanto all'ora sono tolti: i tavoli non
stanno nella barra, come sul Mac. **Freccia dell'isola**: l'isola dell'app finisce sempre con una freccia; al
clic le sezioni escono in 200 ms, la freccia corre in fondo girandosi da › a ‹ e l'ora scivola a destra insieme
all'isola; un clic sulla ‹ fa tutto all'indietro. Vale anche a tutto schermo, dopo i tre cerchi. **Trasparente**
(Impostazioni › Aspetto) ora vuol dire senza isole: tutte le sezioni sempre in vista sul cielo. Prove:
`design/screens/identity/barra-*.png` (anteprime `regolazioni`, `menu_isola`, `isola_freccia`).

**Isole sulla stessa riga** (Ivan 21/12/2026: «non perfettamente allineate in alto»). Cerca era alta quanto la barra e faceva sporgere l'isola dello stato di 2 punti sopra e sotto: ora ogni parte delle isole sta sulla riga 2–28 (`isole_da`, prova `le_isole_stanno_sulla_stessa_riga`). Passaggio e aperto sono una sola pillola (`Desk::pillola`): alta 20, 3 punti dentro l'isola, velo o inchiostro, per sezioni, frecce, Cerca, ora, segni e Spegni; la capsula ambra è la prima pillola dell'isola dello stato. Le Regolazioni scendono 6 punti sotto l'isola come i menu, col bordo destro sul suo.

**Isole in basso** (Ivan 21/12/2026: «più dinamiche», card «Tonde, tutto concentrico», poi senza nomi, anteprime, tavoli e tutto schermo). L'Orizzonte della scrivania sono tre isole come in alto, alte 44 a 6 punti dal bordo, angolo 22: a sinistra l'Indice (il logo) e le app fisse, al centro i fogli aperti, a destra Scaricati e il Cestino. Pillole 36 (angolo 18) e tessere tonde 28 (angolo 14), tutto concentrico (`Icons::tonda` taglia a cerchio la tessera). Al centro ogni foglio ha il nome intero (misurato al disegno in `nomi_w`, perché i caratteri non si possono misurare mentre si dipinge); senza nomi (`Config::nomi`, Impostazioni › Dock) una tessera per app (`DockItem::Gruppo`) con la linea o i pallini (`pallini`). Le anteprime (`Desk::anteprime`, `paint_anteprime`) escono dopo 400 ms e disegnano il foglio vero in piccolo (`xform` + `paint_window`). I tavoli sono pallini senza isola sopra l'isola al centro (`pallini_tavoli`), l'Orizzonte allora prende 68 punti invece di 56. Trasparente: `chiaro_sotto` guarda la luce sotto ogni isola e sceglie voci d'inchiostro o di carta; per questo `zone_basso` fa ridisegnare ogni isola intera (non più la striscia di tutte e tre, che rifaceva lo schermo spostando un foglio vicino al bordo). A tutto schermo `basso_out` le fa uscire dal bordo in basso, di carta con l'ombra. Prove `le_isole_in_basso_sono_concentriche_e_allineate`, `senza_nomi_una_tessera_per_app_e_anteprime_al_passaggio`; anteprime `isole_basso`, `isole_basso_icone`, `isole_basso_anteprime`, `isole_basso_trasparenti`, `isole_basso_tavoli`, `isole_pieno`; manuale tavola 18.

**Barra unica** (Ivan 21/12/2026: «perfetto, questo deve essere il comportamento di sistema»). La riga degli strumenti dell'app sale nell'intestazione se ci sta intera e il nome del documento resta intero (il nome dell'app in grigio solo se ci sta anche lui); se no resta sotto, come prima. Lassù sta al centro del foglio, dopo i verbi, che vanno accanto ai cerchi: 15 punti dai cerchi alla capsula e dalla capsula alla riga. Il foglio guadagna l'altezza della riga. Vale a finestra e a tutto schermo, su scrivania e tablet (il telefono ha la sua riga del titolo, terminale e tasti la loro griglia). L'app la dichiara (`App::riga`: voci x, y, larghezza, altezza e altezza della riga; per le app a comandi il record 9 della dichiarazione, `haiku_testo::draw::riga`) e sa se è salita (`App::riga_su`, `SYS_RIGA`): l'Orologio fa le viste alte come i verbi, Carta fa scendere il menu degli stili sotto la riga salita. Il sistema la ridisegna lassù (`iso::paint_riga`, senza il fondo della riga) e le dà i clic al suo posto vero (`Desk::riga_alta`); la barra di File (`has_toolbar`) prende tutto lo spazio tra i verbi e il titolo, come il percorso nell'intestazione di Dolphin. Movimento in 200 ms come la data (`Desk::su_e`): la riga scivola sotto l'intestazione insieme al foglio, i verbi passano a sinistra e gli strumenti compaiono lassù nell'ultimo terzo, così niente si incrocia; scendere è la salita all'indietro, ma lassù gli strumenti spariscono subito per non coprire titolo e verbi. Il Calendario non ancora: la sua riga cambia con la larghezza. Prove `la_riga_degli_strumenti_sale_nel_titolo_se_ci_sta_intera`, `le_viste_dell_orologio_salite_si_cliccano_nel_titolo`, `la_barra_di_file_sale_nel_titolo_e_scende_se_stretta`; anteprima `barra_unica`; schermate `design/screens/identity/barra-unica.png`.

**Barra laterale e ispettore** (Ivan 21/12/2026, scelta «isola staccata dai bordi»). Due parti di sistema, uguali in ogni app: a sinistra la barra laterale per spostarsi, a destra l'ispettore su ciò che è scelto. Sono isole di carta incavata staccate 6 punti dai bordi della loro colonna (`ui::isola`, `ISOLA`), con gli angoli del raggio dei fogli, così la curva resta concentrica a quella del foglio; colonne di 220 (`LATO`) e 280 (`ISPETTORE`). Nella barra i gruppi hanno l'occhiello (maiuscolo, color luce, `ui::occhiello`), la riga scelta è una pillola piena di luce con l'inchiostro che ci sta sopra (`ui::riga`, `Theme::on`), sotto il puntatore un velo di luce. L'ispettore ha la sua × in alto a destra (`ui::chiudi`) e i campi con l'etichetta piccola sopra il valore (`ui::campo`). Foglio stretto (meno di 600 punti): la barra non sta accanto; F9 la apre sopra il contenuto, con un velo e l'ombra; un clic sceglie e la chiude, Esc la chiude. Tasti: F9 la barra laterale, Ctrl+Alt+I l'ispettore (come Cmd+Opt+I del Finder; Alt+Invio apre la finestra Proprietà del sistema, come in Windows e Dolphin; F11 resta il tutto schermo del sistema). Prima app File (Luoghi, Cartelle, Informazioni); poi Impostazioni e Server (sparita la colonna a tutta altezza del sistema, `App::sidebar`: l'isola la disegna l'app, con la rotella se le righe non ci stanno), Caratteri (righe alte: lo stesso angolo di una riga sola) e Anteprima (pannello di Okular con F9, linguette a pillola); le altre seguono. Prova `la_barra_laterale_di_file_e_un_isola_e_l_ispettore_ha_la_x`; anteprima `dolphin` (`desk_file_dolphin_stretta`); schermate `design/screens/identity/barra-laterale-file.png`.

**I loro tasti nell'intestazione** (Ivan 21/12/2026: «non vedo un tasto per aprire o chiudere la sidebar»). Li mette il sistema, come Mac, Windows e GNOME, solo se l'app ha la parte (`App::lati`: la voce del ☰ che la apre e se ora si vede): la barra laterale in un tondo di 30 punti, 15 dopo i cerchi; l'ispettore nello stesso tondo, 15 prima del nome. Acceso, il tondo è una pillola di luce tenue col segno in luce; il cartellino dice nome e tasto (F9, Ctrl+Alt+I). Segni `pannello` e `ispettore` (`Sym::Lato`, `Sym::Ispettore`). Sul foglio stretto File toglie il tasto dell'ispettore, che non ci sta. Il nome finisce dove finisce la curva dell'angolo, a 20 dal bordo (`win_rad`), non più dentro la curva (scelta di Ivan «libero, a 20 punti»); il Terminale non ripete il suo nome: il titolo è la cartella. Prova `l_intestazione_ha_i_tasti_della_barra_laterale_e_dell_ispettore`.

**Cerca nel titolo** (Ivan 21/12/2026: «la ricerca al centro della barra del titolo, come casella; se gli strumenti salgono diventa icona»). Anche lei è del sistema, come Windows 11 e il Mac: l'app dice solo se cerca e cosa (`App::cerca`: il campo e lo stato corto, «2 di 7», «riga 12») e riceve i tasti (`App::cerca_key`). La casella è una capsula alta 30 come quella dei verbi, larga fino a 280, al centro del foglio; i verbi vanno accanto ai cerchi; la lente sta al centro della curva di sinistra, lo stato finisce al centro di quella di destra e sparisce se lascerebbe al testo meno di metà. Se la casella non ci sta (sotto 160) o se salgono gli strumenti diventa una **lente**, un tondo di 30 15 punti prima dell'ispettore o del nome; la barra unica fa i conti con la lente, non con la casella. Un clic sulla lente apre la casella sopra la zona (strumenti e verbi spariscono finché è aperta), un altro clic o Esc la chiude; la lente è accesa (pillola di luce tenue, segno in luce) mentre si cerca. Il fuoco lo dà il clic sulla casella o il tasto dell'app (`Req::Cerca`: Ctrl+F, Ctrl+Maiusc+F nel Terminale come Konsole); un clic nel foglio lo toglie ma lascia la ricerca. Sul telefono la lente sta tra i verbi della riga del titolo e, accesa, la casella prende la riga. Fatte Terminale, Anteprima (documenti) e Griglia: le loro barre di Cerca in fondo non ci sono più; mentre scrivi Terminale e Anteprima trovano già, Griglia aspetta Invio come Calc. Prova `la_ricerca_sta_al_centro_del_titolo_e_diventa_lente`. Poi le app a cuore: il cuore dichiara la sua ricerca (record 10: fuoco, testo, stato) e il sistema gli dice quando la casella prende o lascia i tasti (`SYS_CERCA`, `App::cerca_su`), così vale uguale per l'involucro della scrivania e per l'app isolata del kernel. **Testo e Carta** (cuore di Testo): la casella al posto del campo in fondo, «1 di 3» (o «Nessun risultato»), Invio avanti e Maiusc+Invio indietro; riparte vuota (non prende la parola scelta: non si vedrebbe scelta e si scriverebbe in coda); Esc la chiude e F3 ritrova l'ultima; con Sostituisci (Ctrl+R, Ctrl+H) in fondo resta una riga sola, «Sostituisci con», Sostituisci, Tutti, ×, e Tab passa dalla casella al campo; «Distingui maiuscole» è nel ☰ (era il tasto Aa). **File**: la sua lente non c'è più (una lente sola, quella del sistema); sotto gli strumenti resta la riga di Dolphin con Nome o Contenuto, Da qui o Ovunque e i tipi, che si apre col fuoco alla casella e si chiude con Esc; lo stato dice «12 trovati»; il titolo resta la cartella (prima diventava «Ricerca: …», che allungandosi faceva scendere gli strumenti saliti); salita, la riga del percorso finisce 15 punti prima della lente, e mentre la casella è aperta sopra gli strumenti questi non prendono clic. Prova `la_ricerca_del_titolo_vale_per_le_app_a_cuore_e_per_file`. **Posta e Contatti**: il campo sopra l'elenco non c'è più (in Posta le colonne salgono in riga con «Cartelle locali»); in Contatti si scrive e si cerca, come in GNOME, e la casella si accende da sola; lo stato dice «3 trovati»; Invio porta ai risultati (Posta apre il primo, Contatti la scheda) e ridà i tasti all'elenco, così R risponde: il cuore lo dice col fuoco del record 10 (`Req::Cerca(false)`). Mentre si scrive un messaggio o si modifica un contatto la casella non c'è. Prova `posta_e_contatti_cercano_nel_titolo`. **Calendario e Password** allo stesso modo: in Calendario il verbo Cerca e il campo sopra l'Agenda non ci sono più (Ctrl+F apre l'Agenda coi risultati, «1 trovato»); in Password si scrive e si cerca, la lista sale in riga con la tessera della Salute, Invio porta ai risultati (e chiede se copiare la password), e a cassaforte chiusa la casella non c'è (chiudere cancella anche la ricerca). Un cuore dichiara il record 10 sempre, anche prima dell'annuncio: l'app isolata lo aspetta per dire che la casella è sua. Prova `calendario_e_password_cercano_nel_titolo`.

**Tasti a sola icona e fili** (Ivan 21/12/2026: «sempre icone senza testo per i tasti degli strumenti; dentro le isole anche dei separatori»). I tasti degli strumenti hanno solo il segno; la parola e il tasto stanno nel cartellino al passaggio. Per i verbi lo fa già il sistema; per i tasti che l'app disegna da sé (la barra di File, le righe salite) l'app dice quale tasto c'è sotto il puntatore (`App::cartellino`) e il sistema lo mostra uguale, anche lassù nel titolo; il foglio si ridisegna quando il tasto sotto cambia. Il «Dividi» di File ha perso la parola. Nella capsula dei verbi un verbo vuoto (`MenuItem::sep`; per le app a comandi il record 5 con la parola vuota) è un filo alto 14 tra due gruppi, largo 9 coi suoi 4 per parte; mai in testa, in coda o due di fila, e il telefono lo salta. Primo uso: Anteprima delle foto, Ruota | Zoom indietro, Zoom avanti. Prova `i_tasti_a_sola_icona_hanno_il_cartellino_e_i_gruppi_un_filo`.
