# Costruttore: il Gestionale che si costruisce da solo (proposta)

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

## 3. Linguaggio naturale, in due strati

1. **Frasi chiuse, in locale** (`archivio::piano`, no_std): un piccolo analizzatore di frasi italiane per i verbi
   che servono (aggiungi, mostra, somma, ordina, avvisami, quando…). Funziona offline, anche sul Game Boy Advance,
   senza modello. Quello che non capisce lo dice e offre i pezzi della Cassetta.
2. **Agente opzionale** («Proponi» con testo libero): il sistema invia la frase all'agente (se c'è e se l'utente lo
   ha permesso, vedi Permessi) e riceve **lo stesso elenco di pezzi**, mai codice. Chi non ha l'agente perde solo
   la libertà di scrivere come vuole.

In entrambi i casi il risultato è un **Piano**: una differenza sul file (cosa aggiunge/cambia) mostrata come
proposta. Si applica solo con «Costruisci tutto» o pezzo per pezzo. Niente parte da sola.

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
6. Permessi, diario, agente opzionale, rapporti a data.

Codice minimo: tutto nel crate `archivio` (no_std) + disegno nell'app; niente nuovi motori.
