//! Cuore dell'app Password (docs/password.md): cassetti a sinistra (Salute, Tutte, Siti, Passkey,
//! Codici, Wi-Fi, Carte, Note), lista per nome, scheda della voce con il codice a due fattori che
//! corre, modifica sul posto col generatore, Salute (deboli e riusate), import CSV/otpauth ed
//! export. Vedere o copiare una password chiede Conferma (scelta di Ivan, 20/12/2026). Dopo 5
//! minuti senza tasti si chiude. La cassaforte la cifra chi ospita il cuore (`haiku_password::vault`).
#![no_std]
extern crate alloc;

pub mod draw;
#[cfg(test)]
mod tests;

use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use kintsugi::argon2::Params;
use zeroize::Zeroize;
pub use haiku_password::vault::{Field, Item, Kind};
use haiku_password::{check, csv, gen, kdbx, totp::Totp, Drbg};
use haiku_testo::{canc, K_PAROLA, K_TUTTO};
pub use haiku_testo::{Metrics, Posti, K_ALT, K_CLICK, K_CTRL, K_DEL, K_DOWN, K_END, K_HOME, K_MENU, K_PGDN, K_PGUP, K_SHIFT, K_SYS, K_UP, SYS_CERCA, SYS_FONT, SYS_WHEEL};

/// Minuti senza tasti prima di chiudersi.
pub const LOCK_S: u64 = 5 * 60;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Drawer {
    Health,
    All,
    Sites,
    Passkeys,
    Codes,
    Wifi,
    Cards,
    Notes,
}

pub const DRAWERS: [(Drawer, &str); 8] = [
    (Drawer::Health, "Salute"),
    (Drawer::All, "Tutte"),
    (Drawer::Sites, "Siti"),
    (Drawer::Passkeys, "Passkey"),
    (Drawer::Codes, "Codici"),
    (Drawer::Wifi, "Wi-Fi"),
    (Drawer::Cards, "Carte"),
    (Drawer::Notes, "Note sicure"),
];

/// Campi del modulo per tipo di voce, con il nome a schermo.
pub fn form(k: Kind) -> &'static [(Field, &'static str)] {
    match k {
        Kind::Wifi => &[(Field::Title, "Rete"), (Field::Secret, "Password"), (Field::Notes, "Note")],
        Kind::Card => &[(Field::Title, "Nome"), (Field::User, "Titolare"), (Field::Secret, "Numero"), (Field::Notes, "Scadenza e note")],
        Kind::Note => &[(Field::Title, "Titolo"), (Field::Notes, "Testo")],
        Kind::Passkey => &[(Field::Title, "Nome"), (Field::Site, "Sito"), (Field::User, "Utente")],
        _ => &[(Field::Title, "Nome"), (Field::Site, "Sito"), (Field::User, "Utente"), (Field::Secret, "Password"), (Field::Totp, "Codice a due fattori"), (Field::Notes, "Note")],
    }
}

/// Minuscole senza accenti, per ordinare e cercare.
pub fn fold(s: &str) -> String {
    s.chars()
        .flat_map(char::to_lowercase)
        .map(|c| match c {
            'à' | 'á' | 'â' => 'a',
            'è' | 'é' | 'ê' => 'e',
            'ì' | 'í' => 'i',
            'ò' | 'ó' | 'ô' => 'o',
            'ù' | 'ú' => 'u',
            c => c,
        })
        .collect()
}

pub fn text(i: &Item, f: Field) -> &str {
    i.get(f).and_then(|v| core::str::from_utf8(v).ok()).unwrap_or("")
}

/// Nome a schermo: il titolo, o il sito, o il tipo.
pub fn name(i: &Item) -> &str {
    [text(i, Field::Title), text(i, Field::Site)].into_iter().find(|s| !s.is_empty()).unwrap_or(match i.kind {
        Kind::Wifi => "Rete senza nome",
        Kind::Card => "Carta",
        Kind::Note => "Nota",
        _ => "Senza nome",
    })
}

pub fn otp(i: &Item) -> Option<Totp> {
    Totp::parse(text(i, Field::Totp))
}

