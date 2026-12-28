# Contatti

Cuore `apps/contatticore` (`haiku-contatti`) sopra `apps/phonecore`; tavole in `design/screens/contatti-app/`.

- **Gruppi**: `Contact::groups` (fino a 4, 24 byte), in vCard come `CATEGORIES` accanto a «Preferiti». Pillole sotto Cerca; Ctrl+G passa al gruppo dopo; nel modulo il campo «Gruppi» (separati da virgola).
- **Doppioni**: `Book::dups` (stesse ultime 9 cifre di un numero) e `Book::merge` (numeri, email e gruppi si sommano, i campi vuoti si riempiono, le note si accodano). Pagina «Doppioni»: Invio unisce, Tab «Non sono la stessa», Ctrl+Z annulla l'unione.
- **Telefono a tocco**: tutto schermo, riga del titolo del sistema (docs/telefono.md §5.1): elenco = Nuovo; scheda = Indietro, Preferito, Modifica; modifica = Indietro, «Fatto» senza segno; doppioni = Indietro + titolo.
- Foto dal sistema: `HAIKU_TOUCH=1 cargo run --example preview -- 384 640 DIR contatti_app` (anche 960 600, 1280 800, 240 320).
- **Verbi della scheda** (tessere Chiama, Messaggio, Posta; Ctrl+Invio chiama): il cuore mette `Rubrica::go` (0 chiama, 1 messaggio, 2 mail), la scrivania lo manda come `Req::To(app, a chi)` e l'app lo riceve in `App::go` (Telefono compone, Messaggi apre la conversazione, Posta scrive col destinatario già messo). Nel kernel l'app isolata non li invia ancora.

## Rubrica di sistema
Una per persona, in vCard: `Library/Contacts.vcf` (nella casa cifrata se c'è un utente). La scrive solo Contatti.

| `File` | cosa fa | chi |
|---|---|---|
| op 60, `off` | legge fino a 4 KB da `off` (meno di 4 KB = fine) | Contatti; le altre col permesso `contacts` («leggere i tuoi contatti») |
| op 61, `off` | scrive un pezzo; il pezzo vuoto chiude e sostituisce la rubrica | solo Contatti |

Chi la legge usa `Book::read_vcard` (`haiku-phonecore`). Oggi: Telefono (la rilegge ogni minuto). Fino a 2000 persone.

## Sincronizzazione (CardDAV)
☰ → «Collega un account» (Ctrl+K): indirizzo, password per le app, server (vuoto = si indovina: iCloud, Yahoo, Fastmail, o il dominio). L'account è quello comune con Posta. Si allinea all'apertura, a ogni «Sincronizza ora» e ogni 15 minuti a app aperta (`apps/contatticore/src/sync.rs`, `apps/davcore`).

- Cambiata da una parte sola: va dall'altra. Da tutte e due: restano due schede (la pagina dei doppioni le unisce).
- Se il server risponde vuoto, o la rubrica qui è vuota, non cancella nulla.
- Le foto che stanno sul server restano sul server.
- Google non c'è (vuole l'accesso dal browser). Provato solo col server finto `tools/dav-prova.py`, mai con un fornitore vero.
- Solo la prima rubrica del server. Lo stato sta in fondo a `Contacts.vcf`.

## Foto
Le tiene il sistema (`Contacts.photos`, 96×96, per nome) e le disegna nei ritratti di ogni app. Arrivano dai `.vcf`, dal server, o aprendo un'immagine con Contatti (va alla persona scelta); ☰ «Togli la foto». File op 62, solo Contatti. Per ora restano qui: non vanno nel `.vcf` esportato né sul server (le foto che sono già sul server restano lì).

## C'è
Elenco con preferiti e lettere · Cerca e filtri · scheda con Chiama, Messaggio, Posta · modifica sul posto · 4 numeri e 4 email · compleanno con gli anni · etichette Cellulare, Casa, Lavoro (toccando il nome del campo o Ctrl+T) · cognome vero · i biglietti tornano com'erano (UID, soprannome, altri indirizzi: fino a 4 KB a persona) · gruppi · doppioni con Annulla · importa ed esporta `.vcf` · schermi stretti (fino a 240×320) · giorno e sera · tastiera · rubrica di sistema con permesso · CardDAV a due sensi · foto delle persone.

## Manca, in ordine
L'elenco di Contatti è chiuso: quello che resta si fa insieme alle altre app.

1. «Con Giulia» (chiamate e messaggi nella scheda), «Scrivi a tutti», «Al Calendario», persona scelta dal Telefono.
2. Posta, Messaggi, Calendario e Foto che leggono la rubrica (ognuno nel suo thread).

## Scelto di non fare
Più rubriche separate (bastano i gruppi) · sincronizzare ad app chiusa · account social · chiamate e chat dentro Contatti (le fanno le loro app).

## Prove
`cargo test` in `apps/contatticore` e `desk` · `x86/scripts/test-contatti.sh` (nel sistema avviato).
