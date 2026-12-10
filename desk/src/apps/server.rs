//! Server: pannello per accendere i servizi e gestire utenti e gruppi (stile DSM / macOS Server).
//! La logica sta nei crate `haiku-server` e `haiku-accounts`; qui solo la vista. Gli utenti sono
//! quelli del sistema: la scrivania li passa con `restore` e li riprende da `Req::ServerSave`.
use super::mini::{self, Hits};
use crate::app::*;
use crate::fs::Fs;
use crate::geom::*;
use crate::input::{Key, Mods};
use crate::paint::Painter;
use crate::icons::{draw_sym, Sym};
use crate::text::Weight;
use crate::ui::{self, TextField};
use alloc::format;
use alloc::string::ToString;
use alloc::string::String;
use haiku_server::services::{self, Cat};
use alloc::vec::Vec;
use haiku_server::users::Error;
use haiku_server::shares::{Access, ShareError};
use haiku_server::services::Who;
use haiku_server::{Accounts, Registry, Shares, Uid};

/// Pannelli della barra laterale: 0 panoramica, 1 condivisioni, 2..=7 categorie, 8 utenti.
const PANES: usize = 9;
const PANE: u16 = 10; // 10..=18
const SVC: u16 = 100; // 100..
const USR: u16 = 200; // 200..
const ADD: u16 = 3;
const ADMIN: u16 = 4;
const OFF: u16 = 5;
const DEL: u16 = 6;
const NEWPW: u16 = 9;
const GUEST: u16 = 20;
const SH_DEL: u16 = 21;
const SH_ADD: u16 = 22;
const SH_DISK: u16 = 23;
const F_BASE: u16 = 30; // 30..=33: nome utente, password, nome condivisione, percorso
const ACC: u16 = 300; // 300..=599: utente * 3 + livello
const SHR: u16 = 600; // 600..
const COLORS: [u32; 6] = [0x0A84FF, 0x30B0C7, 0xFF9F0A, 0xBF5AF2, 0x34C759, 0xFF453A];

pub struct Server {
    pub acc: Accounts,
    pub reg: Registry,
    /// Chi sta usando il pannello (amministratore).
    pub actor: Uid,
    pane: usize,
    sel: Option<Uid>,
    focus: u8,
    fields: [TextField; 4],
    pub shares: Shares,
    share_sel: Option<String>,
    new_disk: bool,
    pub note: String,
    salts: u32,
    /// Sale casuale del kernel (aggiornato a ogni clic) e ultimo testo salvato.
    base_salt: [u8; 16],
    saved: String,
    touched: bool,
    hits: Hits,
}

impl Server {
    pub fn new() -> Server {
        // Primo avvio: amministratore senza password, da proteggere subito dal pannello.
        let acc = Accounts::first_boot();
        let actor = acc.first_admin();
        Server { acc, reg: Registry::default(), actor, pane: 0, sel: Some(actor), focus: 0, fields: Default::default(), shares: Shares::default(), share_sel: None, new_disk: false, note: String::new(), salts: 1, base_salt: [0; 16], saved: String::new(), touched: false, hits: Hits::default() }
    }

    /// Mostra un pannello (per le anteprime): con `demo` aggiunge utenti di prova.
    pub fn show(&mut self, pane: usize, demo: bool) {
        self.pane = pane.min(PANES - 1);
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

    fn say(&mut self, r: Result<(), Error>, ok: &str) {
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
        self.say(r, "Utente creato");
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
            Ok(()) if on => format!("{} acceso", s.name),
            Ok(()) => format!("{} spento", s.name),
            Err(services::SvcError::NotReady) => format!("{}: non ancora disponibile", s.name),
            Err(services::SvcError::PortBusy) => "Porta già usata da un altro servizio".into(),
            Err(services::SvcError::Denied) => "Serve un amministratore".into(),
            Err(_) => "Non riuscito".into(),
        };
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
        self.say(r, "Fatto");
    }
}

