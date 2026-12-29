//! Password (docs/password.md): il cuore `haiku_portachiavi` (`apps/passwordcore`) disegnato a
//! comandi come Contatti. Le voci stanno nella cassaforte `password_dati` (cifrata, `HPW1`); un CSV
//! o un testo con `otpauth://` dato con Apri con si importa; «Esporta» scrive Password.csv in
//! Documenti. Ciò che si copia va negli appunti segreti
//! (`Req::CopiaSegreta`). Cerca sta nel titolo
//! (`SYS_CERCA`, record 10), mai a cassaforte chiusa.
use super::iso;
use crate::app::*;
use crate::fs::{Fs, Id, Kind};
use crate::geom::*;
use crate::input::{Key, Mods};
use crate::paint::Painter;
use crate::password_dati as dati;
use alloc::string::String;
use alloc::vec::Vec;
use haiku_password::Drbg;
use haiku_portachiavi::{Portachiavi, K_CLICK, K_MENU, K_SYS, SYS_CERCA};

/// Secondi dal 1970 per il calendario civile (l'orologio del sistema è in UTC).
pub fn unix(t: crate::desk::Time) -> u64 {
    let (y, m) = if t.month <= 2 { (t.year as i64 - 1, t.month + 9) } else { (t.year as i64, t.month - 3) };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * m as i64 + 2) / 5 + t.day as i64 - 1;
    let days = era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468;
    (days * 86400 + (t.hour * 3600 + t.min * 60 + t.sec) as i64).max(0) as u64
}

pub struct Passwords {
    pub c: Portachiavi,
    rng: Drbg,
    pending: Vec<Id>,
    pronto: bool,
    /// Ultimo salvataggio visto della cassaforte: se un altro (Impostazioni › Wi-Fi) salva, si fonde.
    seen: u32,
    at: (i32, i32),
    sent: iso::Misure,
    buf: Vec<u8>,
    d: iso::Decl,
    /// Controllo in rete già fatto in questa apertura.
    leaks: bool,
    /// Di chi sono le voci mostrate.
    owner: String,
}

impl Passwords {
    pub fn new(file: Option<Id>) -> Passwords {
        let seed = dati::random();
        let mut c = Portachiavi::new(&seed);
        c.key(K_SYS | SYS_CERCA);
        let mut rng = Drbg::new(&seed);
        rng.mix(b"salva");
        match dati::items() {
            Some(v) => c.load(v),
            None => c.note = "La cassaforte non si apre con questa chiave: nulla è stato toccato".into(),
        }
        let mut p = Passwords { c, rng, pending: file.into_iter().collect(), pronto: false, seen: dati::generation(), at: (0, 0), sent: Default::default(), buf: Vec::new(), d: iso::Decl::default(), leaks: false, owner: dati::user().into() };
        p.sync();
        p
    }

    fn sync(&mut self) {
        self.c.declare(&mut self.buf);
        self.d = iso::decl(&self.buf);
    }

    fn save(&mut self) {
        let rng = &mut self.rng;
        dati::save(&self.c.items, &mut |b| rng.fill(b));
        self.seen = dati::generation();
    }

    fn send(&mut self, k: u32) -> bool {
        let r = self.c.key(k);
        if r == Some(true) {
            self.save();
        }
        if r.is_some() {
            self.sync();
        }
        r.is_some()
    }
}

