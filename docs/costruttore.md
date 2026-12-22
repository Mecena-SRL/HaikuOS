# Costruttore: programmi, database e gestionali senza programmare (proposta)

Ivan, 21/12/2026: dopo Appunti, «un ambiente drag and drop a linguaggio naturale, molto semplice e potente»
per creare programmi, database e gestionali. Non riparte da zero: è la linguetta **Costruisci** del Gestionale
(docs/gestionale.md), sopra lo stesso archivio `.hbase`. Tavole: `design/screens/costruttore/` (Carta e luce,
giorno e sera, telefono e tasti).

## 1. L'idea in una riga

Dici cosa ti serve («un registro clienti con fatture e scadenze, avvisami se una scade»). Il sistema **propone
pezzi** (tabelle, viste, schermate, regole). Li accetti, li togli, li trascini, ne cambi le parole. Il risultato
sono **dati di testo nel `.hbase`**, non codice: si leggono a occhio, si copiano, si cifrano, tornano indietro con Ctrl+Z.

## 2. I pezzi (e solo questi)

| Pezzo | Cosa fa | Dov'è già |
|---|---|---|
| Tabella, Campo | cose con campi tipati, collegamenti, formule | `archivio` (c'è) |
| Vista | `where`, `sort`, `group`, `calc`, `as: table/board/chart` | `archivio` + `md::vault::View` (c'è) |
| Schermata | cruscotto: numeri, grafici, elenchi, scheda | nuova riga `screen` |
| Regola | «quando… allora…» da un elenco chiuso | nuova riga `rule` |
| Rapporto | PDF/CSV/mail di una vista, su richiesta o a data | export (c'è) + `rule` |

Ogni pezzo si scrive come **una frase con pastiglie** («Mostra la somma di `Totale` delle fatture dove `Pagata`
`è` `no`»): chi legge capisce, chi tocca una pastiglia la cambia, nessuno scrive sintassi.

## 3. Linguaggio naturale, senza IA esterna

Ivan, 21/12/2026: **il programma non deve aver bisogno di un'IA esterna.** Tutto gira sul dispositivo, offline.

- **Frasi in locale** (`archivio::piano`, no_std): un analizzatore di frasi italiane con un vocabolario scritto a
  mano (verbi: aggiungi, togli, mostra, somma, ordina, raggruppa, avvisami, quando, ogni; nomi: i moduli, le
  tabelle e i campi che ci sono già). Funziona anche sul Game Boy Advance.
- **Ricette**: per ogni tipo di programma (fatture, sceneggiatura, chat, magazzino…) una ricetta scritta a mano
  sa quali moduli, campi e controlli servono. La frase sceglie la ricetta, la guida (§9) la completa.
- Quello che non capisce lo dice, e offre la guida o la Cassetta. Nessuna frase finisce mai su un server.

Il risultato è sempre un **Piano**: la differenza sul file, mostrata come proposta, applicata solo con un sì.

## 4. Trascinare

Cassetta a sinistra (Tabella, Campo, Vista, Schermata, Regola, Rapporto), foglio al centro, **anteprima viva
con i dati veri** a destra. Si trascina dalla Cassetta o fra i pezzi; da tastiera Spazio solleva, frecce spostano,
Invio posa, Esc annulla (stessa grammatica del resto del sistema, dal GBA al PC). Nulla si salva finché non
si preme Fatto; poi un solo passo di annulla.

## 5. File: due righe nuove

```text
screen Cruscotto	tile Da incassare|sum(Totale) where Pagata = false	chart Per cliente|Totale	list Da incassare
rule Avvisami	when Fatture.Scadenza within 7d and Pagata = false	notify me|Fattura {Numero} di {Cliente} scade il {Scadenza}
```

Il formato resta quello di scambio di docs/gestionale.md; le righe che un'app vecchia non conosce vengono
conservate e ignorate.

## 6. Regole sicure

- «Quando» (elenco chiuso): una riga cambia, una data si avvicina, ogni giorno/ora, arriva un file in Scaricati.
- «Allora»: cambia un campo, avvisa, prepara una mail o un PDF, crea una riga. **Mai** eseguire programmi.
- **Prova prima di accendere**: «scatterebbe 1 volta con i dati di oggi».
- Girano con i permessi dell'app (Contatti, Posta, Avvisi) dentro la sandbox; ogni invio fuori dal dispositivo
  chiede il sì dell'utente; c'è un diario (cosa, quando, su quale riga).
- Cifratura, backup ed esportazione sono quelli dell'archivio (cifratura per file, Trama per condividere).

## 7. Confronto

| | Cosa prendiamo | Cosa lasciamo |
|---|---|---|
| Notion / Airtable | tabelle, collegamenti, viste, formule | dati chiusi nel cloud |
| Retool / Power Apps | schermate sopra i dati, regole | JavaScript e connettori da programmatori |
| Bubble | costruire guardando il risultato | pagine web pesanti |
| FileMaker | un file solo, schede e rapporti | linguaggio di script |
| Comandi Rapidi / Automazioni | «quando… allora…» con prova | catene opache |

Il nostro modo: **frasi leggibili**, un file di testo, anteprima con dati veri, gira ovunque, niente server.

## 8. Piano a PR piccole

1. ✓ `archivio`: righe `screen` e `rule` (fatto); poi `Piano` (differenza applicabile e annullabile).
2. ✓ `archivio::piano`: `proponi` (frase → pezzi) e `applica` (fatto, parole chiave + verbi; si allarga con le frasi).
3. ✓ (prima forma) App: ☰ › Tabelle › «Costruisci con una frase…» (Ctrl B): frase, proposta, Invio costruisce. La linguetta grafica con ✓/× per pezzo viene dopo.
4. Cassetta, trascinamento, anteprima viva; tastiera e telefono.
5. Schermate (cruscotto) e motore delle regole con «Prova».
6. Permessi, diario, rapporti a data (senza IA esterna: vedi §3).

Codice minimo: tutto nel crate `archivio` (no_std) + disegno nell'app; niente nuovi motori.

## 9. Guida di progettazione

Un percorso a sei passi, **scritto a mano, non un'IA**: Scopo › Dati › Schermate › Funzioni › Permessi › Prova.

- Ogni passo fa domande a scelta («Che cosa scrivi su ogni fattura?») con le risposte già pronte per il tipo di
  programma (per le fatture: numero progressivo per anno, cliente con P.IVA e codice SDI, righe, IVA…).
- **Controlli della guida**: regole di buon progetto e di legge («il numero riparte da 1 ogni anno», «manca il
  codice fiscale se non c'è la P.IVA», «una chat senza cifratura non si può pubblicare»).
- A destra la **mappa del programma**: moduli, tabelle e campi, schermate, funzioni, regole, permessi. Si clicca
  per andarci. È anche la documentazione del programma (si esporta in PDF o in una nota di Appunti).
- Si può uscire dalla guida in qualsiasi momento e continuare a frasi o trascinando.

## 10. Libreria di moduli e funzioni

Un tabella-e-campi non basta a fare Word o WhatsApp. Per questo il Costruttore compone **moduli**: mattoncini già
scritti in Rust, piccoli, uguali su ogni forma, che si **configurano** e non si programmano.

| Famiglia | Moduli | Viene da |
|---|---|---|
| Documenti | Testo ricco, Sceneggiatura, Modulo da stampare, Firma | `md/`, Documenti, `office/` |
| Dati | Tabella e scheda, Vista, Grafico, Calendario, Mappa | `archivio/`, `md::vault` |
| Denaro | Documento numerato, IVA e ritenute, Fattura elettronica (XML SDI), Scadenzario | nuovi, sopra `archivio` |
| Persone e messaggi | Anagrafica, Conversazione (Trama), Allegati, Agenda | Contatti, `trama/`, Calendario |
| Automazione e sicurezza | Regola, Pianificazione, Permessi per campo, Backup e storico | nuovi + `accounts/`, Kintsugi |

- **Funzioni**: un catalogo unico (formule su numeri, date, testi, IVA, arrotondamenti; azioni: crea riga, stampa,
  invia, firma) usabile da frasi, viste, schermate e regole. L'obiettivo è qualche centinaio, aggiunte a gruppi.
- **Moduli nuovi** si aggiungono come pacchetti `.hpk` (docs/package-format.md): chi sa programmare allarga la
  libreria, chi non sa la usa.

## 11. Che cosa si può costruire

| Programma | Moduli |
|---|---|
| Lettera, relazione (come Word) | Testo ricco + Stili + Intestazioni + Stampa + Firma |
| Sceneggiatura (come Final Draft) | Sceneggiatura + Schede + Personaggi + Report di scena |
| Fatture (come Fatture in Cloud) | Anagrafica + Documento numerato + IVA + Fattura elettronica + Scadenzario |
| Chat (come WhatsApp) | Conversazione Trama + Anagrafica + Allegati |
| Database, gestionale | Tabella + Vista + Grafico + Regola |

Onesto: Word, Final Draft e WhatsApp «veri» sono anni di lavoro. Il Costruttore li rende possibili perché il
lavoro duro sta nei moduli, scritti una volta e condivisi; ogni programma è poi un file leggero di configurazione.

## 12. Disegnare le schermate

Foglio con guide magnetiche e griglia, elementi dalla Cassetta (titolo, numero, elenco, grafico, modulo, pulsante,
testo, immagine, stampa, chat), pannello **Proprietà** (dati, aspetto con le regole di colore, cosa fa al tocco, chi
la vede) e anteprima nelle cinque forme (scrivania, tablet, telefono, tasti, GBA), di giorno, di sera e con
contrasto alto. La grammatica (frecce, Conferma, Indietro) la ricava il sistema. Tavole 5-8.

## 13. Piano aggiornato

4. Guida di progettazione (passi, ricette, controlli, mappa) sopra `archivio::piano`.
5. Formato del programma: un `.hbase` con le righe `module`, `screen`, `rule` (un solo file, leggibile).
6. Disegno delle schermate (foglio, Proprietà, anteprima nelle forme).
7. Moduli, a uno a uno: Documento numerato + IVA + Fattura elettronica; Sceneggiatura; Conversazione; Testo ricco.
8. Regole con «Prova», Pianificazione, Permessi per campo, storico.

## 14. Programmi pronti, e cosa ho imparato usandoli

Ivan, 21/12/2026: «deve poter fare tutto, crea già tu dei template così ti rendi conto di cosa è utile
utilizzandolo». Sette programmi in `archivio/programmi/*.hbase` (`haiku_archivio::piano::PROGRAMMI`), ognuno con
tabelle, viste, moduli, schermate e regole, e righe d'esempio: **Fatture** (come Fatture in Cloud), **Sceneggiatura**
(come Final Draft), **Chat** (come WhatsApp), **Lettere e documenti** (come Word), **Clienti e trattative** (CRM),
**Prenotazioni**, **Biblioteca**. Una frase li sceglie («voglio scrivere una sceneggiatura»); se l'archivio ha già
una tabella con lo stesso nome (Clienti) si unisce aggiungendo i campi che mancano, senza doppioni.
Anteprima: `HAIKU_HOUR=12 desk/target/release/examples/preview 1280 800 DIR costruttore`.

Cosa mancava, e ora c'è (#913):
- **Numero progressivo** (`serial`): fatture e scene si numerano da sole. Non si somma nei totali.
- **Testo lungo** (`long`): corpo della lettera, testo della scena, messaggio. In griglia si vede la prima riga.
- **Somma dai collegati** (`rollup Righe.Importo`, `rollup Scene.count`): l'imponibile della fattura dalle sue
  righe, quante scene ha un personaggio, quante prenotazioni un cliente.
- Unione con le tabelle che ci sono già; moduli dichiarati nel file (`module`).

Cosa manca ancora (in ordine di quanto serve, è il prossimo lavoro):
1. ✓ **Schermate disegnate** (`apps/gestionalecore/src/screen.rs`): nel Gestionale, sotto le tabelle, la sezione
   SCHERMATE. Elementi: tessera (`tile`, somma con filtro), grafico (`chart`), elenco (`list`, un tocco apre la
   riga), filo di messaggi (`thread`), copione impaginato (`script`: intestazioni, nomi al centro, indicazioni),
   pagina (`editor`, `#` titoli), pulsante, casella. Nella chat si scrive davvero: la casella sotto il filo, Invio aggiunge il messaggio (#918).
2. **Righe dentro la scheda** (le righe di una fattura sotto la fattura, i messaggi sotto la conversazione).
3. **Date relative** nelle viste e nelle regole (`oggi`, `fra 7 giorni`), e il campo **ora**.
4. **Numerazione per anno** (2026/41) e il modulo **Fattura elettronica** (XML SDI).
5. ✓ **Prova delle regole** (`archivio::regole::prova`, date `within Nd`, `is today`, `older than Nd` + condizione): nel Gestionale la sezione REGOLE, un tocco dice «oggi scatterebbe N volte: …». Manca ancora l'esecuzione vera (avvisi, cambi di campo) e Trama per la Chat.
6. Nel menu dei tipi di campo: testo lungo, numero progressivo, somma dai collegati.

## 15. Officina: l'editor totale (proposta, 21/12/2026)

Ivan: «un editor totale, che ti fa lavorare al frontend e lavora quasi in automatico lui al backend chiedendoti poche
cose, che ti aiuta a non perdere il filo, annota, con un sistema visivo estremamente dinamico». Tavole 9-11.

**L'inversione.** Non si progettano prima le tabelle: si disegna la schermata, coi dati veri, e il dietro nasce da
solo (`archivio::deduci`, no_std, senza IA):
- il **nome** dice il tipo: Data, Scadenza → data; Totale, Prezzo, Ore → numero; Pagata, Fatto → sì/no; Note,
  Messaggio → testo lungo; Stato, Categoria → scelta; Numero → progressivo;
- un nome che è una tabella (Cliente → Clienti, Fattura → Fatture) diventa un **collegamento**;
- una **riga ripetuta** (`Righe[Descrizione, Quantità, Prezzo]`) diventa una tabella collegata, con
  `Importo = Quantità * Prezzo`, e il Totale sopra diventa la somma delle righe;
- **una domanda** solo quando non si può sapere: «Cliente lo scegli da un elenco o lo scrivi?». La risposta
  trasforma i valori già scritti in righe dell'elenco; la volta dopo non si chiede più.

**Il Filo** (`filo` nel `.hbase`): diario che si scrive da solo (cosa ha fatto il sistema, cosa hai deciso), da fare,
note attaccate ai pezzi come foglietti, e in cima «dove eri rimasto» con un tasto per tornarci.

**La mappa viva**: tutto il programma su una tela che si avvicina e allontana (programma › schermata › elemento):
sopra le schermate e i passaggi, sotto dati e regole, e le linee fra loro; tratteggiato quel che manca.

Nome: **Officina** (proposta), l'editor; il Gestionale resta il posto dove si usano i dati. `appeditor/` (vecchio
prototipo a riga di comando, `.happ`) è superato da `archivio` e si toglierà.

Fatto: `archivio::deduci` (`tipo`, `deduci`, `rispondi`, `plurale`) con prova sulla schermata «Nuova fattura»; righe
`filo` nel file. Prossimi: la tela di Officina (posare elementi, rinominarli, il dietro che si aggiorna a destra),
il pannello del Filo, la mappa.

**Officina è un'app a sé** (Ivan 21/12, card «App a sé: Officina»; `AppKind::Officina`, stesso cuore del
Gestionale con `officina = true`). A sinistra le schermate e gli elementi da posare (☰ Officina: Nuova schermata,
Campo, Data, Numero, Sì/No, Elenco, Testo lungo, Riga ripetuta, Totale); al centro la schermata disegnata con i
valori della prima riga, un foglio di carta coi campi del sistema; a destra la domanda con due tasti, il dietro
(tabelle dedotte, coi tipi) e il Filo, il più recente in cima. I due posti laterali si chiudono dal titolo (F9,
Ctrl+Alt+I) e sotto i 560 punti si aprono sopra la schermata (`haiku_testo::Posti`, 22/12/2026). Anteprima: `preview 1280 800 DIR officina` (tavole `app-officina*.png`).

Secondo giro: un clic sceglie un elemento della schermata (velo e filo di luce), le frecce lo spostano, trascinarlo
su un altro gli prende il posto, Canc lo toglie dal davanti (il dato resta nella tabella, il Filo lo annota). ☰
«Annota nel Filo…» scrive una nota tua (in blu). Riaprendo, Officina torna alla schermata nominata per ultima nel
Filo: dove eri rimasto.

La mappa (terzo giro): «Mappa del programma» a sinistra (☰ id 34) mette al centro tutto il programma: sopra le
schermate, in mezzo le tabelle, sotto le regole, e i fili fra loro (blu schermata→dati, grigio dati→regole, sottili
i collegamenti fra tabelle). Tratteggiato quel che manca: una schermata che non mostra dati, una tabella che nessuna
schermata mostra, una regola senza tabella. Un clic su una schermata la apre. `officina::tables_in` trova le tabelle
di un pezzo dai nomi (o dai campi nominati). Tavole `app-officina-mappa*.png`.

**Le regole scattano davvero** (`archivio::regole`): `avvisi` (regole a tempo con `notify me|testo`, `{Campo}` riempito
dalla riga) arrivano come notifiche del sistema una volta al giorno all'apertura del Gestionale (non in Officina);
`dopo` fa scattare `becomes` quando un campo cambia (azione `set Campo = valore`, scritta nella barra in basso e nel
Filo); `nuova` per `T.new` (pronta per i messaggi che arriveranno da Trama; scrivere tu nella Chat non ti avvisa).
Solo due azioni, mai codice. Nella Chat d'esempio l'avviso è `Messaggi.new and Letto = false`.

**Righe nella scheda e numerazione per anno**: la scheda di una riga mostra in cima le righe figlie di ogni tabella
collegata (le Righe di una fattura, con l'importo) e «+ Nuova riga», che la crea già collegata e la apre da scrivere.
`Base::add_row_oggi`: se la tabella ha un progressivo e una data, la data è oggi e il numero riparte ogni anno.

**Fattura elettronica** (`archivio::sdi::fattura`): dalla fattura scelta, Esporta › «La fattura per lo SDI (XML)»
scrive nei Documenti il file FatturaPA 1.2 (`FPR12`, nome `IT<partita IVA>_<numero>.xml`), validato con lo schema
ufficiale v1.2.2. Legge i campi per nome: tabella **Azienda** (i tuoi dati, nuova nel programma Fatture), Clienti
(ora con CAP, Comune, Provincia), Fatture e le righe collegate; IBAN → pagamento con bonifico. Un'aliquota sola per
fattura (dall'IVA). L'avviso dice cosa manca. Niente firma né invio: il file si carica su «Fatture e Corrispettivi»
o si dà all'intermediario. Prossimi: più aliquote e Natura (forfettari), note di credito (TD04), invio vero.

**Come Movie Magic, come Word** (Ivan 21/12 03:22: «come movie magic, come word, come un database funzionante»):
- Programma pronto **Produzione** (`programmi/produzione.hbase`, `PROGRAMMI[7]`): Scene con spoglio (personaggi,
  oggetti, costumi, comparse) e Giorno di ripresa, Giorni (scene e pagine sommate), Personaggi con attore e paga,
  Luoghi, Budget per conto. Si unisce alla Sceneggiatura se c'è già.
- Elemento nuovo `strips Scene by Giorno di ripresa`: il piano di lavorazione a strisce, colorate come sul set
  (interno giorno bianca, esterno giorno gialla, interno notte azzurra, esterno notte verde), la striscia scura di
  fine giorno con le pagine in ottavi, in fondo le scene «da fissare». Un clic apre la scena.
- Si scrive davvero in `editor` (Lettere: il documento scelto) e `script` (Copione: in fondo all'ultima scena):
  Invio va a capo, un Annulla toglie tutto quel che hai scritto di fila. Le righe lunghe vanno a capo.
- Prossimi: spostare le strisce fra i giorni trascinandole, ordine del giorno in PDF, stili nella pagina.

**Interfacce e cruscotti** (Ivan 21/12 03:30: «potenzia drasticamente la creazione di interfacce, dashboard»):
- Griglia a 12 colonne: `half`, `third`, `quarter`, `twothirds` davanti a un pezzo lo affiancano; le tessere
  senza misura stanno in fila. Ogni pezzo da cruscotto ha il suo riquadro; la rotella scorre (`Gestionale::layout`).
- Pezzi nuovi: `trend Campo by Data` (andamento per mese, ultimi 12), `stack Vista|Campo` (composizione a pezzi
  con legenda e percentuali), `gauge Etichetta|sum(Campo) of N where …` (obiettivo), `table Vista` (tabella
  compatta coi campi di `show:`), `text Titolo|nota`. Le tessere sanno `sum`, `avg`, `count Tabella`, `where`.
- In Officina una schermata col nome da cruscotto («Cruscotto…», «Dashboard», «Riepilogo…») è un cruscotto: a
  sinistra i PEZZI (Numero grande, Barre per gruppo, Andamento, Composizione, Obiettivo, Tabella, Classifica,
  Titolo) e ognuno si scrive a parole: «Da incassare: Totale dove Pagata = false», «Totale per Cliente»,
  «Incassato: Totale 10000». Officina trova campo, tabella, gruppo e obiettivo, crea le viste che servono, e i
  pezzi si scelgono, spostano e tolgono come gli elementi di una scheda.
- I cruscotti dei programmi Fatture e Produzione sono rifatti così. Tavole `app-cruscotto-*.png`.
- Cruscotto vivo: un clic su una barra o su una voce della composizione filtra tutti i pezzi (la sua tabella e
  quelle con un campo dello stesso nome); la pillola blu in alto dice il filtro, un clic la toglie.
- Piano di lavorazione a mano: una striscia si prende e si lascia su un altro giorno (sulla striscia scura o su
  una scena di quel giorno; su «Da fissare» si toglie il giorno); lasciata dov'era apre la scena. Il Filo annota.
