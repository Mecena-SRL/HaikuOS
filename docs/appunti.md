# Appunti: il quaderno Markdown di HaikuOS

Proposta (20/12/2026, Ivan: «visivamente lo vorrei magnifico, prendere il meglio di Notion, Obsidian e tutti
i programmi che ci sono; ho in mente anche una sorta di editor di software/database/gestionale»). Tavole in
`design/screens/appunti/`. Il cuore Markdown è già scritto (`md/`, §8); l'app vera parte dopo.

## 1. Com'è adesso

Non c'è un'app di appunti. Ci sono pezzi sparsi: **Testo** (`apps/testocore`, come Kate) colora i titoli
Markdown ma non li disegna; **Biblioteca** (`suite/src/biblioteca/doc.rs`) legge Markdown per i libri, senza
posizioni nel sorgente (non si può scrivere sopra); **Anteprima** fa i titoli `#` a mano (`desk/src/apps/pagine.rs`);
**Documenti** (`cartacore`) ha il suo formato `.hdoc`; **Griglia** fa le formule. Kintsugi dà versioni e
cifratura, Trama la condivisione cifrata.

## 2. Come sono gli altri

| | Cosa fa meglio di tutti | Cosa non prendo |
|---|---|---|
| **Notion** | Database con viste (tabella, lavagna, calendario, galleria), relazioni, modelli, `/` per inserire | Tutto sul loro server, lento, file non tuoi |
| **Obsidian** | File `.md` tuoi in una cartella, `[[collegamenti]]`, backlink, grafo, *Bases* (viste sulle proprietà), Canvas | Aspetto da programmatore, mille plugin per fare le cose base |
| **Bear** | La più bella: tipografia, temi, `#etichette/annidate` al posto delle cartelle | Solo Apple, poca struttura |
| **Craft** | Pagine come documenti curati, blocchi-scheda, condivisione a pagina web | Formato chiuso |
| **Logseq** | Diario del giorno come porta d'ingresso, blocchi, task e query | Tutto è una lista puntata, si perde il documento |
| **Typora** | Scrittura viva vera: scrivi Markdown, vedi subito il risultato, niente due riquadri | Niente collegamenti né raccolta |
| **iA Writer** | Modo Focus (frase o paragrafo acceso), macchina da scrivere, sintassi delle frasi | Solo scrittura |
| **Apple Note** | Si apre e scrivi; liste di controllo, cartelle smart, scansione | Formato chiuso, poco Markdown |
| **Capacities, Anytype, Tana** | Oggetti con tipo (Persona, Libro, Riunione) e campi propri; Anytype locale e cifrato | Concetti difficili, file non leggibili fuori |
| **Heptabase, Canvas** | Lavagna infinita con le note come carte, per pensare | Lavagna separata dal testo |
| Nicchia: **Zettlr, SilverBullet, Trilium, Standard Notes, Joplin** | Citazioni accademiche; query vive nel testo; nota cifrata una per una; tutto in un file | Aspetto, peso |

## 3. Come la farei io

**In una riga: file Markdown tuoi, scritti come in Typora, collegati come in Obsidian, ordinati come in Notion,
belli come Bear.**

1. **I file restano file.** Una nota = un `.md` normale in una cartella di Kintsugi (predefinita `Documents/Appunti`).
   Si apre con qualsiasi programma, si copia su una chiavetta, sopravvive all'app. Niente database nascosto:
   l'indice (collegamenti, etichette, parole) si ricostruisce dai file e si tiene in cache.
2. **Scrittura viva.** Si vede la pagina formattata; il blocco sotto il cursore mostra i suoi segni (`**`, `#`)
   in grigio chiaro, gli altri no. Il cuore sa dove sta ogni blocco nel sorgente (`Block::at`), quindi si ridisegna
   solo il blocco che cambia. `Ctrl+/` mostra tutto il sorgente per chi lo vuole.
3. **`/` e `[[`.** `/` apre la lista dei blocchi (titolo, task, tabella, codice, formula, riquadro, vista, disegno);
   `[[` cerca tra le note e crea quella che non c'è. Sotto ogni nota: «Collegata da» (backlink) e le citazioni
   senza collegamento («Menzionata in»).
4. **Etichette e cartelle insieme.** Cartelle per chi le vuole, `#etichette/annidate` come Bear per chi no;
   nella barra laterale tutte e due.