/// Problema della voce per la Salute: 0 nessuno, 1 debole, 2 riusata.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Trouble {
    None,
    Weak,
    Reused,
    /// Nell'elenco del dispositivo o trovata dal controllo in rete (se acceso).
    Leaked,
}

/// Modulo aperto: tipo, campi (con il testo), campo col fuoco, id (None = nuova).
pub struct Edit {
    pub kind: Kind,
    pub f: Vec<(Field, String)>,
    pub at: usize,
    pub id: Option<[u8; 16]>,
}

/// Domanda di Conferma prima di un gesto delicato.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Ask {
    Show,
    Copy,
    Delete,
    Share,
    Group,
    Export,
}

#[derive(Clone, Copy, PartialEq)]
enum Hit {
    Drawer(usize),
    Row(usize),
    Find,
    Field(usize),
    Show,
    CopyPw,
    CopyUser,
    CopyCode,
    Edit,
    Gen,
    Done,
    Cancel,
    Yes,
    No,
    Unlock,
    Nothing,
}

pub struct Portachiavi {
    pub items: Vec<Item>,
    pub m: Metrics,
    posti: Posti,
    /// Ora Unix in secondi (codici) e ultimo tasto (blocco).
    pub now: u64,
    last: u64,
    pub locked: bool,
    /// «Apri» premuto a cassaforte chiusa: chi ospita chiede la password, poi chiama `unlock`.
    pub wants_unlock: bool,
    pub drawer: Drawer,
    pub sel: Option<[u8; 16]>,
    pub view: Vec<usize>,
    pub find: String,
    pub finding: bool,
    /// Cerca la disegna il sistema nel titolo (`SYS_CERCA`): niente campo sopra la lista.
    pub cerca: bool,
    pub ed: Option<Edit>,
    pub ask: Option<Ask>,
    /// Domanda della password di un file KeePass: il file da importare (`None` = si esporta) e ciò
    /// che si sta scrivendo.
    pub kx: Option<(Option<Vec<u8>>, String)>,
    /// Password della voce scelta mostrata (fino al cambio di voce).
    pub shown: bool,
    /// Sugli schermi stretti la scheda al posto della lista.
    pub page: bool,
    /// Testo da mettere negli appunti, CSV da scrivere: li prende chi ospita il cuore.
    pub copy: Option<String>,
    pub export: Option<(&'static str, Vec<u8>)>,
    /// Voce da mandare con Messaggi (`vault::encode` di una voce, senza cronologia né gruppo).
    pub share: Option<Vec<u8>>,
    /// Voci trovate trapelate dal controllo in rete (lo fa la scrivania, se l'utente lo accende).
    pub leaked: Vec<[u8; 16]>,
    /// Voce da mettere in un cassetto condiviso con la conversazione che si sceglierà in Messaggi.
    pub group: Option<[u8; 16]>,
    pub note: String,
    rng: Drbg,
    undo: Option<Item>,
    dirty: bool,
    top: usize,
    hits: Vec<([i32; 4], Hit)>,
}

impl Portachiavi {
    pub fn new(seed: &[u8; 32]) -> Self {
        Portachiavi {
            items: Vec::new(),
            m: Metrics::default(),
            posti: Posti::lato(600),
            now: 0,
            last: 0,
            locked: false,
            wants_unlock: false,
            drawer: Drawer::All,
            sel: None,
            view: Vec::new(),
            find: String::new(),
            finding: false,
            cerca: false,
            ed: None,
            ask: None,
            kx: None,
            shown: false,
            page: false,
            copy: None,
            export: None,
            share: None,
            leaked: Vec::new(),
            group: None,
            note: String::new(),
            rng: Drbg::new(seed),
            undo: None,
            dirty: false,
            top: 0,
            hits: Vec::new(),
        }
    }

    pub fn narrow(&self) -> bool {
        self.m.w < 600
    }

    /// I cassetti: a fianco, o sopra la lista sul foglio stretto; non sopra una voce a tutta pagina.
    pub(crate) fn posti(&self) -> Posti {
        self.posti.se(!self.locked && !(self.narrow() && (self.ed.is_some() || self.page)))
    }

