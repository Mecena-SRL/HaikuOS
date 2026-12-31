# Utenti, amministratore e permessi

Stato e piano della gestione multi utente di HaikuOS (09/12/2026). Modello: macOS + ChromeOS,
senza un "root" sempre acceso.

## Oggi (dove sta il codice)
| Pezzo | File | Stato |
|---|---|---|
| Utenti di sistema in `/Library/Accounts`, primo avvio con `admin` senza password | `accounts/`, `x86/kernel/src/desk.rs` | ✅ migrati da `/sistema/server` e `/sistema/password` |
| Hash delle password | `setup/src/password.rs` | ✅ Argon2id 19 MiB, t=2, p=1 (OWASP); PBKDF2 solo in lettura, rifatto al primo accesso |
| Utenti, gruppi, almeno un amministratore, disattivazione | `accounts/src/users.rs` | ✅ |
| Permessi rwx proprietario/gruppo/tutti | `accounts/src/acl.rs` | ✅ l'amministratore non legge per diritto |
| Blocco schermo, scelta utente, attesa crescente, sessione (`Desk::uid`) | `desk/src/desk.rs` | ✅ Impostazioni cambia la password di chi è entrato |
| Casa cifrata `/Users/<nome>` con chiave di recupero | `x86/kernel/src/kfs.rs` (`home`), `kintsugi` (cassaforti), `accounts/src/recovery.rs` | ✅ documenti di Carta in `Documents` |
| Tutti i dischi cifrati, password all'accensione, chiave di recupero loro | `kintsugi/src/velo.rs`, `desk/src/sblocco.rs` | ✅ a scelta, da Dischi o all'installazione; cambiare la password dell'utente non cambia quella dei dischi |
| Conferma dell'amministratore per Server e Dischi (5 minuti) | `accounts` (`confirm_admin`), `desk/src/desk.rs` (`Overlay::Admin`) | ✅ |
| Cartelle riservate dentro una condivisione (ACL di Kintsugi) | `kintsugi/src/acl.rs`, `server/src/vfs.rs`, pannello Server | ✅ valgono in rete (WebDAV, SFTP) |
| Permessi per app (pledge) | `caps/` | ⏳ non applicati finché manca ring 3 |

## Design
1. **Account di sistema, non del Server.** Crate `accounts` (no_std), salvato in
   `/Library/Accounts` su Kintsugi. Scrivania, Impostazioni e Server usano lo stesso elenco: il
   pannello Server lo riceve con `restore` e lo restituisce con `Req::ServerSave`.
2. **Ruoli.** *Amministratore*: lavora come utente normale e conferma con la propria password
   ogni azione di sistema. Oggi: aprire Server (utenti, condivisioni, servizi) e Dischi (anche con
   F7). La conferma vale 5 minuti, solo per quella sessione, e finisce quando si blocca lo schermo.
   Un utente standard può farsi autorizzare da un amministratore (Tab sceglie quale): vale solo
   quella volta. Un amministratore senza password non deve confermare nulla. *Standard*: solo la propria casa e le proprie app. *Ospite*: nessuna password,
   casa temporanea cancellata all'uscita. Niente account root con cui entrare.
3. **Gruppi.** `admins` (0), `users` (1), più gruppi liberi per condividere cartelle.
4. **Identità dei processi.** Ogni processo porta `uid` + insieme di `caps`; il kernel controlla
   `acl::allowed` a ogni apertura di file. I `caps` possono solo restringersi.
5. **Cifratura per utente.** Ogni casa è una cassaforte Kintsugi (`/Users/<nome>`): contenuti e
   nomi cifrati, chiave madre avvolta con Argon2id. Ha due posti: 0 = password, 1 = **chiave di
   recupero** (scelta di Ivan, 09/12/2026). Come funziona:
   - primo accesso: la casa nasce cifrata con la password; i documenti di prima (`/carta`) vi entrano;
   - prima password non vuota: nasce la chiave di recupero (120 bit, `XXXX-XXXX-...`, base32 di
     Crockford), mostrata **una volta** sulla schermata di blocco, mai scritta in chiaro né sulla seriale;
   - cambio da Impostazioni: si riavvolge il posto 0 (`rekey_vault`), i dati non si riscrivono;
   - password cambiata da un amministratore: l'accesso riesce ma la casa chiede la password di prima
     o la chiave di recupero, poi si riavvolge con la nuova. L'amministratore non apre la casa di un altro;
   - un utente alla volta: entrando un altro, la casa di prima si richiude (`lock`).
   Il ponte scrivania-kernel è `Desk::home` (`HomeFn`: `Open`, `Reset`, `Password`).
6. **Sessione.** Blocco automatico dopo inattività, cambio utente rapido senza chiudere le app,
   attesa crescente per utente (già fatta), registro degli accessi e delle conferme admin.
7. **Più avanti.** Chiave di sicurezza FIDO2 / codice TOTP come secondo fattore, PIN locale.

## Passi
1. ✅ Argon2id per tutte le password, migrazione automatica.
2. ✅ Crate `accounts` + `/Library/Accounts`; prova in QEMU: `x86/scripts/test-accounts.sh`.
3. ✅ Casa cifrata per utente legata al login, con chiave di recupero (stessa prova QEMU).
4. ✅ Conferma amministratore a tempo (stessa prova QEMU).
5. `uid` sui processi e controllo nel kernel (dopo ring 3).

## La casa resta su disco

Documenti, Immagini, Musica, Scrivania, Download, Filmati, il Cestino, `Condivisa` e ogni cartella creata in casa restano
dopo il riavvio (`desk/src/custodia.rs`): all'accesso si carica ciò che sta sul disco, poi ogni due secondi, al blocco e
allo spegnimento si scrive ciò che è cambiato. I file oltre 4 MB si leggono quando si aprono. Etichette, stelle,
preferiti e note stanno in `Library/Segni` della casa; le registrazioni dello schermo diventano filmati `.avi`. Non
resta ancora ciò che fa la scrivania fuori dal kernel (in prova).
