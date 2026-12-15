//! Modello dati della rubrica, comune a telefono, Contatti e scrivania. Nessuna
//! sincronizzazione reale. Capacità fissa, come le altre strutture del monolite.
use alloc::string::{String, ToString};
use alloc::vec::Vec;

/// Contatti massimi in rubrica.
pub const MAX_CONTACTS: usize = 128;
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
}