    /// Voci aperte dalla cassaforte.
    pub fn load(&mut self, items: Vec<Item>) {
        self.items = items;
        self.refresh();
    }

    /// L'ora: i codici cambiano, e dopo `LOCK_S` senza tasti si chiude. Vero se c'è da ridisegnare.
    pub fn set_now(&mut self, unix: u64) -> bool {
        let tick = unix != self.now;
        if self.last == 0 {
            self.last = unix;
        }
        self.now = unix;
        if !self.locked && unix.saturating_sub(self.last) >= LOCK_S {
            self.lock();
        }
        tick
    }

    pub fn lock(&mut self) {
        (self.locked, self.shown, self.ask, self.ed, self.finding) = (true, false, None, None, false);
        self.kx = None;
        self.find.clear();
        self.refresh();
    }

    pub fn unlock(&mut self) {
        (self.locked, self.wants_unlock, self.last) = (false, false, self.now);
    }

    fn live(&self) -> impl Iterator<Item = (usize, &Item)> {
        self.items.iter().enumerate().filter(|(_, i)| !matches!(i.kind, Kind::Gone | Kind::Group))
    }

    /// Trapelate, riusate e deboli (in quest'ordine: conta il problema più grave).
    pub fn troubles(&self) -> Vec<Trouble> {
        let mut t = alloc::vec![Trouble::None; self.items.len()];
        for g in check::reused(&self.items) {
            g.into_iter().for_each(|i| t[i] = Trouble::Reused);
        }
        for (i, it) in self.live().filter(|(_, i)| i.kind == Kind::Login) {
            if check::common(text(it, Field::Secret)) || self.leaked.contains(&it.id) {
                t[i] = Trouble::Leaked;
            } else if t[i] == Trouble::None && check::strength(text(it, Field::Secret)) < 3 && !text(it, Field::Secret).is_empty() {
                t[i] = Trouble::Weak;
            }
        }
        t
    }

    /// Per il controllo in rete: (voce, 5 caratteri da chiedere, resto dell'impronta da cercare).
    pub fn leak_checks(&self) -> Vec<([u8; 16], String, String)> {
        self.live().filter(|(_, i)| i.kind == Kind::Login && !text(i, Field::Secret).is_empty()).map(|(_, i)| {
            let (p, s) = check::leak_query(text(i, Field::Secret));
            (i.id, p, s)
        }).collect()
    }

    /// Salute 0..100: quota di password forti e uniche (100 se non ce ne sono).
    pub fn health(&self) -> (u32, usize) {
        let n = self.live().filter(|(_, i)| i.kind == Kind::Login && !text(i, Field::Secret).is_empty()).count();
        let bad = self.troubles().iter().filter(|t| **t != Trouble::None).count();
        (if n == 0 { 100 } else { ((n - bad) * 100 / n) as u32 }, bad)
    }

    fn fits(&self, d: Drawer, i: &Item) -> bool {
        match d {
            Drawer::Health | Drawer::All => true,
            Drawer::Sites => i.kind == Kind::Login,
            Drawer::Passkeys => i.kind == Kind::Passkey,
            Drawer::Codes => i.get(Field::Totp).is_some(),
            Drawer::Wifi => i.kind == Kind::Wifi,
            Drawer::Cards => i.kind == Kind::Card,
            Drawer::Notes => i.kind == Kind::Note,
        }
    }

    pub fn count(&self, d: Drawer) -> usize {
        if d == Drawer::Health {
            return self.health().1;
        }
        self.live().filter(|(_, i)| self.fits(d, i)).count()
    }

