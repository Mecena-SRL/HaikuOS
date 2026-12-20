# Gestionale: un archivio libero

Ivan, 20/12/2026: due app sullo stesso motore («Appunti» per le basi leggere, un'app a parte per il
gestionale) e, come prima forma del gestionale, **l'archivio libero**: chi lo usa crea le sue tabelle e i suoi
campi, come in Airtable. Clienti, progetti e magazzino arrivano dopo, come modelli pronti sopra lo stesso
archivio. Confine con Appunti: docs/appunti.md §4.

## 1. Cosa si fa

- **Tabelle** con un nome (Clienti, Ordini, Libri…). Il primo campo è il nome della riga.
- **Campi a tipo**: testo, numero (si scrive all'italiana, `1.234,5`), data (`20/12/2026` o `2026-12-20`),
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

## 4. L'app (prossimo passo)

Come Appunti nella scrivania: a sinistra le tabelle e le viste salvate; al centro la griglia (Invio scrive
la cella, Tab passa alla prossima, frecce si muovono, intestazione con il tipo del campo, riga dei totali);
a destra la **scheda** della riga scelta, un modulo con un campo per riga e in fondo «Collegata da». Lavagna e
galleria come in Appunti. Poi: modelli (Clienti e fatture, Progetti e ore, Magazzino), import da CSV ed
Excel, storico dei cambi, permessi per persona, automazioni.
