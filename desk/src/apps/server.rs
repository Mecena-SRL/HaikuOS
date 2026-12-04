//! Server: pannello per accendere i servizi e gestire utenti e gruppi (stile DSM / macOS Server).
//! La logica sta nel crate `haiku-server`; qui solo la vista. Per ora in memoria: il salvataggio
//! su Kintsugi e il collegamento con la schermata di blocco arrivano dopo.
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
use haiku_server::{Accounts, Registry, Uid};

/// Pannelli della barra laterale: 0 panoramica, 1..=6 categorie, 7 utenti.
const PANES: usize = 8;
const PANE: u16 = 10; // 10..17
const SVC: u16 = 100; // 100..
const USR: u16 = 200; // 200..
const ADD: u16 = 3;
const ADMIN: u16 = 4;
const OFF: u16 = 5;
const DEL: u16 = 6;
const F_NAME: u16 = 7;
const F_PW: u16 = 8;
const NEWPW: u16 = 9;
const COLORS: [u32; 6] = [0x0A84FF, 0x30B0C7, 0xFF9F0A, 0xBF5AF2, 0x34C759, 0xFF453A];

pub struct Server {
    pub acc: Accounts,
    pub reg: Registry,
    /// Chi sta usando il pannello (amministratore).
    pub actor: Uid,
    pane: usize,
    sel: Option<Uid>,
    focus: u8,
    fields: [TextField; 2],
    pub note: String,
    salts: u32,
    hits: Hits,
}

impl Server {
    pub fn new() -> Server {
        let mut acc = Accounts::new();
        // Primo avvio: amministratore senza password, da proteggere subito dal pannello.
        let actor = acc.add_user_with("admin", "", &[0; 16], true, 1).unwrap_or(0);
        Server { acc, reg: Registry::default(), actor, pane: 0, sel: Some(actor), focus: 0, fields: Default::default(), note: String::new(), salts: 1, hits: Hits::default() }
    }

    /// Mostra un pannello (per le anteprime): con `demo` aggiunge utenti di prova.
    pub fn show(&mut self, pane: usize, demo: bool) {
        self.pane = pane.min(PANES - 1);
        if demo {
            let _ = self.acc.add_user_with("mamma", "x", &[1; 16], false, 1);
            let _ = self.acc.add_user_with("ospite", "x", &[2; 16], false, 1);
        } else {
            let adm = self.actor;
            for id in ["firewall", "vpn"] {
                let _ = self.reg.set_enabled(&self.acc, adm, id, true);
            }
        }
    }

    /// Sale unico (non segreto): tempo e contatore. Il generatore casuale del kernel arriverà dopo.
    fn salt(&mut self, now: u32) -> [u8; 16] {
        self.salts = self.salts.wrapping_add(1);
        let mut s = [0u8; 16];
        for (i, b) in s.iter_mut().enumerate() {
            *b = (now.wrapping_mul(2654435761).rotate_left(i as u32 * 5) ^ self.salts.wrapping_mul(40503 + i as u32)) as u8;
        }
        s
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

const NAMES: [&str; PANES] = ["Panoramica", "Condivisione file", "Rete", "Backup e dischi", "Media center", "Cloud personale", "Accesso remoto", "Utenti e gruppi"];
const SYMS: [Sym; PANES] = [Sym::Home, Sym::Folder, Sym::Wifi, Sym::Disk, Sym::Film, Sym::Share, Sym::Display, Sym::User];
const TILE: [u32; PANES] = [0x8E8E93, 0x0A84FF, 0x30B0C7, 0xFF9F0A, 0xFF453A, 0xBF5AF2, 0x34C759, 0x5E5CE6];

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
            if i == 7 {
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
            if i >= 1 && i <= 6 {
                let n = services::CATALOG.iter().filter(|s| s.cat == Cat::ALL[i - 1] && self.reg.is_on(s.id)).count();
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
                if self.acc.users().iter().any(|u| u.admin && !u.has_password()) {
                    let g = Rect::new(area.x, y, area.w, rh);
                    ui::group(p, g, &th);
                    p.rrect(Rect::new(g.x + 14, g.cy() - 10, 20, 20), 10, rgb(0xFF9F0A));
                    p.text_center(Rect::new(g.x + 14, g.cy() - 10, 20, 20), th.fs, "!", rgb(0xFFFFFF), Weight::Bold);
                    p.text_m(g.x + 46, g.y + 8, th.fs, "L'amministratore non ha password", th.text);
                    p.text(g.x + 46, g.y + 10 + th.fs, th.fs_small, "Impostala in Utenti e gruppi prima di accendere i servizi.", th.text2);
                }
            }
            1..=6 => {
                let cat = Cat::ALL[self.pane - 1];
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
                    p.text_m(rr.x + 58, rr.y + 8, th.fs, s.name, th.text);
                    p.text_fit(rr.x + 58, rr.y + 10 + th.fs, th.fs_small, s.about, th.text2, rr.w - 220, Weight::Regular);
                    let on = self.reg.is_on(s.id);
                    let tg = Rect::new(rr.r() - 52, rr.y, 38, rr.h);
                    if s.ready {
                        ui::toggle(p, tg, on, &th);
                        let port = self.reg.port(s.id);
                        let label = if on { "Acceso" } else { "Spento" };
                        let col = if on { th.green } else { th.text3 };
                        Self::pill(p, &th, Rect::new(rr.x, rr.y, rr.w - 62, rr.h), &if port != 0 { format!("{label} · {port}") } else { label.into() }, col);
                        self.hits.area(tg, SVC + i as u16);
                    } else {
                        Self::pill(p, &th, Rect::new(rr.x, rr.y, rr.w - 14, rr.h), "In arrivo", th.text3);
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
                y += g.h + 18;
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
                    self.hits.area(fr, F_NAME + k as u16);
                }
                self.hits.button(p, &th, Rect::new(g.r() - 14 - 150, g.y + 76, 150, 28), "Crea utente", true, ADD);
                self.hits.button(p, &th, Rect::new(g.r() - 14 - 150 - 160, g.y + 76, 150, 28), "Cambia password", false, NEWPW);
            }
        }
    }
    fn down(&mut self, cx: &mut Ctx, x: i32, y: i32, _c: u8, _m: Mods) {
        self.note.clear();
        match self.hits.at(x, y) {
            Some(c @ 10..=17) => self.pane = (c - PANE) as usize,
            Some(ADD) => self.add_user(cx.now_ms),
            Some(a @ (ADMIN | OFF | DEL | NEWPW)) => self.user_action(a),
            Some(f @ (F_NAME | F_PW)) => self.focus = (f - F_NAME) as u8,
            Some(s @ 100..=199) => self.toggle_service((s - SVC) as usize),
            Some(u) if u >= USR => self.sel = Some(1000 + (u - USR) as u32),
            _ => {}
        }
    }
    fn key(&mut self, cx: &mut Ctx, k: Key, m: Mods) -> bool {
        if self.pane != 7 {
            return false;
        }
        match k {
            Key::Tab => self.focus = (self.focus + 1) % 2,
            Key::Enter => self.add_user(cx.now_ms),
            _ => return self.fields[self.focus as usize].key(k, m),
        }
        true
    }
}