5. **Il Diario come porta.** Ogni giorno una nota `Diario/2026-12-20` già pronta (Logseq, Apple Note: si apre e
   scrivi); i task non fatti si vedono in cima finché li fai.
6. **Proprietà in testata, viste sopra le note.** Le proprietà sono la testata YAML che usano Obsidian e tutti:
   `stato: in corso`, `scadenza: 2027-01-15`. In alto si vedono come un biglietto di campi (non come codice).
   Un blocco *vista* mostra le note che rispondono a un filtro come **tabella, lavagna, calendario, lista o
   galleria**; spostare una carta sulla lavagna cambia la proprietà nel file. È la *Base* di Obsidian e il
   database di Notion, ma i dati restano nei file.
7. **Tipi leggeri.** Un modello (`Modelli/Persona.md`) dà i campi a una nota nuova: Persona, Riunione, Libro,
   Progetto. È l'idea di Capacities e Anytype senza un formato loro.
8. **Lavagna infinita.** Una tavola dove le note diventano carte, con frecce e gruppi (formato aperto
   JSON Canvas, quello di Obsidian). Si apre anche dal grafo.
9. **Grafo** delle note, con le etichette come colori; locale (la nota e i vicini) di base, intero a richiesta.
10. **Scrivere bene.** Modo Focus (paragrafo acceso, il resto sfuma), macchina da scrivere (la riga resta al
    centro), conteggio parole e tempo di lettura, colori del codice da Testo, formule `$…$`, diagrammi a testo
    (Mermaid di base: flussi e sequenze).
11. **Sicuro.** Versioni coi sigilli di Kintsugi (Ctrl+S = sigillo, come in Testo); una nota o una cartella si
    può **chiudere a chiave** (cassaforte Kintsugi). Condividere una nota o una cartella = Trama, cifrata, anche
    a più persone che scrivono insieme.
12. **Dentro e fuori.** Esporta in PDF, HTML (già nel cuore), Documenti (`.hdoc`/`.docx`), Scena (un `---`
    = una diapositiva). Importa Word (`office/`), Notion (cartella Markdown+CSV di Notion), Obsidian e Bear
    (sono già `.md`), Apple Note (dall'export), Evernote (`.enex`).

## 4. Il gestionale: fin dove arriva Appunti

Detto onestamente: **Appunti può essere un piccolo gestionale personale, non un gestionale vero.**

- **Dentro Appunti** (tutto sopra le proprietà dei file): viste tabella/lavagna/calendario, filtri, ordini e
  gruppi, campi calcolati semplici (formule di Griglia: `prezzo * quantità`, giorni alla scadenza), relazioni
  come `[[collegamenti]]` in una proprietà (`cliente: [[Rossi Srl]]`), modelli, conteggi. Va bene fino a qualche
  migliaio di note: clienti, progetti, letture, idee, CRM di una persona.
- **Fuori, in un'app a parte** (nome da scegliere, per ora «Gestionale»): tabelle con molte righe (decine di
  migliaia), moduli per inserire i dati, campi obbligatori e controlli, permessi per persona, storico di ogni
  cambio, automazioni («quando lo stato è Pagato manda la fattura»), stampa di documenti, collegamento a
  programmi esterni (Fatture in Cloud, banca). Qui un file per riga diventa lento e fragile: serve un archivio
  vero (un piccolo database dentro Kintsugi). Il motore delle viste (`md::vault::View`) si riusa, così le due
  app si somigliano e una nota può mostrare una tabella del Gestionale.
- **Griglia** resta il posto dei conti a celle.

## 5. Una grammatica in ogni forma

Frecce + Conferma + Indietro ovunque. **Scrivania**: tre colonne (barra laterale con Diario, cartelle,
etichette, viste; elenco; la nota) che si riducono a una con `F9` (scrittura pulita). **Tablet**: due colonne,
matita per la lavagna. **Telefono**: elenco → nota, la barra dei segni sopra la tastiera (`#`, `[[`, task,
`/`); tieni premuto un task = spunta. **Tasti 240×320**: leggere, cercare, spuntare task, dettare un appunto
veloce nel Diario. **GBA/PSP**: solo leggere e spuntare (il file è testo, sta anche lì).

## 6. Aspetto

