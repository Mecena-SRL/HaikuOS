# Carta e la barra della suite

Prima tranche nativa: Documenti (identità e indice interni invariati) è
esposta come **Carta**. I PNG dell'esempio preview vengono dal renderer
della scrivania. L'app è ancora un editor a stili per paragrafo.

## Carta ora

- Barra diretta, senza ribbon a schede: stile, grassetto/corsivo,
  **Interruzioni**, Formato, Salva, con le azioni anche nei menu nativi.
  Formato mostra stile, allineamento e interruzione del paragrafo.
- A4 in proporzione, a capo, navigazione con rotella o PagSu/PagGiù, stato
  di pagina e sezione. Cmd+Invio (anche Ctrl) inserisce un salto pagina;
  Cmd+Maiusc+Invio apre una sezione su pagina nuova. Sezione continua
  parte dal paragrafo seguente senza salto pagina. A inizio paragrafo il
  primo Backspace elimina il salto senza fondere il testo.
- .hdoc mantiene gli stili preesistenti e codifica i salti in due bit del
  prefisso; vecchi file leggibili dalla nuova app. Una versione vecchia
  non deve risalvare documenti con salti. DOCX preserva pagina e inizio
  sezione nei casi supportati; non implementa gli stili di pagina per
  sezione, né le sezioni dispari/pari/colonna. ODT legge e scrive i salti
  pagina creati da Carta, ma rifiuta l'export se ci sono sezioni che
  andrebbero perse. Non è compatibilità completa con Word o Pages.
- L'adattatore x86 è separato dal ponte legacy a 8 KiB: /carta ospita
  salvataggi e copie esportate. Scrittura su temporaneo, commit,
  sostituzione del nome, commit. Nessun aggiornamento dello stato
  “salvato” se il backend restituisce errore. Limite attuale: 64 file da
  256 KiB. La gestione generica di rinomina/cancellazione dal file
  manager non è ancora collegata a questo archivio.
- Le librerie UI non dipendono da Kintsugi; il renderer host prova la
  stessa app. La verifica del riavvio su disco fisico è separata dai
  test di salvataggio/riapertura della scrivania.

Riferimento formati: [tipo di sezione WordprocessingML](https://learn.microsoft.com/en-us/dotnet/api/documentformat.openxml.wordprocessing.sectiontype)
e [posizione delle proprietà di sezione nel documento](https://learn.microsoft.com/en-us/answers/questions/2261894/section-breaks-appear-to-be-backwards-in-ooxml-vs).

## Linguaggio comune per i prossimi passaggi

Stessa finestra HaikuOS, accento blu, titoli brevi, comandi primari in una
barra e proprietà nell'ispettore. Niente schede tipo ribbon o funzioni
mostrate ma non collegate.

| App | Barra sempre accessibile | Controlli nel contesto |
| --- | --- | --- |
| Carta | Stili, Interruzioni, Formato, Salva | Paragrafo ora; carattere, documento e sezioni avanzate dopo |
| Griglia | Tabella, Grafico, Filtri; riga delle formule distinta | Cella o tabella selezionata: numero, bordi, regole, grafico |
| Scena | Diapositiva, Testo, Media, Presenta | Oggetto selezionato: stile, posizione, allineamento, ordine; note sotto al canvas |

Restano da collegare i font e le proprietà di pagina a un modello
serializzabile, separare Modifica/Visualizzazione/Suggerimenti e misurare
scrittura lunga e scambio file reali. I mockup Griglia e Scena non sono
ancora interfacce native.

```sh
cargo test --manifest-path office/Cargo.toml
cargo test --manifest-path desk/Cargo.toml
cargo run --manifest-path desk/Cargo.toml --example preview -- 1920 1080 /tmp carta
(cd x86/kernel && cargo check --release --locked)
```
