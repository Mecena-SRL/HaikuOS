# Password: le chiavi di casa di HaikuOS

Proposta (20/12/2026, Ivan: «app password super avanzata, come su Mac, siti, Wi-Fi, sincronizzazione super
cifrata, post-quantum»). Tavole in `design/screens/password/`. Il cuore piccolo e ovvio è già scritto
(`password/`, §7); l'app vera parte dopo il sì di Ivan.

## 1. Com'è adesso

Non c'è un'app. Ci sono i pezzi: la casa cifrata per utente (Kintsugi, Argon2id, chiave di recupero:
`docs/users.md`), la crittografia di Trama con busta ibrida X25519 + ML-KEM-768 (`trama/src/pq.rs`),
il Wi-Fi WPA2/WPA3 (`wifi/`) che però non ricorda le reti in un posto comune, e il Browser che non
riempie nulla.

## 2. Come sono gli altri

| | Punto forte | Punto debole |
|---|---|---|
| **Apple Password** (iOS 18-26) | App a sé, semplice; passkey, codici, Wi-Fi, gruppi condivisi; da iOS 26 cronologia delle versioni e import/export passkey (FIDO CXP) | Solo dentro iCloud e Apple; niente carte né note ricche |
| **1Password** | Il più curato: Watchtower, «Travel Mode», Secret Key oltre alla password, PQ annunciato (2026) | Abbonamento, server loro, app pesante |
| **Bitwarden** | Aperto, economico, auto-ospitabile, PQ in arrivo | Aspetto spartano, riempimento meno fine |
| **KeePassXC** | Un file tuo (KDBX), niente server, gratuito | Sincronizzazione «arrangiati», poco adatto al telefono |
| **Proton Pass** | Alias email per ogni sito, cifratura seria | Legato all'account Proton |
| **Google** | Passkey ovunque su Android e Chrome, controllo password trapelate | Tutto a Google |

Cosa rubo: la semplicità di Apple, il controllo di 1Password («Watchtower»), il file tuo di KeePassXC, gli
alias di Proton. Cosa evito: server di qualcun altro, abbonamenti, file opachi.

## 3. Come la farei io

**In una riga: un portachiavi che vive sui tuoi dispositivi, non su un server, e ti avvisa prima che tu sbagli.**

1. **Sette cassetti, una lista.** Siti, Passkey, Codici, Wi-Fi, Carte, Note sicure, Condivise. Con Cerca in cima
   e il «Controllo» (password deboli, riusate, trapelate) come prima voce, col sigillo corallo se c'è da fare.
2. **Si apre con la casa.** La cassaforte è un file dentro `/Users/<nome>/Library/Passwords` (casa già cifrata
   Kintsugi) **e** cifrata di nuovo con la sua chiave (XChaCha20-Poly1305): due serrature. All'accesso la
   casa si apre e il Portachiavi resta chiuso finché non serve; si riapre con la password dell'utente o, dove
   c'è, l'impronta/PIN del dispositivo. Blocco automatico dopo 5 minuti senza uso, a schermo bloccato, a
   sospensione. Chiave di recupero = la stessa della casa (`docs/users.md`): una sola cosa da conservare.
3. **Il sistema riempie, non l'app.** Browser, Impostazioni › Rete e ogni app chiedono al Portachiavi tramite
   il monolite (verbo «Accedi»). L'app che chiede non vede mai le altre password: riceve solo quella del
   suo sito, dopo il tuo Conferma. La cassaforte gira come **processo isolato** (come quella di Trama).
4. **Avviso sui siti falsi.** Si riempie solo sullo stesso sito o un suo sottodominio. Se il sito *somiglia*
   a uno salvato (`paypa1.com`, `poste.com`, nomi in caratteri stranieri `xn--`), niente riempimento e un
   biglietto corallo: «Questo non è poste.it». Le passkey sono immuni per natura.
