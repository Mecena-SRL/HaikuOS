//! Contatti minimi: elenco in ordine alfabetico, ricerca, aggiunta di nome e numero.
use super::mini::{self, Hits};
use crate::app::*;
use crate::fs::Fs;
use crate::geom::*;
use crate::input::{Key, Mods};
use crate::paint::Painter;
use crate::ui::TextField;
use alloc::string::String;
use alloc::vec::Vec;
use haiku_phonecore::contacts::{Book, Contact};

pub struct Contacts {
    pub book: Book,
    /// Campo attivo: 0 ricerca, 1 nome, 2 numero.
    pub focus: u8,
    pub fields: [TextField; 3],
    pub sel: Option<u32>,
    hits: Hits,
}

impl Contacts {
    pub fn new() -> Contacts {
        Contacts { book: Book::new(), focus: 1, fields: Default::default(), sel: None, hits: Hits::default() }
    }
    /// Aggiunge il contatto dai campi (stessa rubrica e stessi controlli del telefono).
    pub fn add(&mut self) -> bool {
        let num: String = self.fields[2].text.chars().filter(|c| c.is_ascii_digit() || *c == '+').collect();
        let ok = self.book.add(self.fields[1].text.trim(), &[num.as_str()], &[]).is_ok();
        if ok {
            self.fields[1].set("");
            self.fields[2].set("");
        }
        ok
    }
    pub fn shown(&self) -> Vec<&Contact> {
        let q = crate::fs::lower(&self.fields[0].text);
        let mut v: Vec<&Contact> = self.book.search("");
        v.retain(|c| q.is_empty() || crate::fs::lower(&c.name).contains(&q) || c.phones.iter().any(|p| p.contains(&q)));
        v
    }
}

impl App for Contacts {
    fn kind(&self) -> AppKind {
        AppKind::Contacts
    }
    fn title(&self, _fs: &Fs) -> String {
        String::new()
    }
    fn size(&self) -> (i32, i32) {
        (560, 460)
    }
    fn draw(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, _focus: bool) {
        let th = *cx.th;
        self.hits.clear();
        let y = mini::header(p, &th, r, "Contatti");
        let lw = r.w * 45 / 100;
        let sr = Rect::new(r.x + 12, y, lw - 12, 30);
        mini::field(p, &th, sr, &self.fields[0].text, "Cerca", self.focus == 0);
        self.hits.area(sr, 10);
        let mut yy = sr.b() + 8;
        let shown: Vec<(u32, String, String)> = self.shown().iter().map(|c| (c.id, c.name.clone(), c.phones.first().cloned().unwrap_or_default())).collect();
        if shown.is_empty() {
            p.text(r.x + 22, yy + 6, th.fs_small, "Nessun contatto", th.text3);
        }
        for (id, name, num) in shown {
            let rr = Rect::new(r.x + 12, yy, lw - 12, th.fs * 3);
            mini::row(p, &th, rr, &name, &num, self.sel == Some(id));
            self.hits.area(rr, 100 + id as u16);
            yy += rr.h + 2;
            if yy > r.b() {
                break;
            }
        }
        // Aggiunta.
        let fx = r.x + lw + 12;
        let fw = r.r() - fx - 16;
        p.text_b(fx, y, th.fs, "Nuovo contatto", th.text2);
        for (k, hint) in [(1u8, "Nome"), (2, "Numero")] {
            let fr = Rect::new(fx, y + th.fs + 10 + (k as i32 - 1) * 40, fw, 30);
            mini::field(p, &th, fr, &self.fields[k as usize].text, hint, self.focus == k);
            self.hits.area(fr, 10 + k as u16);
        }
        self.hits.button(p, &th, Rect::new(fx + fw - 100, y + th.fs + 92, 100, 28), "Aggiungi", true, 1);
    }
    fn down(&mut self, _cx: &mut Ctx, x: i32, y: i32, _c: u8, _m: Mods) {
        match self.hits.at(x, y) {
            Some(1) => {
                self.add();
            }
            Some(id @ 10..=12) => self.focus = (id - 10) as u8,
            Some(id) if id >= 100 => self.sel = Some((id - 100) as u32),
            _ => {}
        }
    }
    fn key(&mut self, _cx: &mut Ctx, k: Key, m: Mods) -> bool {
        match k {
            Key::Tab => self.focus = (self.focus + 1) % 3,
            Key::Enter if self.focus > 0 => {
                self.add();
            }
            _ => return self.fields[self.focus as usize].key(k, m),
        }
        true
    }
}
