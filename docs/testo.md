# Testo (riferimento: Kate)

Un cuore solo, `apps/testocore`, per l'app isolata `apps/testo` e per la scrivania (`desk/src/apps/editor.rs`).
Il testo formattato è di Carta, il Markdown con anteprima di Appunti.

## C'è

- **File**: UTF-8 (anche con BOM), UTF-16, Windows-1252 e fine riga di Windows, risalvati come erano; ☰ › Strumenti
  cambia fine riga o passa a UTF-8. Binari e file oltre 1 MB o 100.000 righe non si aprono e non si toccano.
- **Salvataggio** continuo, versioni (Ctrl+S, Ctrl+Maiusc+S), foglio diviso, stampa: del sistema.
- **Modifica**: annulla e ripeti, appunti condivisi, doppio clic sulla parola, triplo sulla riga, Ctrl+frecce.
- **Righe**: spostare (Ctrl+Maiusc+↑↓), duplicare (Ctrl+Maiusc+D), eliminare (Ctrl+Maiusc+K), unire (Ctrl+J), ordinare,
  maiuscole e minuscole (Ctrl+U), commentare (Ctrl+D), rientrare (Tab; col Tab vero se il file lo usa).
- **Cerca e sostituisci**: nel titolo, maiuscole, parole intere, «Tutti» in un passo, vai alla riga.
- **Vista**: numeri di riga, a capo automatico, ingrandimento (Ctrl + − 0), barra di scorrimento, Tab e caratteri larghi
  in colonna, parentesi compagna, parti piegate, indice e trovati di lato.
- **Codice**: Rust, C e simili, Python, Shell, configurazioni, JSON, Markdown, HTML e XML, CSS; commenti a blocco e
  stringhe su più righe; rientro dopo una parentesi; i programmi JavaScript si eseguono.
- **Scrittura**: sbagli segnati e corretti, parole suggerite.

## Manca

- Numeri di riga, a capo e ingrandimento non si ricordano da un avvio all'altro.
- Su schermi molto grandi (oltre 1920×1080) le ultime righe fitte possono non disegnarsi: il limite dei disegni di
  un'app isolata è di 16 KB, ed è di tutte le app.
- Su ARM64 l'app isolata non sta nella memoria: si usa quella della scrivania.
- Larghezza del rientro fissa a 4.

## Scelto di non fare

Espressioni regolari, più cursori, selezione a blocco, parentesi chiuse da sole, mappa del testo, terminale e git
dentro l'editor, estensioni.
