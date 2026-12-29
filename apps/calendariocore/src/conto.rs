//! Il modulo «Collega un account»: indirizzo, password (per le app), server.
use super::*;

pub const LABELS: [&str; 3] = ["Indirizzo", "Password", "Server"];

#[derive(Default)]
pub struct Form {
    pub v: [String; 3],
    pub at: usize,
    /// Invece dell'account, il nome di un calendario (`Some(None)` = nuovo).
    pub(crate) nome: Option<Option<usize>>,
    /// Il server l'ha scritto la persona (se no segue l'indirizzo).
    pub(crate) own: bool,
}

impl Cal {
    pub(crate) fn form_save(&mut self) {
        let Some(f) = self.form.take() else { return };
        if let Some(k) = f.nome {
            if !self.save_name(k, f.v[0].trim()) {
                self.form = Some(f);
            }
            return;
        }
        let [a, pw, url] = f.v.clone().map(|s| String::from(s.trim()));
        let why = if !a.contains('@') {
            "Scrivi il tuo indirizzo"
        } else if url.is_empty() {
            "Google e Outlook non si collegano ancora: scrivi un altro server"
        } else if !url.starts_with("https://") {
            "Il server deve cominciare con https://"
        } else {
            ""
        };
        if !why.is_empty() {
            (self.note, self.form) = (why.into(), Some(f));
            return;
        }
        self.sync.servers.retain(|s| s.0 != a);
        self.sync.servers.push((a.clone(), url));
        self.sync.new_account = Some((a, pw));
        self.sync.state = "Mi collego…".into();
        self.dirty = true;
    }

    pub(crate) fn form_key(&mut self, b: u32, ch: Option<char>, ctrl: bool, shift: bool) -> bool {
        let Some(f) = &mut self.form else { return false };
        if f.nome.is_some() && matches!(b, 9 | K_UP | K_DOWN) {
            return true;
        }
        match (b, ch) {
            (13, _) => self.form_save(),
            (27, _) => self.form = None,
            (9, _) => f.at = (f.at + if shift { 2 } else { 1 }) % 3,
            (K_UP, _) => f.at = (f.at + 2) % 3,
            (K_DOWN, _) => f.at = (f.at + 1) % 3,
            (8 | K_PAROLA | K_TUTTO, _) => {
                canc(&mut f.v[f.at], b);
                f.typed();
            }
            (_, Some(c)) if !ctrl => {
                f.v[f.at].push(c);
                f.typed();
            }
            _ => return false,
        }
        true
    }
}

impl Form {
    fn typed(&mut self) {
        self.own |= self.at == 2;
        if !self.own && self.nome.is_none() {
            self.v[2] = sync::server(&self.v[0]);
        }
    }
}