5. **Passkey prima delle password.** Dove il sito le accetta, «Crea passkey» è il pulsante principale.
   Passkey FIDO2/WebAuthn salvate nella cassaforte (Ed25519 e P-256), sincronizzate come il resto.
   Import ed export col formato standard FIDO (CXF/CXP).
6. **Codici a due fattori dentro la voce, compatibili con tutto.** TOTP e HOTP a contatore (RFC 6238/4226),
   SHA-1/256/512, da 4 a 10 cifre, periodo qualsiasi (30 s, 60 s...), Steam Guard (5 lettere). Si aggiungono
   leggendo il QR (Fotocamera) o incollando `otpauth://`; si importano in blocco da Google Authenticator
   («Trasferisci account», QR `otpauth-migration://`) e da qualsiasi file che contiene indirizzi `otpauth://`
   (Aegis, 2FAS, Ente Auth, andOTP). Il codice si riempie da solo dopo la password; nella lista il cerchietto
   del tempo. Restano fuori solo i sistemi chiusi che non danno il segreto: **Aruba OTP** per firma remota e
   l'approvazione «push» dell'app Aruba PEC (per quanto risulta il seme resta chiuso nell'app, senza esportazione: da riverificare con un conto vero), come Microsoft
   Authenticator in modalità push e Yandex Key. Per la PEC Aruba si può scegliere la verifica con codice da
   app, se il servizio la offre con un QR standard: allora entra in Password come gli altri.
7. **Wi-Fi come voci vere.** Ogni rete a cui ti colleghi finisce qui; «Condividi» mostra il QR standard
   `WIFI:` per l'ospite. Rete e Impostazioni leggono da qui, non da un file loro.
8. **Controllo senza spiare.** Deboli e riusate: calcolate qui. Trapelate: **lista locale** scaricata a
   pezzi (predefinito) oppure domanda a k-anonimità (escono solo 5 caratteri dell'impronta SHA-1, via
   Fantasma di Trama se acceso). Mai la password, mai l'elenco dei siti.
9. **Sincronizzazione senza server.** Ogni dispositivo dell'utente ha un'identità Trama. Si accoppiano una
   volta (QR + numero di sicurezza da confrontare). Le modifiche viaggiano in buste ibride X25519 + ML-KEM-768
   dirette in casa, o via relay a cassette (il relay vede solo buste sigillate). Conflitti: vince la
   modifica più recente per voce, le cancellazioni restano come lapidi, la vecchia password va in Cronologia.
10. **Condividere con una persona o un gruppo** (famiglia, ufficio): un «cassetto condiviso» con la sua
    chiave, mandata via Trama a chi entra. Chi esce non riceve la chiave nuova. Messaggi ha il verbo
    «Manda una password» che invia una busta che scade.
11. **Importa ed esporta.** CSV (Chrome, Firefox, Apple, Bitwarden), 1PUX di 1Password, JSON di Bitwarden,
    KDBX di KeePass, CXF. Export cifrato (con password) predefinito; in chiaro solo dopo un avviso.
12. **Alias email** (più avanti, se c'è un server di posta HaikuOS): un indirizzo nuovo per ogni sito.

## 4. Una grammatica in ogni forma

Frecce + Conferma + Indietro ovunque. **Scrivania**: barra laterale coi cassetti, lista, scheda della voce
(tre colonne come Posta). **Tablet**: due colonne. **Telefono**: lista → scheda; tieni premuto = copia.
**Tasti (240×320)**: menu dei cassetti, 2-9 salta per lettera, Conferma copia, il codice a due fattori
grande. **GBA/PSP**: solo lettura e codici (generatore a tasti), nessuna sincronizzazione sul GBA: la
cassaforte vive sul dispositivo che ha la casa Kintsugi. Il segreto non si mostra mai senza Conferma; a
schermo sta a puntini, si mostra a gruppi di 4 con le lettere spiegate («A maiuscola, 7 sette»).

## 5. Aspetto (2ª versione, 20/12/2026)

Carta e luce, Inter. Ivan: «graficamente possiamo fare un pochino meglio». Quindi:
- **Anello della Salute** in cima ai cassetti (0-100, `bene`), cassetti con un segno su pigmento, cassetti
  condivisi sotto (Famiglia, Mécena).
- **Lista per lettera**: chi ha un codice lo mostra con l'anello del tempo; chi ha un problema ha il bollino
  («TRAPELATA» corallo, «RIUSATA» grigio). La riga scelta è piena di luce.
- **La voce è un biglietto unico** a righe (etichetta a sinistra, azioni a destra), non tante caselle; in cima
  tessera grande e tre «✓» (Ottima, Unica, Due fattori).
- **Password colorate per tipo di carattere** (cifre in luce, maiuscole in grassetto, simboli in ambra) per
  leggerle e dettarle senza errori.
- Telefono: i cassetti diventano quattro tessere grandi; tasti e GBA: i codici grandi con l'anello.

## 6. Scelte per Ivan (di filosofia)

1. **Il controllo sulle trapelate** — **deciso (20/12/2026, filosofia del progetto: tutto sul
   dispositivo)**: predefinito l'elenco sul dispositivo (`check::common`, le più usate e trapelate); la
   domanda k-anonimità a api.pwnedpasswords.com è un interruttore spento in Impostazioni › Sicurezza
   («Password trapelate: controlla anche in rete», `Config::pw_online`), con la frase su cosa esce: i
   primi 5 caratteri dell'impronta SHA-1, mai la password. Acceso, Password chiede una volta per apertura.
2. **Sblocco** — **deciso da Ivan (20/12/2026)**: con la casa aperta riempie da sola; per vedere o copiare
   una password serve Conferma.
3. **Nome**: «Password» (chiaro) o «Chiavi»? Io: **Password**.

## 7. Stato del programma (20/12/2026)

`password/` (`haiku-password`, no_std + alloc, ~900 righe con le prove, 5 prove):
- `gen`: forte a tre gruppi (`abcdef-ghijk2-lmnopQ`), caratteri a scelta, PIN; estrazione uniforme.
- `totp`: TOTP/HOTP SHA-1/256/512, 4-10 cifre, Steam, `otpauth://` avanti e indietro, `otpauth-migration://` di Google, `scan` su testo qualsiasi (vettori RFC 6238/4226).
- `csv`: import da Chrome, Firefox, Apple, Bitwarden, 1Password, KeePassXC (colonne per nome), salta i doppioni, export CSV.
- `vault`: voci (Siti, Wi-Fi, Passkey, Note, Carte), formato `HPW1` XChaCha20-Poly1305, cronologia
  della password, `merge` per la sincronizzazione con lapidi, segreti azzerati a fine uso.
- `check`: forza 0-4, riusate, k-anonimità (formato «range» di HIBP), `same_site`, `lookalike`.

Compila per il kernel con le stesse bandiere `*_force_soft` di `x86/kernel/.cargo/config.toml`.

**App nella scrivania (20/12/2026)**: `apps/passwordcore` (`haiku-portachiavi`, disegno a comandi come
Contatti) + `desk/src/apps/passwords.rs` + `desk/src/password_dati.rs`. Cassetti con la Salute, lista con
codici e bollini, voce a righe, modulo col generatore (Ctrl+G) e la forza, Conferma per vedere o copiare,
appunti svuotati dopo 90 s, chiusura dopo 5 minuti senza tasti, import (CSV e `otpauth://`, i codici
entrano nella voce dello stesso sito) ed export CSV in Documenti. Nel kernel: `/Library/Passwords` (`HPW1`)
con la chiave in `/Library/PasswordsKey`, nata a caso al primo avvio (provato in QEMU: salva, riavvia, ricarica).
Limite onesto: la chiave sta sullo stesso disco; diventa una seconda serratura vera quando la cassaforte
sarà un processo isolato con la chiave nella casa cifrata dell'utente.

**Wi-Fi (20/12/2026)**: collegandosi a una rete protetta dalle Impostazioni la password finisce in Password
(voce Wi-Fi, cronologia se cambia); la volta dopo basta Invio. L'app aperta fonde i salvataggi degli altri
(`password_dati::generation`).

**Browser (20/12/2026)**: su una pagina con un campo password di un sito salvato (stesso sito o suo
sottodominio, `check::same_site`) una riga sotto la barra offre «Copia utente», «Copia password» e
«Copia codice» (il codice dell'ora); gli appunti con password o codice si svuotano dopo 90 s. Su un
sito che imita uno salvato (`check::lookalike`: lettere scambiate, una lettera in più o in meno,
punycode) la riga diventa corallo, «questo sito non è …», e non offre nulla. Dal 23/12/2026 il Browser
riempie da sé utente e password (decisione di Ivan, §6), una volta per campo: solo campi vuoti e in
vista, solo su una pagina sicura; altrove resta il pulsante «Compila» (`Act::Login` in
`web/src/host/input.rs`, con gli eventi che la pagina si aspetta). Manca: il codice dell'ora da sé.
Anteprima: `preview … browser_password`.

**Passkey (20/12/2026)**: `passkey` nel cuore (WebAuthn, ES256 su P-256 di RustCrypto, già usato da
`wifi/`): `create` (chiave nella voce, campo `Handle` = id utente del sito), `register` (attestazione
«none», AAGUID `HaikuOS-Password`), `sign` (firma su authData ‖ SHA-256 di clientDataJSON),
`for_host` (solo il sito e i suoi sottodomini), `client_data`. Contatore 0 e bit di copia accesi:
viaggiano tra i dispositivi come le altre voci. La prova verifica la firma con la chiave pubblica
COSE. Le chiavette USB (CTAP2) restano dopo.

**Sincronizzazione su Trama (20/12/2026)**: viaggia sui dispositivi collegati di Messaggi (stessa
persona, collegamento accettato a mano sul nuovo). Messaggio di servizio `␄P` con le voci
(`vault::encode`) dentro la busta Trama (X25519+ML-KEM-768 + Double Ratchet), solo verso i miei
dispositivi: i contatti non le ricevono mai. Al collegamento i due si mandano tutto, poi ogni
salvataggio parte da solo; chi riceve fonde (`password_dati::merge_in`: vince la più recente, le
lapidi tolgono) e salva con la sua chiave: nessuna chiave della cassaforte lascia il dispositivo. Parte
quando Messaggi è aperto (i cambi aspettano). Limite: con molte centinaia di voci il messaggio è grande;
poi si potrà mandare solo ciò che è cambiato.

**Condivisione via Trama (20/12/2026)**: ☰ «Manda con Messaggi…» chiede Conferma e manda la voce
(senza cronologia) come allegato `Password.hpw` nella conversazione Trama aperta, cifrata come ogni
messaggio; gli SMS non la portano. Chi la riceve la trova in Password come voce nuova con un id nuovo
(`password_dati::receive_shared`): una voce mandata da altri non può mai sostituire una delle mie.
È una copia; per tenerla allineata c'è il cassetto condiviso (sotto).

**Cassetti condivisi (20/12/2026)**: ☰ «Condividi sempre con Messaggi…» (Conferma) mette la voce nel
cassetto della conversazione Trama aperta (uno per gruppo di persone, nome della conversazione; voce
`Kind::Group` con i membri). Dopo ogni salvataggio il cassetto riparte cifrato verso i membri (servizio
`G` di Messaggi), chi riceve fonde come tra i propri dispositivi, quindi una modifica, anche
un'eliminazione (la lapide tiene il cassetto), arriva a tutti. Regole: entra solo da un membro del
cassetto; una voce del cassetto non può sostituire una voce privata. Mancano: togliere una persona
(con cambio delle password, come fa 1Password), più cassetti per la stessa voce, un cassetto «Condivise»
nella barra laterale (oggi lo dice la scheda: «cassetto condiviso …»).

**Cassaforte nella casa (20/12/2026)**: all'accesso (casa aperta con la password dell'utente) chiave
e voci stanno in `/Users/<nome>/Library/PasswordsKey` e `Passwords`, dentro la casa cifrata Kintsugi:
senza la password dell'utente (o la chiave di recupero) non si aprono, e ogni utente ha la sua. La
cassaforte di sistema (`/Library/Passwords*`) resta solo per chi non ha password; le sue voci passano
nella casa al primo accesso e i file di sistema si tolgono. Cambio utente: l'app sostituisce le voci,
non le mescola. Prova QEMU: `test-accounts.sh` vede «cassaforte nella casa cifrata» al primo accesso.

**Passkey nel Browser (20/12/2026)**: l'interprete JS ha `navigator.credentials.create/get`
(`web/src/host/webauthn.rs`), solo su https o localhost e solo per il sito della pagina o un suo dominio
padre. Il motore chiede a un fornitore (`set_provider`); sulla scrivania è Password
(`password_dati::webauthn`): crea e salva la passkey, o firma con quella del sito, da sola a casa
aperta. Le risposte sono nel formato `toJSON()` (base64url). Dal 23/12/2026 le pagine
restano vive e hanno `fetch`: la risposta arriva al sito.

Prossimi: processo isolato (filone di sistema sulle app isolate) (WebAuthn, CTAP2 per le chiavette USB);
accoppiamento e sincronizzazione su Trama; condivisione; processo isolato.

## 8. C'è / manca (29/12/2026, studio a fondo)

Confronto con Password di Apple, 1Password, Bitwarden e KeePassXC.

**C'è**: cassetti e Cerca; generatore e forza; codici a due fattori (ogni formato, anche Google Authenticator);
passkey; Wi-Fi; carte e note; deboli, riusate, trapelate; siti sosia; riempimento nel Browser; sincronizzazione
tra i propri dispositivi e cassetti condivisi (Trama); annulla eliminazione; cronologia salvata; blocco da solo;
import CSV e KDBX 4; export KDBX 4 cifrato e CSV.

**Manca**, in ordine di peso:
1. Cassaforte in un processo isolato (oggi vive nel kernel insieme alla scrivania).
2. Vedere e rimettere le password di prima (oggi si vede solo quante sono).
3. «Eliminati di recente» (oggi un solo Annulla).
4. Il codice a due fattori scritto da sé dal Browser; leggerlo da un QR con la Fotocamera.
5. Generatore regolabile (lunghezza, simboli) per i siti schizzinosi; `gen::chars` c'è già.
6. Scegliere fra più account dello stesso sito nel Browser.
7. Chiave USB o impronta per aprire; chiavette FIDO2 (CTAP2).
8. File KeePass con file-chiave, KDBX 3 e 1PUX.

## 9. Sicurezza (revisione del 29/12/2026)

- Casualità: ogni `password_dati::random()` è nuova (prima lo stesso seme per tutto l'avvio).
- Chiusa (5 minuti, Ctrl+L, schermo bloccato): si riapre con la password dell'utente, con l'attesa crescente
  dell'accesso; menu e verbi muti. Chiudere e riaprire la finestra a casa aperta non la chiede (§6).
- Appunti: `Req::CopiaSegreta` non entra nel vassoio e si toglie dopo 90 secondi, anche ad app chiusa.
- Export in chiaro solo con Conferma; il KDBX chiede almeno 8 caratteri (Argon2id 19 MiB).
- Un file che non si apre non si sovrascrive; cronologia di 10 password, azzerate quando escono.
- Restano: chiave e voci in chiaro nella memoria del kernel finché la casa è aperta; le stringhe del modulo
  non sono azzerate; ciò che si è già copiato può essere stato letto da un'altra app.
