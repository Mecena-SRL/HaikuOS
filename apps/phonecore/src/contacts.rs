//! Modello dati della rubrica, comune a telefono, Contatti e scrivania. Nessuna
//! sincronizzazione reale. Capacità fissa, come le altre strutture del monolite.
use alloc::string::{String, ToString};
use alloc::vec::Vec;

/// Contatti massimi in rubrica.
pub const MAX_CONTACTS: usize = 2000;
/// Numeri o indirizzi per contatto.
pub const MAX_FIELDS: usize = 4;
/// Lunghezza massima del nome (byte).
pub const MAX_NAME_BYTES: usize = 64;

/// Testo libero di un campo (azienda, indirizzo, sito) e delle note, in byte.
pub const MAX_TEXT_BYTES: usize = 255;
pub const MAX_NOTE_BYTES: usize = 1024;

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Contact {
    pub id: u32,
    pub name: String,
    pub phones: Vec<String>,
    pub emails: Vec<String>,
    /// Azienda o ruolo, indirizzo su una riga, sito, note.
    pub org: String,
    pub addr: String,
    pub web: String,
    pub note: String,
    /// Compleanno `aaaammgg` (anno 0 = senza anno, 0 = nessuno).
    pub bday: u32,
    pub fav: bool,
    /// Gruppi (Famiglia, Lavoro…): fino a `MAX_FIELDS`, 24 byte l'uno.
    pub groups: Vec<String>,
    /// Il cognome come l'ha scritto il biglietto (vuoto = l'ultima parola del nome).
    pub family: String,
    /// Etichetta di un numero o di un indirizzo: (valore, `TIPI`).
    pub kinds: Vec<(String, u8)>,
    /// Righe del biglietto che qui non si mostrano (UID, soprannome, altri indirizzi…): tornano com'erano.
    pub rest: Vec<String>,
}

/// Etichette: 0 nessuna.
pub const TIPI: [&str; 4] = ["", "Cellulare", "Casa", "Lavoro"];

impl Contact {
    pub fn kind(&self, v: &str) -> u8 {
        self.kinds.iter().find(|k| k.0 == v).map_or(0, |k| k.1)
    }

