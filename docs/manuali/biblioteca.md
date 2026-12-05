# Biblioteca — libri, documenti, fumetti e manuali

**Biblioteca** è il lettore di HaikuOS: libri **EPUB** e **Markdown**, documenti **PDF**,
**Word** e **OpenDocument**, **fumetti e manga** (CBZ, cartelle di immagini, EPUB a
immagini), **riviste** in PDF e tutti i manuali del sistema, compreso questo. Somiglia a Libri
del Mac per i libri e a Komikku[^komikku] per i fumetti: una Home con quello che stai
leggendo, un catalogo per genere, una pagina pulita, senza distrazioni.

[^komikku]: Komikku è il lettore di manga di GNOME. Da lui Biblioteca prende le idee (serie,
capitoli, modi di lettura, cataloghi OPDS), non il codice.

## La Home

Si apre dal Dock o con **Cmd Spazio** e «bib». La Home ha queste file:

- **Continua a leggere**: libri, documenti e capitoli aperti di recente, da tutti i
  cataloghi, con la barra dell'avanzamento e i minuti che mancano alla fine del capitolo (o
  le pagine, per i fumetti). Un clic e riprendi dalla pagina giusta.
- **Fumetti e Manga**: il prossimo capitolo da leggere di ogni serie.
- **Da leggere**, **Manuali di HaikuOS** e **Dalla tua libreria**: il resto dello scaffale.

## I cataloghi

La barra laterale divide lo scaffale in **cataloghi**, ognuno con la sua vista:

| Catalogo | Cosa ci va | Vista |
|---|---|---|
| **Libri** | EPUB e Markdown | copertine |
| **Documenti** | PDF, Word (`.docx`), OpenDocument (`.odt`), note di testo | elenco |
| **Fumetti e Manga** | CBZ, cartelle di immagini, EPUB a immagini dentro *Fumetti*, *Manga*, *Comics* o *Webtoon* | serie, come Komikku |
| **Riviste** | i PDF della cartella *Riviste* | copertine grandi, sfogliate come una rivista |
| **Manuali di HaikuOS** | i manuali del sistema e delle app, sempre aggiornati | copertine |

Sotto ci sono **Tutti**, **Da leggere**, **Finiti** e le tue **raccolte**. Sugli schermi
stretti la barra diventa una fila di icone in alto.

Ogni catalogo ha in alto i **filtri** (Tutti, Da iniziare, In corso, Finiti) e il menu
**Ordina** (Recenti, Titolo, Autore, Avanzamento): le scelte valgono per la vista aperta.

## La libreria

- Le copertine vere degli EPUB si vedono così come sono; gli altri libri ne hanno una
  disegnata dal titolo, i PDF mostrano la prima pagina.
- Sotto ogni copertina: avanzamento in percentuale, **NUOVO** se non l'hai mai aperto,
  **Finito** se l'hai concluso.
- I due pulsanti in alto passano da **griglia** a **elenco** (titolo, autore, tipo, letto).
- Il campo **Cerca** filtra per titolo e autore.
- **Clic destro** su un libro: Apri, Informazioni, Da leggere, Segna come finito,
  Ricomincia da capo e le tue raccolte.

Biblioteca trova da sola i file `.epub`, `.pdf`, `.md`, `.docx`, `.odt`, `.cbz` e le
cartelle di immagini della cartella **Inizio**; un doppio clic su uno di questi in **File** lo
apre qui.

## Le raccolte

**+ Nuova raccolta** in fondo alla barra laterale crea una raccolta: scrivi il nome e premi
Invio. Per metterci un libro usa il clic destro o il pannello **Informazioni**. *Da leggere*
e *Finiti* funzionano allo stesso modo; i cataloghi si riempiono da soli.

## Leggere

Un clic sulla copertina apre il libro. Sullo schermo largo vedi **due pagine affiancate**,
come un libro aperto; sullo stretto una sola.

| Per | Fai |
|---|---|
| Pagina successiva | **→**, **Spazio**, **PgDn** o clic sulla metà destra |
| Pagina precedente | **←**, **PgUp** o clic sulla metà sinistra |
| Inizio e fine | **Home**, **Fine** |
| Tornare alla libreria | **Esc** o la freccia in alto a sinistra |
| Segnalibro | **B** o **Cmd D**, oppure il nastro in alto a destra |
| Indice, segnalibri e note | **T** o il pulsante con la barra laterale |
| Cercare nel libro | **Cmd F** |
| Testo più grande o piccolo | **Cmd +**, **Cmd −** |
| Cambiare tema | **Cmd 1** … **Cmd 7** |