    /// Lista a schermo: il cassetto, poi Cerca (nome, sito, utente), per nome.
    pub fn refresh(&mut self) {
        let f = fold(self.find.trim());
        let tr = self.troubles();
        let mut v: Vec<usize> = self
            .live()
            .filter(|(n, i)| self.fits(self.drawer, i) && (self.drawer != Drawer::Health || tr[*n] != Trouble::None))
            .filter(|(_, i)| f.is_empty() || [Field::Title, Field::Site, Field::User].iter().any(|k| fold(text(i, *k)).contains(&f)))
            .map(|(n, _)| n)
            .collect();
        v.sort_by_cached_key(|n| fold(name(&self.items[*n])));
        self.view = v;
        if self.sel.is_none_or(|s| !self.view.iter().any(|n| self.items[*n].id == s)) {
            self.sel = self.view.first().map(|n| self.items[*n].id);
            self.shown = false;
        }
    }

    pub fn cur(&self) -> Option<&Item> {
        self.sel.and_then(|s| self.items.iter().find(|i| i.id == s && !matches!(i.kind, Kind::Gone | Kind::Group)))
    }

    fn cur_mut(&mut self) -> Option<&mut Item> {
        let s = self.sel?;
        self.items.iter_mut().find(|i| i.id == s)
    }

    fn pos(&self) -> Option<usize> {
        self.view.iter().position(|n| Some(self.items[*n].id) == self.sel)
    }

    fn step(&mut self, d: i32) {
        if self.view.is_empty() {
            return;
        }
        let p = self.pos().map_or(0, |p| (p as i32 + d).clamp(0, self.view.len() as i32 - 1) as usize);
        self.sel = Some(self.items[self.view[p]].id);
        self.shown = false;
    }

    fn set_drawer(&mut self, d: Drawer) {
        (self.drawer, self.top, self.page) = (d, 0, false);
        self.refresh();
    }

    /// Nuova voce del tipo del cassetto; le password nascono già forti.
    pub fn new_item(&mut self) {
        let kind = match self.drawer {
            Drawer::Wifi => Kind::Wifi,
            Drawer::Cards => Kind::Card,
            Drawer::Notes => Kind::Note,
            _ => Kind::Login,
        };
        let mut f: Vec<(Field, String)> = form(kind).iter().map(|(k, _)| (*k, String::new())).collect();
        if matches!(kind, Kind::Login | Kind::Wifi) {
            let pw = self.generate();
            f.iter_mut().filter(|x| x.0 == Field::Secret).for_each(|x| x.1 = pw.clone());
        }
        self.ed = Some(Edit { kind, f, at: 0, id: None });
    }

    pub fn generate(&mut self) -> String {
        let mut r = |b: &mut [u8]| self.rng.fill(b);
        gen::strong(&mut r)
    }

    fn edit(&mut self) {
        let Some(it) = self.cur() else { return };
        let kind = it.kind;
        let f = form(kind).iter().map(|(k, _)| (*k, text(it, *k).to_string())).collect();
        self.ed = Some(Edit { kind, f, at: 0, id: Some(it.id) });
    }

    /// Salva il modulo. Un segreto a due fattori scritto a mano (base32) diventa un `otpauth://`.
    fn done(&mut self) {
        let Some(ed) = self.ed.take() else { return };
        let now = self.now * 1000;
        let mut fields: Vec<(Field, String)> = ed.f.into_iter().map(|(k, v)| (k, v.trim().to_string())).collect();
        for (k, v) in fields.iter_mut() {
            if *k == Field::Site {
                *v = csv::host(v).to_string();
            }
            if *k == Field::Totp && !v.is_empty() && !v.starts_with("otpauth") {
                match haiku_password::totp::base32(v).filter(|s| s.len() >= 10) {
                    Some(s) => *v = Totp::new(s).to_uri(),
                    None => {
                        self.note = "Il codice a due fattori non si legge: incolla l'indirizzo otpauth:// o la chiave".into();
                        v.clear();
                    }
                }
            }
        }
        let id = match ed.id {
            Some(id) => id,
            None => {
                let mut id = [0u8; 16];
                self.rng.fill(&mut id);
                self.items.push(Item { kind: ed.kind, id, when: now, fields: Vec::new() });
                id
            }
        };
        self.sel = Some(id);
        if let Some(it) = self.cur_mut() {
            for (k, v) in fields {
                if v.is_empty() {
                    it.fields.retain(|(f, _)| *f != k);
                } else if it.get(k) != Some(v.as_bytes()) {
                    it.set(k, v.as_bytes(), now);
                }
            }
            it.when = now;
        }
        self.dirty = true;
        self.refresh();
    }

