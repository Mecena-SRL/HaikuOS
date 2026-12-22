//! Server, come il Pannello di controllo di Synology e Cockpit con le Impostazioni di GNOME: i
//! servizi da accendere (SFTP e WebDAV con la porta), le condivisioni, gli utenti e che cosa c'è
//! di vero sulla macchina (indirizzi, memoria, da quanto è accesa). La logica sta nei crate
//! `haiku-server` e `haiku-accounts`; qui solo la vista. Gli utenti sono quelli del sistema: la
//! scrivania li passa con `restore` e li riprende da `Req::ServerSave`.
//!
//! Larga (da 520 punti): la barra dei pannelli a sinistra e la pagina. Stretta (PSP, telefono):
//! l'elenco dei pannelli, poi la pagina con «Indietro». Tutto si fa anche con la tastiera: frecce,
//! Invio, Esc, Tab sui campi.
use super::about::{mem, since};
use super::mini::Hits;
use crate::app::*;
use crate::fs::Fs;
use crate::geom::*;
use crate::icons::{draw_sym, Sym};
use crate::input::{Key, Mods};
use crate::lang::{say, tr};
use crate::paint::Painter;
use crate::text::{Face, Weight};
use crate::theme::Theme;
use crate::lato::{El, Lato, Segno, Voce};
use crate::ui::{self, TextField};
use crate::{net, sysinfo};
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use haiku_server::services::{self, Cat, SvcError, Who};
use haiku_server::shares::{Access, ShareError};
use haiku_server::users::Error;
use haiku_server::{Accounts, Registry, Shares, Uid};

/// Pannelli: 0 panoramica, 1 condivisioni, 2..=7 categorie di servizi, 8 utenti.
const PANES: usize = 9;
/// Aree: i pannelli, gli interruttori dei servizi, gli utenti, i pulsanti, i campi.
const PANE: u16 = 10; // 10..=18
const SVC: u16 = 100; // 100..=199
const USR: u16 = 200; // 200..=299
const ADD: u16 = 3;
const ADMIN: u16 = 4;
const OFF: u16 = 5;
const DEL: u16 = 6;
const NEWPW: u16 = 9;
const GUEST: u16 = 20;
const SH_DEL: u16 = 21;
const SH_ADD: u16 = 22;
const SH_DISK: u16 = 23;
const F_BASE: u16 = 30; // 30..=34: nome utente, password, nome condivisione, percorso, porta
const PORT_SET: u16 = 41;
const PORT_DEF: u16 = 42;
const WARN: u16 = 43;
const BACK: u16 = 44;
const HN_OK: u16 = 45;
const HN_NO: u16 = 46;
const ONLY: u16 = 1200; // 1200..=1299: utente da aggiungere o togliere da «chi può usare»
const HN_RM: u16 = 1100; // 1100..=1119: NAS abbinato da togliere
const ACC: u16 = 300; // 300..=599: utente * 3 + livello
const SHR: u16 = 600; // 600..=999
const PICK: u16 = 1000; // 1000..=1099: il servizio di cui si vede la scheda
/// Voci di menu e verbi: fuori da 1-52 e 900-999, che sono del sistema.
const M_GO: u16 = 1600; // 1600..=1608
const M_SIDE: u16 = 1609;
const M_NEWU: u16 = 1620;
const M_NEWS: u16 = 1621;
const M_ADDR: u16 = 1622;
/// Il sistema toglie la barra laterale sotto questa larghezza (`Desk::draw_window`).
const WIDE: i32 = crate::stile::LATO_MIN;
const SAID: u32 = 2200;
const COLORS: [u32; 6] = [0x3F5FA8, 0x30B0C7, 0xD9813B, 0x8A6BB8, 0x5E9B62, 0xC8553D];

const NAMES: [&str; PANES] = ["Panoramica", "Condivisioni", "Condivisione file", "Rete", "Backup e dischi", "Media center", "Cloud personale", "Accesso remoto", "Utenti e gruppi"];
const SYMS: [Sym; PANES] = [Sym::Home, Sym::Share, Sym::Folder, Sym::Wifi, Sym::Disk, Sym::Film, Sym::Share, Sym::Display, Sym::User];
const TILE: [u32; PANES] = [0x7A7F8C, 0x5E9B62, 0x3F5FA8, 0x30B0C7, 0xD9813B, 0xC8553D, 0x8A6BB8, 0x5E9B62, 0x4B4E9A];

pub struct Server {
    pub acc: Accounts,
    pub reg: Registry,
    /// Chi sta usando il pannello (amministratore).
    pub actor: Uid,
    pane: usize,
    /// Finestra stretta: si vede l'elenco dei pannelli invece di un pannello.
    list: bool,
    wide: bool,
    /// La barra laterale chiusa dal suo tasto (foglio largo).
    chiusa: bool,
    lato: Lato,
    sel: Option<Uid>,
    /// Il servizio di cui si vede la scheda (indice in `CATALOG`).
    svc: Option<usize>,
    /// Il campo in cui si scrive: 0 nome, 1 password, 2 nome condivisione, 3 percorso, 4 porta.
    focus: Option<u8>,
    /// Il fuoco della tastiera tra gli elementi della pagina (frecce e Invio).
    kb: Option<usize>,
    /// Quanti elementi dell'ultimo disegno stanno nella barra laterale (non nella pagina).
    side: usize,
    pub fields: [TextField; 5],
    pub shares: Shares,
    share_sel: Option<String>,
    new_disk: bool,
    /// Il pulsante che aspetta una seconda pressione (Elimina, Rimuovi condivisione).
    confirm: Option<u16>,
    pub note: String,
    said: Option<u32>,
    scroll: i32,
    total: i32,
    view: Rect,
    /// La memoria della macchina e gli indirizzi di rete (si rileggono ogni due secondi).
    ram: String,
    nets: Vec<(String, String)>,
    nets_t: u32,
    salts: u32,
    /// Sale casuale del kernel (aggiornato a ogni clic) e ultimo testo salvato.
    base_salt: [u8; 16],
    saved: String,
    touched: bool,
    hits: Hits,
}

impl Default for Server {
    fn default() -> Self {
        Self::new()
    }
}

impl Server {
    pub fn new() -> Server {
        // Primo avvio: amministratore senza password, da proteggere subito dal pannello.
        let acc = Accounts::first_boot();
        let actor = acc.first_admin();
        Server {
            acc,
            reg: Registry::default(),
            actor,
            pane: 0,
            list: true,
            chiusa: false,
            wide: true,
            lato: Lato::default(),
            sel: Some(actor),
            svc: None,
            focus: None,
            kb: None,
            side: 0,
            fields: Default::default(),
            shares: Shares::default(),
            share_sel: None,
            new_disk: false,
            confirm: None,
            note: String::new(),
            said: None,
            scroll: 0,
            total: 0,
            view: Rect::new(0, 0, 0, 0),
            ram: sysinfo::get().map(|h| mem(h.ram_mb)).unwrap_or_default(),
            nets: Vec::new(),
            nets_t: 0,
            salts: 0,
            base_salt: [0; 16],
            saved: String::new(),
            touched: false,
            hits: Hits::default(),
        }
    }

    /// Mostra un pannello (per le anteprime): con `demo` aggiunge utenti di prova.
    pub fn show(&mut self, pane: usize, demo: bool) {
        self.go_pane(pane);
        if pane == 1 {
            let _ = self.acc.add_user_with("mamma", "x", &[1; 16], false, 1);
            let adm = self.actor;
            let _ = self.shares.add(&self.acc, adm, "Foto di famiglia", "/dischi/dati/foto", false);
            let _ = self.shares.add(&self.acc, adm, "Disco Film", "/dischi/media", true);
            let m = self.acc.by_name("mamma").map(|u| u.uid).unwrap_or(0);
            let _ = self.shares.set_access(&self.acc, adm, "Foto di famiglia", Who::User(m), Access::Read);
            self.share_sel = Some("Foto di famiglia".into());
        } else if demo {
            let _ = self.acc.add_user_with("mamma", "x", &[1; 16], false, 1);
            let _ = self.acc.add_user_with("ospite", "x", &[2; 16], false, 1);
        } else {
            let adm = self.actor;
            for id in ["firewall", "vpn"] {
                let _ = self.reg.set_enabled(&self.acc, adm, id, true);
            }
        }
    }