In fondo alla pagina c'è la barra dell'avanzamento: quanti minuti restano nel capitolo e nel
libro, e a che pagina sei. I link dentro i libri e i manuali funzionano: portano al capitolo
o all'altro manuale.

Un clic su un **richiamo di nota**[^nota] (il numerino sollevato) apre la nota a piè di
pagina in un riquadro, senza perdere la pagina; un altro clic lo chiude.

[^nota]: Proprio così: questa è una nota a piè di pagina. Nei Markdown si scrive `[^nome]`
nel testo e `[^nome]: testo` a parte; negli EPUB funzionano i rimandi alle note del libro.

## L'aspetto

Il pulsante **Aa** apre il pannello dell'aspetto:

- **A piccola** e **A grande**: sette corpi del testo.
- **Sette temi**: Originale, Quieto, Carta, Deciso, Calmo, Concentrato, Notte.
- Il carattere: **Source Serif** (con grazie, il predefinito) o **Inter**.
- La spaziatura delle righe: Compatta, Normale, Ampia.
- **Giustifica il testo**: righe allineate ai due margini, senza fiumi bianchi.
- **A capo con il trattino**: le parole lunghe si spezzano in sillabe, con le regole
  dell'italiano (ca-sa, gat-to, ac-qua, pa-sta, po-e-ta). Niente tagli nelle sigle, nei
  nomi con l'apostrofo e nelle parole con cifre.
- **Pagina arricciata**: la pagina si piega invece di scorrere.
- **Leggi ad alta voce…**: per ora HaikuOS non ha una voce sintetica, e il pannello lo dice
  chiaro invece di fingere.

Le scelte valgono per tutti i libri e restano al prossimo avvio.

## Sottolineature e note

1. Trascina sul testo per selezionarlo: sopra compare un menu.
2. Scegli un colore (giallo, verde, blu, rosa, viola): il tratto resta sottolineato.
3. **Nota** apre un foglietto per scrivere un commento; **Fine** lo chiude.
4. **Cerca** cerca le parole selezionate nel libro.
5. **Dizionario** mostra la parola nel **Dizionario** italiano-inglese, con un
   pulsante per aprirlo.

Un **doppio clic** su una parola la seleziona subito, pronta per il menu.

Un clic su una sottolineatura riapre il menu, per cambiare colore, scrivere la nota o
toglierla con **Elimina**. Tutto si ritrova nella barra laterale, nella scheda **Note**, con
la pagina: un clic e ci torni.

## Fumetti e Manga

La vista dei fumetti ha cinque schede, come Komikku:

- **Libreria**: le **serie** (una cartella per serie, un file o una cartella di immagini per
  capitolo) con la copertina, il pallino dei **capitoli da leggere** e le **categorie**
  (Manga, Webtoon, le tue: il «+» ne crea una). Un fumetto da solo è una serie di un
  capitolo.
- **Novità**: i capitoli arrivati per ultimi, raggruppati per giorno.
- **Cronologia**: gli ultimi capitoli letti, con la pagina a cui sei arrivato.
- **Esplora**: le **sorgenti** (vedi sotto), con il filtro per lingua.
- **Download**: la coda dei capitoli, con le pagine scaricate. I capitoli finiscono in
  *Documenti/Fumetti/<serie>* come CBZ (con i crediti dentro) e compaiono subito nella
  libreria; i libri di Gutenberg in *Documenti/Libri*.

### Le sorgenti

Come in Komikku, ogni sorgente ha le sue sezioni (**In italiano**, **Popolari**, **Novità**),
la ricerca, la scheda del manga con i capitoli e il pulsante **Segui**: le serie seguite
compaiono in cima alle **Novità**, con i capitoli nuovi (**Controlla** le aggiorna).