    fn delete(&mut self) {
        let Some(it) = self.cur().cloned() else { return };
        let (id, now) = (it.id, self.now * 1000);
        self.note = format!("«{}» eliminata · Ctrl+Z la rimette", name(&it));
        self.undo = Some(it);
        haiku_password::vault::remove(&mut self.items, &id, now);
        self.dirty = true;
        self.refresh();
    }

    fn restore(&mut self) {
        if let Some(mut it) = self.undo.take() {
            it.when = self.now * 1000 + 1;
            let id = it.id;
            if let Some(slot) = self.items.iter_mut().find(|i| i.id == id) {
                *slot = it;
            }
            self.sel = Some(id);
            self.dirty = true;
            self.refresh();
        }
    }

    /// Un file `.kdbx` dato con Apri con: chiede la sua password.
    pub fn open_kdbx(&mut self, file: Vec<u8>) {
        if !self.locked {
            (self.kx, self.ed, self.ask) = (Some((Some(file), String::new())), None, None);
        }
    }

    /// Invio nella domanda del file KeePass.
    fn kx_done(&mut self) {
        let Some((file, mut pw)) = self.kx.take() else { return };
        let now = self.now * 1000;
        let mut r = |b: &mut [u8]| self.rng.fill(b);
        match file {
            Some(f) => match kdbx::open(&f, &pw, now, &mut r) {
                Ok(new) => self.add(new, 0),
                Err(kdbx::Error::Open) => {
                    self.note = "Password del file sbagliata".into();
                    self.kx = Some((Some(f), String::new()));
                }
                Err(kdbx::Error::Heavy) => self.note = "Il file chiede troppa memoria: in KeePass abbassala a 64 MB".into(),
                Err(kdbx::Error::Format) => self.note = "File non letto: in KeePass salvalo come KDBX 4".into(),
            },
            None if pw.chars().count() < 8 => {
                self.note = "Almeno 8 caratteri per la password del file".into();
                self.kx = Some((None, pw));
                return;
            }
            None => {
                self.export = Some(("Password.kdbx", kdbx::save(&self.items, &pw, Params::DEFAULT, &mut r)));
                self.note = "Esportate cifrate in Documenti/Password.kdbx".into();
            }
        }
        pw.zeroize();
    }

    /// Voci arrivate da un file (più `joined` codici già uniti a voci che c'erano).
    fn add(&mut self, new: Vec<Item>, joined: usize) {
        let found = new.len() + joined;
        let n = csv::add_new(&mut self.items, new) + joined;
        self.note = match (found, n) {
            (0, _) => "Nel file non ci sono password né codici".into(),
            (_, 0) => "Le voci del file c'erano già".into(),
            (f, n) if f == n => format!("Importate {n} voci"),
            (f, n) => format!("Importate {n} voci (già presenti: {})", f - n),
        };
        self.dirty |= n > 0;
        self.refresh();
    }

    /// Conferma data: fa il gesto chiesto.
    fn yes(&mut self) {
        match self.ask.take() {
            Some(Ask::Show) => self.shown = true,
            Some(Ask::Copy) => {
                if let Some(it) = self.cur() {
                    self.copy = Some(text(it, Field::Secret).into());
                    self.note = "Password copiata: gli appunti si svuotano tra 90 secondi".into();
                }
            }
            Some(Ask::Delete) => self.delete(),
            Some(Ask::Share) => {
                if let Some(it) = self.cur() {
                    let mut c = it.clone();
                    c.fields.retain(|f| !matches!(f.0, Field::Old | Field::Group));
                    self.share = Some(haiku_password::vault::encode(&[c]));
                    self.note = "Scegli in Messaggi la conversazione Trama: la voce parte cifrata lì".into();
                }
            }
            Some(Ask::Group) => {
                self.group = self.cur().map(|i| i.id);
                self.note = "Scegli in Messaggi la conversazione Trama: la voce resterà aggiornata per tutti".into();
            }
            Some(Ask::Export) => {
                self.export = Some(("Password.csv", csv::export(&self.items).into_bytes()));
                self.note = "Esportate in Documenti/Password.csv: il file è in chiaro, cancellalo dopo l'uso".into();
            }
            None => {}
        }
    }