    /// Il pannello aperto (0 panoramica … 8 utenti) e se si vede l'elenco dei pannelli (finestra stretta).
    pub fn pane(&self) -> usize {
        self.pane
    }
    pub fn listing(&self) -> bool {
        self.list
    }

    /// Apre la scheda di un servizio (anteprime e prove): il pannello della sua categoria.
    pub fn pick(&mut self, id: &str) {
        if let Some(i) = services::CATALOG.iter().position(|c| c.id == id) {
            let pane = 2 + Cat::ALL.iter().position(|c| *c == services::CATALOG[i].cat).unwrap_or(0);
            self.go_pane(pane);
            self.pick_service(i);
        }
    }

    /// Sale unico: i byte casuali del kernel più un contatore, così due utenti creati di fila
    /// non hanno mai lo stesso sale.
    fn salt(&mut self, now: u32) -> [u8; 16] {
        self.salts = self.salts.wrapping_add(1);
        let mut s = self.base_salt;
        for (i, b) in s.iter_mut().enumerate() {
            *b ^= (now.wrapping_mul(2654435761).rotate_left(i as u32 * 5) ^ self.salts.wrapping_mul(40503 + i as u32)) as u8;
        }
        s
    }

    /// Tutto lo stato da salvare: utenti, condivisioni, servizi (hash, mai password in chiaro).
    pub fn export(&self) -> String {
        format!("[utenti]\n{}[condivisioni]\n{}[servizi]\n{}", self.acc.encode(), self.shares.encode(), self.reg.encode())
    }

    /// Ricarica lo stato salvato. Se è illeggibile resta quello attuale.
    pub fn import(&mut self, text: &str) -> bool {
        let part = |name: &str| -> Option<&str> {
            let start = text.find(name)? + name.len();
            let rest = &text[start..];
            if rest.starts_with('[') {
                return Some("");
            }
            Some(rest.find("\n[").map_or(rest, |i| &rest[..i + 1]))
        };
        // Utenti obbligatori; condivisioni e servizi mancanti restano come sono.
        let Some(u) = part("[utenti]\n") else { return false };
        let s = part("[condivisioni]\n").map(Shares::decode).transpose();
        let v = part("[servizi]\n").map(Registry::decode).transpose();
        let (Ok(acc), Ok(shares), Ok(reg)) = (Accounts::decode(u), s, v) else { return false };
        let Some(admin) = acc.users().iter().find(|x| x.admin && !x.disabled).map(|x| x.uid) else { return false };
        self.acc = acc;
        if let Some(s) = shares {
            self.shares = s;
        }
        if let Some(r) = reg {
            self.reg = r;
        }
        self.actor = admin;
        self.sel = Some(admin);
        self.saved = String::from(text);
        true
    }

    fn done(&mut self, r: Result<(), Error>, ok: &str) {
        self.note = match r {
            Ok(()) => ok.into(),
            Err(Error::BadName) => "Nome non valido: solo lettere minuscole, cifre, - e _".into(),
            Err(Error::Exists) => "Esiste già".into(),
            Err(Error::LastAdmin) => "Deve restare almeno un amministratore attivo".into(),
            Err(_) => "Non riuscito".into(),
        };
    }

    pub fn add_user(&mut self, now: u32) {
        let salt = self.salt(now);
        let (n, pw) = (self.fields[0].text.clone(), self.fields[1].text.clone());
        let r = self.acc.add_user(&n, &pw, &salt, false).map(|u| self.sel = Some(u));
        if r.is_ok() {
            self.fields[0].set("");
            self.fields[1].set("");
        }
        self.done(r, "Utente creato");
    }

    pub fn add_share(&mut self) {
        let (n, p) = (self.fields[2].text.clone(), self.fields[3].text.clone());
        self.note = match self.shares.add(&self.acc, self.actor, &n, &p, self.new_disk) {
            Ok(()) => {
                self.share_sel = Some(n.trim().into());
                self.fields[2].set("");
                self.fields[3].set("");
                "Condivisione creata (privata: aggiungi chi può usarla)".into()
            }
            Err(ShareError::BadName) => "Nome non valido: niente / : , | =".into(),
            Err(ShareError::BadPath) => "Percorso non valido: deve iniziare con /".into(),
            Err(ShareError::Exists) => "Esiste già una condivisione con questo nome".into(),
            Err(_) => "Non riuscito".into(),
        };
    }

    /// Cicla l'accesso di un utente sulla condivisione scelta: dato il livello cliccato.
    fn set_level(&mut self, idx: usize, level: usize) {
        let (Some(name), Some(uid)) = (self.share_sel.clone(), self.acc.users().get(idx).map(|u| u.uid)) else { return };
        let r = match level {
            0 => self.shares.set_access(&self.acc, self.actor, &name, Who::User(uid), Access::None),
            1 => self.shares.set_access(&self.acc, self.actor, &name, Who::User(uid), Access::Read),
            _ => self.shares.set_access(&self.acc, self.actor, &name, Who::User(uid), Access::ReadWrite),
        };
        if r.is_err() {
            self.note = "Non riuscito".into();
        }
    }

    pub fn toggle_service(&mut self, i: usize) {
        let Some(s) = services::CATALOG.get(i) else { return };
        let on = !self.reg.is_on(s.id);
        self.note = match self.reg.set_enabled(&self.acc, self.actor, s.id, on) {
            Ok(()) if on => format!("{} {}", s.name, say("acceso", "on")),
            Ok(()) => format!("{} {}", s.name, say("spento", "off")),
            Err(SvcError::NotReady) => format!("{}: {}", s.name, say("non ancora disponibile", "not available yet")),
            Err(SvcError::PortBusy) => "Porta già usata da un altro servizio".into(),
            Err(SvcError::Denied) => "Serve un amministratore".into(),
            Err(_) => "Non riuscito".into(),
        };
    }

    /// La scheda di un servizio: la porta che si cambia e chi lo può usare.
    fn pick_service(&mut self, i: usize) {
        self.svc = Some(i);
        let port = self.reg.port(services::CATALOG[i].id);
        self.fields[4].set(&port.to_string());
        self.focus = None;
    }

    /// Utenti, poi gruppi: chi si può scegliere in «chi può usare».
    fn who_list(&self) -> Vec<(String, Who)> {
        let u = self.acc.users().iter().map(|u| (u.name.clone(), Who::User(u.uid)));
        let g = self.acc.groups().iter().map(|g| (format!("{} ({})", g.name, tr("gruppo")), Who::Group(g.gid)));
        u.chain(g).collect()
    }

    /// Aggiunge o toglie un utente o gruppo da «chi può usare» il servizio della scheda (vuoto = tutti).
    fn toggle_only(&mut self, k: usize) {
        let Some(i) = self.svc else { return };
        let Some(w) = self.who_list().get(k).map(|x| x.1) else { return };
        let id = services::CATALOG[i].id;
        let mut only = self.reg.only(id).to_vec();
        match only.iter().position(|x| *x == w) {
            Some(j) => {
                only.remove(j);
            }
            None => only.push(w),
        }
        if self.reg.set_only(&self.acc, self.actor, id, only).is_err() {
            self.note = "Serve un amministratore".into();
        }
    }

    /// Cambia la porta del servizio di cui si vede la scheda.
    pub fn set_port(&mut self) {
        let Some(s) = self.svc.and_then(|i| services::CATALOG.get(i)) else { return };
        let Ok(port) = self.fields[4].text.trim().parse::<u16>() else {
            self.note = "Porta non valida: da 1 a 65535".into();
            return;
        };
        self.note = match self.reg.set_port(&self.acc, self.actor, s.id, port) {
            Ok(()) => "Porta cambiata".into(),
            Err(SvcError::BadPort) => "Porta non valida: da 1 a 65535".into(),
            Err(SvcError::PortBusy) => "Porta già usata da un altro servizio".into(),
            Err(SvcError::Denied) => "Serve un amministratore".into(),
            Err(_) => "Non riuscito".into(),
        };
        let now = self.reg.port(s.id);
        self.fields[4].set(&now.to_string());
    }

    /// La porta di partenza del servizio.
    fn default_port(&mut self) {
        if let Some(s) = self.svc.and_then(|i| services::CATALOG.get(i)) {
            self.fields[4].set(&s.port.to_string());
            self.set_port();
        }
    }