const NAMES: [&str; PANES] = ["Panoramica", "Condivisioni", "Condivisione file", "Rete", "Backup e dischi", "Media center", "Cloud personale", "Accesso remoto", "Utenti e gruppi"];
const SYMS: [Sym; PANES] = [Sym::Home, Sym::Share, Sym::Folder, Sym::Wifi, Sym::Disk, Sym::Film, Sym::Share, Sym::Display, Sym::User];
const TILE: [u32; PANES] = [0x8E8E93, 0x34C759, 0x0A84FF, 0x30B0C7, 0xFF9F0A, 0xFF453A, 0xBF5AF2, 0x34C759, 0x5E5CE6];

impl Server {
    fn pill(p: &mut Painter, th: &crate::theme::Theme, r: Rect, text: &str, col: Color) {
        let w = p.text_w(th.fs_small, text) + 16;
        let b = Rect::new(r.r() - w, r.cy() - (th.fs_small + 8) / 2, w, th.fs_small + 8);
        p.rrect(b, b.h / 2, rgba(col & 0xFFFFFF, 46));
        p.text_center(b, th.fs_small, text, col, Weight::Medium);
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
    fn sidebar(&self) -> i32 {
        210
    }
    fn has_toolbar(&self) -> bool {
        true
    }
    fn toolbar(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect) {
        let th = cx.th;
        p.text_b(r.x + 14, r.y + (r.h - th.fs_title * 5 / 4) / 2, th.fs_title, NAMES[self.pane], th.text);
        if !self.note.is_empty() {
            let w = p.text_w(th.fs_small, &self.note);
            p.text(r.r() - w - 16, r.y + (r.h - th.fs_small * 5 / 4) / 2, th.fs_small, &self.note, th.text2);
        }
    }
    fn draw(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, _focus: bool) {
        let th = *cx.th;
        self.hits.clear();
        // Barra laterale.
        let sb = 210;
        let mut y = r.y + 6;
        let me = self.acc.user(self.actor).map(|u| u.name.clone()).unwrap_or_default();
        p.circle(r.x + 30, y + 18, 16, rgb(COLORS[0]));
        p.text_center(Rect::new(r.x + 14, y + 2, 32, 32), th.fs, &me.chars().next().map(|c| c.to_ascii_uppercase()).unwrap_or('?').to_string(), rgb(0xFFFFFF), Weight::Bold);
        p.text_m(r.x + 54, y + 6, th.fs, &me, th.text);
        p.text(r.x + 54, y + 8 + th.fs, th.fs_small, "Amministratore", th.text2);
        y += 50;
        for i in 0..PANES {
            if i == 8 {
                p.fill(Rect::new(r.x + 14, y, sb - 28, 1), th.sep);
                y += 8;
            }
            let ir = Rect::new(r.x + 8, y, sb - 16, th.row_h + 2);
            let on = self.pane == i;
            if on {
                p.rrect(ir, 6, th.accent);
            }
            let k = th.row_h - 6;
            let ib = Rect::new(ir.x + 6, ir.y + (ir.h - k) / 2, k, k);
            p.rrect(ib, 5, rgb(TILE[i]));
            draw_sym(p, cx.icons, SYMS[i], ib.inset(k / 5), rgb(0xFFFFFF));
            p.text_fit(ib.r() + 8, ir.y + (ir.h - th.fs * 5 / 4) / 2, th.fs, NAMES[i], if on { rgb(0xFFFFFF) } else { th.text }, ir.w - k - 20, Weight::Regular);
            if i >= 2 && i <= 7 {
                let n = services::CATALOG.iter().filter(|s| s.cat == Cat::ALL[i - 2] && self.reg.is_on(s.id)).count();
                if n > 0 {
                    p.circle(ir.r() - 14, ir.cy(), 4, if on { rgb(0xFFFFFF) } else { th.green });
                }
            }
            self.hits.area(ir, PANE + i as u16);
            y += th.row_h + 4;
        }
        // Contenuto.
        let area = Rect::new(r.x + sb + 1, r.y, r.w - sb - 1, r.h).inset_xy(20, 14);
        let rh = th.row_h + 22;
        let mut y = area.y;
        match self.pane {
            0 => {
                let on = self.reg.count_on();
                let users = self.acc.users().len();
                let admins = self.acc.users().iter().filter(|u| u.admin).count();
                let cw = (area.w - 24) / 3;
                for (i, (n, l, col)) in [(on, "Servizi accesi", th.green), (users, "Utenti", th.accent), (admins, "Amministratori", rgb(0xFF9F0A))].iter().enumerate() {
                    let c = Rect::new(area.x + i as i32 * (cw + 12), y, cw, 84);
                    ui::group(p, c, &th);
                    p.rrect(Rect::new(c.x + 14, c.y + 14, 4, 24), 2, *col);
                    p.text_ex(c.x + 26, c.y + 8, th.fs_title * 2, &n.to_string(), th.text, crate::text::Face::Ui, Weight::Bold);
                    p.text(c.x + 14, c.b() - th.fs_small * 2 - 4, th.fs_small, l, th.text2);
                }
                y += 84 + 18;
                p.text_m(area.x + 4, y, th.fs_small, "ATTIVI ORA", th.text2);
                y += th.fs_small + 10;
                let active: Vec<usize> = (0..services::CATALOG.len()).filter(|&i| self.reg.is_on(services::CATALOG[i].id)).collect();
                if active.is_empty() {
                    let g = Rect::new(area.x, y, area.w, rh * 2);
                    ui::group(p, g, &th);
                    p.text_center(g, th.fs, "Nessun servizio acceso. Scegli una categoria a sinistra.", th.text2, Weight::Regular);
                    y += rh * 2 + 18;
                } else {
                    let g = Rect::new(area.x, y, area.w, rh * active.len() as i32);
                    ui::group(p, g, &th);
                    for (k, &i) in active.iter().enumerate() {
                        let s = &services::CATALOG[i];
                        let rr = Rect::new(g.x, g.y + k as i32 * rh, g.w, rh);
                        if k > 0 {
                            p.fill(Rect::new(rr.x + 14, rr.y, rr.w - 28, 1), th.sep);
                        }
                        p.circle(rr.x + 20, rr.cy(), 5, th.green);
                        p.text_m(rr.x + 36, rr.y + 8, th.fs, s.name, th.text);
                        p.text(rr.x + 36, rr.y + 10 + th.fs, th.fs_small, s.about, th.text2);
                        let port = self.reg.port(s.id);
                        if port != 0 {
                            Self::pill(p, &th, Rect::new(rr.x, rr.y, rr.w - 14, rr.h), &format!("porta {port}"), th.text2);
                        }
                    }
                    y += g.h + 18;
                }
                {
                    let g = Rect::new(area.x, y, area.w, rh);
                    ui::group(p, g, &th);
                    p.text_m(g.x + 14, g.y + 8, th.fs, "Nome host locale", th.text);
                    p.text(g.x + 14, g.y + 10 + th.fs, th.fs_small, "Gli altri computer della rete raggiungono il server con questo nome", th.text2);
                    let n = "haiku-server.local";
                    let w = p.text_w(th.fs, n);
                    p.text(g.r() - w - 14, g.cy() - th.fs * 5 / 8, th.fs, n, th.text2);
                    y += g.h + 14;
                }
                if self.acc.users().iter().any(|u| u.admin && !u.has_password()) {
                    let g = Rect::new(area.x, y, area.w, rh);
                    ui::group(p, g, &th);
                    p.rrect(Rect::new(g.x + 14, g.cy() - 10, 20, 20), 10, rgb(0xFF9F0A));
                    p.text_center(Rect::new(g.x + 14, g.cy() - 10, 20, 20), th.fs, "!", rgb(0xFFFFFF), Weight::Bold);
                    p.text_m(g.x + 46, g.y + 8, th.fs, "L'amministratore non ha password", th.text);
                    p.text(g.x + 46, g.y + 10 + th.fs, th.fs_small, "Impostala in Utenti e gruppi prima di accendere i servizi.", th.text2);
                }
            }
            1 => {
                let n = self.shares.list().len() as i32;
                if n == 0 {
                    let g = Rect::new(area.x, y, area.w, rh * 2);
                    ui::group(p, g, &th);
                    p.text_center(g, th.fs, "Nessuna condivisione. Creane una qui sotto: un disco o una cartella.", th.text2, Weight::Regular);
                    y += g.h + 16;
                } else {
                    let g = Rect::new(area.x, y, area.w, rh * n);
                    ui::group(p, g, &th);
                    for (k, sh) in self.shares.list().iter().enumerate() {
                        let rr = Rect::new(g.x, g.y + k as i32 * rh, g.w, rh);
                        if k > 0 {
                            p.fill(Rect::new(rr.x + 14, rr.y, rr.w - 28, 1), th.sep);
                        }
                        if self.share_sel.as_deref() == Some(sh.name.as_str()) {
                            p.rrect(rr.inset(3), 8, th.sel_soft);
                        }
                        let t = Rect::new(rr.x + 14, rr.cy() - 16, 32, 32);
                        p.rrect(t, 8, rgb(if sh.disk { 0xFF9F0A } else { 0x0A84FF }));
                        draw_sym(p, cx.icons, if sh.disk { Sym::Disk } else { Sym::Folder }, t.inset(7), rgb(0xFFFFFF));
                        p.text_m(rr.x + 58, rr.y + 8, th.fs, &sh.name, th.text);
                        p.text_fit(rr.x + 58, rr.y + 10 + th.fs, th.fs_small, &sh.path, th.text2, rr.w - 230, Weight::Regular);
                        let people = sh.entries.iter().filter(|e| e.1 != Access::None).count();
                        let txt = if sh.guest { format!("{people} + ospiti") } else { format!("{people} con accesso") };
                        Self::pill(p, &th, Rect::new(rr.x, rr.y, rr.w - 14, rr.h), &txt, if sh.guest { rgb(0xFF9F0A) } else { th.text2 });
                        self.hits.area(rr, SHR + k as u16);
                    }
                    y += g.h + 14;
                }
                // Chi può usare la condivisione scelta.
                if let Some(name) = self.share_sel.clone().filter(|n| self.shares.get(n).is_some()) {
                    let users: Vec<(String, u32)> = self.acc.users().iter().map(|u| (u.name.clone(), u.uid)).collect();
                    let rh2 = 38;
                    let g = Rect::new(area.x, y, area.w, 30 + rh2 * (users.len() as i32 + 1));
                    ui::group(p, g, &th);
                    p.text_m(g.x + 14, g.y + 10, th.fs_small, &format!("CHI PUÒ USARE «{}»", name.to_uppercase()), th.text2);
                    for (k, (un, uid)) in users.iter().enumerate() {
                        let rr = Rect::new(g.x, g.y + 30 + k as i32 * rh2, g.w, rh2);
                        p.circle(rr.x + 28, rr.cy(), 11, rgb(COLORS[(*uid % 6) as usize]));
                        p.text_center(Rect::new(rr.x + 17, rr.cy() - 11, 22, 22), th.fs_small, &un.chars().next().unwrap_or('?').to_ascii_uppercase().to_string(), rgb(0xFFFFFF), Weight::Bold);
                        p.text(rr.x + 48, rr.cy() - th.fs * 5 / 8, th.fs, un, th.text);
                        let cur = self.shares.explicit(&name, *uid);
                        let w = 92;
                        for (l, lab) in ["Nessuno", "Lettura", "Scrittura"].iter().enumerate() {
                            let b = Rect::new(rr.r() - 14 - (3 - l as i32) * (w + 4), rr.cy() - 13, w, 26);
                            let on = cur == Some([Access::None, Access::Read, Access::ReadWrite][l]);
                            p.rrect(b, 6, if on { if l == 0 { th.red } else { th.accent } } else { th.control });
                            p.text_center(b, th.fs_small, lab, if on { rgb(0xFFFFFF) } else { th.text }, Weight::Medium);
                            self.hits.area(b, ACC + (k * 3 + l) as u16);
                        }
                    }
                    let rr = Rect::new(g.x, g.y + 30 + users.len() as i32 * rh2, g.w, rh2);
                    p.fill(Rect::new(rr.x + 14, rr.y, rr.w - 28, 1), th.sep);
                    p.text(rr.x + 14, rr.cy() - th.fs * 5 / 8, th.fs, "Ospiti senza password (sola lettura)", th.text);
                    let on = self.shares.get(&name).is_some_and(|s| s.guest);
                    let tg = Rect::new(rr.r() - 52, rr.y, 38, rr.h);
                    ui::toggle(p, tg, on, &th);
                    self.hits.area(tg, GUEST);
                    y += g.h + 10;
                    self.hits.button(p, &th, Rect::new(area.r() - 170, y, 170, 28), "Rimuovi condivisione", false, SH_DEL);
                    y += 40;
                }
                // Nuova condivisione.
                let g = Rect::new(area.x, y, area.w, 116);
                ui::group(p, g, &th);
                p.text_m(g.x + 14, g.y + 10, th.fs_small, "NUOVA CONDIVISIONE", th.text2);
                let fw = (g.w - 28 - 12) / 2;
                for (k, hint) in [(2u8, "Nome"), (3, "Percorso, es. /dischi/dati")] {
                    let fr = Rect::new(g.x + 14 + (k as i32 - 2) * (fw + 12), g.y + 34, fw, 30);
                    mini::field(p, &th, fr, &self.fields[k as usize].text, hint, self.focus == k);
                    self.hits.area(fr, F_BASE + k as u16);
                }
                self.hits.button(p, &th, Rect::new(g.x + 14, g.y + 76, 150, 28), if self.new_disk { "Disco intero" } else { "Cartella" }, false, SH_DISK);
                self.hits.button(p, &th, Rect::new(g.r() - 14 - 150, g.y + 76, 150, 28), "Condividi", true, SH_ADD);
            }
            2..=7 => {
                let cat = Cat::ALL[self.pane - 2];
                let list: Vec<usize> = (0..services::CATALOG.len()).filter(|&i| services::CATALOG[i].cat == cat).collect();
                let g = Rect::new(area.x, y, area.w, rh * list.len() as i32);
                ui::group(p, g, &th);
                for (k, &i) in list.iter().enumerate() {
                    let s = &services::CATALOG[i];
                    let rr = Rect::new(g.x, g.y + k as i32 * rh, g.w, rh);
                    if k > 0 {
                        p.fill(Rect::new(rr.x + 14, rr.y, rr.w - 28, 1), th.sep);
                    }
                    let t = Rect::new(rr.x + 14, rr.cy() - 16, 32, 32);
                    p.rrect(t, 8, rgb(if s.ready { TILE[self.pane] } else { 0xAEAEB2 }));
                    p.text_center(t, th.fs, &s.name.chars().next().unwrap_or(' ').to_string(), rgb(0xFFFFFF), Weight::Bold);
                    let on = self.reg.is_on(s.id);
                    let port = self.reg.port(s.id);
                    p.text_m(rr.x + 58, rr.y + 8, th.fs, s.name, th.text);
                    let (dot, label) = if !s.ready { (th.text3, "In arrivo") } else if on { (th.green, "Attivo") } else { (th.red, "Non attivo") };
                    p.circle(rr.x + 63, rr.y + 10 + th.fs + th.fs_small / 2 + 1, 4, dot);
                    let st = if on && port != 0 { format!("{label} · porta {port} · {}", s.about) } else { format!("{label} · {}", s.about) };
                    p.text_fit(rr.x + 74, rr.y + 10 + th.fs, th.fs_small, &st, th.text2, rr.w - 220, Weight::Regular);
                    // Info (i) a destra, come nelle Impostazioni di Mac.
                    let ic = Rect::new(rr.r() - 14 - 20, rr.cy() - 10, 20, 20);
                    p.ring(ic.cx(), ic.cy(), 9, 1, th.text3);
                    p.text_center(ic, th.fs_small, "i", th.text3, Weight::Medium);
                    if s.ready {
                        let tg = Rect::new(ic.x - 52, rr.y, 38, rr.h);
                        ui::toggle(p, tg, on, &th);
                        self.hits.area(tg, SVC + i as u16);
                    } else {
                        self.hits.area(rr, SVC + i as u16);
                    }
                }
            }
            _ => {
                let n = self.acc.users().len() as i32;
                let g = Rect::new(area.x, y, area.w, rh * n);
                ui::group(p, g, &th);
                for (k, u) in self.acc.users().iter().enumerate() {
                    let rr = Rect::new(g.x, g.y + k as i32 * rh, g.w, rh);
                    if k > 0 {
                        p.fill(Rect::new(rr.x + 14, rr.y, rr.w - 28, 1), th.sep);
                    }
                    if self.sel == Some(u.uid) {
                        p.rrect(rr.inset(3), 8, th.sel_soft);
                    }
                    let c = rgb(COLORS[(u.uid % 6) as usize]);
                    p.circle(rr.x + 30, rr.cy(), 15, if u.disabled { th.text3 } else { c });
                    p.text_center(Rect::new(rr.x + 15, rr.cy() - 15, 30, 30), th.fs, &u.name.chars().next().unwrap_or('?').to_ascii_uppercase().to_string(), rgb(0xFFFFFF), Weight::Bold);
                    p.text_m(rr.x + 58, rr.y + 8, th.fs, &u.name, th.text);
                    let sub = if u.has_password() { "Password impostata" } else { "Senza password" };
                    p.text(rr.x + 58, rr.y + 10 + th.fs, th.fs_small, sub, th.text2);
                    let mut right = rr.r() - 14;
                    for (txt, col, on) in [("Disattivato", th.red, u.disabled), ("Amministratore", th.accent, u.admin)] {
                        if on {
                            let w = p.text_w(th.fs_small, txt) + 16;
                            Self::pill(p, &th, Rect::new(rr.x, rr.y, right - rr.x, rr.h), txt, col);
                            right -= w + 6;
                        }
                    }
                    self.hits.area(rr, USR + (u.uid - 1000).min(700) as u16);
                }
                y += g.h + 10;
                // Utente ospite: come su Mac, accesso senza password (qui: sola lettura nelle condivisioni).
                let gr = Rect::new(area.x, y, area.w, rh);
                ui::group(p, gr, &th);
                p.circle(gr.x + 30, gr.cy(), 15, th.text3);
                draw_sym(p, cx.icons, Sym::User, Rect::new(gr.x + 20, gr.cy() - 10, 20, 20), rgb(0xFFFFFF));
                p.text_m(gr.x + 58, gr.y + 8, th.fs, "Utente ospite", th.text);
                p.text(gr.x + 58, gr.y + 10 + th.fs, th.fs_small, "Non può entrare nel sistema: vede solo le condivisioni aperte agli ospiti", th.text2);
                y += gr.h + 14;
                // Azioni sull'utente scelto.
                if let Some((adm, off)) = self.sel.and_then(|u| self.acc.user(u)).map(|u| (u.admin, u.disabled)) {
                    let bw = (area.w - 24) / 3;
                    for (k, (l, id)) in [(if adm { "Togli amministratore" } else { "Rendi amministratore" }, ADMIN), (if off { "Riattiva" } else { "Disattiva" }, OFF), ("Elimina", DEL)].iter().enumerate() {
                        self.hits.button(p, &th, Rect::new(area.x + k as i32 * (bw + 12), y, bw, 30), l, false, *id);
                    }
                    y += 46;
                }
                // Nuovo utente / nuova password.
                let g = Rect::new(area.x, y, area.w, 116);
                ui::group(p, g, &th);
                p.text_m(g.x + 14, g.y + 10, th.fs_small, "NUOVO UTENTE O NUOVA PASSWORD", th.text2);
                let fw = (g.w - 28 - 12) / 2;
                for (k, hint) in [(0u8, "Nome"), (1, "Password")] {
                    let fr = Rect::new(g.x + 14 + k as i32 * (fw + 12), g.y + 34, fw, 30);
                    let shown: String = if k == 1 { "•".repeat(self.fields[1].text.chars().count()) } else { self.fields[0].text.clone() };
                    mini::field(p, &th, fr, &shown, hint, self.focus == k);
                    self.hits.area(fr, F_BASE + k as u16);
                }
                self.hits.button(p, &th, Rect::new(g.r() - 14 - 150, g.y + 76, 150, 28), "Crea utente", true, ADD);
                self.hits.button(p, &th, Rect::new(g.r() - 14 - 150 - 160, g.y + 76, 150, 28), "Cambia password", false, NEWPW);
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
        false
    }
    fn down(&mut self, cx: &mut Ctx, x: i32, y: i32, _c: u8, _m: Mods) {
        self.touched = true;
        self.base_salt = cx.salt;
        self.note.clear();
        match self.hits.at(x, y) {
            Some(c @ 10..=18) => self.pane = (c - PANE) as usize,
            Some(ADD) => self.add_user(cx.now_ms),
            Some(a @ (ADMIN | OFF | DEL | NEWPW)) => self.user_action(a),
            Some(f @ 30..=33) => self.focus = (f - F_BASE) as u8,
            Some(SH_ADD) => self.add_share(),
            Some(SH_DISK) => self.new_disk = !self.new_disk,
            Some(SH_DEL) => {
                if let Some(n) = self.share_sel.take() {
                    let r = self.shares.remove(&self.acc, self.actor, &n);
                    self.note = if r.is_ok() { "Condivisione rimossa".into() } else { "Non riuscito".into() };
                }
            }
            Some(GUEST) => {
                if let Some(n) = self.share_sel.clone() {
                    let on = self.shares.get(&n).is_some_and(|s| s.guest);
                    let _ = self.shares.set_guest(&self.acc, self.actor, &n, !on);
                }
            }
            Some(a @ 300..=599) => self.set_level(((a - ACC) / 3) as usize, ((a - ACC) % 3) as usize),
            Some(h @ 600..=999) => self.share_sel = self.shares.list().get((h - SHR) as usize).map(|s| s.name.clone()),
            Some(s @ 100..=199) => self.toggle_service((s - SVC) as usize),
            Some(u @ 200..=299) => self.sel = Some(1000 + (u - USR) as u32),
            _ => {}
        }
    }
    fn key(&mut self, cx: &mut Ctx, k: Key, m: Mods) -> bool {
        self.touched = true;
        self.base_salt = cx.salt;
        let (lo, hi) = match self.pane {
            1 => (2u8, 4u8),
            8 => (0, 2),
            _ => return false,
        };
        if self.focus < lo || self.focus >= hi {
            self.focus = lo;
        }
        match k {
            Key::Tab => self.focus = if self.focus + 1 >= hi { lo } else { self.focus + 1 },
            Key::Enter if self.pane == 1 => self.add_share(),
            Key::Enter => self.add_user(cx.now_ms),
            _ => return self.fields[self.focus as usize].key(k, m),
        }
        true
    }
}
