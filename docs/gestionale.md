# Gestionale: un archivio libero

Ivan, 20/12/2026: due app sullo stesso motore («Appunti» per le basi leggere, un'app a parte per il
gestionale) e, come prima forma del gestionale, **l'archivio libero**: chi lo usa crea le sue tabelle e i suoi
campi, come in Airtable. Clienti, progetti e magazzino arrivano dopo, come modelli pronti sopra lo stesso
archivio. Confine con Appunti: docs/appunti.md §4.

## 1. Cosa si fa

- **Tabelle** con un nome (Clienti, Ordini, Libri…). Il primo campo è il nome della riga.
- **Campi a tipo**: testo, numero (si scrive all'italiana, `1.234,5`), importo in euro (`1.234,50 €`), allegato, data (`20/12/2026` o `2026-12-20`),
  sì/no, scelta (l'elenco cresce scrivendo un valore nuovo), **collegamento** a un'altra tabella (si scrivono
  i nomi; quelli che mancano diventano righe nuove, come in Airtable), **formula** (`Prezzo * Quantità`).
- **Controlli**: un numero o una data sbagliati non entrano, e il campo lo dice. Le formule non si scrivono.
- **Viste salvate** per tabella, nella stessa lingua dei blocchi ```` ```view ```` di Appunti: `where`,
  `sort`, `group`, `show`, `as: table | board | gallery | list`, `formula`, `calc` (totali). Chi sa usare una
  vista in Appunti sa usarla qui.
- **Chi mi indica**: ogni riga mostra le righe delle altre tabelle che la collegano (gli ordini di un cliente).
- Togliere una riga toglie anche i collegamenti che la indicavano.

## 2. Il file

Un archivio è un file di testo `.hbase` in Documenti: si legge a occhio, si copia, si mette sotto Trama.

```text
# haiku-base 1
table Ordini
field Nome	text
field Cliente	link Clienti
field Totale	formula Prezzo * Quantità
view Da pagare	where: Pagato = false\nsort: Consegna
row 1	Tavoli	3	1200.5
```

Celle separate da tabulazioni (`\t`, `\n`, `\\` dentro le celle); i collegamenti tengono gli id delle righe,
così si possono rinominare. Onesto: un file di testo letto tutto in memoria va bene fino a qualche decina di
migliaia di righe. Oltre serve un archivio con indici dentro Kintsugi; il formato del file resta quello di
scambio.

## 3. Il motore

`archivio/` (`haiku-archivio`, no_std + alloc, solo `haiku-md`): `Base` (`parse`, `write`, `add_table`,
`add_field`, `add_row`, `set` che controlla e normalizza, `remove_row`, `view`, `value`, `links_to`) e `Cell`,
che fa da riga alle viste. Le viste sono di `haiku_md::vault::View`, ora generiche su `Row`: una nota di
Appunti e una riga dell'archivio si filtrano, ordinano e sommano con lo stesso codice.

## 4. L'app

`apps/gestionalecore` (`haiku-gestionale`, disegno a comandi come Appunti) e `desk/src/apps/gestionale.rs`
(`AppKind::Base`, «Gestionale», tessera Archivio). I `.hbase` si aprono qui; senza file apre il primo di
Documenti o crea «Archivio.hbase» al primo cambio; ogni cambio va nel file e su disco. Esempio «Negozio.hbase»
(Ordini, Clienti, Prodotti; viste «Da pagare» e «Per stato» a lavagna). Tavole: `design/screens/gestionale/`.

- A sinistra le tabelle (col numero di righe) e, sotto quella aperta, le sue viste; «+ Nuova vista»,
  «+ Nuova tabella».
- Al centro la griglia: intestazione col tipo del campo, numeri a destra, scelte a pillola, collegamenti in
  colore, sì/no a quadratino (un clic lo cambia), riga «Totali» coi numeri sommati, «+ Nuova riga», «+» per
  un campo nuovo (nome, poi il tipo fra sette; collegamento: quale tabella; formula: l'espressione).
- Frecce si muovono, Invio o una lettera aprono la cella, Invio scrive e scende, Tab scrive e va a destra,
  Esc lascia stare, Canc svuota. Un valore sbagliato resta aperto con l'avviso in fondo. Ctrl+N riga nuova,
  Ctrl+F cerca, Ctrl+Z annulla (20 passi).
- A destra la scheda della riga scelta: un campo per riga, e «Collegata da» con le righe delle altre tabelle
  che la indicano (un clic ci va).
- Viste con `as: board`: una colonna per valore del gruppo, una carta per riga.
- Telefono: elenco delle righe, poi la scheda (‹ Righe torna).

- **Modelli pronti** (☰ › Tabelle › «Nuova tabella da modello», `haiku_archivio::MODELLI`): Clienti e fatture
  (IVA e totale calcolati, «Da incassare», grafico per cliente), Progetti e ore (lavagna per stato, ore per
  progetto), Magazzino (Mancano = Minimo − Scorta, «Da riordinare», valore per categoria). Se un nome c'è già
  la tabella diventa «Clienti 2» e i collegamenti la seguono (`add_tables`).
- **Importa da Scaricati** (CSV ed Excel): ogni file diventa una tabella; la prima riga dà i nomi, il tipo si
  indovina (numeri anche all'italiana, `1.200` = milleduecento; date). Excel passa dal lettore di Griglia:
  al più 10.000 righe e 64 colonne del primo foglio.
- **Grafici**: `as: chart` (anche nei blocchi ```` ```view ```` di Appunti) = una barra per gruppo, lunga quanto
  il primo `calc` o il numero di righe (`View::chart`).
- **Esporta** la vista aperta in PDF (colonne allineate, 48 righe per pagina), CSV o Excel, in Documenti.
- **Senza scrivere regole**: un clic sull'intestazione ordina (su, giù, niente); ☰ Campi: ordina, «Solo le
  righe con questo valore», togli ordine e filtro. ☰ Viste: mostra a tabella, lavagna, calendario o grafico,
  raggruppa per il campo scelto, salva l'ordine come vista.
- **Copia e incolla** (Ctrl+C, X, V, A; Maiusc con le frecce o col tocco sceglie più celle): a schede e righe,
  quindi va e viene da Griglia ed Excel; quel che non ci sta fa righe nuove.
- **Allegati**: un campo tiene file di Documenti, Scaricati e Immagini (il percorso in casa, separati da `|`);
  nella scheda si aprono e si staccano. Il file non si copia: se si sposta lo si ritrova per nome.
- **Calendario**: il mese con le righe nel loro giorno; due tocchi su un giorno vuoto fanno una riga con quella
  data. Sul telefono è l'elenco in ordine di data.
- **Campi e tabelle**: cambiare tipo (i valori si rileggono), spostare, nascondere; rinominare aggiorna formule,
  viste e somme; duplicare una riga (Ctrl+D); togliere una tabella (i collegamenti restano come testo).

## 5. C'è / manca (29/12/2026)

Confronto con Airtable, NocoDB, Baserow e le basi di Notion.

| Funzione | Noi |
|---|---|
| Tabelle, collegamenti, somme dai collegati, formule | c'è (formule solo di conto, niente testo o date) |
| Griglia, lavagna, calendario, elenco (telefono), grafico | c'è |
| Galleria, linea del tempo, mappa | manca |
| Modulo per inserire i dati | c'è la scheda della riga; manca un modulo da dare ad altri |
| Ordina, filtra, raggruppa senza scrivere regole | c'è (un filtro al volo per volta) |
| Importa CSV ed Excel, esporta PDF, CSV, Excel | c'è (un foglio o una vista per volta) |
| Allegati nelle righe | c'è (il file resta dov'è; niente miniature) |
| Valuta | solo euro |
| Percentuale, scelta multipla, valutazione | manca |
| Copia e incolla di celle, anche con Griglia ed Excel | c'è |
| Storico dei cambi e commenti per riga | manca (Annulla: 20 passi, finché l'app è aperta) |
| Permessi, lavoro a più mani, collegamento ad altri programmi | manca |
| Regole automatiche | in parte (avvisi e «metti campo = valore») |
| Oltre qualche decina di migliaia di righe (file fino a 4 MB) | manca: serve un archivio con indici |

Prossimi: storico dei cambi, miniature degli allegati, percentuale.