Carta e luce 2ª edizione (`docs/manuale-design.md`): Inter per l'interfaccia, **Source Serif 4 per la nota
quando si legge** (il «modo lettura» previsto dal manuale), JetBrains Mono per il codice. Pagina larga al
massimo 70 caratteri, molto bianco, titoli decisi; le etichette sono pastiglie del colore dell'etichetta;
i task sono cerchi che si riempiono di luce; i riquadri `> [!nota]` hanno il colore del tipo (luce = nota,
ambra = attenzione, sigillo = pericolo, `bene` = consiglio). Di sera la carta quasi nera e la luce ciano.
Ogni disegno da cache: si ridisegna solo il blocco toccato.

## 7. Scelte per Ivan

1. **Il gestionale** (§4) — **deciso da Ivan (20/12/2026): due app, stesso motore.** Appunti fa le «basi
   leggere»; il Gestionale arriva dopo come app a parte, con un archivio vero, e riusa `md::vault::View`.
2. **Nome**: «Appunti» (chiaro) o altro («Quaderno», «Taccuino»)? Io: **Appunti**.

Decisi da me (tecnici): file `.md` puri con testata YAML (leggibili da Obsidian, Bear, Typora); viste scritte in
un blocco ` ```view ` come le Bases; lavagna in JSON Canvas.

## 8. Stato del programma (20/12/2026)

`md/` (`haiku-md`, no_std + alloc, senza dipendenze, ~1150 righe con le prove, 6 prove incluso un giro a caso
contro i panici; compila per x86_64-unknown-none e aarch64-unknown-none):
- `parse`: blocchi piatti con posizione nel sorgente (titoli anche sottolineati, paragrafi, elenchi annidati e
  numerati, task, citazioni annidate, riquadri `> [!tipo]`, tabelle GFM con allineamenti, codice con lingua,
  formule `$$`, righe); `block_at` per la scrittura viva; `toggle` spunta un task cambiando una lettera.
- `inline`: grassetto, corsivo, barrato, evidenziato, codice, formula, collegamenti (anche nudi e `<…>`),
  immagini, `[[nota|alias]]`, `![[incorporata]]`, `#etichetta/annidata`, escape; i segni senza chiusura
  restano lettere (`2 * 3`, `snake_case`, `5$`).
- `props`: testata YAML semplice (testo, numeri, sì/no, date, liste), `set` per l'editor di proprietà.
- `vault`: raccolta di note, `resolve` (percorso, nome, alias), backlink, archi del grafo, collegamenti
  mancanti, etichette con i genitori, ricerca; `View` (from/where/sort/group/show/as) per tabella e lavagna.
- `html`: nota → HTML per esportare, per il Browser e per Anteprima.

**App nella scrivania (20/12/2026)**: `apps/appunticore` (`haiku-appunti`, sopra `md` e Testo) e
`desk/src/apps/appunti.rs` (`AppKind::Notes`). Le note sono i `.md` di Documenti e delle sue cartelle; i
`.md` si aprono con Appunti e vanno su disco come gli altri documenti, anche nelle sottocartelle (`kfs::carta_name`). Fatto:
- barra laterale (Diario di oggi, Cerca, Tutte, Task, cartelle, etichette), elenco con estratto,
  etichetta e task, nota con testata a biglietto, scrittura viva (il blocco del cursore mostra i segni,
  a capo per parole), titoli, paragrafi in Source Serif, elenchi e task a cerchio (clic = spunta),
  riquadri, tabelle, codice, formule, backlink in fondo;
- `[[collegamento]]` apre la nota o la crea; `#etichetta` apre il filtro; Ctrl+N nuova nota, Ctrl+D Diario
  (porta i task aperti del giorno prima), Ctrl+K cerca, Ctrl+Invio spunta, Ctrl+/ tutti i segni; Invio
  continua elenchi e task; sul telefono una colonna alla volta (Conferma apre, Esc torna).
- Anteprime: `HAIKU_TOUCH=1 cargo run --example preview -- 384 640 DIR appunti` (o 1280 800).

