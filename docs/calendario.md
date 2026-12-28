# Calendario

Riferimento: Merkuro e KOrganizer; guardati anche GNOME Calendario e Calendario del Mac. App isolata
(`apps/calendario`), cuore `apps/calendariocore` (anche per la scrivania del computer di prova e ARM64).

## Come è fatto
- `rrule.rs` ripetizioni · `zone.rs` fusi e ora legale · `ics.rs` file `.ics` · `modifica.rs` evento aperto ·
  `draw.rs` viste ·
  `sync.rs` CalDAV (sopra `apps/davcore`) · `conto.rs` «Collega un account»
  e nome del calendario · `altro.rs` compleanni, esportazione, nomi, trascinamento.
- Rete: op File 30-34 e 40-41 (`apps/rete.rs`, permesso di rete); l'account sta nel cassetto Password, comune con
  la Posta. Il giro parte al collegamento, ogni 5 minuti ad app aperta e 3 secondi dopo una modifica.
- Se un evento è cambiato nei due posti vince il server, e quello di qui resta come «(copia di qui)».
- Gli orari restano nel fuso in cui sono nati e si mostrano nel fuso scelto nelle Impostazioni.
- Le righe di un `.ics` che qui non si usano si riscrivono come sono: nulla si perde.
- Avvisi ad app chiusa: li tiene la scrivania (record 7, lo stesso servizio dell'Orologio). L'ultima cifra dei
  secondi: 0 Foglio del giorno e avviso, 1 solo Foglio, 2 solo avviso (preavviso).

## C'è
Mese, Settimana, Giorno, Agenda, mese a lato, Cerca · eventi su più giorni e a cavallo della mezzanotte ·
ripetizioni (ogni giorno, feriali, settimana, 2 settimane, mese, «il secondo martedì», anno, N volte; le regole
dei file, comprese le eccezioni) · «Solo questo» o «Tutta la serie» · attività con o senza scadenza · avviso col
preavviso · invitati e risposta (nel file) · note · fusi · import `.ics` (e annullamenti) · Canc e Ctrl+Z ·
tastiera · schermi stretti · **sincronizzazione CalDAV** nei due versi, eventi e attività
(dovrebbe funzionare con iCloud, Yahoo, Fastmail e server propri con `https://`) · compleanni dalla rubrica di
sistema (col permesso dei contatti, sola lettura) · «Esporta in Documenti» (`.ics`) · trascinare col mouse un evento
su un altro giorno o ora (di una serie si sposta solo quello; Ctrl+Z) · calendari nuovi e rinominati (quelli di qui).

## Manca
Outlook: non parla CalDAV, serve un secondo scambio (Microsoft Graph) con un accesso a parte (`haiku_account::oauth`,
scope del calendario; la registrazione `CLIENT_MICROSOFT` è ancora vuota) · Google: serve l'accesso dal browser, non
ancora scritto · rete su ARM64 (non c'è ancora nel sistema).

## Scelto di non fare
Eventi di esempio nel sistema vero (avviserebbero e andrebbero sul server) · «Questo e i successivi» ·
sincronizzare ad app chiusa (serve il permesso di fondo) · ripetizioni al minuto o all'ora · calendario
lunare o di altre culture · mandare inviti per posta da qui (li manda il server) ·
eliminare un calendario, o crearne uno sul server.

## Prove
`cargo test` in `apps/calendariocore` (anche la sincronizzazione contro `tools/dav-prova.py`);
`x86/scripts/test-calendario.sh` nel sistema avviato: collega l'account, scarica, crea un evento che arriva al
server. Mai provato con un server o un account vero.
