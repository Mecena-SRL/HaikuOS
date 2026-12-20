//! Messaggi: il cuore `haiku_messaggi` (`apps/messaggicore`: elenco unico SMS + Trama, cartelle,
//! bolle regolabili, messaggi che spariscono) disegnato a comandi (`iso::paint_cmds`) con ☰, verbi
//! e riga in fondo da `iso::decl`. Gli SMS passano dal telefono (`haiku-phonecore`, modem finto
//! finché il kernel non collega il vero); i messaggi Trama aspettano il collegamento a `trama/`.
use super::iso;
use crate::app::*;
use crate::fs::Fs;
use crate::geom::*;
use crate::input::{Key, Mods};
use crate::paint::Painter;
use alloc::string::String;
use alloc::vec::Vec;
use haiku_messaggi::{Chan, Messaggi, K_CLICK, K_MENU, K_SYS, SYS_WHEEL};
use haiku_phonecore::phone::Phone;
use haiku_phonecore::telephony::SimModem;

pub struct Messages {
    pub phone: Phone<SimModem>,
    pub c: Messaggi,
    /// SMS del telefono già passati al cuore.
    seen: usize,
    /// Dati cambiati dall'ultimo salvataggio.
    changed: bool,
    /// Angolo dell'area, misure mandate, comandi e dichiarazione dell'ultimo disegno.
    at: (i32, i32),
    sent: (Rect, i32),
    pronto: bool,
    buf: Vec<u8>,
    d: iso::Decl,
}

impl Default for Messages {
    fn default() -> Self {
        Self::new()
    }
}

impl Messages {
    pub fn new() -> Messages {
        let mut m = Messages { phone: Phone::new(SimModem::new()), c: Messaggi::new(), seen: 0, changed: false, at: (0, 0), sent: (Rect::default(), 0), pronto: false, buf: Vec::new(), d: iso::Decl::default() };
        // Chiavi e conversazioni salvate; senza, un seme nuovo del kernel (se c'è) accende Trama.
        if !crate::messaggi_dati::text().is_empty() {
            m.c.load(crate::messaggi_dati::text());
        } else if let Some(r) = crate::messaggi_dati::random() {
            m.c.vault = Some(haiku_messaggi::cifra::Cassaforte::new(r));
            m.changed = true;
        }
        m.sync();
        m
    }

    /// Dichiarazione del cuore (☰, verbi, riga in fondo), pronta prima del disegno.
    pub fn sync(&mut self) {
        self.c.declare(&mut self.buf);
        self.d = iso::decl(&self.buf);
    }

    pub fn send(&mut self, k: u32) -> bool {
        let used = self.c.key(k).is_some();
        if used {
            self.changed = true;
            self.pump();
            self.sync();
        }
        used
    }

    /// Dal cuore al telefono: gli SMS da spedire (i Trama aspettano il collegamento).
    fn pump(&mut self) {
        for (chan, to, text) in core::mem::take(&mut self.c.out) {
            match chan {
                Chan::Sms => _ = self.phone.send_sms(&to, &text),
                Chan::Trama => match (crate::messaggi_dati::mailbox_of(&to), haiku_messaggi::cifra::unhex(&text)) {
                    (Some(mb), Some(blob)) => {
                        crate::messaggi_dati::send(mb, blob);
                        self.c.note = "Messaggio cifrato in coda per il relay".into();
                    }
                    _ => {}
                },
            }
        }
    }
}

impl App for Messages {
    fn go(&mut self, to: &str) {
        self.c.go(to);
        self.sync();
    }
    fn kind(&self) -> AppKind {
        AppKind::Messages
    }
    fn title(&self, _fs: &Fs) -> String {
        "Messaggi".into()
    }
    fn size(&self) -> (i32, i32) {
        (900, 580)
    }
    fn typing(&self) -> bool {
        self.c.sel.is_some() || self.c.finding
    }
    fn draw(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, _focus: bool) {
        let th = *cx.th;
        if self.sent != (r, th.fs) {
            self.sent = (r, th.fs);
            iso::metrics(p, &th, r).into_iter().for_each(|k| _ = self.c.key(k));
        }
        self.at = (r.x, r.y);
        self.c.paint(&mut self.buf);
        iso::paint_icons(p, &th, r, &self.buf, Some(&mut *cx.icons));
        self.sync();
    }
    /// Orologio e SMS arrivati dal modem.
    fn tick(&mut self, cx: &mut Ctx) -> bool {
        if !self.pronto {
            (self.pronto, self.c.m.w) = (true, if cx.forma == crate::config::Forma::Tastierino { 240 } else { cx.screen.0.min(1040) });
        }
        let mut changed = self.c.tick(cx.now_min);
        if let Some(v) = &self.c.vault {
            crate::messaggi_dati::set_mailbox(v.mailbox());
        }
        for blob in crate::messaggi_dati::take_inbox() {
            changed |= self.c.receive_wire(&haiku_messaggi::cifra::hex(&blob));
        }
        // Allegati arrivati interi: le foto vanno in Immagini (e quindi in Foto, con l'EXIF); il resto non ha ancora un posto.
        for (name, data) in core::mem::take(&mut self.c.inbox) {
            let dir = cx.fs.pictures;
            if crate::importa::import_photo(cx.fs, dir, &name, &data, cx.now_min).is_err() {
                self.c.note = "Allegato ricevuto che non so aprire".into();
            }
            changed = true;
        }
        // «Manda a…» da un'altra app: parte nella conversazione aperta (se non c'è, aspetta che l'utente la apra).
        if crate::messaggi_dati::has_share() {
            if self.c.sel.is_none() {
                self.c.note = "Apri una conversazione Trama: l'allegato parte lì".into();
                changed = true;
            } else if let Some((name, data)) = crate::messaggi_dati::take_share() {
                self.c.attach(&name, &data);
                changed = true;
            }
        }
        self.phone.poll();
        let news: Vec<_> = self.phone.sms.iter().skip(self.seen).filter(|s| s.incoming).map(|s| (s.peer.clone(), s.text.clone())).collect();
        self.seen = self.phone.sms.len();
        changed |= !news.is_empty();
        self.changed |= changed;
        for (peer, text) in news {
            self.c.receive(Chan::Sms, &peer, &peer, &text);
        }
        self.pump();
        if self.changed && self.c.compose.is_empty() {
            self.changed = false;
            crate::messaggi_dati::put(self.c.save());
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
    fn wheel(&mut self, _cx: &mut Ctx, _x: i32, _y: i32, d: i32) {
        self.send(K_SYS | SYS_WHEEL | d.clamp(-127, 127) as i8 as u8 as u32);
    }
    /// Ctrl+lettera (Ctrl+N nuovo, Ctrl+F cerca, Ctrl+D preferito, Ctrl+Z) prima del sistema;
    /// Ctrl+W, Q e S restano al sistema.
    fn claims(&self, k: Key, m: Mods) -> bool {
        m.ctrl && !m.sup && !m.alt && !matches!(k, Key::Char('w' | 'q' | 's'))
    }
    fn key(&mut self, _cx: &mut Ctx, k: Key, m: Mods) -> bool {
        iso::code(k, m).is_some_and(|c| self.send(c))
    }
    fn menus(&self, _fs: &Fs) -> Vec<Menu> {
        self.d.menus.clone()
    }
    fn menu(&mut self, _cx: &mut Ctx, id: u16) {
        if let Some(id) = id.checked_sub(iso::APP_IDS) {
            self.send(K_MENU | id as u32);
        }
    }
}
