# Posta

Riferimento: KMail; guardati anche Mail del Mac e Thunderbird. App isolata (`apps/posta`), cuore `apps/postacore`.

## Come è fatta
- Protocolli senza rete propria nel cuore: `imap.rs`, `smtp.rs`, `mime.rs`; `sync.rs` allinea la casella.
- Rete: l'app chiede al sistema due connessioni (`File` op 30-34, permesso `NET`); il TLS sta nel kernel (`x86/kernel/src/flussi.rs`), coi certificati del sistema. Aprire, cifrare e scrivere fanno aspettare l'app, mai la scrivania.
- Account (`apps/accountcore`): nel cassetto cifrato delle password, voce «Accesso» coi server nelle note (op 40-41). Calendario e Contatti useranno lo stesso.
- Senza rete: ogni messaggio ricorda com'è sul server, le differenze partono al ritorno.
- Messaggi non fidati: l'HTML diventa testo (niente script, niente immagini da fuori), l'indirizzo dei collegamenti resta scritto.

## C'è
Account dal modulo (server suggeriti per i fornitori comuni) · IMAP cifrato · SMTP cifrato o STARTTLS · cartelle del server · 200 messaggi per cartella e «Carica altri» · testi dei 40 più recenti in anticipo (il primo MB) · allegati salvabili fino a circa 12 MB · al massimo 2000 messaggi scaricati per cartella, gli altri con la ricerca · letto, importante, sposta, cestino, Annulla · invio con Cc e Ccn e copia in Inviata · firma (nel modulo dell'account) · più account (uno per volta a vista, scelta nella barra laterale; la posta nuova si avvisa solo per quello a vista) · nomi degli allegati · discussioni, cerca (Invio cerca anche sul server, nella cartella aperta), bozze copiate anche sul server (quelle scritte altrove non si vedono) · salva gli allegati in Download · allega file (Ctrl+M: menu dei 12 più recenti in Documenti, Download e Immagini; al massimo 8 MB) · avviso di posta nuova ad app aperta.

La posta nuova arriva subito in Arrivo (IMAP IDLE); il controllo ogni minuto resta per i server che non lo hanno.

## Manca
Scegliere un allegato fuori dai 12 recenti · controllare che gli allegati salvati restino dopo il riavvio · avvisi ad app chiusa · rete su ARM64.

## Scelto di non fare
HTML impaginato e immagini remote · POP3 · IMAP senza cifratura.

## Accesso ai fornitori (verificato il 28/12/2026)
- Gmail, iCloud, Yahoo: funziona una «password per le app» (Gmail vuole la verifica in due passaggi). Niente da registrare.
- Outlook.com e Microsoft 365: solo OAuth, **scritto** (`haiku_account::oauth`, col codice da digitare su un altro dispositivo, provato con un finto Microsoft). Manca solo `CLIENT_MICROSOFT`: finché è vuoto il pulsante non c'è. Registrazione (una volta, su entra.microsoft.com, da un account con una directory): App registrations → New registration, nome HaikuOS, «Accounts in any organizational directory and personal Microsoft accounts»; poi Authentication → «Allow public client flows»: Yes; si copia «Application (client) ID» nella costante. Nel cassetto la password è `oauth:<gettone di rinnovo>`.
- OAuth di Google per tutti richiede la verifica dell'app (ambito riservato): non ora.

## Prove
`cargo test` in `apps/postacore` (contro `tools/posta-prova.py`) · `x86/scripts/test-posta.sh` (nel sistema avviato, server di prova sull'host).
