# L'app Telefono: cosa c'è e cosa manca (29/12/2026)

Disegno e forme: [telefono.md](telefono.md) §7. Qui il confronto con Telefono di Apple (iOS 26), Telefono di
Google, GNOME Calls e Linphone, e come si chiama da un computer senza modem.

## Come si chiama

| Strada | Stato |
| --- | --- |
| Account SIP (un operatore internet o un centralino) | **c'è** (Ctrl+K, «Linea telefonica») |
| Il proprio cellulare via Bluetooth (il computer fa da vivavoce, profilo HFP) | manca, prossima tappa |
| Modem cellulare | manca (nessun computer di prova ne ha uno) |
| Chiamate cifrate fra HaikuOS | **la parte del Telefono c'è, manca il bottone «Chiama» in Messaggi**: mai provate fra due computer |

Cifrate: Messaggi (che ha le chiavi di Trama) manda invito, accetto e chiudi con una chiave nuova per chiamata e
passa gli ordini al Telefono (`desk/src/voce_dati.rs`, `File` op 63); la voce va diretta fra i due, RTP G.711
dentro XChaCha20-Poly1305 (`apps/telefono/src/cifrata.rs`). Senza server: i due si devono raggiungere (stessa rete).

Il pezzo SIP è `sip/` (registrazione, chiamate fatte e ricevute, voce G.711, toni), l'app lo collega in
`apps/telefono/src/linea.rs`. La password sta nel cassetto cifrato. Numeri veri (fissi e cellulari) solo se
l'account li vende. **Niente cifratura** (TLS/SRTP): la chiamata va in chiaro fino all'operatore, quindi i
fornitori che la pretendono non funzionano. Provato solo contro Asterisk in QEMU (`x86/scripts/test-telefono.sh`,
`sip/prova.sh`), mai con un operatore vero né su un computer vero.

## C'è

Tastierino, chiamate e perse per giorno, ricerca fra chiamate e rubrica, nome e foto da Contatti, muto,
tasti in chiamata (DTMF), suoneria, attesa (anche l'altro lo sa), rispondi e rifiuta, numeri bloccati, segnalazioni di spam di questo telefono,
quattro forme (tasti, telefono, tablet, scrivania).

## Manca, in ordine

1. **Squillo con l'app chiusa**: oggi la chiamata in arrivo si vede e suona solo con l'app aperta. Non c'è una
   scelta della suoneria.
2. Cellulare via Bluetooth.
3. Trasferimento, conferenza.
4. TLS e SRTP.
5. Dalla scheda: aggiungi ai contatti, manda un messaggio; 0 tenuto = +; «Scollega» che avvisa il server.
6. Tastiera a schermo nei campi dell'account.
7. Con un motore della voce (IA locale): filtro delle chiamate, trascrizione, registrazione, «Aspetta per
   me», segreteria letta. Sono disegnati e provati nel cuore ma **nascosti** finché il motore non c'è
   (`Telefono::motore`): Apple e Google li hanno.