| Sorgente | Cos'è | Cosa serve |
|---|---|---|
| **MangaDex** | manga tradotti dalla comunità, molti in italiano (API pubblica) | niente; rete |
| **Catalogo di prova** | sezioni, ricerca e capitoli da scaricare | niente: funziona senza rete |
| **Project Gutenberg** | libri di pubblico dominio in EPUB, anche italiani (OPDS) | rete |
| **Komga** | il tuo server di fumetti (API REST) | indirizzo, utente e password o chiave API |
| **Kavita** | il tuo server, dal suo catalogo OPDS | indirizzo e chiave API |
| **Suwayomi** | la libreria del tuo server Suwayomi | indirizzo (utente e password se li chiede) |
| **Catalogo OPDS** | qualsiasi catalogo OPDS | l'indirizzo del feed |

L'**italiano** è la lingua predefinita: la lista delle sorgenti, le sezioni e i capitoli di
MangaDex sono in italiano finché non scegli un'altra lingua (o **Tutte**) in alto. Il
pulsante **Sorgenti** apre le impostazioni: accendere o spegnere ogni sorgente, la lingua
dei capitoli, i **contenuti per adulti** (spenti di serie), il **risparmio dati** di
MangaDex, indirizzo e credenziali dei tuoi server.

MangaDex chiede rispetto: Biblioteca si presenta con il suo nome, fa al massimo quattro
richieste al secondo e solo quando lo chiedi tu, e mostra i gruppi di traduzione di ogni
capitolo. I capitoli che stanno solo sul sito dell'editore (per esempio MANGA Plus) restano
lì: si vede «Sul sito dell'editore».

Biblioteca non cerca né legge siti pirata o aggregatori di scan: solo editori ufficiali,
archivi aperti, i tuoi server e i tuoi file.

La **pagina della serie** mostra copertina, autore, generi, trama, il pulsante **Continua**
(o **Inizia**), il modo di lettura della serie, le categorie e i **capitoli**: letti in
grigio, la pagina a cui sei, il nastro se ci sono segnalibri. Clic destro su un capitolo:
Segna come letto, **Segna come letti fin qui**, Ricomincia.

### Leggere un fumetto

| Modo | Per |
|---|---|
| **Manga** (da destra a sinistra) | manga giapponesi: si va avanti con **←**; riconosciuto da solo se il CBZ lo dice (`ComicInfo.xml`) |
| **Fumetto** (da sinistra a destra) | fumetti occidentali e riviste |
| **Verticale** | una pagina sotto l'altra, separate |
| **Webtoon** | una striscia continua, senza spazi; riconosciuto dalle pagine molto alte |

Il pulsante con i cursori apre le **impostazioni**: modo (per la serie o per tutti),
adattamento (**Schermo**, **Larghezza**, **Altezza**, **Originale**), **zoom**, **sfondo**
(nero, grigio, bianco), **due pagine** affiancate sugli schermi larghi (con la copertina da
sola), **rifilo dei margini** bianchi o neri, **pagine larghe a tutta altezza** (le doppie
pagine si vedono intere e si scorrono).

| Per | Fai |
|---|---|
| Pagina avanti e indietro | clic sui lati, **←** **→** (secondo il modo), **Spazio**, **PgDn** |
| Zoom | **+**, **−**, **0**; trascina per spostarti |
| Segnalibro | **B** o il nastro |
| Nascondere le barre | **F** o un clic al centro |
| Tornare | **Esc** |

In basso c'è l'**indicatore** con il cursore delle pagine (rovesciato nei manga) e i
pulsanti del capitolo prima e dopo; all'ultima pagina si passa al capitolo seguente. Le
pagine dopo si decodificano in anticipo.

### Formati dei fumetti

| Formato | |
|---|---|
| **CBZ** (zip) | sì, con `ComicInfo.xml` (titolo, serie, numero, autore, trama, generi, manga) |
| **Cartella di immagini** | sì, in ordine naturale (2 prima di 10) |
| **EPUB a immagini** | sì, nell'ordine del libro |
| **PDF di scansioni** | sì, un'immagine per pagina (JPEG o immagini non compresse) |
| **CBR** (rar) | no: il formato RAR è proprietario; convertilo in CBZ |
| **CB7** (7-zip) | no |

Immagini: JPEG, PNG, GIF, WebP senza perdita, BMP, QOI, PNM.

## Formati dei libri

