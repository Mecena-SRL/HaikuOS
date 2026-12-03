//! Posta minima: arrivo con messaggio di benvenuto, lettura, scrittura nella cartella Inviati.
//! Nessun account ancora: i messaggi scritti restano in "In uscita" finché non c'è un server.
use super::mini::{self, Hits};
use crate::app::*;
use crate::fs::Fs;
use crate::geom::*;
use crate::input::{Key, Mods};
use crate::paint::Painter;
use crate::text::Weight;
use crate::ui::TextField;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

#[derive(Clone)]
pub struct Msg {
    pub from: String,
    pub to: String,
    pub subject: String,
    pub body: String,
}

pub struct Mail {
    /// 0 arrivo, 1 in uscita.
    pub folder: usize,
    pub boxes: [Vec<Msg>; 2],
    pub open: usize,
    /// Scrittura: campi a, oggetto, testo e campo attivo.
    pub compose: Option<([TextField; 3], usize)>,
    hits: Hits,
}

impl Mail {
    pub fn new() -> Mail {
        let hello = Msg {
            from: "HaikuOS".into(),
            to: "utente".into(),
            subject: "Benvenuto in Posta".into(),
            body: "Questa è una versione minima. Si possono leggere e scrivere messaggi; l'invio arriverà con gli account (IMAP e SMTP sopra TLS).".into(),
        };
        Mail { folder: 0, boxes: [vec![hello], Vec::new()], open: 0, compose: None, hits: Hits::default() }
    }
    /// Mette il messaggio scritto in "In uscita". Falso se manca il destinatario.
    pub fn queue(&mut self) -> bool {
        let Some((f, _)) = &self.compose else { return false };
        if !f[0].text.contains('@') {
            return false;
        }
        let m = Msg { from: "utente".into(), to: f[0].text.clone(), subject: f[1].text.clone(), body: f[2].text.clone() };
        self.boxes[1].push(m);
        self.compose = None;
        self.folder = 1;
        self.open = self.boxes[1].len() - 1;
        true
    }
}

impl App for Mail {
    fn kind(&self) -> AppKind {
        AppKind::Mail
    }
    fn title(&self, _fs: &Fs) -> String {
        String::new()
    }
    fn size(&self) -> (i32, i32) {
        (760, 500)
    }
    fn draw(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, _focus: bool) {
        let th = *cx.th;
        self.hits.clear();
        let y = mini::header(p, &th, r, "Posta");
        self.hits.button(p, &th, Rect::new(r.r() - 112, r.y + 12, 96, 26), "Scrivi", true, 1);
        // Cartelle.
        let fw = 140;
        for (i, n) in ["Arrivo", "In uscita"].iter().enumerate() {
            let rr = Rect::new(r.x + 8, y + i as i32 * 32, fw, 28);
            mini::row(p, &th, rr, n, "", self.folder == i && self.compose.is_none());
            self.hits.area(rr, 10 + i as u16);
        }
        // Elenco.
        let lx = r.x + fw + 16;
        let lw = (r.w - fw) * 2 / 5;
        let mut yy = y;
        for (i, m) in self.boxes[self.folder].iter().enumerate() {
            let rr = Rect::new(lx, yy, lw - 8, th.fs * 3);
            let who = if self.folder == 0 { &m.from } else { &m.to };
            mini::row(p, &th, rr, who, &m.subject, self.open == i);
            self.hits.area(rr, 100 + i as u16);
            yy += rr.h + 2;
        }
        // Lettura o scrittura.
        let vr = Rect::new(lx + lw, y, r.r() - lx - lw - 12, r.b() - y - 12);
        p.rrect(vr, 10, th.sidebar);
        if let Some((f, act)) = &self.compose {
            for (k, hint) in ["A (indirizzo)", "Oggetto", "Testo"].iter().enumerate() {
                let h = if k == 2 { vr.h - 130 } else { 30 };
                let fr = Rect::new(vr.x + 10, vr.y + 10 + k as i32 * 40, vr.w - 20, h);
                mini::field(p, &th, fr, &f[k].text, hint, *act == k);
                self.hits.area(fr, 20 + k as u16);
            }
            self.hits.button(p, &th, Rect::new(vr.r() - 120, vr.b() - 38, 110, 28), "Metti in uscita", true, 2);
        } else if let Some(m) = self.boxes[self.folder].get(self.open) {
            p.text_fit(vr.x + 14, vr.y + 12, th.fs_title, &m.subject, th.text, vr.w - 28, Weight::Bold);
            let who = alloc::format!("Da {} a {}", m.from, m.to);
            p.text_fit(vr.x + 14, vr.y + 16 + th.fs_title * 3 / 2, th.fs_small, &who, th.text2, vr.w - 28, Weight::Regular);
            let mut ly = vr.y + 30 + th.fs_title * 3 / 2;
            // A capo per parole.
            let mut line = String::new();
            for w in m.body.split(' ') {
                if p.text_w(th.fs, &line) + p.text_w(th.fs, w) > vr.w - 40 && !line.is_empty() {
                    p.text(vr.x + 14, ly, th.fs, &line, th.text);
                    ly += th.fs * 3 / 2;
                    line.clear();
                }
                line.push_str(w);
                line.push(' ');
            }
            p.text(vr.x + 14, ly, th.fs, &line, th.text);
        }
    }
    fn down(&mut self, _cx: &mut Ctx, x: i32, y: i32, _c: u8, _m: Mods) {
        match self.hits.at(x, y) {
            Some(1) => self.compose = Some((Default::default(), 0)),
            Some(2) => {
                self.queue();
            }
            Some(id @ 10..=11) => {
                self.folder = (id - 10) as usize;
                self.open = 0;
                self.compose = None;
            }
            Some(id @ 20..=22) => {
                if let Some((_, a)) = &mut self.compose {
                    *a = (id - 20) as usize;
                }
            }
            Some(id) if id >= 100 => self.open = (id - 100) as usize,
            _ => {}
        }
    }
    fn key(&mut self, _cx: &mut Ctx, k: Key, m: Mods) -> bool {
        let Some((f, a)) = &mut self.compose else { return false };
        match k {
            Key::Tab => *a = (*a + 1) % 3,
            Key::Enter if *a < 2 => *a += 1,
            Key::Enter if m.cmd() => {
                self.queue();
            }
            Key::Esc => self.compose = None,
            _ => return f[*a].key(k, m),
        }
        true
    }
}