    fn user_action(&mut self, id: u16) {
        let Some(u) = self.sel.and_then(|u| self.acc.user(u)).map(|u| (u.uid, u.admin, u.disabled)) else { return };
        let r = match id {
            ADMIN => self.acc.set_admin(u.0, !u.1),
            NEWPW => {
                let salt = self.salt(self.salts.wrapping_mul(7919));
                let pw = self.fields[1].text.clone();
                let r = self.acc.set_password(u.0, &pw, &salt);
                self.fields[1].set("");
                r
            }
            OFF => self.acc.set_disabled(u.0, !u.2),
            _ => self.acc.remove_user(u.0).map(|_| self.sel = None),
        };
        self.done(r, "Fatto");
    }

    // ------------------------------------------------------------------ navigazione

    fn go_pane(&mut self, i: usize) {
        self.pane = i.min(PANES - 1);
        self.list = false;
        self.scroll = 0;
        self.kb = None;
        self.focus = None;
        self.confirm = None;
        self.svc = None;
    }

    fn back(&mut self) {
        self.list = true;
        self.scroll = 0;
        // L'elenco riparte dal pannello da cui si torna.
        self.kb = Some(self.pane);
        self.focus = None;
        self.confirm = None;
    }

    /// Un clic o Invio su un elemento della pagina.
    fn act(&mut self, cx: &mut Ctx, id: u16) {
        if !matches!(id, DEL | SH_DEL) {
            self.confirm = None;
        }
        match id {
            c @ 10..=18 => self.go_pane((c - PANE) as usize),
            ADD => self.add_user(cx.now_ms),
            a @ (ADMIN | OFF | NEWPW) => self.user_action(a),
            DEL | SH_DEL if self.confirm != Some(id) => {
                self.confirm = Some(id);
                self.note = "Premi di nuovo per confermare: non si può disfare".into();
            }
            DEL => {
                self.confirm = None;
                self.user_action(DEL);
            }
            SH_DEL => {
                self.confirm = None;
                if let Some(n) = self.share_sel.take() {
                    let r = self.shares.remove(&self.acc, self.actor, &n);
                    self.note = if r.is_ok() { "Condivisione rimossa".into() } else { "Non riuscito".into() };
                }
            }
            f @ 30..=34 => self.focus = Some((f - F_BASE) as u8),
            SH_ADD => self.add_share(),
            SH_DISK => self.new_disk = !self.new_disk,
            GUEST => {
                if let Some(n) = self.share_sel.clone() {
                    let on = self.shares.get(&n).is_some_and(|s| s.guest);
                    let _ = self.shares.set_guest(&self.acc, self.actor, &n, !on);
                }
            }
            a @ 300..=599 => self.set_level(((a - ACC) / 3) as usize, ((a - ACC) % 3) as usize),
            h @ 600..=999 => self.share_sel = self.shares.list().get((h - SHR) as usize).map(|s| s.name.clone()),
            s @ 100..=199 => self.toggle_service((s - SVC) as usize),
            u @ 200..=299 => self.sel = Some(1000 + (u - USR) as u32),
            s @ 1000..=1099 => self.pick_service((s - PICK) as usize),
            o @ 1200..=1299 => self.toggle_only((o - ONLY) as usize),
            BACK => self.back(),
            HN_OK => {
                if let Some(n) = net::hnet() {
                    let ok = (n.pending)().is_some_and(|(_, c)| (n.approve)(c));
                    self.note = if ok { "NAS abbinato".into() } else { "Non riuscito".into() };
                }
            }
            HN_NO => {
                if let Some(n) = net::hnet() {
                    (n.reject)();
                }
            }
            r @ 1100..=1119 => {
                if let Some(n) = net::hnet() {
                    if let Some(name) = (n.peers)().get((r - HN_RM) as usize) {
                        self.note = if (n.remove)(name) { "NAS tolto dall'elenco".into() } else { "Non riuscito".into() };
                    }
                }
            }
            PORT_SET => self.set_port(),
            PORT_DEF => self.default_port(),
            WARN => {
                self.go_pane(8);
                self.focus = Some(1);
            }
            _ => {}
        }
    }

    /// Un tasto mentre si scrive in un campo.
    fn type_key(&mut self, cx: &mut Ctx, f: u8, k: Key, m: Mods) -> bool {
        let (lo, hi) = match self.pane {
            1 => (2, 4),
            8 => (0, 2),
            _ => (4, 5),
        };
        match k {
            Key::Tab => self.focus = Some(if f + 1 >= hi { lo } else { f + 1 }),
            Key::Enter if self.pane == 1 => self.add_share(),
            Key::Enter if self.pane == 8 => self.add_user(cx.now_ms),
            Key::Enter => self.set_port(),
            Key::Esc | Key::Up | Key::Down => self.focus = None,
            // La porta: solo cifre, al più cinque.
            Key::Char(c) if f == 4 && (!c.is_ascii_digit() || self.fields[4].text.len() >= 5) => {}
            _ => return self.fields[f as usize].key(k, m),
        }
        true
    }
}

/// I servizi che il kernel segue davvero (`nasd`: accensione e porta; hotspot e DHCP solo accensione).
/// Tutti i «pronti» sono collegati.
fn live(id: &str) -> bool {
    matches!(id, "sftp" | "webdav" | "haikunet" | "hotspot" | "dhcp" | "firewall" | "vpn")
}

/// I servizi che dopo l'accesso controllano «chi può usare» (WebDAV e SFTP).
fn enforced(id: &str) -> bool {
    matches!(id, "sftp" | "webdav")
}

fn button(p: &mut Painter, th: &Theme, h: &mut Hits, r: Rect, label: &str, primary: bool, id: u16) {
    h.button(p, th, r, label, primary, id);
}

/// Campo di testo: il segnaposto, il cursore, i puntini per le password.
fn field(p: &mut Painter, th: &Theme, h: &mut Hits, r: Rect, f: &TextField, hint: &str, active: bool, mask: bool, id: u16) {
    f.campo(p, r, hint, mask, active, th);
    h.area(r, id);
}

/// Il testo a capo in `w` punti (già tradotto: si disegna con `text_raw`).
fn wrap(p: &mut Painter, w: i32, size: i32, s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut line = String::new();
    for word in s.split_whitespace() {
        let t = if line.is_empty() { String::from(word) } else { format!("{line} {word}") };
        if !line.is_empty() && p.width_raw(size, &t, Face::Ui, Weight::Regular) > w {
            out.push(core::mem::take(&mut line));
            line = String::from(word);
        } else {
            line = t;
        }
    }
    if !line.is_empty() {
        out.push(line);
    }
    out
}

/// Il testo al centro di un riquadro vuoto, a capo.
fn empty(p: &mut Painter, th: &Theme, g: Rect, msg: &str) {
    let lines = wrap(p, g.w - 28, th.fs, tr(msg));
    let lh = th.fs * 5 / 4;
    let top = g.cy() - lines.len() as i32 * lh / 2;
    for (k, l) in lines.iter().enumerate() {
        let w = p.width_raw(th.fs, l, Face::Ui, Weight::Regular);
        p.text_raw(g.cx() - w / 2, top + k as i32 * lh, th.fs, l, th.text2, Face::Ui, Weight::Regular);
    }
}

/// Una pillola a destra della riga `r`.
fn pill(p: &mut Painter, th: &Theme, r: Rect, text: &str, col: Color) -> i32 {
    let w = p.text_w(th.fs_small, text) + 16;
    let b = Rect::new(r.r() - w, r.cy() - (th.fs_small + 8) / 2, w, th.fs_small + 8);
    p.rrect(b, b.h / 2, rgba(col & 0xFFFFFF, 46));
    p.text_center(b, th.fs_small, text, col, Weight::Regular);
    w
}

fn initial(s: &str) -> String {
    s.chars().next().map(|c| c.to_ascii_uppercase()).unwrap_or('?').to_string()
}

fn sep(p: &mut Painter, th: &Theme, g: Rect, y: i32) {
    p.fill(Rect::new(g.x + 14, y, g.w - 28, 1), th.sep);
}

