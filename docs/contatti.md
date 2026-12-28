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
| op 42, `off` | legge fino a 4 KB da `off` (meno di 4 KB = fine) | Contatti; le altre col permesso `contacts` («leggere i tuoi contatti») |
| op 43, `off` | scrive un pezzo; il pezzo vuoto chiude e sostituisce la rubrica | solo Contatti |

Chi la legge usa `Book::read_vcard` (`haiku-phonecore`). Oggi: Telefono (la rilegge ogni minuto). Fino a 2000 persone.

## C'è
Elenco con preferiti e lettere · Cerca e filtri · scheda con Chiama, Messaggio, Posta · modifica sul posto · 4 numeri e 4 email · compleanno con gli anni · gruppi · doppioni con Annulla · importa ed esporta `.vcf` · schermi stretti · rubrica di sistema con permesso.

## Manca, in ordine
1. Biglietti fedeli: etichette (Cellulare, Casa, Lavoro), cognome vero, campi sconosciuti conservati (oggi si perdono).
2. Foto delle persone (`PHOTO`).
3. CardDAV con gli account comuni (`apps/davcore`, condiviso col Calendario).
4. «Con Giulia» (chiamate e messaggi nella scheda), «Scrivi a tutti», «Al Calendario», persona scelta dal Telefono.
5. Posta, Messaggi, Calendario e Foto che leggono la rubrica (ognuno nel suo thread).

## Scelto di non fare
Più rubriche separate (bastano i gruppi) · account social · chiamate e chat dentro Contatti (le fanno le loro app).

## Prove
`cargo test` in `apps/contatticore` e `desk` · `x86/scripts/test-contatti.sh` (nel sistema avviato).
