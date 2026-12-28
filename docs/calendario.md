# Calendario

Riferimento: Merkuro e KOrganizer; guardati anche GNOME Calendario e Calendario del Mac. App isolata
(`apps/calendario`), cuore `apps/calendariocore` (anche per la scrivania del computer di prova e ARM64).

## Come è fatto
- `rrule.rs` ripetizioni · `zone.rs` fusi e ora legale · `ics.rs` file `.ics` · `modifica.rs` evento aperto ·
  `draw.rs` viste.
- Gli orari restano nel fuso in cui sono nati e si mostrano nel fuso scelto nelle Impostazioni.
- Le righe di un `.ics` che qui non si usano si riscrivono come sono: nulla si perde.
- Avvisi ad app chiusa: li tiene la scrivania (record 7, lo stesso servizio dell'Orologio). L'ultima cifra dei
  secondi: 0 Foglio del giorno e avviso, 1 solo Foglio, 2 solo avviso (preavviso).

## C'è
Mese, Settimana, Giorno, Agenda, mese a lato, Cerca · eventi su più giorni e a cavallo della mezzanotte ·
ripetizioni (ogni giorno, feriali, settimana, 2 settimane, mese, «il secondo martedì», anno, N volte; le regole
dei file, comprese le eccezioni) · «Solo questo» o «Tutta la serie» · attività con o senza scadenza · avviso col
preavviso · invitati e risposta (nel file) · note · fusi · import `.ics` (e annullamenti) · Canc e Ctrl+Z ·
tastiera · schermi stretti.

## Manca
Sincronizzazione CalDAV (prossimo passo; fino ad allora gli inviti non partono) · compleanni dalla Rubrica ·
esportare un evento in un file · trascinare gli eventi col mouse · creare e rinominare calendari.

## Scelto di non fare
Eventi di esempio nel sistema vero (avviserebbero e andrebbero sul server) · «Questo e i successivi» ·
sincronizzare ad app chiusa (serve il permesso di fondo) · ripetizioni al minuto o all'ora · calendario
lunare o di altre culture · mandare inviti per posta da qui (li manda il server).

## Prove
`cargo test` in `apps/calendariocore`; nel sistema avviato con `x86/scripts/qemu-ui.py`.