    fn copy_field(&mut self, f: Field) {
        let Some(it) = self.cur() else { return };
        let s = if f == Field::Totp { otp(it).map(|t| t.code(self.now).0) } else { Some(text(it, f).into()) };
        if let Some(s) = s.filter(|s| !s.is_empty()) {
            self.copy = Some(s);
            self.note = if f == Field::Totp { "Codice copiato".into() } else { "Copiato".into() };
        }
    }

    /// Un CSV (Chrome, Firefox, Apple, Bitwarden, 1Password, KeePassXC) o un testo con `otpauth://`.
    pub fn import(&mut self, s: &str) {
        let now = self.now * 1000;
        let mut r = |b: &mut [u8]| self.rng.fill(b);
        let mut new = csv::import(s, now, &mut r);
        if new.iter().all(|i| i.kind == Kind::Note) {
            new.clear();
        }
        let mut joined = 0;
        for t in haiku_password::totp::scan(s) {
            // Un codice per un sito che c'è già va dentro quella voce (come fa Apple).
            let who = fold(if t.issuer.is_empty() { &t.label } else { &t.issuer }).replace(' ', "");
            let same = |i: &Item| {
                i.kind == Kind::Login && i.get(Field::Totp).is_none() && !who.is_empty() && (fold(name(i)).replace(' ', "") == who || fold(text(i, Field::Site)).contains(&who))
            };
            if let Some(i) = self.items.iter_mut().find(|i| same(i)) {
                i.set(Field::Totp, t.to_uri().as_bytes(), now);
                joined += 1;
                continue;
            }
            let mut id = [0u8; 16];
            r(&mut id);
            let title = if t.issuer.is_empty() { t.label.clone() } else { t.issuer.clone() };
            let mut fields = alloc::vec![(Field::Title, title.into_bytes()), (Field::Totp, t.to_uri().into_bytes())];
            if !t.label.is_empty() {
                fields.push((Field::User, t.label.clone().into_bytes()));
            }
            new.push(Item { kind: Kind::Login, id, when: now, fields });
        }
        self.add(new, joined);
    }

    pub fn wheel(&mut self, d: i32) {
        self.top = (self.top as i32 - d).clamp(0, self.view.len().saturating_sub(1) as i32) as usize;
    }

    fn click(&mut self, x: i32, y: i32) {
        let h = self.hits.iter().rev().find(|(r, _)| x >= r[0] && y >= r[1] && x < r[0] + r[2] && y < r[1] + r[3]).map_or(Hit::Nothing, |h| h.1);
        self.finding = h == Hit::Find;
        match h {
            Hit::Drawer(i) => {
                self.set_drawer(DRAWERS[i].0);
                self.posti.scelto();
            }
            Hit::Row(i) => {
                if let Some(n) = self.view.get(i) {
                    (self.sel, self.page, self.shown) = (Some(self.items[*n].id), true, false);
                }
            }
            Hit::Field(k) => {
                if let Some(ed) = &mut self.ed {
                    ed.at = k;
                }
            }
            Hit::Show if self.shown => self.shown = false,
            Hit::Show => self.ask = Some(Ask::Show),
            Hit::CopyPw => self.ask = Some(Ask::Copy),
            Hit::CopyUser => self.copy_field(Field::User),
            Hit::CopyCode => self.copy_field(Field::Totp),
            Hit::Edit => self.edit(),
            Hit::Gen => self.regen(),
            Hit::Done => self.done(),
            Hit::Cancel => self.ed = None,
            Hit::Yes if self.kx.is_some() => self.kx_done(),
            Hit::Yes => self.yes(),
            Hit::No => (self.ask, self.kx) = (None, None),
            Hit::Unlock => self.wants_unlock = true,
            Hit::Find | Hit::Nothing => {}
        }
    }