| Formato | Cosa si vede |
|---|---|
| EPUB | capitoli, indice, copertina, immagini, corsivi, citazioni, elenchi, tabelle |
| PDF | il testo pagina per pagina, titoli riconosciuti dal corpo, versi a capo; se è solo immagini (scansioni, riviste) le pagine come in un fumetto |
| Word, OpenDocument | il testo con titoli e paragrafi |
| Markdown | titoli, elenchi, tabelle, codice, citazioni, immagini, link |
| Testo (dagli agenti) | paragrafi |

Gli EPUB e i PDF si aprono grazie a [Prisma](prisma.md), che ne scioglie la compressione.

## Per gli agenti (MCP)

Tutto quello che fai con il mouse lo può fare anche un agente. Il percorso `path` è quello
del file; i manuali si chiamano `biblioteca:manuali/<nome>.md`.

| Strumento | Cosa fa |
|---|---|
| `biblioteca_list {collection?, sort?, filter?}` | i libri con avanzamento e catalogo, filtrati e ordinati |
| `biblioteca_add {path, title?, author?}` | mette un libro sullo scaffale |
| `biblioteca_remove {path}` | lo toglie (il file resta) |
| `biblioteca_read {path, page?, percent?, chapter?}` | legge una pagina e ricorda la posizione |
| `biblioteca_toc {path}` | l'indice con le pagine |
| `biblioteca_search {path, query, max?}` | cerca nel libro, con pagina e contesto |
| `biblioteca_mark {path, at?}` | mette o toglie un segnalibro |
| `biblioteca_highlight {path, quote? o from/to, color?, note?}` | sottolinea, con colore e nota |
| `biblioteca_unhighlight {path, index}` | toglie una sottolineatura |
| `biblioteca_notes {path}` | segnalibri, sottolineature e note |
| `biblioteca_collection {name, path?, on?}` | crea o elimina raccolte, ci mette o toglie libri |
| `biblioteca_prefs {theme?, font?, size?, spacing?, justify?, turn?, hyphenate?}` | l'aspetto della lettura |
| `biblioteca_comic {path, page?, mode?, mark?}` | apre un fumetto: serie, pagine, modo, pagine a schermo |
| `biblioteca_series {series?, category?, on?}` | le serie con i capitoli letti; mette una serie in una categoria |
| `biblioteca_opds {source?, server?, url?, query?}` | sfoglia un catalogo OPDS (o quello di prova) |
| `biblioteca_sources {lang?}` | le sorgenti nella lingua scelta (italiano di serie) |
| `biblioteca_source_settings {server, on?, lang?, nsfw?, data_saver?, url?, user?, password?, key?}` | le impostazioni di una sorgente |
| `biblioteca_source_browse {server, section? o query?, page?}` | sezioni e ricerca di una sorgente |
| `biblioteca_source_manga {server, id, follow?}` | scheda e capitoli; segue la serie |
| `biblioteca_source_download {server, manga, chapter}` | scarica un capitolo in CBZ |
| `biblioteca_download {url, source?, dir?}` | scarica un capitolo nella cartella della sua serie |
| `biblioteca_comic_prefs {mode?, fit?, background?, double?, cover_alone?, crop?, landscape_zoom?}` | le impostazioni del lettore di fumetti |

Lo stato sta nel file `~/.biblioteca`, una riga per voce: `prefs`, `comic`, `coll`, `cat`,
`serie`, `source`, `lingua`, `server`, `follow`, `book`, `note`.

## Cosa manca

- Niente caratteri con le grazie né corsivi veri: il corsivo è inclinato a mano.
- I PDF di testo mostrano solo il testo: niente disegni o impaginazione originale.
- Senza appunti di sistema, «Copia» diventa **Cerca**.
- Niente lettura ad alta voce (manca una voce sintetica) né sincronizzazione.
- Fumetti: niente CBR (RAR è proprietario) né CB7; WebP solo senza perdita.
- Sorgenti: senza rete funziona solo il catalogo di prova. La rete blocca la finestra
  mentre carica una pagina della sorgente (le copertine e i download no). Le password dei
  tuoi server restano in chiaro in `~/.biblioteca`.
- Niente MANGA Plus (la sua API non è pubblica né documentata, e non ha l'italiano) né
  Webtoon (nessuna API pubblica): i loro capitoli su MangaDex si aprono sul loro sito.
- La sillabazione segue le regole, non un dizionario: qualche parola straniera si spezza
  male (meglio spegnerla per i libri in inglese).