impl Server {
    /// La barra dei pannelli (finestra larga) o l'elenco dei pannelli (stretta).
    fn who_am_i(&self, cx: &mut Ctx, p: &mut Painter, x: i32, y: i32) {
        let th = *cx.th;
        let me = self.acc.user(self.actor).map(|u| u.name.clone()).unwrap_or_default();
        p.circle(x + 16, y + 18, 16, rgb(COLORS[0]));
        p.text_center(Rect::new(x, y + 2, 32, 32), th.fs, &initial(&me), rgb(0xFFFFFF), Weight::Bold);
        p.text(x + 40, y + 6, th.fs, &me, th.text);
        p.text(x + 40, y + 8 + th.fs, th.fs_small, "Amministratore", th.text2);
    }

    /// L'elenco dei pannelli si vede: a fianco, o da solo nel foglio stretto.
    fn barra_su(&self) -> bool {
        if self.wide { !self.chiusa } else { self.list }
    }

    /// Barra laterale di sistema (isola): chi sono, poi i pannelli con la tessera tonda, concentrica
    /// alla riga.
    fn draw_side(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect) {
        let th = *cx.th;
        let l = self.lato.isola(p, r, &th);
        let oc = p.clip_to(l);
        self.who_am_i(cx, p, l.x + 10, l.y + 8);
        p.restore(oc);
        let mut els = Vec::new();
        for i in 0..PANES {
            if i == 8 {
                els.push(El::Filo);
            }
            let v = Voce::new(PANE + i as u16, Segno::Tessera(SYMS[i], rgb(TILE[i])), NAMES[i], self.pane == i);
            els.push(El::Voce(v.punto(self.has_on(i).then_some(th.green))));
        }
        self.lato.righe(cx, p, l.y + 58, &els);
    }

    /// Nel pannello c'è un servizio acceso.
    fn has_on(&self, pane: usize) -> bool {
        (2..=7).contains(&pane) && services::CATALOG.iter().any(|s| s.cat == Cat::ALL[pane - 2] && self.reg.is_on(s.id))
    }

    /// Finestra stretta: l'elenco dei pannelli.
    fn draw_list(&mut self, cx: &mut Ctx, p: &mut Painter, area: Rect, mut y: i32) -> i32 {
        let th = *cx.th;
        self.who_am_i(cx, p, area.x, y);
        y += 52;
        let rh = th.row_h + 22;
        let g = Rect::new(area.x, y, area.w, rh * PANES as i32);
        ui::group(p, g, &th);
        for i in 0..PANES {
            let rr = Rect::new(g.x, g.y + i as i32 * rh, g.w, rh);
            if i > 0 {
                sep(p, &th, g, rr.y);
            }
            let k = rh - 22;
            let t = Rect::new(rr.x + 12, rr.cy() - k / 2, k, k);
            p.rrect(t, 7, rgb(TILE[i]));
            draw_sym(p, cx.icons, SYMS[i], t.inset(k / 5), rgb(0xFFFFFF));
            p.text_fit(t.r() + 12, rr.cy() - th.fs * 5 / 8, th.fs, NAMES[i], th.text, rr.w - k - 70, Weight::Regular);
            if self.has_on(i) {
                p.circle(rr.r() - 38, rr.cy(), 4, th.green);
            }
            draw_sym(p, cx.icons, Sym::Forward, Rect::new(rr.r() - 30, rr.cy() - 9, 18, 18), th.text3);
            self.hits.area(rr, PANE + i as u16);
        }
        y + g.h + 12
    }

    fn draw_page(&mut self, cx: &mut Ctx, p: &mut Painter, area: Rect, mut y: i32) -> i32 {
        let th = *cx.th;
        if !self.wide {
            // Finestra stretta: si torna all'elenco dei pannelli (Esc fa lo stesso).
            let b = Rect::new(area.x - 4, y - 6, 120.min(area.w), 30);
            draw_sym(p, cx.icons, Sym::Back, Rect::new(b.x, b.y + 5, 20, 20), th.accent);
            p.text_fit(b.x + 24, b.y + 7, th.fs, "Server", th.accent, b.w - 24, Weight::Regular);
            self.hits.area(b, BACK);
            y += 30;
        }
        p.title_fit(area.x + 2, y, th.fs_title * 115 / 100, NAMES[self.pane], th.text, area.w - 4);
        y += th.fs_title * 3 / 2 + 12;
        match self.pane {
            0 => self.page_overview(cx, p, area, y),
            1 => self.page_shares(cx, p, area, y),
            2..=7 => self.page_services(cx, p, area, y),
            _ => self.page_users(cx, p, area, y),
        }
    }

    fn page_overview(&mut self, cx: &mut Ctx, p: &mut Painter, area: Rect, mut y: i32) -> i32 {
        let th = *cx.th;
        let rh = th.row_h + 22;
        let on = self.reg.count_on();
        let users = self.acc.users().len();
        let admins = self.acc.users().iter().filter(|u| u.admin).count();
        let stats = [(on, "Servizi accesi", th.green), (users, "Utenti", th.accent), (admins, "Amministratori", rgb(0xD9813B))];
        if area.w >= 360 {
            let cw = (area.w - 24) / 3;
            for (i, (n, l, col)) in stats.iter().enumerate() {
                let c = Rect::new(area.x + i as i32 * (cw + 12), y, cw, 84);
                ui::group(p, c, &th);
                p.rrect(Rect::new(c.x + 14, c.y + 14, 4, 24), 2, *col);
                p.text_ex(c.x + 26, c.y + 8, th.fs_title * 2, &n.to_string(), th.text, Face::Ui, Weight::Bold);
                p.text_fit(c.x + 14, c.b() - th.fs_small * 2 - 4, th.fs_small, l, th.text2, c.w - 20, Weight::Regular);
            }
            y += 84 + 18;
        } else {
            let g = Rect::new(area.x, y, area.w, rh * 3);
            ui::group(p, g, &th);
            for (i, (n, l, col)) in stats.iter().enumerate() {
                let rr = Rect::new(g.x, g.y + i as i32 * rh, g.w, rh);
                if i > 0 {
                    sep(p, &th, g, rr.y);
                }
                p.rrect(Rect::new(rr.x + 14, rr.cy() - 10, 4, 20), 2, *col);
                p.text_fit(rr.x + 28, rr.cy() - th.fs * 5 / 8, th.fs, l, th.text, rr.w - 80, Weight::Regular);
                let v = n.to_string();
                let w = p.text_w(th.fs, &v);
                p.text(rr.r() - w - 14, rr.cy() - th.fs * 5 / 8, th.fs, &v, th.text);
            }
            y += g.h + 18;
        }
        p.text_b(area.x + 4, y, th.fs_small, "ATTIVI ORA", th.text2);
        y += th.fs_small + 10;
        let active: Vec<usize> = (0..services::CATALOG.len()).filter(|&i| self.reg.is_on(services::CATALOG[i].id)).collect();
        if active.is_empty() {
            let g = Rect::new(area.x, y, area.w, rh * 2);
            ui::group(p, g, &th);
            empty(p, &th, g, "Nessun servizio acceso. Accendili dai pannelli.");
            y += g.h + 18;
        } else {
            let g = Rect::new(area.x, y, area.w, rh * active.len() as i32);
            ui::group(p, g, &th);
            for (k, &i) in active.iter().enumerate() {
                let s = &services::CATALOG[i];
                let rr = Rect::new(g.x, g.y + k as i32 * rh, g.w, rh);
                if k > 0 {
                    sep(p, &th, g, rr.y);
                }
                p.circle(rr.x + 20, rr.cy(), 5, th.green);
                let port = self.reg.port(s.id);
                let pw = if port != 0 && self.wide_enough(area) { pill(p, &th, Rect::new(rr.x, rr.y, rr.w - 14, rr.h), &format!("{} {port}", say("porta", "port")), th.text2) + 20 } else { 0 };
                p.text_fit(rr.x + 36, rr.y + 8, th.fs, s.name, th.text, rr.w - 50 - pw, Weight::Regular);
                let sub = if port != 0 && pw == 0 { format!("{} {port}", say("porta", "port")) } else { String::from(s.about) };
                p.text_fit(rr.x + 36, rr.y + 10 + th.fs, th.fs_small, &sub, th.text2, rr.w - 50 - pw, Weight::Regular);
                self.hits.area(rr, PANE + 2 + Cat::ALL.iter().position(|c| *c == s.cat).unwrap_or(0) as u16);
            }
            y += g.h + 18;
        }
        // Che cosa c'è di vero sulla macchina.
        p.text_b(area.x + 4, y, th.fs_small, "QUESTO SERVER", th.text2);
        y += th.fs_small + 10;
        let mut rows: Vec<(String, String)> = Vec::new();
        if self.nets.is_empty() {
            rows.push((tr("Indirizzo").into(), tr("Nessuna rete").into()));
        }
        for (n, ip) in &self.nets {
            rows.push((format!("{} · {n}", tr("Indirizzo")), ip.clone()));
        }
        if !self.ram.is_empty() {
            rows.push((tr("Memoria").into(), self.ram.clone()));
        }
        rows.push((tr("In funzione da").into(), since(cx.now_ms)));
        let g = Rect::new(area.x, y, area.w, (rh - 8) * rows.len() as i32);
        ui::group(p, g, &th);
        for (k, (l, v)) in rows.iter().enumerate() {
            let rr = Rect::new(g.x, g.y + k as i32 * (rh - 8), g.w, rh - 8);
            if k > 0 {
                sep(p, &th, g, rr.y);
            }
            let vw = p.width_raw(th.fs, v, Face::Ui, Weight::Regular).min(rr.w / 2);
            p.fit_raw(rr.x + 14, rr.cy() - th.fs * 5 / 8, th.fs, l, th.text, rr.w - vw - 40, Face::Ui, Weight::Regular);
            p.fit_raw(rr.r() - vw - 14, rr.cy() - th.fs * 5 / 8, th.fs, v, th.text2, vw + 2, Face::Ui, Weight::Regular);
        }
        y += g.h + 14;
        if self.acc.users().iter().any(|u| u.admin && !u.has_password()) {
            let g = Rect::new(area.x, y, area.w, rh);
            ui::group(p, g, &th);
            p.rrect(Rect::new(g.x + 14, g.cy() - 10, 20, 20), 10, rgb(0xD9813B));
            p.text_center(Rect::new(g.x + 14, g.cy() - 10, 20, 20), th.fs, "!", rgb(0xFFFFFF), Weight::Bold);
            p.text_fit(g.x + 46, g.y + 8, th.fs, "L'amministratore non ha password", th.text, g.w - 60, Weight::Regular);
            p.text_fit(g.x + 46, g.y + 10 + th.fs, th.fs_small, "Impostala in Utenti e gruppi prima di accendere i servizi.", th.text2, g.w - 60, Weight::Regular);
            self.hits.area(g, WARN);
            y += g.h + 14;
        }
        y
    }