    /// Nel modulo: una password nuova nel campo Password.
    fn regen(&mut self) {
        let pw = self.generate();
        if let Some(ed) = &mut self.ed {
            if let Some(i) = ed.f.iter().position(|x| x.0 == Field::Secret) {
                (ed.f[i].1, ed.at) = (pw, i);
            }
        }
    }

    /// Un messaggio dalla scrivania: `None` se non lo usa, `Some(true)` se le voci sono cambiate.
    pub fn key(&mut self, k: u32) -> Option<bool> {
        self.posti = self.posti();
        if (self.ask.is_none() || k & K_SYS != 0) && self.posti.key(k, &self.m) {
            return Some(false);
        }
        let used = if k & K_SYS != 0 {
            if k & SYS_CERCA != 0 {
                // La casella del titolo prende i tasti (bit 0) o li lascia.
                (self.cerca, self.finding) = (true, k & 1 != 0);
            } else if k & SYS_WHEEL != 0 {
                self.wheel(k as u8 as i8 as i32);
            } else {
                self.m.misura(k);
            }
            true
        } else {
            self.last = self.now;
            self.note.clear();
            if k & K_MENU != 0 {
                return self.menu(k as u16);
            }
            if k & K_CLICK != 0 {
                self.click((k >> 12 & 0xFFF) as i32, (k & 0xFFF) as i32);
                true
            } else {
                self.press(k)
            }
        };
        used.then(|| core::mem::take(&mut self.dirty))
    }

    fn press(&mut self, k: u32) -> bool {
        let (ctrl, alt, shift) = (k & K_CTRL != 0, k & K_ALT != 0, k & K_SHIFT != 0);
        let b = k & !(K_CTRL | K_ALT | K_SHIFT);
        let ch = char::from_u32(b).filter(|c| b < K_UP && !c.is_control());
        if self.locked {
            self.wants_unlock = b == 13;
            return b == 13;
        }
        if self.ask.is_some() {
            match b {
                13 => self.yes(),
                27 | 8 => self.ask = None,
                _ => return false,
            }
            return true;
        }
        if let Some((_, pw)) = &mut self.kx {
            match (b, ch) {
                (13, _) => self.kx_done(),
                (27, _) => self.kx = None,
                (8 | K_PAROLA | K_TUTTO, _) => canc(pw, b),
                (_, Some(c)) if !ctrl && pw.len() < 200 => pw.push(c),
                _ => return false,
            }
            return true;
        }
        if self.ed.is_some() {
            return self.edit_key(b, ch, ctrl, shift);
        }
        // Invio porta ai risultati: la ricerca lascia i tasti alla lista.
        self.finding &= b != 13;
        match (b, ch.map(|c| c.to_ascii_lowercase())) {
            (_, Some(c @ '1'..='8')) if alt => self.set_drawer(DRAWERS[c as usize - '1' as usize].0),
            (_, Some('n')) if ctrl => self.new_item(),
            (_, Some('f')) if ctrl => self.finding = true,
            (_, Some('e')) if ctrl => self.edit(),
            (_, Some('c')) if ctrl && shift => self.copy_field(Field::Totp),
            (_, Some('c')) if ctrl => self.ask = self.cur().map(|_| Ask::Copy),
            (_, Some('b')) if ctrl => self.copy_field(Field::User),
            (_, Some('m')) if ctrl => self.ask = self.cur().map(|_| Ask::Show),
            (_, Some('z')) if ctrl => self.restore(),
            (_, Some('l')) if ctrl => self.lock(),
            _ if ctrl || alt => return false,
            (_, Some(_)) => {
                self.finding = true;
                self.find.extend(ch);
                self.refresh();
            }
            (8 | K_PAROLA | K_TUTTO, _) if !self.find.is_empty() => {
                canc(&mut self.find, b);
                self.refresh();
            }
            (27, _) if self.finding || !self.find.is_empty() => {
                self.finding = false;
                self.find.clear();
                self.refresh();
            }
            (27 | 8, _) if self.page => self.page = false,
            (K_UP, _) => self.step(-1),
            (K_DOWN, _) => self.step(1),
            (K_PGUP, _) => self.step(-8),
            (K_PGDN, _) => self.step(8),
            (K_HOME, _) => self.step(-100_000),
            (K_END, _) => self.step(100_000),
            (9, _) => {
                let i = DRAWERS.iter().position(|d| d.0 == self.drawer).unwrap_or(0);
                self.set_drawer(DRAWERS[(i + if shift { 7 } else { 1 }) % 8].0);
            }
            (13, _) if self.narrow() && !self.page && self.sel.is_some() => self.page = true,
            (13, _) if self.cur().is_some_and(|i| i.get(Field::Secret).is_some()) => self.ask = Some(Ask::Copy),
            (13, _) => self.edit(),
            (K_DEL, _) => self.ask = self.cur().map(|_| Ask::Delete),
            _ => return false,
        }
        true
    }