impl App for Passwords {
    fn kind(&self) -> AppKind {
        AppKind::Passwords
    }
    fn title(&self, _fs: &Fs) -> String {
        "Password".into()
    }
    fn size(&self) -> (i32, i32) {
        (1000, 600)
    }
    fn go(&mut self, to: &str) {
        match to {
            "sblocca" => self.c.unlock(),
            "chiudi" => self.c.lock(),
            _ => return,
        }
        self.sync();
    }
    fn typing(&self) -> bool {
        self.c.ed.is_some() || self.c.kx.is_some() || self.c.finding
    }
    fn give(&mut self, f: Id) -> bool {
        self.pending.push(f);
        true
    }
    fn draw(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, focus: bool) {
        // Passando ad altro la password mostrata torna coperta.
        self.c.shown &= focus;
        let th = *cx.th;
        self.sent.di(p, &th, r, &self.d, |k| _ = self.c.key(k));
        self.at = (r.x, r.y);
        self.c.paint(&mut self.buf);
        self.sent.disegna(p, &th, r, &self.buf, Some(&mut *cx.icons));
        self.sync();
    }
    /// L'ora (codici e blocco), file da importare, appunti ed esportazione.
    fn tick(&mut self, cx: &mut Ctx) -> bool {
        if !self.pronto {
            (self.pronto, self.c.m.w) = (true, if cx.forma == crate::config::Forma::Tastierino { 240 } else { cx.screen.0.min(1000) });
            self.sent.1 = 0; // Se si è già disegnata, la misura vera torna al prossimo disegno.
            self.rng.mix(&cx.now_ms.to_le_bytes());
            self.sync();
        }
        let mut changed = self.c.set_now(unix(cx.time));
        if self.seen != dati::generation() {
            self.seen = dati::generation();
            // Un altro utente è entrato: le sue voci sostituiscono quelle di prima, mai mescolate.
            let other = self.owner != dati::user();
            self.owner = dati::user().into();
            if let Some(v) = dati::items() {
                if other {
                    self.c.items.clear();
                }
                haiku_password::vault::merge(&mut self.c.items, v);
                self.c.refresh();
                changed = true;
            }
        }
        if let Some(s) = self.c.copy.take() {
            cx.reqs.push(Req::CopiaSegreta(s));
        }
        if core::mem::take(&mut self.c.wants_unlock) {
            if cx.has_password {
                cx.reqs.push(Req::Unlock(AppKind::Passwords));
            } else {
                self.go("sblocca");
                changed = true;
            }
        }
        for f in core::mem::take(&mut self.pending) {
            // A cassaforte chiusa il file aspetta che si apra.
            if self.c.locked {
                self.pending.push(f);
                continue;
            }
            if cx.fs.exists(f) && cx.fs.node(f).name.to_ascii_lowercase().ends_with(".kdbx") {
                if let Some(b) = crate::pacchetti::byte(cx.fs, f) {
                    self.c.open_kdbx(b.into_owned());
                    changed = true;
                }
                continue;
            }
            if let Some(Kind::Text(s)) = cx.fs.exists(f).then(|| &cx.fs.node(f).kind) {
                let s = s.clone();
                self.c.import(&s);
                self.save();
                changed = true;
            }
        }
        // Trapelate in rete, solo se l'utente l'ha acceso: una volta per apertura, al massimo 100 voci.
        if cx.cfg.pw_online && !self.leaks {
            self.leaks = true;
            let mut asked: Vec<(String, String)> = Vec::new();
            for (id, pre, suf) in self.c.leak_checks().into_iter().take(100) {
                if !asked.iter().any(|a| a.0 == pre) {
                    let r = super::web::fetch_text(&alloc::format!("https://api.pwnedpasswords.com/range/{pre}")).unwrap_or_default();
                    asked.push((pre.clone(), r));
                }
                let reply = &asked.iter().find(|a| a.0 == pre).unwrap().1;
                if haiku_password::check::leak_count(&suf, reply) > 0 && !self.c.leaked.contains(&id) {
                    self.c.leaked.push(id);
                }
            }
            self.c.refresh();
            changed = true;
        }
        // Manda con Messaggi: parte cifrata nella conversazione Trama aperta (gli SMS non portano allegati).
        if let Some(id) = self.c.group.take() {
            crate::password_dati::want_group(id);
            cx.reqs.push(Req::Launch(AppKind::Messages));
        }
        if let Some(b) = self.c.share.take() {
            crate::messaggi_dati::share("Password.hpw".into(), b);
            cx.reqs.push(Req::Launch(AppKind::Messages));
        }
        if let Some((nome, v)) = self.c.export.take() {
            let (docs, len) = (cx.fs.docs, v.len() as u64);
            let n = cx.fs.free_name(docs, nome);
            if cx.office_store.is_some_and(|w| !w(&n, &v, false)) {
                self.c.note = "Esportate solo in questa sessione: il disco non risponde".into();
            }
            // Il CSV è testo, il `.kdbx` sono byte.
            let kind = if nome.ends_with(".csv") { Kind::Text(String::from_utf8_lossy(&v).into_owned()) } else { Kind::Office(v) };
            cx.fs.add(docs, &n, kind, len, cx.now_min);
            changed = true;
        }
        if changed {
            self.sync();
        }
        changed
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
    /// Ctrl+lettera e Alt+1…8 (cassetti) prima del sistema; Ctrl+W, Q e S restano al sistema.
    fn claims(&self, k: Key, m: Mods) -> bool {
        m.ctrl && !m.sup && !m.alt && !matches!(k, Key::Char('w' | 'q' | 's')) || m.alt && matches!(k, Key::Char('1'..='8'))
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

#[cfg(test)]
mod tests {
    #[test]
    fn ora_unix() {
        let t = crate::desk::Time { year: 2026, month: 12, day: 20, hour: 17, min: 0, sec: 5 };
        assert_eq!(super::unix(t), 1_797_786_005);
        let t = crate::desk::Time { year: 1970, month: 1, day: 1, hour: 0, min: 0, sec: 59 };
        assert_eq!(super::unix(t), 59);
    }
}