**Seconda passata (20/12/2026)**:
- un blocco ```` ```view ```` si disegna come vista viva delle note (`md::vault::View`): tabella (colonne
  dai campi, liste a pillole, una riga per nota), lavagna (una colonna per valore di `group`, carte con i
  campi e la barra dei task; sul telefono le colonne vanno una sotto l'altra), galleria, elenco; un clic
  apre la nota; col cursore dentro torna il testo da cambiare. Nota d'esempio «Lavagna dei progetti».
- menu `/` (a inizio riga o dopo uno spazio): titoli, task, elenchi, citazione, riquadro, collegamento,
  tabella, vista a tabella, lavagna, codice, formula, linea, data di oggi; si filtra scrivendo, frecce e
  Invio (o clic) inseriscono, Esc chiude.
- Focus (Ctrl+. o ☰): solo la pagina, più stretta; Esc esce.
- rifiniture: etichette a pillola, riquadri tradotti («Consiglio», «Attenzione»…) col fondo a misura, il
  codice va a capo invece di uscire, quel che esce in alto si taglia invece di schiacciarsi sul bordo.

**Carte da trascinare (20/12/2026)**: una carta della lavagna si prende e si lascia in un'altra colonna;
la nota cambia il campo di `group` nella sua testata (`props::set`) e si salva. Un clic senza muoversi la
apre. `group: stato: da fare, in corso, fatto` fissa le colonne (anche vuote) e il loro ordine. Il
rilascio arriva all'app come `K_RELEASE` (`K_CLICK | K_ALT`).

**Lavagna libera (20/12/2026)**: i file `.canvas` (JSON Canvas 1.0, come Obsidian; `md::canvas` legge e
riscrive, i campi sconosciuti si perdono) si aprono in Appunti. Schede di testo Markdown, note (`file`),
siti e gruppi su un piano a puntini; frecce a gomito con etichetta. Clic sceglie, secondo clic scrive la
scheda (o apre la nota), trascinare sposta, dal pallino a destra si tira una freccia, sul fondo si scorre;
Canc toglie, frecce spostano, Ctrl+più/meno zoom (all'apertura si adatta per vedere tutto). Barra:
«+ Scheda», «+ Nota», zoom. ☰ «Nuova lavagna». Esempio «Idee per Alba.canvas». Su disco come i `.md`.

**Grafo (20/12/2026)**: «Grafo» nella barra laterale, Ctrl+G o ☰: ogni nota un pallino (più grande se più
collegata), ogni collegamento un filo (anche le note messe su una lavagna); la nota aperta e le vicine si
accendono, un clic apre, Esc chiude. Disposizione `Vault::layout` (molle e repulsione, solo interi, sempre
uguale per gli stessi dati), rifatta solo quando cambiano i collegamenti. Fili col comando 8 (segmento
sottile, nuovo nel protocollo a comandi).

**Un solo Markdown (20/12/2026)**: Biblioteca (`suite/src/biblioteca/doc.rs::markdown`) ora legge coi
blocchi di `haiku_md` (resta sua solo la parte delle note `[^1]`, tolto il vecchio lettore); Anteprima
impagina i `.md` dal cuore (`desk/src/apps/pagine.rs::markdown`: titoli, codice, voci, tabelle, niente
testata).

**Calcoli nelle viste (20/12/2026)**: `formula: resta = budget - speso; …` (più, meno, per, diviso,
parentesi, numeri, campi; anche formule su formule, quelle che girano in tondo non danno niente) e
`calc: sum(budget), avg(x), min(x), max(x), count`. Le formule valgono come campi in `where`, `sort`,
`group` e `show`; i totali vanno in una riga in fondo alla tabella, sotto la loro colonna. Numeri
all'italiana a schermo (1.234,5). Esempio nella «Lavagna dei progetti».

**Esporta (20/12/2026)**: ☰ › Esporta: «Come PDF» (pagine di testo, a capo per parole), «Come documento
Word» (`.docx` da Documenti: titoli, grassetto e corsivo, voci, tabelle a tabulazioni), «Come
presentazione» (`.pptx`: una diapositiva per titolo o linea). La copia va in Documenti accanto alla nota
(`office_files::save_copy`).

**Importa (20/12/2026)**: ☰ «Importa da Scaricati» legge i `.md`, i `.docx` di Word (titoli, grassetto,
corsivo), i `.csv` e gli `.zip` esportati da Notion o da Obsidian (anche uno zip dentro l'altro; fuori le
cartelle nascoste). Da Notion (`md::import`) spariscono i codici di 32 cifre dai nomi, i collegamenti
`[x](Pagina%20….md)` diventano `[[Pagina|x]]`, le righe «Chiave: valore» sotto il titolo vanno in testata;
ogni base dati CSV diventa una nota con la vista a tabella più una nota per riga (`database: nome`). Le note
vanno tutte in Documenti, in piano (su disco ci sono solo quelle); un nome che c'è già non si tocca. Elenco
degli zip con `haiku_office::zip::list`.

**Cifratura per nota (20/12/2026)**: ☰ › Cifratura › «Cifra con una password». Nel file resta solo
`cifrata: sì` in testata e `%%haiku-cifrata <sale> <cifrato>%%` (esadecimale; chiave Argon2id della password
come all'accesso, XChaCha20-Poly1305 come la cassaforte: `haiku_password::vault::seal_bytes`). Aperta, la
nota chiede la password al posto del testo (nell'elenco si legge «Cifrata»); giusta, si scrive in chiaro e
ogni salvataggio la ricifra. «Chiudi a chiave» la richiude, «Togli la cifratura» la rimette in chiaro. Le
note cifrate non si esportano finché sono chiuse. La password non si recupera: lo dice il campo stesso.

**Immagini, allegati e tabelle (20/12/2026)**: `![[foto.jpg]]` da solo su una riga mostra l'immagine nella
nota (miniatura dal sistema, la si cerca per nome nella cartella di casa) con il nome sotto; un altro file
(`![[manuale.pdf]]`) diventa un biglietto con il tipo e «Apri». ☰ «Allega un file…» sceglie tra Immagini,
Scaricati e Documenti e mette la riga sotto il cursore. In una vista a tabella con `group` le righe si
trascinano da un gruppo all'altro come le carte. La riga in fondo dice da quante note è collegata la nota.

**Modelli e tante note (20/12/2026)**: ☰ «Nuova nota da modello…»: Riunione, Progetto, Libro, Settimana,
più ogni nota della cartella `Modelli` (come Obsidian); `{{data}}`, `{{giorno}}` (1 dicembre 2026) e
`{{titolo}}` si riempiono. La raccolta tiene pronti per ogni nota collegamenti, etichette, task aperti e testo
in minuscolo, con un indice dei nomi rifatto solo quando cambiano collegamenti o alias: con 5000 note un
fotogramma passa da 230 a 7 ms e una ricerca costa 1,5 ms (sul PC di prova).

**Sottocartelle su disco (20/12/2026)**: le note (e ogni documento) nelle cartelle di Documenti vanno su
disco nella stessa cartella (`Documents/Lavoro/Clienti/Rossi.md`, fino a 3 livelli) e al riavvio le cartelle
si rifanno (`kfs::carta_files`: fino a 512 file e 16 MB, 64 per cartella). Prova nel kernel:
`x86/scripts/test-appunti.sh` (scrive in `Progetti/Note`, riavvia, la ritrova con Ctrl+K).

## 9. C'è / manca (29/12/2026)

Confronto con Note del Mac, Obsidian, GNOME Note e Marknote di KDE.

**C'è**: note `.md` in cartelle, anche una raccolta di Obsidian; scrittura viva; `[[collegamenti]]`, «collegata da»,
grafo, lavagna `.canvas`; etichette, task, Diario, modelli, ricerca; viste a tabella e lavagna; immagini e
allegati; cifratura per nota; importa ed esporta; rinomina e sposta (☰ o clic sul nome sopra la nota: i
`[[collegamenti]]` e le lavagne seguono), Cestino, nota nuova nella cartella aperta, nome preso dal titolo; le
più recenti in cima (☰ Ordina per nome), note fissate (☰ Fissa in cima, `fissata: true` in testata, visibile anche a
Obsidian; non per le note cifrate); «Trova nella nota» (Ctrl F, Invio e Maiusc Invio; Ctrl K cerca tra tutte).

**Cartella di Obsidian** (si copia in Documenti; prova `desk/tests/appunti_obsidian.rs`): aprire non riscrive
niente; un file cambiato tiene BOM e a capo di Windows (se misti vince il più frequente); la lavagna tiene i campi
che non usiamo; `.obsidian` resta dopo il riavvio; `%%commenti%%` e `^nomi` di blocco non si mostrano; i file
copiati o tolti ad app aperta si vedono subito.

**Manca**, in ordine di peso:
1. sostituisci dentro la nota; sommario dei titoli;
2. cartelle ad albero (ora ognuna è una riga col percorso), trascinare una nota su una cartella;
3. note a piè di pagina, formule composte, diagrammi Mermaid (si leggono come testo);
4. allegati dentro «Importa» (gli `.zip` importati vanno in piano: per una raccolta intera conviene estrarla);
5. aprire una raccolta direttamente da una chiavetta; dettatura, scansione, disegno a mano;
6. note condivise (Trama). Le estensioni di Obsidian non girano.