    fn edit_key(&mut self, b: u32, ch: Option<char>, ctrl: bool, shift: bool) -> bool {
        match (b, ch.map(|c| c.to_ascii_lowercase())) {
            (13, _) => self.done(),
            (27, _) => self.ed = None,
            (_, Some('g')) if ctrl => self.regen(),
            _ => {
                let Some(ed) = &mut self.ed else { return false };
                let n = ed.f.len();
                match (b, ch) {
                    (9, _) => ed.at = (ed.at + if shift { n - 1 } else { 1 }) % n,
                    (K_UP, _) => ed.at = ed.at.saturating_sub(1),
                    (K_DOWN, _) => ed.at = (ed.at + 1).min(n - 1),
                    (8 | K_PAROLA | K_TUTTO, _) => canc(&mut ed.f[ed.at].1, b),
                    (_, Some(c)) if !ctrl && ed.f[ed.at].1.len() < 1000 => ed.f[ed.at].1.push(c),
                    _ => return false,
                }
            }
        }
        true
    }

    /// Voci del ☰ e dei verbi (`draw::declare`).
    pub fn menu(&mut self, id: u16) -> Option<bool> {
        // A cassaforte chiusa nessuna voce del menu fa qualcosa.
        if self.locked {
            return None;
        }
        match id {
            1 => self.new_item(),
            2 => self.edit(),
            3 => self.ask = self.cur().map(|_| Ask::Delete),
            4 => self.restore(),
            5 => self.ask = self.cur().map(|_| Ask::Copy),
            6 => self.copy_field(Field::User),
            7 => self.copy_field(Field::Totp),
            8 => self.ask = self.cur().map(|_| Ask::Show),
            9 => self.ask = Some(Ask::Export),
            10 => self.lock(),
            14 => (self.kx, self.ed, self.ask) = (Some((None, String::new())), None, None),
            11 => self.finding = true,
            12 => self.ask = self.cur().map(|_| Ask::Share),
            13 => self.ask = self.cur().map(|_| Ask::Group),
            20..=27 => self.set_drawer(DRAWERS[id as usize - 20].0),
            30 => self.done(),
            31 => self.ed = None,
            32 => self.regen(),
            33 => self.page = false,
            40 => self.yes(),
            41 => self.ask = None,
            _ => return None,
        }
        Some(core::mem::take(&mut self.dirty))
    }

    /// Riga in fondo: l'ultimo avviso, o cosa c'è nel cassetto.
    pub fn status(&self) -> String {
        if !self.note.is_empty() {
            return self.note.clone();
        }
        if self.locked {
            return "Password è chiusa · Invio per aprire".into();
        }
        if self.kx.is_some() {
            return "Invio conferma · Esc annulla".into();
        }
        if self.ed.is_some() {
            return "Invio salva · Esc annulla · Tab campo dopo · Ctrl+G nuova password".into();
        }
        let (s, bad) = self.health();
        let n = match self.count(Drawer::All) {
            1 => "1 voce".into(),
            n => format!("{n} voci"),
        };
        match bad {
            0 => format!("{n} · Salute {s} · Invio copia la password"),
            b => format!("{n} · Salute {s}: {b} da sistemare"),
        }
    }
}
