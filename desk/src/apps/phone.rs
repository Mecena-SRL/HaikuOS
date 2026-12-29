//! Telefono (docs/telefono.md §7): lo stesso cuore dell'app isolata (`haiku_telefono`,
//! `apps/telefonocore`), che disegna a comandi coi segni del telefono (`iso::paint_icons`) e dichiara
//! ☰, verbi, promemoria e riga in fondo (`iso::decl`). Senza una linea le chiamate non partono; nel kernel la tiene l'app isolata. Sul telefono a tasti, in chiamata
//! il tasto rosso è Termina (`rosso`).
use super::iso;
use crate::app::*;
use crate::fs::Fs;
use crate::geom::*;
use crate::input::{Key, Mods};
use crate::paint::Painter;
use alloc::string::String;
use alloc::vec::Vec;
use haiku_telefono::{minuti, Telefono, K_CLICK, K_MENU, K_SYS, SYS_CERCA};

pub struct PhoneApp {
    pub t: Telefono,
    /// Angolo dell'area, misure mandate, comandi e dichiarazione dell'ultimo disegno.
    at: (i32, i32),
    sent: iso::Misure,
    buf: Vec<u8>,
    d: iso::Decl,
    /// Promemoria già dati al sistema (`Req::Alarms`).
    told: Option<Vec<(u32, String)>>,
    pub pronto: bool,
    /// Minuto dell'ultima lettura della rubrica.
    letta: u32,
}

impl Default for PhoneApp {
    fn default() -> Self {
        Self::new()
    }
}

impl PhoneApp {
    pub fn new() -> PhoneApp {
        let mut a = PhoneApp { t: Telefono::new(), at: (0, 0), sent: Default::default(), buf: Vec::new(), d: iso::Decl::default(), told: None, pronto: false, letta: u32::MAX };
        a.t.ph.modem.online = false;
        a.sync();
        a
    }

    /// Rilegge la dichiarazione: dopo ogni cambio fatto da fuori (le anteprime).
    pub fn sync(&mut self) {
        self.t.declare(&mut self.buf);
        self.d = iso::decl(&self.buf);
    }

    fn send(&mut self, k: u32) -> bool {
        let used = self.t.key(k).is_some();
        if used {
            self.sync();
        }
        used
    }
}

impl App for PhoneApp {
    fn go(&mut self, to: &str) {
        self.t.chiama(to);
        self.sync();
    }
    fn kind(&self) -> AppKind {
        AppKind::Phone
    }
    fn title(&self, _fs: &Fs) -> String {
        "Telefono".into()
    }
    fn size(&self) -> (i32, i32) {
        (1040, 660)
    }
    fn typing(&self) -> bool {
        self.t.finding
    }
    fn draw(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, _focus: bool) {
        let th = *cx.th;
        self.sent.di(p, &th, r, &self.d, |k| _ = self.t.key(k));
        self.at = (r.x, r.y);
        self.t.paint(&mut self.buf);
        self.sent.disegna(p, &th, r, &self.buf, Some(&mut *cx.icons));
        self.sync();
    }
    /// L'ora che passa (il tempo della chiamata, gli squilli, la tessera accesa), gli eventi del
    /// modem e i promemoria da dare al sistema, prima del disegno.
    fn tick(&mut self, cx: &mut Ctx) -> bool {
        let t = cx.time;
        let now = minuti(t.year as i32, t.month, t.day, t.hour, t.min);
        if !self.pronto {
            (self.pronto, self.t.now) = (true, now);
            // L'intestazione si disegna prima del primo `draw`: la larghezza giusta per la forma già ora.
            self.t.m.w = if cx.forma == crate::config::Forma::Tastierino { 240 } else { cx.screen.0.min(1040) };
            self.sent.1 = 0; // Se si è già disegnata, la misura vera torna al prossimo disegno.
            self.sync();
        }
        let mut r = self.t.tick(now * 60 + t.sec, now);
        // La rubrica di sistema, riletta al più una volta al minuto.
        if self.letta != now {
            self.letta = now;
            r |= self.t.contatti(core::str::from_utf8(&crate::rubrica_dati::read(0, usize::MAX >> 1)).unwrap_or(""));
        }
        if r {
            self.sync();
        }
        if self.told.as_ref() != Some(&self.d.alarms) {
            self.told = Some(self.d.alarms.clone());
            cx.reqs.push(Req::Alarms(AppKind::Phone, self.d.alarms.clone()));
        }
        r
    }
    fn status(&self) -> Option<&str> {
        Some(&self.d.status)
    }
    fn head(&self) -> Vec<MenuItem> {
        self.d.head.clone()
    }
    fn pagina(&self) -> Option<String> {
        self.d.pagina.clone()
    }
    fn down(&mut self, _cx: &mut Ctx, x: i32, y: i32, _c: u8, _m: Mods) {
        let (x, y) = ((x - self.at.0).clamp(0, 0xFFF) as u32, (y - self.at.1).clamp(0, 0xFFF) as u32);
        self.send(K_CLICK | x << 12 | y);
    }
    fn wheel(&mut self, _cx: &mut Ctx, x: i32, _y: i32, d: i32) {
        self.send(iso::rotella(x - self.at.0, d));
    }
    /// Ctrl+lettera (M muto, R registra, T tastiera, B blocca…) prima del sistema; Ctrl+W, Q e S
    /// restano al sistema.
    fn claims(&self, k: Key, m: Mods) -> bool {
        m.ctrl && !m.sup && !m.alt && !matches!(k, Key::Char('w' | 'q' | 's'))
    }
    fn key(&mut self, cx: &mut Ctx, k: Key, m: Mods) -> bool {
        let f = self.d.fuoco();
        let r = self.sent.3.tasto(&self.d, k, m).is_some_and(|v| v.into_iter().fold(true, |_, c| self.send(c)));
        self.d.segui(f, cx.reqs);
        r
    }
    fn lati(&self) -> [Option<(u16, bool)>; 3] {
        self.d.lati
    }
    fn cerca(&self) -> Option<(crate::ui::TextField, String)> {
        self.sent.3.casella(&self.d)
    }
    fn cerca_mut(&mut self) -> Option<&mut crate::ui::TextField> {
        self.sent.3.titolo(&self.d)
    }
    fn campi(&mut self) -> Vec<&mut crate::ui::TextField> {
        self.sent.3.campi()
    }
    fn cerca_key(&mut self, cx: &mut Ctx, k: Key, m: Mods) {
        self.key(cx, k, m);
    }
    fn cerca_su(&mut self, su: bool) {
        self.send(K_SYS | SYS_CERCA | su as u32);
    }
    fn rosso(&mut self, _cx: &mut Ctx) -> bool {
        if self.t.cur.is_none() {
            return false;
        }
        self.t.termina(false);
        self.sync();
        true
    }
    fn fatto(&self) -> Option<Fatto> {
        self.d.fatto.clone()
    }
    fn righe(&mut self) -> Option<&mut crate::anteprima::Righe> {
        Some(&mut self.sent.3.righe)
    }
    fn di_lato(&mut self, _cx: &mut Ctx, x: i32, y: i32, destra: bool) {
        self.send(iso::di_lato((x - self.at.0, y - self.at.1), destra));
    }
    fn menus(&self, _fs: &Fs) -> Vec<Menu> {
        self.d.menus.clone()
    }
    fn menu(&mut self, cx: &mut Ctx, id: u16) {
        if let Some(id) = id.checked_sub(iso::APP_IDS) {
            let f = self.d.fuoco();
            self.send(K_MENU | id as u32);
            self.d.segui(f, cx.reqs);
        }
    }
}
