# Utenti, amministratore e permessi

Stato e piano della gestione multi utente di HaikuOS (09/12/2026). Modello: macOS + ChromeOS,
senza un "root" sempre acceso.

## Oggi (dove sta il codice)
| Pezzo | File | Stato |
|---|---|---|
| Primo avvio, utente amministratore | `setup/src/wizard.rs` | ✅ |
| Hash delle password | `setup/src/password.rs` | ✅ Argon2id 19 MiB, t=2, p=1 (OWASP); PBKDF2 solo in lettura, rifatto al primo accesso |
| Utenti, gruppi, almeno un amministratore, disattivazione | `server/src/users.rs` | ✅ |
| Permessi rwx proprietario/gruppo/tutti | `server/src/acl.rs` | ✅ l'amministratore non legge per diritto |
| Blocco schermo, scelta utente, attesa crescente | `desk/src/lock.rs`, `desk/src/desk.rs` | ✅ |
| Cartelle casa `/Users/<nome>` | `desk/src/fs.rs`, `docs/system-tree.md` | ✅ solo nella scrivania |
| Permessi per app (pledge) | `caps/` | ⏳ non applicati finché manca ring 3 |

## Design
1. **Account di sistema, non del Server.** `Accounts` esce da `server/` in un crate `accounts`
   (no_std), salvato in `/Library/Accounts` su Kintsugi. Server, scrivania e kernel leggono lo stesso.
2. **Ruoli.** *Amministratore*: lavora come utente normale e conferma con la propria password
   ogni azione di sistema (installare, utenti, rete, dischi). La conferma vale 5 minuti, solo per
   quella sessione. *Standard*: solo la propria casa e le proprie app. *Ospite*: nessuna password,
   casa temporanea cancellata all'uscita. Niente account root con cui entrare.
3. **Gruppi.** `admins` (0), `users` (1), più gruppi liberi per condividere cartelle.
4. **Identità dei processi.** Ogni processo porta `uid` + insieme di `caps`; il kernel controlla
   `acl::allowed` a ogni apertura di file. I `caps` possono solo restringersi.
5. **Cifratura per utente.** Ogni casa è un dataset Kintsugi cifrato (`Users/<nome>`), chiave
   avvolta con Argon2id dalla password (`Pool::load_key`). Login = sblocco della casa; uscita =
   `unload_key`. Cambio password = `change_key` (i dati non si riscrivono). Recupero (deciso da Ivan,
   09/12/2026): **chiave di recupero** mostrata alla creazione dell'utente, che avvolge la stessa
   chiave della casa. L'amministratore non può aprire la casa di un altro.
6. **Sessione.** Blocco automatico dopo inattività, cambio utente rapido senza chiudere le app,
   attesa crescente per utente (già fatta), registro degli accessi e delle conferme admin.
7. **Più avanti.** Chiave di sicurezza FIDO2 / codice TOTP come secondo fattore, PIN locale.

## Passi
1. ✅ Argon2id per tutte le password, migrazione automatica.
2. Crate `accounts` + salvataggio in `/Library/Accounts`; il primo avvio crea l'amministratore lì.
3. Casa cifrata per utente legata al login, con chiave di recupero.
4. Conferma amministratore a tempo.
5. `uid` sui processi e controllo nel kernel (dopo ring 3).
