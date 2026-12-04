//! Server: pannello per accendere i servizi e gestire utenti e gruppi (stile DSM / macOS Server).
//! La logica sta nel crate `haiku-server`; qui solo la vista. Per ora in memoria: il salvataggio
//! su Kintsugi e il collegamento con la schermata di blocco arrivano dopo.
use super::mini::{self, Hits};
use crate::app::*;
use crate::fs::Fs;
use crate::geom::*;
use crate::input::{Key, Mods};
use crate::paint::Painter;
use crate::ui::{self, TextField};
use alloc::format;
use alloc::string::String;
use haiku_server::services::{self, Cat};
use haiku_server::users::Error;
use haiku_server::{Accounts, Registry, Uid};

const TAB_SERVICES: u16 = 1;
const TAB_USERS: u16 = 2;
const CAT: u16 = 10; // 10..15
const SVC: u16 = 100; // 100..
const USR: u16 = 200; // 200..
const ADD: u16 = 3;
const ADMIN: u16 = 4;
const OFF: u16 = 5;
const DEL: u16 = 6;
const F_NAME: u16 = 7;
const F_PW: u16 = 8;

pub struct Server {
    pub acc: Accounts,
    pub reg: Registry,
    /// Chi sta usando il pannello (amministratore).
    pub actor: Uid,
    tab: u16,
    cat: usize,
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
        Server { acc, reg: Registry::default(), actor, tab: TAB_SERVICES, cat: 0, sel: Some(actor), focus: 0, fields: Default::default(), note: String::new(), salts: 1, hits: Hits::default() }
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
            OFF => self.acc.set_disabled(u.0, !u.2),
            _ => self.acc.remove_user(u.0).map(|_| self.sel = None),
        };
        self.say(r, "Fatto");
    }
}

impl App for Server {
    fn kind(&self) -> AppKind {
        AppKind::Server
    }
    fn title(&self, _fs: &Fs) -> String {
        String::new()
    }
    fn size(&self) -> (i32, i32) {
        (760, 520)
    }
    fn draw(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, _focus: bool) {
        let th = *cx.th;
        self.hits.clear();
        let y = mini::header(p, &th, r, "Server");
        let note = if self.note.is_empty() { format!("{} servizi accesi", self.reg.count_on()) } else { self.note.clone() };
        p.text_fit(r.x + 130, r.y + 14, th.fs_small, &note, th.text2, r.w - 150, crate::text::Weight::Regular);
        let tabs = [(TAB_SERVICES, "Servizi"), (TAB_USERS, "Utenti e gruppi")];
        for (k, (id, l)) in tabs.iter().enumerate() {
            self.hits.button(p, &th, Rect::new(r.x + 16 + k as i32 * 150, y, 140, 28), l, self.tab == *id, *id);
        }
        let y = y + 40;
        if self.tab == TAB_SERVICES {
            let lw = 190;
            for (i, c) in Cat::ALL.iter().enumerate() {
                let rr = Rect::new(r.x + 12, y + i as i32 * (th.fs * 2 + 6), lw, th.fs * 2);
                mini::row(p, &th, rr, c.name(), "", self.cat == i);
                self.hits.area(rr, CAT + i as u16);
            }
            let x = r.x + lw + 28;
            let mut yy = y;
            for (i, s) in services::CATALOG.iter().enumerate().filter(|(_, s)| s.cat == Cat::ALL[self.cat]) {
                let rr = Rect::new(x, yy, r.r() - x - 16, th.fs * 3 + 6);
                let sub = if s.ready { format!("{} · porta {}", s.about, self.reg.port(s.id)).replace(" · porta 0", "") } else { format!("{} · in arrivo", s.about) };
                mini::row(p, &th, rr, s.name, &sub, false);
                ui::toggle(p, Rect::new(rr.r() - 44, rr.y, 34, rr.h), self.reg.is_on(s.id), &th);
                self.hits.area(rr, SVC + i as u16);
                yy += rr.h + 4;
            }
        } else {
            let lw = r.w * 45 / 100;
            let mut yy = y;
            for u in self.acc.users() {
                let rr = Rect::new(r.x + 12, yy, lw - 12, th.fs * 3);
                let sub = format!("{}{}", if u.admin { "amministratore" } else { "utente" }, if u.disabled { " · disattivato" } else { "" });
                mini::row(p, &th, rr, &u.name, &sub, self.sel == Some(u.uid));
                self.hits.area(rr, USR + (u.uid - 1000).min(700) as u16);
                yy += rr.h + 2;
            }
            let fx = r.x + lw + 12;
            let fw = r.r() - fx - 16;
            p.text_b(fx, y, th.fs, "Nuovo utente", th.text2);
            for (k, hint) in [(0u8, "Nome"), (1, "Password")] {
                let fr = Rect::new(fx, y + th.fs + 10 + k as i32 * 40, fw, 30);
                let shown: String = if k == 1 { "•".repeat(self.fields[1].text.chars().count()) } else { self.fields[0].text.clone() };
                mini::field(p, &th, fr, &shown, hint, self.focus == k);
                self.hits.area(fr, F_NAME + k as u16);
            }
            let by = y + th.fs + 100;
            self.hits.button(p, &th, Rect::new(fx + fw - 100, by, 100, 28), "Crea", true, ADD);
            let sel = self.sel.and_then(|u| self.acc.user(u)).map(|u| (u.admin, u.disabled));
            if let Some((adm, off)) = sel {
                let by = by + 48;
                p.text_b(fx, by, th.fs, "Utente selezionato", th.text2);
                self.hits.button(p, &th, Rect::new(fx, by + 28, fw, 28), if adm { "Togli amministratore" } else { "Rendi amministratore" }, false, ADMIN);
                self.hits.button(p, &th, Rect::new(fx, by + 62, fw, 28), if off { "Riattiva" } else { "Disattiva" }, false, OFF);
                self.hits.button(p, &th, Rect::new(fx, by + 96, fw, 28), "Elimina", false, DEL);
            }
        }
    }
    fn down(&mut self, cx: &mut Ctx, x: i32, y: i32, _c: u8, _m: Mods) {
        self.note.clear();
        match self.hits.at(x, y) {
            Some(t @ (TAB_SERVICES | TAB_USERS)) => self.tab = t,
            Some(c @ 10..=15) => self.cat = (c - CAT) as usize,
            Some(ADD) => self.add_user(cx.now_ms),
            Some(a @ (ADMIN | OFF | DEL)) => self.user_action(a),
            Some(f @ (F_NAME | F_PW)) => self.focus = (f - F_NAME) as u8,
            Some(s @ 100..=199) => self.toggle_service((s - SVC) as usize),
            Some(u) if u >= USR => self.sel = Some(1000 + (u - USR) as u32),
            _ => {}
        }
    }
    fn key(&mut self, cx: &mut Ctx, k: Key, m: Mods) -> bool {
        if self.tab != TAB_USERS {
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