    /// C'è posto per le pillole a destra delle righe.
    fn wide_enough(&self, area: Rect) -> bool {
        area.w >= 420
    }

    fn page_shares(&mut self, cx: &mut Ctx, p: &mut Painter, area: Rect, mut y: i32) -> i32 {
        let th = *cx.th;
        let rh = th.row_h + 22;
        let n = self.shares.list().len() as i32;
        if n == 0 {
            let g = Rect::new(area.x, y, area.w, rh * 2);
            ui::group(p, g, &th);
            empty(p, &th, g, "Nessuna condivisione. Creane una qui sotto: un disco o una cartella.");
            y += g.h + 16;
        } else {
            let g = Rect::new(area.x, y, area.w, rh * n);
            ui::group(p, g, &th);
            for (k, sh) in self.shares.list().iter().enumerate() {
                let rr = Rect::new(g.x, g.y + k as i32 * rh, g.w, rh);
                if k > 0 {
                    sep(p, &th, g, rr.y);
                }
                if self.share_sel.as_deref() == Some(sh.name.as_str()) {
                    p.rrect(rr.inset(3), 8, th.sel_soft);
                }
                let t = Rect::new(rr.x + 14, rr.cy() - 16, 32, 32);
                p.rrect(t, 8, rgb(if sh.disk { 0xD9813B } else { 0x3F5FA8 }));
                draw_sym(p, cx.icons, if sh.disk { Sym::Disk } else { Sym::Folder }, t.inset(7), rgb(0xFFFFFF));
                let people = sh.entries.iter().filter(|e| e.1 != Access::None).count();
                let txt = if sh.guest { format!("{people} + {}", say("ospiti", "guests")) } else { format!("{people} {}", say("con accesso", "with access")) };
                let col = if sh.guest { rgb(0xD9813B) } else { th.text2 };
                let (pw, sub) = if self.wide_enough(area) { (pill(p, &th, Rect::new(rr.x, rr.y, rr.w - 14, rr.h), &txt, col) + 20, sh.path.clone()) } else { (0, txt) };
                p.text_fit(rr.x + 58, rr.y + 8, th.fs, &sh.name, th.text, rr.w - 72 - pw, Weight::Regular);
                p.text_fit(rr.x + 58, rr.y + 10 + th.fs, th.fs_small, &sub, th.text2, rr.w - 72 - pw, Weight::Regular);
                self.hits.area(rr, SHR + k as u16);
            }
            y += g.h + 14;
        }
        // Chi può usare la condivisione scelta.
        if let Some(name) = self.share_sel.clone().filter(|n| self.shares.get(n).is_some()) {
            let users: Vec<(String, u32)> = self.acc.users().iter().map(|u| (u.name.clone(), u.uid)).collect();
            let two = area.w < 420;
            let rh2 = if two { 78 } else { 38 };
            let g = Rect::new(area.x, y, area.w, 30 + rh2 * users.len() as i32 + 38);
            ui::group(p, g, &th);
            p.text_fit(g.x + 14, g.y + 10, th.fs_small, &format!("{} «{}»", tr("CHI PUÒ USARE"), name.to_uppercase()), th.text2, g.w - 28, Weight::Bold);
            for (k, (un, uid)) in users.iter().enumerate() {
                let rr = Rect::new(g.x, g.y + 30 + k as i32 * rh2, g.w, rh2);
                let ry = if two { rr.y + 20 } else { rr.cy() };
                p.circle(rr.x + 28, ry, 11, rgb(COLORS[(*uid % 6) as usize]));
                p.text_center(Rect::new(rr.x + 17, ry - 11, 22, 22), th.fs_small, &initial(un), rgb(0xFFFFFF), Weight::Bold);
                p.text_fit(rr.x + 48, ry - th.fs * 5 / 8, th.fs, un, th.text, rr.w - 60, Weight::Regular);
                let cur = self.shares.explicit(&name, *uid);
                let (w, bx, by) = if two { ((rr.w - 28 - 8) / 3, rr.x + 14, rr.y + 40) } else { (92, rr.r() - 14 - 3 * 96 + 4, rr.cy() - 13) };
                for (l, lab) in ["Nessuno", "Lettura", "Scrittura"].iter().enumerate() {
                    let b = Rect::new(bx + l as i32 * (w + 4), by, w, 26);
                    let on = cur == Some([Access::None, Access::Read, Access::ReadWrite][l]);
                    p.rrect(b, 6, if on { if l == 0 { th.red } else { th.accent } } else { th.control });
                    p.text_center(b, th.fs_small, lab, if on { rgb(0xFFFFFF) } else { th.text }, Weight::Bold);
                    self.hits.area(b, ACC + (k * 3 + l) as u16);
                }
            }
            let rr = Rect::new(g.x, g.y + 30 + users.len() as i32 * rh2, g.w, 38);
            sep(p, &th, g, rr.y);
            p.text_fit(rr.x + 14, rr.cy() - th.fs * 5 / 8, th.fs, "Ospiti senza password (sola lettura)", th.text, rr.w - 80, Weight::Regular);
            let on = self.shares.get(&name).is_some_and(|s| s.guest);
            let tg = Rect::new(rr.r() - 52, rr.y, 38, rr.h);
            ui::toggle(p, tg, on, &th);
            self.hits.area(tg, GUEST);
            y += g.h + 10;
            let label = if self.confirm == Some(SH_DEL) { "Premi di nuovo: rimuovi" } else { "Rimuovi condivisione" };
            let bw = if two { area.w } else { 190 };
            let b = Rect::new(area.r() - bw, y, bw, 28);
            if self.confirm == Some(SH_DEL) {
                p.rrect(b, 6, th.red);
                p.text_center(b, th.fs, label, rgb(0xFFFFFF), Weight::Bold);
                self.hits.area(b, SH_DEL);
            } else {
                button(p, &th, &mut self.hits, b, label, false, SH_DEL);
            }
            y += 40;
        }
        // Nuova condivisione.
        let two = area.w < 420;
        let g = Rect::new(area.x, y, area.w, if two { 150 } else { 116 });
        ui::group(p, g, &th);
        p.text_b(g.x + 14, g.y + 10, th.fs_small, "NUOVA CONDIVISIONE", th.text2);
        let fw = if two { g.w - 28 } else { (g.w - 28 - 12) / 2 };
        for (k, hint) in [(2u8, "Nome"), (3, "Percorso, es. /dischi/dati")] {
            let fr = if two { Rect::new(g.x + 14, g.y + 34 + (k as i32 - 2) * 36, fw, 30) } else { Rect::new(g.x + 14 + (k as i32 - 2) * (fw + 12), g.y + 34, fw, 30) };
            field(p, &th, &mut self.hits, fr, &self.fields[k as usize], tr(hint), self.focus == Some(k), false, F_BASE + k as u16);
        }
        let by = g.b() - 40;
        let bw = if two { (g.w - 28 - 8) / 2 } else { 150 };
        button(p, &th, &mut self.hits, Rect::new(g.x + 14, by, bw, 28), if self.new_disk { "Disco intero" } else { "Cartella" }, false, SH_DISK);
        button(p, &th, &mut self.hits, Rect::new(g.r() - 14 - bw, by, bw, 28), "Condividi", true, SH_ADD);
        y + g.h + 14
    }

