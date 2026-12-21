# HaikuOS Server — piano

Un solo OS. Nelle app una cartella **Server** (o Rete) con un pannello dove si accendono i servizi, come Synology DSM e macOS Server: tanti controlli, dettagliati, semplici.

## Fasi

**0. Basi mancanti (prima di tutto)**
- Multi-utente: utenti, gruppi, proprietari dei file su Kintsugi, permessi (ACL), sessioni, password con PBKDF2, 2FA.
- Ring 3 per servizio, `syscall`, `caps` applicato davvero: un servizio compromesso non tocca gli altri.
- Dischi: specchio, snapshot, scrub portati dal simulatore al kernel; stato SMART.
- Hardware: IOAPIC, SMP, ACPI (spegnimento), prove su PC vero.
- Registro eventi e audit.

**1. Pannello Server (scrivania)**
- Elenco servizi con interruttore, stato, quota (CPU/RAM/disco), registro, permessi per utente.
- Cruscotto: risorse, dischi, rete, avvisi.
- Stessa interfaccia raggiungibile dal browser (HTTPS + VPN) per amministrare da remoto.
- Un manifest per servizio (`servizio.toml`): porte, permessi, quote. Il monolite approva.

**2. Condivisione file** (ordine)
1. SFTP e WebDAV (piccoli, sicuri) 2. SMB per Windows/Mac 3. AFP/NFS se serve 4. Time Machine / backup su rete 5. cestino di rete, quote per utente, link di condivisione.

**3. Protocollo interno HaikuNet (NAS ↔ NAS)**
- Scoperta automatica in LAN, accoppiamento con codice, autenticazione reciproca con chiavi per dispositivo.
- Canale cifrato (base Noise/WireGuard già nel repo) con scambio chiavi ibrido post-quantistico, rotazione continua (forward secrecy).
- Cosa porta: replica snapshot incrementale, sincronizzazione cartelle, failover, backup tra sedi, VPN a maglia.
- Onestà: "impossibile da intercettare" non si può garantire. Si può rendere il contenuto illeggibile a chi intercetta, e nascondere il più possibile il traffico (dimensioni e tempi regolari). Non nasconde che il traffico esiste.

**4. Servizi (a ondate)**
- Cloud personale (sincronizzazione, app mobile), foto (Kairos), media center (Moviola, DLNA/streaming), calendario/contatti (CalDAV/CardDAV), VPN server (WireGuard già pronto), DNS/DHCP/firewall (già pronti), posta (ultima), backup, download, domotica.
- Servizi di terzi: pacchetti firmati, ognuno in ring 3 con manifest di permessi e quote, negozio con revisione.

## Prima consegna (PR)
Fase 0 utenti + permessi file; poi pannello Server con 3 servizi (SFTP, WebDAV, VPN); poi HaikuNet v1 (replica snapshot tra due VM).

## Scelte di Ivan (04/12/2026)
Un solo OS con servizi da accendere; servizi di terzi possibili; protocollo interno nostro; tutti i protocolli.