    /// Cognome e nome.
    pub fn split(&self) -> (&str, &str) {
        let n = self.name.trim();
        if !self.family.is_empty() {
            if let Some(nome) = n.strip_suffix(self.family.as_str()) {
                return (&self.family, nome.trim());
            }
        }
        n.rsplit_once(' ').map_or((n, ""), |(a, b)| (b, a.trim()))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ContactError {
    /// Rubrica piena.
    Full,
    /// Nome vuoto o troppo lungo.
    BadName,
    /// Troppi numeri o indirizzi.
    TooManyFields,
    /// Telefono non valido (solo cifre, `+` iniziale ammesso, 3-20 caratteri).
    BadPhone,
    /// Indirizzo mail non valido.
    BadEmail,
    /// Contatto inesistente.
    NotFound,
}

fn valid_phone(p: &str) -> bool {
    let body = p.strip_prefix('+').unwrap_or(p);
    let len = p.chars().count();
    (3..=20).contains(&len) && !body.is_empty() && body.chars().all(|c| c.is_ascii_digit())
}

fn valid_email(e: &str) -> bool {
    valid_address(e)
}

/// Controllo minimo: una sola `@`, parte locale e dominio non vuoti, dominio con `.`.
pub fn valid_address(addr: &str) -> bool {
    let mut parts = addr.split('@');
    match (parts.next(), parts.next(), parts.next()) {
        (Some(local), Some(domain), None) => {
            !local.is_empty() && !domain.is_empty() && domain.contains('.') && !domain.starts_with('.') && !domain.ends_with('.')
        }
        _ => false,
    }
}

#[derive(Debug, Default)]
pub struct Book {
    contacts: Vec<Contact>,
    next_id: u32,
}

impl Book {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn len(&self) -> usize {
        self.contacts.len()
    }

    pub fn is_empty(&self) -> bool {
        self.contacts.is_empty()
    }

    fn check(name: &str, phones: &[String], emails: &[String]) -> Result<(), ContactError> {
        if name.trim().is_empty() || name.len() > MAX_NAME_BYTES {
            return Err(ContactError::BadName);
        }
        if phones.len() > MAX_FIELDS || emails.len() > MAX_FIELDS {
            return Err(ContactError::TooManyFields);
        }
        if phones.iter().any(|p| !valid_phone(p)) {
            return Err(ContactError::BadPhone);
        }
        if emails.iter().any(|e| !valid_email(e)) {
            return Err(ContactError::BadEmail);
        }
        Ok(())
    }

    pub fn add(&mut self, name: &str, phones: &[&str], emails: &[&str]) -> Result<u32, ContactError> {
        let v = |l: &[&str]| l.iter().map(|s| s.to_string()).collect();
        self.put(Contact { name: name.to_string(), phones: v(phones), emails: v(emails), ..Contact::default() })
    }

    /// Mette un contatto intero con gli stessi controlli di `add`: `id` 0 è nuovo, un `id` che
    /// c'è lo sostituisce, uno che non c'è più (Annulla dopo Elimina) torna col suo numero.
    /// I testi liberi troppo lunghi si tagliano.
    pub fn put(&mut self, mut c: Contact) -> Result<u32, ContactError> {
        Self::check(&c.name, &c.phones, &c.emails)?;
        c.groups.retain(|g| !g.is_empty() && g.len() <= 24);
        c.groups.truncate(MAX_FIELDS);
        for (s, n) in [(&mut c.org, MAX_TEXT_BYTES), (&mut c.addr, MAX_TEXT_BYTES), (&mut c.web, MAX_TEXT_BYTES), (&mut c.note, MAX_NOTE_BYTES)] {
            let mut n = n.min(s.len());
            while !s.is_char_boundary(n) {
                n -= 1;
            }
            s.truncate(n);
        }
        if let Some(x) = self.contacts.iter_mut().find(|x| c.id != 0 && x.id == c.id) {
            *x = c;
            return Ok(x.id);
        }
        if self.contacts.len() >= MAX_CONTACTS {
            return Err(ContactError::Full);
        }
        if c.id == 0 {
            self.next_id += 1;
            c.id = self.next_id;
        }
        let id = c.id;
        self.next_id = self.next_id.max(id);
        self.contacts.push(c);
        Ok(id)
    }

    pub fn get(&self, id: u32) -> Option<&Contact> {
        self.contacts.iter().find(|c| c.id == id)
    }

    /// Sostituisce nome, numeri e indirizzi di un contatto, con gli stessi controlli di `add`.
    pub fn update(&mut self, id: u32, name: &str, phones: &[&str], emails: &[&str]) -> Result<(), ContactError> {
        let mut c = self.get(id).ok_or(ContactError::NotFound)?.clone();
        let v = |l: &[&str]| l.iter().map(|s| s.to_string()).collect();
        (c.name, c.phones, c.emails) = (name.to_string(), v(phones), v(emails));
        self.put(c).map(|_| ())
    }

    /// Tutti i contatti, nell'ordine in cui sono entrati.
    pub fn all(&self) -> &[Contact] {
        &self.contacts
    }

    pub fn remove(&mut self, id: u32) -> Result<Contact, ContactError> {
        let pos = self.contacts.iter().position(|c| c.id == id).ok_or(ContactError::NotFound)?;
        Ok(self.contacts.remove(pos))
    }

    /// Ricerca per prefisso del nome, senza distinzione di maiuscole. Ordinata per nome.
    pub fn search(&self, prefix: &str) -> Vec<&Contact> {
        let p = prefix.to_lowercase();
        let mut v: Vec<&Contact> = self
            .contacts
            .iter()
            .filter(|c| c.name.to_lowercase().starts_with(&p))
            .collect();
        v.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
        v
    }

    /// Chi ha questo numero o indirizzo (per chiamate e mail in arrivo).
    pub fn find_by_address(&self, addr: &str) -> Option<&Contact> {
        self.contacts
            .iter()
            .find(|c| c.phones.iter().any(|p| p == addr) || c.emails.iter().any(|e| e == addr))
    }

    /// Coppie che sembrano la stessa persona: hanno un numero uguale (le ultime 9 cifre).
    pub fn dups(&self) -> Vec<(u32, u32)> {
        let key = |p: &String| {
            let d: String = p.chars().filter(char::is_ascii_digit).collect();
            d[d.len().saturating_sub(9)..].to_string()
        };
        let mut v = Vec::new();
        for (i, a) in self.contacts.iter().enumerate() {
            for b in &self.contacts[i + 1..] {
                if a.phones.iter().any(|p| b.phones.iter().any(|q| key(p) == key(q))) {
                    v.push((a.id, b.id));
                }
            }
        }
        v
    }

    /// Unisce `other` in `keep` senza perdere nulla: numeri, email e gruppi si sommano, i campi
    /// vuoti si riempiono, le note si accodano. Torna `keep` e `other` com'erano (per Annulla).
    pub fn merge(&mut self, keep: u32, other: u32) -> Result<(Contact, Contact), ContactError> {
        let (a, b) = (self.get(keep).ok_or(ContactError::NotFound)?.clone(), self.get(other).ok_or(ContactError::NotFound)?.clone());
        let mut m = a.clone();
        let add = |to: &mut Vec<String>, from: &Vec<String>| {
            for x in from {
                if !to.contains(x) && to.len() < MAX_FIELDS {
                    to.push(x.clone());
                }
            }
        };
        (add(&mut m.phones, &b.phones), add(&mut m.emails, &b.emails), add(&mut m.groups, &b.groups));
        m.kinds.extend(b.kinds.iter().filter(|k| a.kind(&k.0) == 0).cloned());
        m.rest.extend(b.rest.iter().filter(|r| !a.rest.contains(r) && !r.starts_with("UID")).cloned());
        for (x, y) in [(&mut m.org, &b.org), (&mut m.addr, &b.addr), (&mut m.web, &b.web)] {
            if x.is_empty() {
                *x = y.clone();
            }
        }
        if m.bday == 0 {
            m.bday = b.bday;
        }
        if !b.note.is_empty() && !m.note.contains(&b.note) {
            m.note = if m.note.is_empty() { b.note.clone() } else { alloc::format!("{}\n{}", m.note, b.note) };
        }
        m.fav |= b.fav;
        self.remove(other)?;
        self.put(m)?;
        Ok((a, b))
    }
}