    fn page_services(&mut self, cx: &mut Ctx, p: &mut Painter, area: Rect, mut y: i32) -> i32 {
        let th = *cx.th;
        let rh = th.row_h + 22;
        let cat = Cat::ALL[self.pane - 2];
        let list: Vec<usize> = (0..services::CATALOG.len()).filter(|&i| services::CATALOG[i].cat == cat).collect();
        let g = Rect::new(area.x, y, area.w, rh * list.len() as i32);
        ui::group(p, g, &th);
        let roomy = self.wide_enough(area);
        for (k, &i) in list.iter().enumerate() {
            let s = &services::CATALOG[i];
            let rr = Rect::new(g.x, g.y + k as i32 * rh, g.w, rh);
            if k > 0 {
                sep(p, &th, g, rr.y);
            }
            if self.svc == Some(i) {
                p.rrect(rr.inset(3), 8, th.sel_soft);
            }
            let t = Rect::new(rr.x + 14, rr.cy() - 16, 32, 32);
            p.rrect(t, 8, rgb(if s.ready { TILE[self.pane] } else { 0xAEAEB2 }));
            p.text_center(t, th.fs, &initial(s.name), rgb(0xFFFFFF), Weight::Bold);
            let on = self.reg.is_on(s.id);
            let port = self.reg.port(s.id);
            let right = (if s.ready { 14 + 38 + 8 } else { 14 }) + if roomy { 28 } else { 0 };
            p.text_fit(rr.x + 58, rr.y + 8, th.fs, s.name, th.text, rr.w - 58 - right, Weight::Regular);
            let (dot, label) = if !s.ready { (th.text3, "In arrivo") } else if on { (th.green, "Attivo") } else { (th.red, "Non attivo") };
            p.circle(rr.x + 63, rr.y + 10 + th.fs + th.fs_small / 2 + 1, 4, dot);
            let st = if roomy {
                if on && port != 0 { format!("{} · {} {port} · {}", tr(label), say("porta", "port"), s.about) } else { format!("{} · {}", tr(label), s.about) }
            } else if on && port != 0 {
                format!("{} · {port}", tr(label))
            } else {
                String::from(tr(label))
            };
            p.text_fit(rr.x + 74, rr.y + 10 + th.fs, th.fs_small, &st, th.text2, rr.w - 74 - right, Weight::Regular);
            self.hits.area(rr, PICK + i as u16);
            let mut x = rr.r() - 14;
            if roomy {
                // «i» a destra: apre la scheda del servizio.
                let ic = Rect::new(x - 20, rr.cy() - 10, 20, 20);
                p.ring(ic.cx(), ic.cy(), 9, 1, th.text3);
                p.text_center(ic, th.fs_small, "i", th.text3, Weight::Regular);
                x = ic.x - 8;
            }
            if s.ready {
                let tg = Rect::new(x - 38, rr.y, 38, rr.h);
                ui::toggle(p, tg, on, &th);
                self.hits.area(tg, SVC + i as u16);
            }
        }
        y += g.h + 12;
        match self.svc.filter(|&i| services::CATALOG[i].cat == cat) {
            Some(i) => self.service_card(cx, p, area, y, i),
            None => {
                p.text_fit(area.x + 4, y, th.fs_small, "Scegli un servizio per vedere i dettagli.", th.text3, area.w - 8, Weight::Regular);
                y + th.fs_small * 2
            }
        }
    }

    /// La scheda del servizio: che cos'è, la porta, chi lo può usare.
    fn service_card(&mut self, cx: &mut Ctx, p: &mut Painter, area: Rect, y: i32, i: usize) -> i32 {
        let th = *cx.th;
        let s = &services::CATALOG[i];
        let lh = th.fs_small * 5 / 4 + 2;
        let two = area.w < 420;
        let about = wrap(p, area.w - 28, th.fs_small, tr(s.about));
        let port = self.reg.port(s.id);
        let mut h = 14 + th.fs * 5 / 4 + 6 + lh * about.len() as i32 + 12;
        let hn = if s.id == "haikunet" { net::hnet() } else { None };
        let (pend, peers) = hn.map(|n| ((n.pending)(), (n.peers)())).unwrap_or((None, Vec::new()));
        if !s.ready || !live(s.id) {
            h += lh * 2 + 8;
        } else if s.port != 0 {
            h += th.fs_small + 8 + 34 + if two && port != s.port { 36 } else { 0 } + 8;
        }
        let vpn_msg = if s.id == "vpn" { wrap(p, area.w - 28, th.fs_small, tr("Entrano i dispositivi abbinati con il codice (NAS abbinati, nella scheda HaikuNet). Ognuno ha il suo indirizzo nel tunnel: 10.9.0.2, 10.9.0.3… nell'ordine dell'elenco. Il tunnel arriva solo ai servizi del NAS, non alla rete di casa.")) } else { Vec::new() };
        h += if vpn_msg.is_empty() { 0 } else { lh * vpn_msg.len() as i32 + 8 };
        let users = self.who_list();
        if enforced(s.id) {
            h += th.fs_small + 8 + lh + 6 + 30 * users.len() as i32 + 8;
        }
        if hn.is_some() && s.ready && live(s.id) {
            h += th.fs_small + 8 + if pend.is_some() { lh * 3 + 42 } else { lh * 2 + 8 } + peers.len().min(8) as i32 * 32 + 8;
        }
        let g = Rect::new(area.x, y, area.w, h);
        ui::group(p, g, &th);
        let mut yy = g.y + 14;
        p.text_fit(g.x + 14, yy, th.fs, s.name, th.text, g.w - 28, Weight::Bold);
        yy += th.fs * 5 / 4 + 6;
        for l in &about {
            p.text_raw(g.x + 14, yy, th.fs_small, l, th.text2, Face::Ui, Weight::Regular);
            yy += lh;
        }
        yy += 12;
        if !s.ready || !live(s.id) {
            let msg = if s.ready { "Non ancora collegato: questo interruttore non accende il servizio." } else { "Non ancora disponibile: il servizio è in lavorazione e non si può accendere." };
            let msg = wrap(p, g.w - 28, th.fs_small, tr(msg));
            for l in &msg {
                p.text_raw(g.x + 14, yy, th.fs_small, l, rgb(0xD9813B), Face::Ui, Weight::Regular);
                yy += lh;
            }
            return g.b() + 12;
        }
        if s.port != 0 {
            p.text_b(g.x + 14, yy, th.fs_small, "PORTA", th.text2);
            yy += th.fs_small + 8;
            let fr = Rect::new(g.x + 14, yy, 90, 30);
            field(p, &th, &mut self.hits, fr, &self.fields[4], "Porta", self.focus == Some(4), false, F_BASE + 4);
            button(p, &th, &mut self.hits, Rect::new(fr.r() + 8, yy + 1, 96, 28), "Cambia", true, PORT_SET);
            if port != s.port {
                let lab = format!("{} ({})", tr("Predefinita"), s.port);
                let (bx, by) = if two { (g.x + 14, yy + 38) } else { (fr.r() + 8 + 96 + 8, yy + 1) };
                button(p, &th, &mut self.hits, Rect::new(bx, by, 140, 28), &lab, false, PORT_DEF);
            }
            yy += 42 + if two && port != s.port { 36 } else { 0 };
        }
        for l in &vpn_msg {
            p.text_raw(g.x + 14, yy, th.fs_small, l, th.text2, Face::Ui, Weight::Regular);
            yy += lh;
        }
        if !vpn_msg.is_empty() {
            yy += 8;
        }
        if enforced(s.id) {
            p.text_b(g.x + 14, yy, th.fs_small, "CHI PUÒ USARLO", th.text2);
            yy += th.fs_small + 8;
            p.text_fit(g.x + 14, yy, th.fs_small, tr("Nessuno scelto: lo possono usare tutti."), th.text2, g.w - 28, Weight::Regular);
            yy += lh + 6;
            let only = self.reg.only(s.id).to_vec();
            for (k, (un, w)) in users.iter().enumerate() {
                let rr = Rect::new(g.x, yy, g.w, 30);
                p.text_fit(rr.x + 14, rr.cy() - th.fs * 5 / 8, th.fs, un, th.text, rr.w - 80, Weight::Regular);
                let tg = Rect::new(rr.r() - 52, rr.y + 2, 38, 26);
                ui::toggle(p, tg, only.contains(w), &th);
                self.hits.area(tg, ONLY + k as u16);
                yy += 30;
            }
            yy += 8;
        }
        if let Some(n) = hn {
            p.text_b(g.x + 14, yy, th.fs_small, "ABBINAMENTO", th.text2);
            yy += th.fs_small + 8;
            if let Some((name, code)) = pend {
                let msg = format!("«{}» {} {:06}. {}", name, tr("chiede di abbinarsi. Codice:"), code, tr("Se è lo stesso sullo schermo dell'altro NAS, abbina."));
                for l in wrap(p, g.w - 28, th.fs_small, &msg) {
                    p.text_raw(g.x + 14, yy, th.fs_small, &l, th.text, Face::Ui, Weight::Regular);
                    yy += lh;
                }
                yy += 6;
                button(p, &th, &mut self.hits, Rect::new(g.x + 14, yy, 110, 30), tr("Abbina"), true, HN_OK);
                button(p, &th, &mut self.hits, Rect::new(g.x + 14 + 118, yy, 110, 30), tr("Rifiuta"), false, HN_NO);
                yy += 36;
            } else {
                let msg = wrap(p, g.w - 28, th.fs_small, tr("Quando un altro NAS HaikuOS si collega qui, compare con un codice da confrontare."));
                for l in &msg {
                    p.text_raw(g.x + 14, yy, th.fs_small, l, th.text2, Face::Ui, Weight::Regular);
                    yy += lh;
                }
                yy += 8;
            }
            for (i, name) in peers.iter().take(8).enumerate() {
                p.text_fit(g.x + 14, yy + 6, th.fs, name, th.text, g.w - 28 - 110, Weight::Regular);
                button(p, &th, &mut self.hits, Rect::new(g.r() - 14 - 100, yy, 100, 28), tr("Rimuovi"), false, HN_RM + i as u16);
                yy += 32;
            }
        }
        g.b() + 12
    }

