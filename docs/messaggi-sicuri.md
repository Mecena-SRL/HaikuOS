# Messaggi sicuri e senza centro

Proposta (19/12/2026) per rendere l'app Messaggi (tavole in `design/screens/messaggi-app/`) più avanti di Signal.
Nome in codice del protocollo: **Trama**. Niente codice ancora: prima le scelte (§9).

## 1. Principi

1. **Nessun server centrale**: chiunque può far girare un relay; nessun relay è necessario.
2. **Nessun numero di telefono**: l'identità è una chiave, non un dato personale.
3. **Il relay non sa niente**: né chi scrive, né a chi, né quanto (buste sigillate e della stessa misura).
4. **Resistente al futuro**: parte post-quantum fin dal primo giorno (ibrido: se uno dei due cade, regge l'altro).
5. **Stessa grammatica dal GBA al PC** (§8) e codice piccolo: crittografia già scritta e verificata da altri, non inventata qui.

## 2. Identità e verifica

- Ogni persona ha una **chiave d'identità** (Ed25519 per firmare, X25519 per accordarsi) più una chiave **ML-KEM-768** (post-quantum).
  L'indirizzo è l'hash della chiave pubblica: non si rivela nulla, non si registra nulla.
- Si aggiunge un contatto in presenza (codice a vista, NFC o Bluetooth vicino) o da un invito firmato di un contatto comune (Contatti).
- **Numero di sicurezza**: 60 cifre uguali sui due telefoni; sui tasti e sul GBA 6 gruppi da 4 cifre più 4 segni di Carta e luce,
  da confrontare a voce. Se la chiave di qualcuno cambia, la conversazione si ferma e lo dice (mai in silenzio).
- La chiave privata non vive nell'app ma in un processo a parte, la **cassaforte delle chiavi** (§7): un'app compromessa non può rubarla.

## 3. Cifratura

| Caso | Scelta | Perché |
|---|---|---|
| Uno a uno, avvio | **PQXDH** (X25519 + ML-KEM) | quello di Signal dal 2023, ibrido |
| Uno a uno, durata | **Double Ratchet** + rinnovo post-quantum periodico (idea del triple ratchet di Signal) | segreto in avanti e recupero dopo un furto di chiave |
| Gruppi grandi | **MLS** (RFC 9420), suite ibrida | costo log n, aggiungere/togliere persone senza rifare tutto |
| Gruppi piccoli (≤ 8) e GBA | una busta per persona (sender key) | molto meno codice di MLS |
| Cifrario | ChaCha20-Poly1305, BLAKE2s | già nel crate `wg/`, veloce senza hardware dedicato |

Si riusa `wg/` (X25519, ChaCha, BLAKE2s di RustCrypto) e `kintsugi/` (Argon2id, BLAKE3); da aggiungere solo Ed25519 e ML-KEM,
sempre da crate RustCrypto `no_std`, mai scritti a mano. Dettaglio da misurare sul GBA: ML-KEM costa alcuni secondi, ma solo all'avvio
della conversazione; poi il ratchet è solo ChaCha, leggerissimo.

## 4. Rete senza centro

```
 tu ──busta──▶ [relay A] ──▶ [relay B] ──▶ lei        (modo Fantasma: 3 salti a cipolla)
  └──────────── diretto, se entrambi online ──────────┘   (WireGuard, `wg/`)
  └──────────── Bluetooth / Wi-Fi vicino, senza internet ─┘
```

- **Diretto** quando entrambi sono accesi; **vicino** (Bluetooth, Wi-Fi Direct, cavo link del GBA) senza rete; **relay** per i messaggi lasciati a chi è spento.
- **Relay a cassette**: tengono buste sigillate 30 giorni. Ognuno può farne uno (il NAS di Ivan, un router, la `server edition`).
  La cassetta cambia a ogni messaggio (derivata dal ratchet): il relay non può collegare due messaggi alla stessa persona.
- **Mittente sigillato**: dentro la busta c'è chi scrive, il relay vede solo la cassetta di arrivo. Buste di misura fissa (256 B sul GBA, 1 KB altrove, con riempimento).
- **Modo Fantasma** (per conversazione): 3 salti con rimescolamento (stile Sphinx/mixnet) contro chi guarda la rete intera. Costa tempo e batteria, quindi non è il predefinito.
- Sconosciuti: possono scrivere solo con un invito o dopo una piccola prova di calcolo (hashcash) contro lo spam. Niente gettoni, niente pagamenti.
- Onestà: il metadato «sono online» non sparisce del tutto con il diretto; per questo il relay con buste sigillate è il predefinito.

## 5. Blockchain: serve?

**Quasi mai.** Per la messaggistica una catena pubblica è lenta, pesante, ricorda tutto per sempre e rende pubblici i metadati: l'opposto dell'obiettivo.

| Uso | Verdetto |
|---|---|
| Trasportare i messaggi | **No**: costo e latenza, metadati pubblici |
| Moneta/gettoni anti-spam o per pagare i relay | **No**: complica, attira abusi; basta la prova di calcolo |
| Elenco di chi è chi (directory) | **Sì, ma senza moneta**: un **registro di trasparenza** (albero di Merkle che si può solo aggiungere, firmato e controllato da più testimoni, come Certificate Transparency). Chi cambia chiave lascia traccia; un relay non può mentire su una chiave senza che si veda. Kintsugi ha già gli alberi di Merkle, quindi poco codice |
| Trovare i relay | **No**: lista firmata più ricerca tra pari |

Quindi: **l'idea utile della blockchain (registro che non si può riscrivere) sì; la catena, i gettoni e il consenso globale no.**

## 6. Cosa vedono tutti i giorni

- **Messaggi che spariscono**: timer per conversazione (1 ora … 4 settimane). Ogni messaggio ha una sua chiave nella cassaforte Kintsugi;
  allo scadere si butta la chiave e il testo diventa irrecuperabile anche dal disco. Limite onesto: nessuno può costringere il telefono dell'altro.
- **Più dispositivi**: ognuno ha la sua chiave, firmata dal principale (QR per collegarlo); ogni messaggio parte una volta per dispositivo.
  La cronologia passa da dispositivo a dispositivo, cifrata, solo se approvi. Nessun backup in nuvola; copia in una cassaforte con la chiave di recupero (`docs/users.md`).
- **Recapito**: tre segni sul messaggio (partito, arrivato, letto), il «letto» si può spegnere.
- **Uscita**: esportare tutto (Contatti `.vcf`, conversazioni in testo) è sempre possibile.

## 7. Nel sistema

- App isolata (`docs/app-sandbox.md`) con permesso rete; la **cassaforte delle chiavi** è un secondo programma isolato che firma e apre buste su richiesta e non restituisce mai la chiave privata.
- Crate nuovo `trama/` (`no_std`, obiettivo ~1500 righe, prove con vettori noti) sotto il cuore `apps/messaggicore`; il relay è un modulo di `server/`.
- **Fatto (passo 1, `trama/`, 247 righe + 6 prove)**: identità a chiavi (Ed25519 + X25519, indirizzo = hash), prechiave firmata, accordo 3DH, Double Ratchet (disordine fino a 64 messaggi, stato intatto se un messaggio è alterato), numero di sicurezza (12 gruppi + 4 segni). Mancano: parte post-quantum (ML-KEM nel segreto iniziale), intestazione cifrata, buste e cassette.
- Tappe: 1 identità + PQXDH + ratchet; 2 relay semplice e invio diretto; 3 gruppi; 4 più dispositivi; 5 registro di trasparenza; 6 modo Fantasma. Tavole di verifica, avviso chiave cambiata e timer: dopo l'ok di Ivan.

## 8. Una grammatica

| Verbo | Tasti / GBA | Tocco / PC |
|---|---|---|
| Invia | Conferma | ➤ / Invio |
| Verifica | Menu › «Sicurezza», cifre e 4 segni | scheda del contatto, QR e cifre |
| Spariscono | Menu › «Timer» (ciclo con ◀ ▶) | menu della conversazione |
| Fantasma | Menu › «Fantasma» (interruttore) | idem |
| Lucchetto | segno fisso in testa: chiuso = verificato, aperto = non ancora | stesso segno |

## 8b. L'app: iMessage + Telegram + Signal, nel nostro stile

Richiesta di Ivan (19/12/2026): un'app sola che faccia da SMS e da chat, personalizzabile, all'avanguardia, bella e coerente con Carta e luce.
Tavole in `design/screens/messaggi-sicuri/` (`messaggi-sicuri.html`, 4 png; 2× in `/mnt/project-files/messaggi-sicuri/`).

| Idea | Da dove | Come la facciamo |
|---|---|---|
| Un elenco solo, SMS e chat insieme | iMessage | segno **Trama** (luce, lucchetto) o **SMS** (sabbia) su ogni conversazione; chi entra su Trama passa da solo da SMS a Trama; banda onesta «Non cifrata» con «Invita» |
| Cartelle tue, canali, Appunti (chat con te) | Telegram | i filtri sono cartelle scelte dall'utente; canali a sola lettura senza avvisi; Appunti sempre in cima |
| Modifica e ritira, risposta con citazione, reazioni, vocali con onda, invia dopo, silenzioso | Telegram, iMessage | tenendo premuto ➤ (invio programmato con l'allarme di sistema) |
| Lucchetto, verifica, timer, avviso di chiave cambiata | Signal | §2 e §6; mai in silenzio |
| Spam, link spenti, «Aggiungi al Calendario», auguri dai compleanni | già nelle tavole di Messaggi | invariati |
| Molto personalizzabile | KDE / Impostazioni | bolle Luce/Inchiostro/Carta, colore per conversazione, forma, densità, sfondo, carattere, gesti di scorrimento, cartelle: salvato per persona (`docs/impostazioni.md`); cambia l'atmosfera, non la grammatica; contrasto minimo fisso |

**Più carattere (tavola 08, Ivan: «un poco anonimo»).** Ogni persona ha un colore suo che tinge tessera, filo dell'elenco, cielo della conversazione e bolle;
tessere quadrate piene al posto dei cerchi (come le icone delle app); titolo grande e sottile; il **sigillo** di HaikuOS è il gesto di invio e il segno «Sigillato e consegnato»;
i messaggi che spariscono hanno una **miccia** che si consuma; foto grandi ed emoji giganti da sole; la luce segue l'ora (giorno/sera). Le tavole 04-07 restano la struttura, la 08 è la pelle.

**Sfondi e Carte (tavole 09 e 10, Ivan 20/12: «Sfondi e Carte»).** Lo sfondo di ogni conversazione è un disegno vettoriale generato dal colore della persona
(onde, punti, strisce, cerchi, stelle, carta piegata; `docs/vector-generative.md`), con versione a 4 colori per tasti e GBA, e cambia con la luce.
Le **Carte** (luogo, evento, file, pacchetto di auguri) sono dati dichiarati dall'app e disegnati dal sistema, uguali in ogni forma; il pacchetto si apre toccando il sigillo,
lo propone il Calendario dai compleanni e non parte mai da solo. Ricognizione che le motiva: `docs/messaggi-ricognizione.md`.

**Bolle, intestazione minimale e schermate (tavole 11-13, Ivan 20/12: «tra WhatsApp e Telegram», «la barra in alto è enorme»).**
Predefinito **Intreccio** (angoli morbidi, ora dentro la bolla, mie in tinta tenue, coda solo sull'ultima del blocco); altri cinque stili (Classica, Gradiente, Carta, Linee, Contorno);
regolabili stile, angoli, coda, riempimento (tenue, pieno, sfumato, vuoto), ora (dentro, sotto, mai), larghezza, spazio, testo, per persona e per conversazione; il contrasto minimo non si tocca.
L'intestazione è **una riga sola** (52 px); un tocco sul nome la allarga (azioni, stato, timer, Fantasma, sfondo, media), un secondo apre la scheda; sui tasti resta la riga.

**Tutte le forme nel nuovo stile (tavole 13-16, Ivan 20/12: «mostramelo su telefono piccolo, tablet e desktop»).** Telefono a tocco (13), tablet 960×600 con elenco e conversazione affiancati (14),
scrivania 1280×800 con quattro colonne e scheda fissa a destra (15), telefono piccolo a tasti 240×320 con riga di titolo da 24 px, verbi numerati e regolazioni con ◀ ▶ (16).
Le tavole 04-07 restano come prima versione della struttura.

Regole: un solo foglio «impostazioni della conversazione» (colore, timer, silenzio, conferme di lettura, Fantasma) si apre dal nome in cima;
stesso schema su telefono, tablet, scrivania e tasti (tavola 07); nessun invio automatico di auguri o risposte; i vocali e le foto restano cifrati come il testo.
Fuori dal primo giro: chiamate e video cifrati (si riusa `wg/`), sondaggi, storie, bot e mini-app (Telegram): da decidere dopo.

## 8b. L'app: iMessage + Telegram + Signal, nel nostro stile

Richiesta di Ivan (19/12/2026): un'app sola che faccia da SMS e da chat, personalizzabile, all'avanguardia, bella e coerente con Carta e luce.
Tavole in `design/screens/messaggi-sicuri/` (`messaggi-sicuri.html`, 4 png; 2× in `/mnt/project-files/messaggi-sicuri/`).

| Idea | Da dove | Come la facciamo |
|---|---|---|
| Un elenco solo, SMS e chat insieme | iMessage | segno **Trama** (luce, lucchetto) o **SMS** (sabbia) su ogni conversazione; chi entra su Trama passa da solo da SMS a Trama; banda onesta «Non cifrata» con «Invita» |
| Cartelle tue, canali, Appunti (chat con te) | Telegram | i filtri sono cartelle scelte dall'utente; canali a sola lettura senza avvisi; Appunti sempre in cima |
| Modifica e ritira, risposta con citazione, reazioni, vocali con onda, invia dopo, silenzioso | Telegram, iMessage | tenendo premuto ➤ (invio programmato con l'allarme di sistema) |
| Lucchetto, verifica, timer, avviso di chiave cambiata | Signal | §2 e §6; mai in silenzio |
| Spam, link spenti, «Aggiungi al Calendario», auguri dai compleanni | già nelle tavole di Messaggi | invariati |
| Molto personalizzabile | KDE / Impostazioni | bolle Luce/Inchiostro/Carta, colore per conversazione, forma, densità, sfondo, carattere, gesti di scorrimento, cartelle: salvato per persona (`docs/impostazioni.md`); cambia l'atmosfera, non la grammatica; contrasto minimo fisso |

Regole: un solo foglio «impostazioni della conversazione» (colore, timer, silenzio, conferme di lettura, Fantasma) si apre dal nome in cima;
stesso schema su telefono, tablet, scrivania e tasti (tavola 07); nessun invio automatico di auguri o risposte; vocali e foto restano cifrati come il testo.
Fuori dal primo giro: chiamate e video cifrati (si riusa `wg/`), sondaggi, storie, bot e mini-app (Telegram): da decidere dopo.

## 9. Decisioni per Ivan (di filosofia)

**Approvate da Ivan il 19/12/2026 («ok su tutto»).**

**Approvate da Ivan il 19/12/2026 («ok su tutto»).**

1. **Nessun numero di telefono, solo chiavi**: raccomando sì (privacy forte; costo: gli inviti sono un po' meno immediati).
2. **Predefinito veloce (relay + buste sigillate), Fantasma a scelta**: raccomando sì (Fantasma sempre acceso costa troppo su un GBA o un vecchio telefono).
3. **Della blockchain solo il registro di trasparenza, niente catena né gettoni** (§5): raccomando sì.

## 10. Rattle

Il repository `anthropics/rattle` è un linguaggio sperimentale simile a Rust con prove di correttezza (research preview, «non mantenuto, non accetta contributi, non per l'uso reale»), che oggi produce solo eseguibili x86-64 Linux.
Non ha target `no_std`, ARM né GBA, quindi **non lo adottiamo**: il progetto resta Rust `no_std` (decisione di architettura). Torna interessante più avanti
solo come **strumento di verifica** del cuore crittografico di `trama/`, se un giorno supporterà i nostri bersagli.

## 11. Stato del programma (20/12/2026)

Fatto e provato: `trama/` (3DH firmato, Double Ratchet salvabile, numero di sicurezza, buste sigillate, busta ibrida X25519 + ML-KEM-768 dal secondo messaggio, relay a cassette, finestre sull'orologio, tunnel WireGuard per conversazione con pezzi), `apps/messaggicore` (elenco unico SMS + Trama, richieste e inviti, cartelle, sei stili di bolla, messaggi che spariscono, gruppi con messaggio a ciascuno, intervallo delle finestre, salvataggio), `desk/src/apps/messages.rs` e `messaggi_dati.rs` (presa per la rete, `/Library/Messages`).

Idee di Ivan messe nel disegno: finestre agganciate all'orologio con intervalli che dividono l'ora; chi scrive porta il messaggio e nessuno interroga; l'ultimo indirizzo viaggia con i messaggi; l'invito arriva per SMS/mail/QR e diventa una richiesta da accettare o rifiutare (rifiutare lascia l'SMS).

Limiti dichiarati: il primo messaggio verso uno sconosciuto non è post-quantum e passa dal relay; il Double Ratchet interno è classico (la protezione quantistica è nella busta); i gruppi sono «un messaggio a ciascuno» (per i grandi resta MLS); le chiavi stanno nel disco dell'utente finché la cassaforte non è un processo isolato; `ml-kem` non è stato verificato da terzi.

Provato nel kernel x86 (QEMU, `x86/scripts/test-trama.sh`, nodo di prova sul host): socket UDP 4650, primo incontro a pezzi (`trama::frag`), tunnel WireGuard aperto nella finestra e messaggio consegnato. Il relay sa già servire `P`ut e `G`et firmato (`Relay::serve`, nodo in kernel non ancora cablato; il GET firmato non ferma un riflesso di traffico: da limitare). Una prova su tre ha avuto la consegna nella finestra in ritardo: da indagare.

Relay: il client è in Messaggi (`relayc`: lascia le buste, ritira con richiesta firmata ogni 30 s; indirizzo in `/Library/MessagesRelay`), provato in memoria contro `Relay::serve`; manca il servizio UDP nel kernel/host e la prova in QEMU. Da fare: modo Fantasma a tre salti, registro di trasparenza, più dispositivi per persona, Carte e sticker nel disegno.
**Allegati (20/12/2026).** `Messaggi::attach(nome, byte)` spedisce un file (fino a 512 KB) nella chat Trama aperta: parte a pezzi da 4 KB, ognuno una busta cifrata (`ATAG`: id, indice, totale, nome, byte) per restare sotto i 16 KB del relay; nella chat compare «Allegato: nome · N KB». Chi riceve li ricompone (solo da persone già accettate, al più 8 allegati a metà) e li mette in `Messaggi::inbox`: la scrivania importa le foto in Immagini, quindi in Foto, con l'EXIF. Non ancora: SMS/MMS, gruppi, allegati non-foto, miniatura nella bolla.
Da fare: relay come servizio vero (client in Messaggi + kernel), modo Fantasma a tre salti, registro di trasparenza, più dispositivi per persona, Carte e sticker nel disegno.
**Allegati (20/12/2026).** `Messaggi::attach(nome, byte)` spedisce un file (fino a 512 KB) nella chat Trama aperta: parte a pezzi da 4 KB, ognuno una busta cifrata (`ATAG`: id, indice, totale, nome, byte) per restare sotto i 16 KB del relay; nella chat compare «Allegato: nome · N KB». Chi riceve li ricompone (solo da persone già accettate, al più 8 allegati a metà) e li mette in `Messaggi::inbox`: la scrivania importa le foto in Immagini, quindi in Foto, con l'EXIF. Nei gruppi il file parte a ciascun membro e lo riceve nella chat con chi lo manda. Le foto hanno la miniatura nella bolla: il cuore riserva il posto (`slots`) per le chiavi `have` che la scrivania ha, e la scrivania ci disegna l’immagine (nessun nuovo comando nel protocollo); le miniature vivono solo in memoria. Gli altri file vanno in Documenti (scritti sul disco, al più 64). Non ancora: SMS/MMS.

**Fantasma e registro (20/12/2026).** `trama::fantasma`: la busta si incarta per tre salti (uno strato sigillato per salto, chiave effimera nuova); ogni salto sa solo da dove arriva e dove manda. Limite: la lunghezza cala a ogni salto (celle fisse e ritardi casuali da fare) e Messaggi non sceglie ancora i salti (serve un elenco di nodi). `trama::merkle`: registro di trasparenza (albero di Merkle, prova di inclusione, `root_at` per controllare che il passato non cambi); il relay o un servizio di chiavi lo pubblica, la scrivania non lo controlla ancora. `trama/examples/relay.rs`: il relay come programma UDP (porta 4651). Impostazioni → Messaggi sceglie l'intervallo delle finestre.

**Fantasma in Messaggi (20/12/2026).** ☰ → «Modo Fantasma»: le buste dirette al relay (`P`) partono da uno di tre nodi scelti a caso (file `/Library/MessagesNodes`, righe «chiave a.b.c.d:porta»; programma `trama/examples/nodo.rs`). Le celle sono tutte lunghe uguale (`fantasma::CELL`, 1228 byte): ogni salto rifà la cella con riempimento casuale. Il relay vede solo il nodo d'uscita, non chi scrive. Limiti: il ritiro (`G`) va ancora dritto al relay (il relay sa a che ora e da quale indirizzo ritiri, non da chi ricevi), nessun ritardo casuale tra i salti, la rotta è sempre di tre nodi, e mancano i nodi: chi li gestisce li pubblica a mano.

**Prova in QEMU con relay vero.** `x86/scripts/test-trama.sh` avvia sull'host il relay (4651) e Bob (`peer.rs`); il kernel (Alice) lascia la busta in cassetta, Bob la ritira e risponde dal relay, poi si apre il tunnel diretto nella finestra: i tre controlli passano.

**Relay nel kernel (20/12/2026).** Se esiste `/Library/MessagesServe` il dispositivo fa da relay sulla porta UDP 4651 (cassette in memoria, limiti e scadenza di `Relay`). Provato in QEMU (`x86/scripts/test-relay.sh`): l'host lascia una busta da 1500 byte, la ritira con la richiesta firmata ed è identica; a fine prova la cassetta è vuota. Limiti: le cassette non sopravvivono a un riavvio, e non c'è ancora un limite di traffico per indirizzo (un GET firmato può essere riflesso: la risposta va all'indirizzo da cui arriva).

**Carte nella chat (20/12/2026).** Si scrive `/luogo Bar Sport | via Roma 3` (anche `/evento`, `/auguri`, `/adesivo`): in una chat Trama diventa una carta (striscia colorata per tipo, tipo in testa, titolo e dettaglio); in un SMS parte il testo leggibile «Luogo: Bar Sport, via Roma 3». Nell'elenco si legge allo stesso modo. Ancora da fare: scegliere la carta da un menu invece di scriverla, la carta del file con miniatura, gli adesivi disegnati grandi (oggi sono una carta con il nome).

**Più dispositivi per persona (20/12/2026).** Ogni dispositivo ha chiavi sue; il principale firma un certificato per ciascun altro (`device_cert`: chi sono + prechiave del dispositivo + firma). Dal principale si scrive `/collega trama:…` (l'invito del nuovo): il nuovo dispositivo riceve il certificato e **deve accettare a mano** (☰ «Accetta il collegamento»: un estraneo non può farsi mandare copie); poi chiede i contatti e il principale gli manda nome e invito di ciascuno. I contatti ricevono il certificato (`A`) e da quel momento scrivono a tutti i dispositivi (un messaggio cifrato per ciascuno); chi scrive da un dispositivo manda una copia (`S`) agli altri suoi. Per la migrazione non cambia nulla delle sessioni esistenti: sono messaggi di servizio nuovi (`␄`), le chat già cifrate restano come sono. Limiti: niente storico sul nuovo dispositivo, un dispositivo collegato non ne collega altri, e il principale non si può togliere (togliere un dispositivo non è ancora previsto). Trovato e corretto lungo la strada: le carte della chat usavano lo stesso marcatore degli allegati e su Trama non arrivavano; ora hanno `␅`.

**Gruppi grandi (20/12/2026).** Dai 8 membri in su un gruppo non manda più «un messaggio a ciascuno». Chi lo crea manda a ogni membro, a coppia e cifrato, il segreto del gruppo (che dà l'indirizzo della **cassetta di gruppo** sul relay e la chiave per leggerla). Ogni membro fa una **catena del mittente** (`trama::senderkey`) e la annuncia nella cassetta stessa, cifrata col segreto del gruppo e firmata con le sue chiavi: così i membri non devono avere sessioni a coppia fra loro (e due che si scrivono per primi nello stesso momento non si pestano i piedi). Un messaggio si cifra **una volta** con la chiave che esce dalla catena, si firma e va nella cassetta (`Q`); tutti la leggono con una richiesta firmata col segreto del gruppo (`H`, «da quale numero») senza svuotarla (il relay dà al massimo 8 buste per volta). Provato con nove persone. Compromessi dichiarati: sicurezza **dopo una compromissione** più debole di MLS (una catena rubata si legge finché il mittente non la rifà), chi esce dal gruppo conosce ancora il segreto (togliere un membro richiede rifare segreto e catene: non ancora fatto), il relay vede quanti messaggi ci sono e a che ora, non chi scrive.

**Dispositivi: storico e revoca (20/12/2026).** Quando un dispositivo nuovo accetta il collegamento riceve, oltre ai contatti, gli ultimi 30 messaggi di ogni chat (200 in tutto: ognuno è una busta cifrata a parte); chi c'è già non si duplica. `/scollega <inizio dell'indirizzo>` toglie un dispositivo: il principale lo dimentica, dice ai contatti di smettere di scrivergli (`X`) e al dispositivo stesso di scollegarsi. Limite: un dispositivo spento non sa di essere stato scollegato finché non riceve la revoca, ma intanto i contatti non gli scrivono più.

Tavole «verifica» e «chiave cambiata» rifatte nel nuovo stile (2ª edizione): `design/screens/messaggi-sicuri/13-verifica-nuova.png` (giorno e sera, colore e cielo della persona).

### 11.x Relay che ricorda e Fantasma anche in ritiro (20/12)
- Il relay salva le cassette (`Relay::to_bytes/load`, `/Library/MessagesRelayData`, ogni 60 s se cambiate, max 4 MB) e frena il traffico per indirizzo sorgente (2400 datagrammi/minuto: una foto ne fa decine).
- Con Fantasma acceso anche il ritiro (`G`/`H`) e le scritture di gruppo passano da 3 nodi: ogni nodo ricorda per 60 s da chi ha ricevuto la cella (`fantasma::Node`, segnaposto di 8 byte) e la risposta del relay torna per la stessa strada (`'r'`+segnaposto+datagramma). `examples/nodo.rs` aggiunge un ritardo casuale 0–1,5 s a ogni passaggio.

### 11.z Carte e adesivi dal menu (20/12)
Menu «Carte e adesivi»: tre carte (luogo, evento, auguri) preparano il campo con `/tipo ` e basta scrivere «titolo | dettaglio»; otto adesivi (`STICKERS`) partono con un tocco e si disegnano come tessere piene di colore, senza bolla.
### 11.y Togliere un membro dai gruppi grandi (20/12)
`/togli <inizio indirizzo>` nella chat del gruppo: segreto nuovo (cassetta nuova), mandato a coppia a chi resta (`␆R`, accettato solo da un membro); le catene si rifanno e si annunciano nella cassetta nuova. Chi esce non riceve il segreto e non legge più i messaggi seguenti (quelli già letti restano suoi).

### 11.w Miniature dopo il riavvio (20/12)
Le ultime 12 miniature (≤170 px, JPEG q70) si salvano in righe `T` in coda a `/Library/Messages` e tornano al riavvio.

### 11.w Prova fra più HaikuOS avviati (28/12)
`x86/scripts/duo.py` accende più HaikuOS in QEMU (kernel con la feature `duo-test`) col relay sull'host: identità e invito arrivano da fw_cfg, i comandi sono tasti e mouse, le righe salvate escono sulla seriale. Visto funzionare fra due macchine: invito incollato, richiesta accettata, risposta, `✓✓`, consegna a destinatario spento, rete caduta e tornata, foto da Foto («Manda a…»). La prova ha trovato e fatto correggere: ora sbagliata verso il relay, rete ferma a schermo fermo, «Manda a…» introvabile nella Foto isolata, seconda finestra di Messaggi, foto perse per code troppo piccole (socket 16 posti, Messaggi 64 datagrammi). Gli allegati ora hanno conferma e rinvio come i messaggi (i pezzi restano in memoria: dopo un riavvio di chi manda non ripartono).

### 11.v Impostazioni «Messaggi» (20/12)
Oltre all'intervallo delle finestre: interruttore Modo Fantasma (id 621), relay in uso, numero di nodi e dispositivi collegati.

### 11.u Ritocchi visivi (20/12)
Controllo in quattro forme (scena `preview … messaggi`): il testo delle bolle e delle carte era centrato per un errore (larghezza passata al disegno), ora sta a sinistra; gli adesivi si centrano nella tessera e non si tagliano; «SMS» sta accanto all'ora nell'elenco; lo sfondo vettoriale è più leggero.

### 11.t Ritocchi dal controllo qualità (21/12)
Sfondo spento di default; niente coda quadrata sulle bolle con bordo; orari oltre un giorno = data breve («12 gen»); riga selezionata dell'elenco col colore PICK come Appunti e Password.

### 11.s Cominciare una chat e un gruppo dall'app (28/12)
Menu «Copia il mio invito Trama» e «Invita con un SMS»; un invito incollato in Cerca (o toccato quando arriva) apre la conversazione cifrata. «Nuovo gruppo» sceglie le persone dall'elenco; «/nome …» rinomina (nel gruppo il nome e i membri seguono il messaggio di chi ne fa parte), «Esci dal gruppo» avvisa gli altri, i file mandati in un gruppo arrivano nel gruppo. I messaggi arrivano e avvisano anche con la finestra chiusa (se Messaggi è già stato aperto una volta).

**Gruppi fra chi non si conosce (28/12).** Chi legge un invito manda subito la propria prechiave firmata; chi crea un gruppo la passa agli altri membri (`␆B`), così ciascuno può scrivere a tutti senza essersi mai scritto. Se due si scrivono per primi nello stesso momento vale l'apertura di chi ha l'indirizzo minore. Il gruppo nuovo si chiama «Gruppo di N» (prima portava i nomi visti da chi lo creava).

### 11.r Consegna e azioni sul messaggio (28/12)
Ogni messaggio Trama ha un numero. Chi riceve conferma la consegna (`✓`) e, se le conferme di lettura sono accese (menu), la lettura (`✓✓`). Senza conferma il messaggio riparte dopo 1, 5, 30, 120 minuti e poi ogni 6 ore, per 14 giorni, anche dopo un riavvio (`…` = non ancora consegnato): così non si perde se il relay è spento o i suoi datagrammi si perdono. Un tocco sul messaggio (o Alt+freccia) apre le azioni: reazioni (a parole, finché il sistema non ha le emoji), Rispondi, Copia, Inoltra, Modifica, Elimina per tutti, Elimina per me. Limiti: modifiche, cancellazioni e reazioni non si rimandano se la busta si perde; chi ha un programma modificato può ignorare una cancellazione; nei gruppi da 8 membri in su non ci sono né conferme né azioni condivise.

### 11.q Cosa c'è e cosa manca rispetto a Signal, Messaggi del Mac, Telegram, WhatsApp (28/12)

**C'è:** chat cifrate a due e di gruppo senza numero di telefono né server centrale; consegna con rinvio e conferme; risposte, reazioni a parole, modifica, cancellazione, inoltro; foto e file fino a 512 KB; messaggi vocali fino a un minuto (WAV μ-law a 8 kHz, qualità telefono, in Documenti/Vocali: al più 64 restano dopo il riavvio; un tocco li fa sentire); ricerca; fissate e cartelle; messaggi che spariscono; silenzia e blocca; avvisi a finestra chiusa; numero di sicurezza; più dispositivi; carte e adesivi; SMS nello stesso elenco.

Profilo: chi scrive con me vede il nome del mio utente (o `/profilo Nome`; `/profilo -` non lo dice), cifrato e con la tilde perché è quello che uno dice di sé: la foto di un contatto arriva solo dopo `/nome`. Le conversazioni SMS prendono i nomi dalla rubrica di sistema. La propria foto non si manda (scelta). Copia di sicurezza (☰ o `/copia frase`, `/ripristina frase`, almeno 8 caratteri): `Documenti/Messaggi.copia`, cifrata con XChaCha20-Poly1305 e chiave Argon2id dalla frase; dentro identità, prechiavi e conversazioni, **non le sessioni** (un ratchet rimesso in uso ripeterebbe le chiavi). Dopo il ripristino si ricomincia con una sessione nuova: chi riceve un'apertura nuova da chi già conosce la accetta, una volta sola. Per passare a un altro apparecchio si porta il file nei suoi Documenti. Limiti: foto e vocali non sono nel file; i messaggi mandati a me prima del mio primo messaggio dopo il ripristino si leggono solo al loro rinvio; chi ha scambiato messaggi solo con la versione di prima non ha il mio invito (né io il suo) e va reinvitato; frase debole = copia debole; la frase si vede mentre si scrive. Chiamate (con l'app Telefono): «Chiama» nella testata o nel ☰ delle chat Trama a due; invito, accetto e chiudi viaggiano come messaggi cifrati e vanno subito al relay; la chiave della voce è nuova ogni volta. Un invito più vecchio di 2 minuti non squilla («Chiamata persa»); dopo 60 secondi senza risposta si smette. Limiti: serve il relay, Messaggi aperto, i due apparecchi che si raggiungono direttamente (niente NAT), niente gruppi né video; l'audio non è ancora stato sentito (in emulazione il microfono è muto). **Manca:** chiamate di gruppo e video e videochiamate; file grandi e video; nome e foto del profilo (un contatto nuovo si chiama «Persona nuova» finché non si scrive `/nome`); emoji (le porta il lavoro su Caratteri); copia di sicurezza e ripristino (passare a un dispositivo nuovo con `/collega` porta solo gli ultimi 30 messaggi per chat); «sta scrivendo»; QR a schermo da inquadrare; l'ora del messaggio è quella di arrivo; nei gruppi da 8 in su niente conferme né azioni; gli allegati si rinviano solo finché chi manda resta acceso.

**Scelto di non fare:** numero di telefono come identità, elenco centrale degli utenti, «ultimo accesso», storie, canali pubblici e bot, copie di sicurezza in chiaro nel cloud.

**Sicurezza:** vale solo quanto scritto nei «Limiti dichiarati» di §11; il protocollo non è stato verificato da terzi.