## Stato (08/12/2026)
- Fatto: utenti e permessi (`server/`), condivisioni di dischi e cartelle, pannello Server nella scrivania, vista Pool in Dischi (protezione per volume).
- Fatto (21/12/2026): app Server rivista (`docs/carta-e-luce.md` §6): forme strette, tastiera, Panoramica con indirizzi veri, scheda del servizio con la porta (SFTP e WebDAV; `nasd::reload` la applica subito). Trovato: il kernel legge il registro dei servizi solo in `nasd` e nessuno controlla `Registry::only` («chi può usare un servizio»); firewall, DHCP, hotspot e VPN non seguono l'interruttore. Da fare: passare il registro a `webdav::handle` e a `GateBackend`, collegare i quattro servizi.
- Fatto (nucleo, senza rete): `server/src/vfs.rs` (accesso ai file delle condivisioni uguale per ogni protocollo: percorsi puliti, permessi, ospite, condivisioni invisibili a chi non ha accesso) e `server/src/webdav.rs` (WebDAV: OPTIONS, GET, HEAD, PUT, MKCOL, DELETE, MOVE, PROPFIND; password solo su HTTPS; attesa dopo troppi errori). Il servizio WebDAV resta «in arrivo» finché non è collegato al TCP/TLS del kernel e ai file di Kintsugi.
- Fatto (09/12/2026): `kfs::VolumeStore` collega i file di un volume Kintsugi al vfs (compila su x86-64, non provato in una macchina virtuale: qui manca QEMU). Manca ancora la rete: il TLS del kernel è solo da client, serve un TLS da server (certificato e chiave del NAS) e un ascolto sulla porta. Senza TLS le password non viaggiano, quindi il servizio resta «in arrivo».
- Fatto (09/12/2026): `servertls/` crea il certificato autofirmato del NAS (Ed25519, seme nel pool) e la configurazione TLS da server; la stretta di mano con un client rustls e lo scambio di dati sono provati sull'host (2 test), e un nome sbagliato viene rifiutato. Nel kernel compila (`tlsio::nas_identity`, `nas_config`). Manca il ciclo di ascolto sul socket TCP (accetta, stretta di mano, passa le richieste a WebDAV): non provabile qui senza QEMU. I client dovranno fidarsi dell'impronta del certificato, come con SSH.
- Aggiornamento (09/12/2026, sera): gli utenti sono passati al sistema, `/Library/Accounts` (crate `accounts/`, docs/users.md); in `/sistema/server` restano condivisioni e servizi.
- Fatto (09/12/2026): utenti, condivisioni e servizi del Server si salvano su Kintsugi (`/sistema/server`, solo hash delle password) e tornano al riavvio; il sale delle password viene dal generatore casuale del kernel. Se almeno un utente ha una password, la schermata di blocco chiede nome (Tab cambia utente) e password, con attesa crescente per utente. Senza password sul Server resta il blocco di prima. Provato con test sull'host; il salvataggio nel kernel compila ma non è stato visto girare (manca QEMU).
- Fatto (09/12/2026): nuovo volume cifrato dall'app Dischi (campo passphrase, almeno 8 caratteri; vuota = nessuna cifratura). Il kernel crea il dataset cifrato di Kintsugi (Argon2id). Dopo il riavvio un volume cifrato risulta «Bloccato» nella vista Pool: un clic sulla riga chiede la passphrase e lo apre (14/12/2026). Limite: non si può cifrare un volume già esistente. Il volume di sistema non è cifrato.
- Fatto (14/12/2026): WebDAV su HTTPS collegato. `server/src/http.rs` legge le richieste a pezzi e scrive le risposte (4 test); `servertls::Session` è la connessione TLS che non blocca (test con client rustls, byte a pezzi da 100); `x86/kernel/src/nasd.rs` accetta le connessioni, le passa a `webdav::handle` e risponde; `kfs::PoolStore` apre i file (`/volumi/NOME/...` è il volume NOME, il resto è il volume di sistema). Il servizio è acceso solo se l'amministratore lo attiva. **Sperimentale.** Lo stesso percorso (TLS `Session` → `http::Parser` → `webdav::handle`) è stato provato sull'host con curl vero (OpenSSL) su un socket: PUT, GET, PROPFIND, MKCOL, MOVE, DELETE rispondono bene, password sbagliata → 401, certificato non fidato → rifiutato (`servertls/examples/davd.rs`, si lancia con `cargo run --example davd -- 8443`, utente anna/uno). **Provato anche nel kernel x86-64 vero in QEMU** (smoltcp, TLS, Kintsugi; `x86/scripts/test-nas.sh`): con curl PUT, GET, PROPFIND, MKCOL, MOVE, DELETE, password sbagliata 401, file da 3 MB identico all'andata e al ritorno. Non provato: Finder, Windows e hardware vero. La scheda dice «Sperimentale». Una richiesta per connessione, corpo massimo 16 MB.
- Fatto (14/12/2026): SFTP. `sshd/` è un server SSH 2 scritto da zero (`no_std`): scambio di chiavi curve25519-sha256, chiave dell'host ssh-ed25519, aes128-ctr, hmac-sha2-256, accesso con password (max 6 errori), un canale con il sottosistema sftp; SFTP v3 (apri, leggi, scrivi, cartelle, rinomina, cancella) sempre tramite `Gate`, quindi stessi utenti e permessi di WebDAV. Provato sull'host con un client SSH vero (paramiko: `sshd/tests/paramiko_sftp.py` contro `cargo run --example sftpd -- 2222`): elenco, invio e lettura di un file da 65 KB (la finestra del canale), cartelle, rinomina, cancellazione, password sbagliata rifiutata. Collegato al kernel in `nasd.rs` (porta 22), come WebDAV. **Provato nel kernel x86-64 vero in QEMU** (14/12/2026, `x86/scripts/test-nas.sh`, feature `nas-test`: anna/uno, condivisione «Prova» su un volume Kintsugi): con paramiko elenco, invio e lettura di 65 KB, cartelle, rinomina, cancellazione, password sbagliata rifiutata. Limiti: solo password (niente chiavi pubbliche), nessuna shell, una sessione per connessione, i file si caricano interi in memoria.
- Fatto (14/12/2026): cuore di HaikuNet in `haikunet/` (crate `haiku-hnet`, `no_std`): Noise_XX_25519_ChaChaPoly_SHA256 (ogni NAS prova chi è con la sua chiave fissa, chiavi di sessione effimere = riservatezza in avanti), prologo con la versione, abbinamento con codice di 6 cifre da confrontare sui due schermi (chi si mette in mezzo ottiene codici diversi: test), elenco dei NAS abbinati (`peers`, solo chiavi pubbliche), messaggi (Ping, Offer, Chunk, End con SHA-256, Done) e rimessa insieme dei flussi di replica di Kintsugi con limiti. Provato contro un'altra implementazione di Noise (python `noiseprotocol`, `haikunet/tests/noise_interop.py` contro `cargo run --example hnetd`): stretta di mano e traffico cifrato nei due versi, stesso codice di abbinamento. **Non c'è una parte post-quantistica**, e nessuna cifratura rende il traffico «impossibile da intercettare»: si nasconde il contenuto, non il fatto che due NAS si parlano. Non ancora collegato al kernel: mancano ascolto e invio nel kernel, la schermata di abbinamento e l'invio programmato degli snapshot.
- Fatto (14/12/2026): la scrivania su ARM64, con la feature `desk` del kernel `arm64/` (`cargo build --release --features desk,tablet`): lo stesso `haiku-desk` dell'x86-64 nel framebuffer ramfb, comandato dal tablet virtio-input (tocco = puntatore). Per farci stare la scrivania: heap da 96 MB (con `desk`; il resto resta 1 MB), tabelle di pagine per i primi 16 MB dell'immagine (prima 2 MB: testo e rodata della scrivania sono più grandi) e `fb::pixels()`. **Mai eseguita**: qui non c'è QEMU ARM64, compila e si collega (2,9 MB) e basta. Lo script `arm64/scripts/test-desk.sh` la prova (avvio, schermo disegnato, tocco) dove QEMU c'è. Mancano: tastiera, disco (Kintsugi), rete, orologio vero, suono; l'ora parte da una data fissa. Quindi Server e Dischi si aprono ma su ARM64 non hanno ancora file né rete da gestire.
- Prossimo: provare WebDAV e SFTP su una macchina vera (Finder, Windows, davfs), poi ciclo di ascolto TCP per WebDAV, poi SFTP, poi SMB; HaikuNet; applicare utenti al blocco schermo e salvarli su Kintsugi.
- ARM64: `haiku-server`, `haiku-disks` e `haiku-desk` compilano per `aarch64-unknown-none` (verificato con `cargo check --target aarch64-unknown-none`). Non girano ancora su ARM64 perché manca la scrivania sul kernel ARM64 (heap 1 MB, schermo 640x480 di prova): è la voce "scrivania su ARM64" di `docs/gap-analysis.md`.