    fn page_users(&mut self, cx: &mut Ctx, p: &mut Painter, area: Rect, mut y: i32) -> i32 {
        let th = *cx.th;
        let rh = th.row_h + 22;
        let roomy = self.wide_enough(area);
        let n = self.acc.users().len() as i32;
        let g = Rect::new(area.x, y, area.w, rh * n);
        ui::group(p, g, &th);
        for (k, u) in self.acc.users().iter().enumerate() {
            let rr = Rect::new(g.x, g.y + k as i32 * rh, g.w, rh);
            if k > 0 {
                sep(p, &th, g, rr.y);
            }
            if self.sel == Some(u.uid) {
                p.rrect(rr.inset(3), 8, th.sel_soft);
            }
            let c = rgb(COLORS[(u.uid % 6) as usize]);
            p.circle(rr.x + 30, rr.cy(), 15, if u.disabled { th.text3 } else { c });
            p.text_center(Rect::new(rr.x + 15, rr.cy() - 15, 30, 30), th.fs, &initial(&u.name), rgb(0xFFFFFF), Weight::Bold);
            let mut right = rr.r() - 14;
            let mut pills = 0;
            if roomy {
                for (txt, col, on) in [("Disattivato", th.red, u.disabled), ("Amministratore", th.accent, u.admin)] {
                    if on {
                        let w = pill(p, &th, Rect::new(rr.x, rr.y, right - rr.x, rr.h), tr(txt), col);
                        right -= w + 6;
                        pills += w + 6;
                    }
                }
            }
            p.text_fit(rr.x + 58, rr.y + 8, th.fs, &u.name, th.text, rr.w - 72 - pills, Weight::Regular);
            let mut sub: Vec<&str> = Vec::new();
            if !roomy && u.admin {
                sub.push(tr("Amministratore"));
            }
            if !roomy && u.disabled {
                sub.push(tr("Disattivato"));
            }
            sub.push(tr(if u.has_password() { "Password impostata" } else { "Senza password" }));
            p.text_fit(rr.x + 58, rr.y + 10 + th.fs, th.fs_small, &sub.join(" · "), th.text2, rr.w - 72 - pills, Weight::Regular);
            self.hits.area(rr, USR + (u.uid - 1000).min(90) as u16);
        }
        y += g.h + 10;
        // Utente ospite: accesso senza password (qui: sola lettura nelle condivisioni).
        let gr = Rect::new(area.x, y, area.w, rh);
        ui::group(p, gr, &th);
        p.circle(gr.x + 30, gr.cy(), 15, th.text3);
        draw_sym(p, cx.icons, Sym::User, Rect::new(gr.x + 20, gr.cy() - 10, 20, 20), rgb(0xFFFFFF));
        p.text_fit(gr.x + 58, gr.y + 8, th.fs, "Utente ospite", th.text, gr.w - 72, Weight::Regular);
        p.text_fit(gr.x + 58, gr.y + 10 + th.fs, th.fs_small, "Non può entrare nel sistema: vede solo le condivisioni aperte agli ospiti", th.text2, gr.w - 72, Weight::Regular);
        y += gr.h + 14;
        // Azioni sull'utente scelto.
        if let Some((adm, off)) = self.sel.and_then(|u| self.acc.user(u)).map(|u| (u.admin, u.disabled)) {
            let acts = [(if adm { "Togli amministratore" } else { "Rendi amministratore" }, ADMIN), (if off { "Riattiva" } else { "Disattiva" }, OFF), ("Elimina", DEL)];
            let bw = (area.w - 24) / 3;
            for (k, (l, id)) in acts.iter().enumerate() {
                let b = if roomy { Rect::new(area.x + k as i32 * (bw + 12), y, bw, 30) } else { Rect::new(area.x, y + k as i32 * 38, area.w, 30) };
                if *id == DEL && self.confirm == Some(DEL) {
                    p.rrect(b, 6, th.red);
                    p.text_center(b, th.fs, "Premi di nuovo: elimina", rgb(0xFFFFFF), Weight::Bold);
                    self.hits.area(b, DEL);
                } else {
                    button(p, &th, &mut self.hits, b, l, false, *id);
                }
            }
            y += if roomy { 46 } else { 38 * 3 + 8 };
        }
        // Nuovo utente / nuova password.
        let g = Rect::new(area.x, y, area.w, if roomy { 116 } else { 150 });
        ui::group(p, g, &th);
        p.text_fit(g.x + 14, g.y + 10, th.fs_small, "NUOVO UTENTE O NUOVA PASSWORD", th.text2, g.w - 28, Weight::Bold);
        let fw = if roomy { (g.w - 28 - 12) / 2 } else { g.w - 28 };
        for (k, hint) in [(0u8, "Nome"), (1, "Password")] {
            let fr = if roomy { Rect::new(g.x + 14 + k as i32 * (fw + 12), g.y + 34, fw, 30) } else { Rect::new(g.x + 14, g.y + 34 + k as i32 * 36, fw, 30) };
            field(p, &th, &mut self.hits, fr, &self.fields[k as usize], tr(hint), self.focus == Some(k), k == 1, F_BASE + k as u16);
        }
        if roomy {
            button(p, &th, &mut self.hits, Rect::new(g.r() - 14 - 150, g.y + 76, 150, 28), "Crea utente", true, ADD);
            button(p, &th, &mut self.hits, Rect::new(g.r() - 14 - 150 - 160, g.y + 76, 150, 28), "Cambia password", false, NEWPW);
        } else {
            let bw = (g.w - 28 - 8) / 2;
            button(p, &th, &mut self.hits, Rect::new(g.x + 14, g.b() - 40, bw, 28), "Cambia password", false, NEWPW);
            button(p, &th, &mut self.hits, Rect::new(g.r() - 14 - bw, g.b() - 40, bw, 28), "Crea utente", true, ADD);
        }
        y + g.h + 14
    }
}

