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
