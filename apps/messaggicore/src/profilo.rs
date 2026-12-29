//! Profilo: il nome con cui mi vede chi scrive con me (quello dell'utente, o `/profilo Nome`;
//! `/profilo -` non lo dice) e quello che gli altri dicono di sé. Sul filo, cifrato: `␇n␈nome`.
//! Un nome detto da altri si mostra con la tilde: non prende la foto di un contatto finché non
//! lo si conferma con `/nome`. Insieme viaggia il mio invito (`␈trama:…`), così chi ripristina una
//! copia sa come ricominciare a scrivere.
use super::*;

pub const NTAG: &str = "\u{7}n\u{8}";

fn pulito(n: &str) -> String {
    n.chars().filter(|c| !c.is_control() && *c != '~').take(40).collect::<String>().trim().into()
}

/// Un nome che non ho scelto io.
fn automatico(n: &str) -> bool {
    n == "Persona nuova" || n.starts_with('~') || n.strip_prefix("Trama ").is_some_and(|h| h.len() == 8 && h.bytes().all(|b| b.is_ascii_hexdigit()))
}

impl Messaggi {
    pub fn my_name(&self) -> String {
        match self.profile.as_deref() {
            Some("-") => String::new(),
            p => pulito(p.unwrap_or(&self.account)),
        }
    }

    pub(crate) fn set_profile(&mut self, n: &str) {
        self.profile = Some(if n == "-" { "-".into() } else { pulito(n) }).filter(|p| !p.is_empty());
        self.told.clear();
        let n = self.my_name();
        self.note = if n.is_empty() { "Il tuo nome non viene mandato".into() } else { format!("Ti vedranno come {n}") };
    }

    /// Dice il mio nome (e il mio invito) a `to`, una volta per avvio.
    pub(crate) fn tell_name(&mut self, to: &str) {
        let (n, inv) = (self.my_name(), self.invite().unwrap_or_default());
        if !self.told.iter().any(|t| t == to) && self.push_wire(to, &format!("{NTAG}{n}\u{8}{inv}")) {
            self.told.push(to.into());
        }
    }

    pub(crate) fn learn_name(&mut self, addr: &str, rest: &str) {
        let (n, inv) = rest.split_once('\u{8}').unwrap_or((rest, ""));
        // L'invito vale solo se è proprio di chi scrive.
        if let Some(b) = cifra::Cassaforte::parse_invite(inv).filter(|b| cifra::hex(&b.id.address()) == addr) {
            if let Some(v) = self.vault.as_mut() {
                v.know(b);
            }
        }
        let n = pulito(n);
        if n.is_empty() {
            return;
        }
        self.names.retain(|a| a.0 != addr);
        // Il limite evita che sconosciuti riempiano il salvataggio.
        if self.names.len() >= 200 {
            self.names.remove(0);
        }
        self.names.push((addr.into(), n));
        self.apply_name(addr);
    }

    /// Il nome detto da lui, con la tilde; se manca, l'inizio dell'indirizzo.
    pub(crate) fn name_of(&self, addr: &str) -> String {
        match self.names.iter().find(|a| a.0 == addr) {
            Some(a) => format!("~{}", a.1),
            None => format!("Trama {}", &addr[..8.min(addr.len())]),
        }
    }

    pub(crate) fn apply_name(&mut self, addr: &str) {
        let name = self.name_of(addr);
        if !name.starts_with('~') {
            return;
        }
        for c in self.chats.iter_mut().filter(|c| c.chan == Chan::Trama && c.peer == addr && automatico(&c.name)) {
            c.name = name.clone();
        }
        self.refresh();
    }

    /// I nomi della rubrica alle conversazioni SMS che hanno ancora solo il numero.
    pub fn from_book(&mut self, find: impl Fn(&str) -> Option<String>) -> bool {
        let mut changed = false;
        for c in self.chats.iter_mut().filter(|c| c.chan == Chan::Sms && c.name == c.peer) {
            if let Some(n) = find(&c.peer) {
                (c.name, changed) = (n, true);
            }
        }
        if changed {
            self.refresh();
        }
        changed
    }
}

/// Comandi della copia: la passphrase la consuma chi ospita il cuore (che ha disco e caso).
impl Messaggi {
    /// Il testo di una copia: chiavi senza sessioni, conversazioni, impostazioni.
    pub fn copy_text(&self) -> String {
        let mut o = self.vault.as_ref().map(|v| v.copy()).unwrap_or_default();
        for l in self.save_chats().lines() {
            // La mia catena nei gruppi grandi non si copia: se ne fa una nuova.
            match l.split('\t').collect::<Vec<_>>()[..] {
                ["B", id, secret, since, _, chains] => o += &format!("B\t{id}\t{secret}\t{since}\t-\t{chains}\n"),
                _ => o += &format!("{l}\n"),
            }
        }
        o
    }

    /// Rimette una copia al posto di quello che c'è; `now_s` è l'ora (diversa a ogni ripristino).
    pub fn restore(&mut self, text: &str, now_s: u64) {
        self.load(text);
        if let Some(v) = self.vault.as_mut() {
            v.skip(now_s);
        }
        self.told.clear();
        (self.sel, self.picked, self.page) = (None, None, false);
        let groups: Vec<String> = self.big.iter().map(|b| b.id.clone()).collect();
        for g in groups {
            self.share_chain(&g);
        }
        self.refresh();
    }
}