impl App for Server {
    fn kind(&self) -> AppKind {
        AppKind::Server
    }
    fn title(&self, _fs: &Fs) -> String {
        "Server".into()
    }
    fn size(&self) -> (i32, i32) {
        (820, 560)
    }
    fn min_size(&self) -> (i32, i32) {
        (300, 240)
    }
    fn typing(&self) -> bool {
        self.focus.is_some()
    }
    fn campi(&mut self) -> Vec<&mut TextField> {
        self.fields.iter_mut().collect()
    }
    fn claims(&self, k: Key, m: Mods) -> bool {
        m.ctrl && k == Key::Char('n')
    }
    fn draw(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, _focus: bool) {
        let th = *cx.th;
        self.lato.togli();
        self.hits.clear();
        self.wide = r.w >= WIDE;
        if self.nets_t == 0 || cx.now_ms.wrapping_sub(self.nets_t) > 2000 {
            self.nets = net::schede().iter().map(|s| (s.nome.clone(), net::ip(s.ip))).collect();
            self.nets_t = cx.now_ms.max(1);
        }
        let sb = ui::larghi(p, r.w, [self.wide && !self.chiusa, false])[0];
        let x0 = r.x + sb;
        let area0 = Rect::new(x0, r.y, r.r() - x0, r.h);
        if sb > 0 {
            self.draw_side(cx, p, Rect { w: sb, ..r });
        }
        self.side = self.hits.0.len();
        let area = area0.inset_xy(if self.wide { 20 } else { 12 }, 12);
        self.view = area0;
        let old = p.clip_to(area0);
        let top = area.y - self.scroll;
        let end = if !self.wide && self.list { self.draw_list(cx, p, area, top) } else { self.draw_page(cx, p, area, top) };
        self.total = end + self.scroll - area0.y + 12;
        self.scroll = self.scroll.clamp(0, (self.total - area0.h).max(0));
        ui::scrollbar(p, area0, self.total, area0.h, self.scroll, &th);
        if let Some(&(c, _)) = self.kb.and_then(|i| self.hits.0.get(self.side + i)) {
            p.stroke(c.inset(1), 6, 2, th.accent);
        }
        p.restore(old);
        if !self.note.is_empty() {
            let t = *self.said.get_or_insert(cx.now_ms);
            if cx.now_ms.wrapping_sub(t) < SAID {
                ui::biglietto(p, r, &self.note, false, &th);
            } else {
                self.note.clear();
                self.said = None;
            }
        }
    }
    fn restore(&mut self, saved: &str) {
        self.import(saved);
    }
    fn tick(&mut self, cx: &mut Ctx) -> bool {
        if core::mem::take(&mut self.touched) {
            let now = self.export();
            if now != self.saved {
                self.saved = now.clone();
                cx.reqs.push(Req::ServerSave(now));
            }
        }
        self.said.is_some_and(|t| cx.now_ms.wrapping_sub(t) < SAID + 100) || (self.pane == 0 && (self.wide || !self.list) && cx.now_ms % 60_000 < 40)
    }
    fn wheel(&mut self, _cx: &mut Ctx, x: i32, y: i32, d: i32) {
        if self.lato.wheel(x, y, d) {
            return;
        }
        self.scroll = (self.scroll - d * 24).clamp(0, (self.total - self.view.h).max(0));
    }
    fn down(&mut self, cx: &mut Ctx, x: i32, y: i32, _c: u8, _m: Mods) {
        self.touched = true;
        self.base_salt = cx.salt;
        self.note.clear();
        self.said = None;
        self.kb = None;
        let id = self.hits.at(x, y).or(self.lato.hit(x, y));
        if !matches!(id, Some(30..=34)) {
            self.focus = None;
        }
        match id {
            Some(id) => self.act(cx, id),
            None => self.confirm = None,
        }
    }
    fn key(&mut self, cx: &mut Ctx, k: Key, m: Mods) -> bool {
        self.touched = true;
        self.base_salt = cx.salt;
        if m.ctrl && k == Key::Char('n') {
            self.menu(cx, if self.pane == 1 { M_NEWS } else { M_NEWU });
            return true;
        }
        if m.ctrl || m.alt || m.sup {
            return false;
        }
        if let Some(f) = self.focus {
            return self.type_key(cx, f, k, m);
        }
        let max = (self.total - self.view.h).max(0);
        let page = (self.view.h - 40).max(40);
        match k {
            Key::Esc if !self.wide && !self.list => self.back(),
            Key::Esc if self.kb.is_some() => self.kb = None,
            Key::PgUp => self.scroll = (self.scroll - page).max(0),
            Key::PgDn => self.scroll = (self.scroll + page).min(max),
            Key::Home => self.scroll = 0,
            Key::End => self.scroll = max,
            // Larga e senza fuoco nella pagina: su e giù cambiano pannello.
            Key::Up | Key::Down if self.wide && self.kb.is_none() => {
                let to = if k == Key::Up { self.pane.saturating_sub(1) } else { (self.pane + 1).min(PANES - 1) };
                self.go_pane(to);
            }
            Key::Tab if self.kb.is_none() => self.kb = (self.hits.0.len() > self.side).then_some(0),
            Key::Up | Key::Down | Key::Left | Key::Right | Key::Enter => {
                let cells: Vec<(u16, Rect)> = self.hits.0[self.side..].iter().map(|&(r, id)| (id, r)).collect();
                let (view, total) = (self.view, self.total);
                match ui::focus(&mut self.kb, &cells, k, &mut self.scroll, view, total) {
                    Some(Some(id)) => self.act(cx, id),
                    Some(None) => {}
                    None => return false,
                }
            }
            _ => return false,
        }
        true
    }
    fn menus(&self, _fs: &Fs) -> Vec<Menu> {
        let mut v = alloc::vec![
            MenuItem::new("Nuovo utente…", "Ctrl N", M_NEWU).sym(Sym::Plus),
            MenuItem::new("Nuova condivisione…", "", M_NEWS).sym(Sym::Plus),
            MenuItem::new("Copia l'indirizzo", "", M_ADDR).sym(Sym::Copy).enabled(!self.nets.is_empty()),
            MenuItem::sep(),
        ];
        for (i, n) in NAMES.iter().enumerate() {
            v.push(MenuItem::new(n, "", M_GO + i as u16).on(self.pane == i && (self.wide || !self.list)));
        }
        v.extend([MenuItem::sep(), MenuItem::new("Barra laterale", "F9", M_SIDE).on(self.barra_su())]);
        alloc::vec![("Server", v)]
    }
    fn lati(&self) -> [Option<(u16, bool)>; 3] {
        [Some((M_SIDE, self.barra_su())), None, None]
    }
    fn head(&self) -> Vec<MenuItem> {
        // Non dipende dalla larghezza: l'intestazione si disegna prima della pagina.
        match self.pane {
            1 if !self.list => alloc::vec![MenuItem::new("Nuova condivisione", "", M_NEWS).sym(Sym::Plus)],
            8 if !self.list => alloc::vec![MenuItem::new("Nuovo utente", "Ctrl N", M_NEWU).sym(Sym::Plus)],
            _ => Vec::new(),
        }
    }
    fn menu(&mut self, cx: &mut Ctx, id: u16) {
        self.touched = true;
        match id {
            M_SIDE if self.wide => self.chiusa = !self.chiusa,
            M_SIDE => self.list = !self.list,
            M_NEWU => {
                self.go_pane(8);
                self.focus = Some(0);
            }
            M_NEWS => {
                self.go_pane(1);
                self.focus = Some(2);
            }
            M_ADDR => {
                if let Some((_, ip)) = self.nets.first() {
                    *cx.clip = ip.clone();
                    self.note = "Indirizzo copiato".into();
                }
            }
            g @ M_GO..=1608 => self.go_pane((g - M_GO) as usize),
            _ => {}
        }
    }
}
