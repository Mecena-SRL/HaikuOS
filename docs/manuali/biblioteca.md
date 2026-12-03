# Biblioteca — libri e manuali

**Biblioteca** è il lettore di HaikuOS: libri **EPUB**, documenti **PDF**, testi **Markdown**
e tutti i manuali del sistema, compreso questo. Somiglia a Libri del Mac: una Home con quello
che stai leggendo, una libreria di copertine e una pagina pulita, senza distrazioni.

## La Home

Si apre dal Dock o con **Cmd Spazio** e «bib». La Home ha tre file:

- **Continua a leggere**: i libri aperti di recente, con la barra dell'avanzamento e i minuti
  che mancano alla fine del capitolo. Un clic e riprendi dalla pagina giusta.
- **Da leggere**: i libri che ti sei messo da parte.
- **Manuali di HaikuOS** e **Dalla tua libreria**: il resto dello scaffale.

A sinistra c'è la barra laterale: **Home**, **Tutti**, **Da leggere**, **Finiti**, **Libri**,
**PDF**, poi le raccolte (*Manuali di HaikuOS* e le tue). Sugli schermi stretti diventa una
fila di icone in alto.

## La libreria

- Le copertine vere degli EPUB si vedono così come sono; gli altri libri ne hanno una
  disegnata dal titolo, i PDF mostrano la prima pagina.
- Sotto ogni copertina: avanzamento in percentuale, **NUOVO** se non l'hai mai aperto,
  **Finito** se l'hai concluso.
- I due pulsanti in alto passano da **griglia** a **elenco** (titolo, autore, tipo, letto).
- Il campo **Cerca** filtra per titolo e autore.
- **Clic destro** su un libro: Apri, Informazioni, Da leggere, Segna come finito,
  Ricomincia da capo e le tue raccolte.

Biblioteca trova da sola i file `.epub`, `.pdf` e `.md` della cartella **Inizio**;
un doppio clic su uno di questi in **File** lo apre qui.

## Le raccolte

**+ Nuova raccolta** in fondo alla barra laterale crea una raccolta: scrivi il nome e premi
Invio. Per metterci un libro usa il clic destro o il pannello **Informazioni**. *Da leggere*
e *Finiti* funzionano allo stesso modo, *Libri*, *PDF* e *Manuali* si riempiono da sole.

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

## L'aspetto

Il pulsante **Aa** apre il pannello dell'aspetto:

- **A piccola** e **A grande**: sette corpi del testo.
- **Sette temi**: Originale, Quieto, Carta, Deciso, Calmo, Concentrato, Notte.
- Il carattere: **Source Serif** (con grazie, il predefinito) o **Inter**.
- La spaziatura delle righe: Compatta, Normale, Ampia.
- **Giustifica il testo** e **Pagina arricciata**: la pagina si piega invece di scorrere.

Le scelte valgono per tutti i libri e restano al prossimo avvio.

## Sottolineature e note

1. Trascina sul testo per selezionarlo: sopra compare un menu.
2. Scegli un colore (giallo, verde, blu, rosa, viola): il tratto resta sottolineato.
3. **Nota** apre un foglietto per scrivere un commento; **Fine** lo chiude.
4. **Cerca** cerca le parole selezionate nel libro.

Un clic su una sottolineatura riapre il menu, per cambiare colore, scrivere la nota o
toglierla con **Elimina**. Tutto si ritrova nella barra laterale, nella scheda **Note**, con
la pagina: un clic e ci torni.

## Formati

| Formato | Cosa si vede |
|---|---|
| EPUB | capitoli, indice, copertina, immagini, corsivi, citazioni, elenchi, tabelle |
| PDF | il testo pagina per pagina, titoli riconosciuti dal corpo, versi a capo |
| Markdown | titoli, elenchi, tabelle, codice, citazioni, immagini, link |
| Testo (dagli agenti) | paragrafi |

Gli EPUB e i PDF si aprono grazie a [Prisma](prisma.md), che ne scioglie la compressione.

## Per gli agenti (MCP)

Tutto quello che fai con il mouse lo può fare anche un agente. Il percorso `path` è quello
del file; i manuali si chiamano `biblioteca:manuali/<nome>.md`.

| Strumento | Cosa fa |
|---|---|
| `biblioteca_list {collection?}` | i libri con avanzamento e raccolte, anche filtrati |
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
| `biblioteca_prefs {theme?, font?, size?, spacing?, justify?, turn?}` | l'aspetto della lettura |

Lo stato sta nel file `~/.biblioteca`, una riga per voce: `prefs`, `coll`, `book`, `note`.

## Cosa manca

- Niente caratteri con le grazie né corsivi veri: il corsivo è inclinato a mano.
- I PDF mostrano solo il testo: niente immagini, disegni o impaginazione originale.
- Senza appunti di sistema, «Copia» diventa **Cerca**.
- Niente lettura ad alta voce né sincronizzazione tra dispositivi.
