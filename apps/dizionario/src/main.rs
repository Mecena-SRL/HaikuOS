//! Dizionario isolato (ring 3 / EL0), come il Dizionario del Mac: italiano e inglese insieme, voci
//! complete (significati, esempi, forme, sinonimi), cronologia e preferite. I dati sono il file del
//! sistema (`haiku-dizionario`, `File` op 53); la casella è la Cerca del titolo.
#![no_std]
#![no_main]
extern crate alloc;

#[path = "../../heap.rs"]
mod heap;
#[path = "../../kit.rs"]
mod kit;

use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use haiku_dizionario::{Diz, EN, IT};
use haiku_testo::{Metrics, SYS_FONT};
use kit::*;

const K_SYS: u32 = 0x8000_0000;
const SYS_WHEEL: u32 = 1 << 25;
const K_INCOLLA: u32 = haiku_testo::draw::K_INCOLLA;
const FILE: &[u8] = b"parole";
const M_INDIETRO: u16 = 1;
const M_AVANTI: u16 = 2;
const M_STELLA: u16 = 3;
const M_CASO: u16 = 4;
const M_SVUOTA: u16 = 5;
const M_PIU: u16 = 6;
const M_MENO: u16 = 7;
const M_FONTI: u16 = 8;
const BUF: usize = 16 << 10;

#[repr(C)]
struct Out {
    cmds: [u8; BUF],
    reply: [u8; 16],
}
/// Manifest: schermo e tasti (`haiku-caps`). Nota ELF `Haiku`, tipo 1.
#[used]
#[link_section = ".note.haiku"]
static CAPS: [u32; 6] = [6, 4, 1, u32::from_le_bytes(*b"Haik"), u32::from_le_bytes(*b"u\0\0\0"), 0x03];
#[link_section = ".bss.app"]
static mut OUT: Out = Out { cmds: [0; BUF], reply: [0; 16] };
static mut DIZ: Diz = Diz::new();
static mut VOCE: [u8; BUF] = [0; BUF];

/// Il file del sistema, 4 KB per richiesta.
fn leggi(out: &mut Out, at: u32, mut dst: &mut [u8]) -> bool {
    let mut at = at;
    while !dst.is_empty() {
        let mut d = Cmds { b: &mut out.cmds, n: 0 };
        d.req(53, 0, &[], at, &[], &mut out.reply);
        let Some(n) = d.file_wait(&mut out.reply).filter(|&n| n > 0) else { return false };
        let n = n.min(dst.len());
        dst[..n].copy_from_slice(&out.cmds[..n]);
        dst = &mut dst[n..];
        at += n as u32;
    }
    true
}

/// Una riga di ciò che si vede a destra: corpo, colore, stile, posto, testo.
struct Riga {
    fs: u8,
    c: u8,
    st: u8,
    x: i32,
    y: i32,
    s: String,
    /// Clic: tabella e parola.
    va: Option<(usize, String)>,
}

struct App {
    m: Metrics,
    q: String,
    /// Voci a sinistra: tabella e parola; un'intestazione ha la tabella 2.
    lista: Vec<(usize, String)>,
    scelta: usize,
    /// La voce mostrata.
    voce: Option<(usize, String)>,
    righe: Vec<Riga>,
    prima: Vec<(usize, String)>,
    dopo: Vec<(usize, String)>,
    preferite: Vec<(usize, String)>,
    recenti: Vec<(usize, String)>,
    giu: i32,
    giu_lista: usize,
    piu: i32,
    c_e: bool,
    incolla: String,
    caso: u32,
    /// La parola è cambiata: si cerca quando non ci sono altri tasti in coda.
    nuova: bool,
}

impl App {
    fn largo(&self) -> i32 {
        if self.m.w >= 560 {
            (self.m.w * 30 / 100).clamp(200, 260)
        } else {
            0
        }
    }
    /// Sul foglio stretto si vede l'elenco oppure la voce.
    fn solo_voce(&self) -> bool {
        self.largo() == 0 && self.voce.is_some()
    }

    fn cerca(&mut self, out: &mut Out) {
        let diz = diz();
        self.lista.clear();
        (self.scelta, self.giu_lista) = (0, 0);
        if self.q.is_empty() {
            for (nome, v) in [("Preferite", &self.preferite), ("Recenti", &self.recenti)] {
                if !v.is_empty() {
                    self.lista.push((2, nome.into()));
                    self.lista.extend(v.iter().cloned());
                }
            }
            return;
        }
        let q = self.q.trim().to_string();
        for (t, max) in [(IT, 40), (EN, 20)] {
            let lista = &mut self.lista;
            let mut n = 0;
            diz.cerca(&mut |a, b| leggi(out, a, b), t, &q, |w, _| {
                if t == EN && n == 0 {
                    lista.push((2, "Inglese".into()));
                }
                lista.push((t, w.into()));
                n += 1;
                n < max
            });
        }
        if self.lista.is_empty() {
            let lista = &mut self.lista;
            diz.forse(&mut |a, b| leggi(out, a, b), IT, &q, 6, |w| {
                if lista.is_empty() {
                    lista.push((2, "Forse cercavi".into()));
                }
                lista.push((IT, w.into()));
            });
        }
        self.scelta = self.lista.iter().position(|v| v.0 < 2).unwrap_or(0);
        // Mentre si scrive si vede già la prima voce (sul foglio largo).
        if self.largo() > 0 {
            match self.lista.get(self.scelta).filter(|v| v.0 < 2).cloned() {
                Some(v) => self.mostra(out, v),
                None => (self.voce, self.righe) = (None, Vec::new()),
            }
        } else {
            (self.voce, self.righe) = (None, Vec::new());
        }
    }

    fn cerca_se_nuova(&mut self, out: &mut Out) {
        if core::mem::take(&mut self.nuova) {
            self.cerca(out);
        }
    }

    fn mostra(&mut self, out: &mut Out, v: (usize, String)) {
        self.voce = Some(v);
        self.giu = 0;
        self.impagina(out);
    }

    /// Apre una voce scelta: entra nella cronologia e tra le recenti.
    fn apri(&mut self, out: &mut Out, v: (usize, String)) {
        if self.voce.as_ref() != Some(&v) {
            if let Some(p) = self.voce.take() {
                self.prima.push(p);
                self.dopo.clear();
            }
        }
        self.ricorda(out, v.clone());
        self.mostra(out, v);
    }

    fn ricorda(&mut self, out: &mut Out, v: (usize, String)) {
        self.recenti.retain(|r| r != &v);
        self.recenti.insert(0, v);
        self.recenti.truncate(20);
        self.salva(out);
    }

    fn passo(&mut self, out: &mut Out, avanti: bool) {
        let (da, a) = if avanti { (&mut self.dopo, &mut self.prima) } else { (&mut self.prima, &mut self.dopo) };
        if let Some(v) = da.pop() {
            a.extend(self.voce.take());
            self.mostra(out, v);
        } else if !avanti && self.largo() == 0 {
            (self.voce, self.righe) = (None, Vec::new());
        }
    }

    fn salva(&self, out: &mut Out) {
        let mut s = String::new();
        for (tag, v) in [('*', &self.preferite), ('-', &self.recenti)] {
            for (t, w) in v {
                s += &format!("{tag}{t}{w}\n");
            }
        }
        s += &format!("+{}\n", self.piu);
        let mut d = Cmds { b: &mut out.cmds, n: 0 };
        d.file(true, FILE, 0, &s.as_bytes()[..s.len().min(4000)], &mut out.reply);
        d.file_wait(&mut out.reply);
    }

    fn carica(&mut self, out: &mut Out) {
        let mut d = Cmds { b: &mut out.cmds, n: 0 };
        d.file(false, FILE, 0, &[], &mut out.reply);
        let Some(n) = d.file_wait(&mut out.reply) else { return };
        let Ok(s) = core::str::from_utf8(&out.cmds[..n]) else { return };
        for r in s.lines() {
            let mut c = r.chars();
            let tag = c.next();
            if tag == Some('+') {
                self.piu = c.as_str().parse().unwrap_or(0).clamp(-4, 8);
                continue;
            }
            let Some(t) = c.next().and_then(|t| t.to_digit(2)) else { continue };
            let v = (t as usize, c.as_str().to_string());
            match tag {
                Some('*') => self.preferite.push(v),
                Some('-') => self.recenti.push(v),
                _ => {}
            }
        }
    }

    /// Il testo di una voce (`t`, `parola`).
    fn testo(&self, out: &mut Out, t: usize, parola: &str) -> Option<(String, String)> {
        // SAFETY: un solo thread; `VOCE` serve solo qui.
        let b = unsafe { &mut *core::ptr::addr_of_mut!(VOCE) };
        diz().voce_di(&mut |a, b| leggi(out, a, b), t, parola, b).map(|(w, s)| (w.into(), s.into()))
    }

    fn impagina(&mut self, out: &mut Out) {
        self.righe.clear();
        let Some((t, parola)) = self.voce.clone() else { return };
        let Some((w, testo)) = self.testo(out, t, &parola) else { return };
        let mut p = Pagina { m: self.m, fs: (self.m.fs + self.piu).clamp(9, 30), w: self.m.w - self.largo() - 40, y: 14, righe: Vec::new() };
        p.voce(t, &w, &testo, true);
        // Una forma («andrò», «case»): sotto c'è la voce intera.
        if let Some(base) = lemma(&testo).filter(|l| *l != w) {
            if let Some((w, testo)) = self.testo(out, t, &base) {
                p.y += 16;
                p.voce(t, &w, &testo, false);
            }
        }
        self.righe = p.righe;
    }

    fn disegna(&mut self, out: &mut Out) {
        let (w, h, lw) = (self.m.w, self.m.h, self.largo());
        let mut d = Cmds { b: &mut out.cmds, n: 0 };
        if !self.c_e {
            d.vuoto([0, 0, w as u16, h as u16], 17, "Dizionario non installato", "Manca il file delle parole del sistema.");
        }
        // L'elenco.
        if self.c_e && (lw > 0 || !self.solo_voce()) {
            let cw = if lw > 0 { lw } else { w };
            if lw > 0 {
                d.rect(0, 0, lw as u16, h as u16, 0, T_SIDEBAR);
            }
            let rh = self.m.riga().max(30);
            let mut y = 6;
            for (i, (t, s)) in self.lista.iter().enumerate().skip(self.giu_lista) {
                if y + rh > h {
                    break;
                }
                if *t == 2 {
                    d.text(14, (y + rh - self.m.fs - 8) as u16, 0, (self.m.fs - 2).max(9) as u8, T_TEXT2, true, s.as_bytes());
                } else {
                    d.riga([6, y as u16, (cw - 12) as u16, rh as u16], 255, taglia(s, 200), b"", i == self.scelta);
                }
                y += rh;
            }
            if self.lista.is_empty() {
                let (titolo, frase) = if self.q.is_empty() { ("Cerca una parola", "Italiano e inglese.") } else { ("Nessuna voce", "Prova a scriverla in un altro modo.") };
                d.vuoto([0, 0, cw as u16, h as u16], 17, titolo, frase);
            }
        }
        // La voce.
        if self.c_e && (lw > 0 || self.solo_voce()) {
            for r in &self.righe {
                let y = r.y - self.giu;
                if y >= 0 && y + r.fs as i32 + 4 <= h {
                    d.text_st((lw + 20 + r.x) as u16, y as u16, 0, r.fs, r.c, r.st | 4, taglia(&r.s, 255));
                }
            }
        }
        d.send(&mut out.reply);
        self.dichiara(out);
    }

    fn dichiara(&self, out: &mut Out) {
        let spenta = |v: bool| !v as u8;
        let stella = self.voce.as_ref().is_some_and(|v| self.preferite.contains(v));
        let mut d = Cmds { b: &mut out.cmds, n: 0 };
        d.menu(b"Voce");
        d.item(M_INDIETRO, spenta(!self.prima.is_empty()), b"Alt \xe2\x86\x90", b"Indietro");
        d.item(M_AVANTI, spenta(!self.dopo.is_empty()), b"Alt \xe2\x86\x92", b"Avanti");
        d.item(M_STELLA, spenta(self.voce.is_some()) | (stella as u8) << 1, b"Ctrl D", b"Preferita");
        d.item(M_CASO, spenta(self.c_e), b"Ctrl R", b"Parola a caso");
        d.sep();
        d.item(M_PIU, 0, b"Ctrl +", b"Testo pi\xc3\xb9 grande");
        d.item(M_MENO, 0, "Ctrl -".as_bytes(), b"Testo pi\xc3\xb9 piccolo");
        d.sep();
        d.item(M_SVUOTA, spenta(!self.recenti.is_empty()), b"", b"Svuota le recenti");
        d.item(M_FONTI, 0, b"", b"Fonti e licenze");
        d.verb(M_INDIETRO, spenta(!self.prima.is_empty() || self.solo_voce()), 4, b"", b"Indietro");
        d.verb(M_AVANTI, spenta(!self.dopo.is_empty()), 7, b"", b"Avanti");
        d.verb(M_STELLA, spenta(self.voce.is_some()) | (stella as u8) << 1, 6, b"Ctrl D", b"Preferita");
        d.sys();
        d.cerca(true, self.q.as_bytes(), b"");
        // Record 22: quello che «Copia» prende adesso.
        if let Some(r) = self.righe.iter().find(|r| r.s.len() > 1 && r.c == T_TEXT && r.y > 40) {
            let s = taglia(&r.s, 255);
            if d.n + 2 + s.len() <= d.b.len() {
                d.b[d.n..d.n + 2].copy_from_slice(&[22, s.len() as u8]);
                d.b[d.n + 2..d.n + 2 + s.len()].copy_from_slice(s);
                d.n += 2 + s.len();
            }
        }
        d.declare(&mut out.reply);
    }

    fn menu(&mut self, out: &mut Out, id: u16) {
        match id {
            M_INDIETRO => self.passo(out, false),
            M_AVANTI => self.passo(out, true),
            M_STELLA => {
                if let Some(v) = self.voce.clone() {
                    match self.preferite.iter().position(|p| p == &v) {
                        Some(i) => drop(self.preferite.remove(i)),
                        None => self.preferite.insert(0, v),
                    }
                    self.preferite.truncate(60);
                    self.salva(out);
                }
            }
            M_CASO => {
                // Due lettere a caso, la prima parola che comincia così.
                let mut t = [0; 16];
                call(&TIME, &mut t);
                self.caso = self.caso.wrapping_mul(1_103_515_245).wrapping_add(u32_at(&t, 1));
                let l = |n: u32| b"abcdefgilmnoprstv"[n as usize % 17] as char;
                let mut q = String::from(l(self.caso >> 3));
                q.push(b"aeiour"[(self.caso >> 11) as usize % 6] as char);
                let (mut salta, mut presa) = ((self.caso >> 17) % 60, None);
                diz().cerca(&mut |a, b| leggi(out, a, b), IT, &q, |w, _| {
                    presa = Some(String::from(w));
                    salta = salta.saturating_sub(1);
                    salta > 0
                });
                if let Some(w) = presa {
                    self.apri(out, (IT, w));
                }
            }
            M_FONTI => self.mostra(out, (IT, "Fonti e licenze".into())),
            M_SVUOTA => {
                self.recenti.clear();
                self.salva(out);
                if self.q.is_empty() {
                    self.cerca(out);
                }
            }
            M_PIU | M_MENO => {
                self.piu = (self.piu + if id == M_PIU { 1 } else { -1 }).clamp(-4, 8);
                self.salva(out);
                self.impagina(out);
            }
            _ => {}
        }
    }

    fn click(&mut self, out: &mut Out, x: i32, y: i32) {
        let lw = self.largo();
        if (lw > 0 && x < lw) || (lw == 0 && !self.solo_voce()) {
            let rh = self.m.riga().max(30);
            let i = self.giu_lista + ((y - 6).max(0) / rh) as usize;
            if let Some(v) = self.lista.get(i).filter(|v| v.0 < 2).cloned() {
                self.scelta = i;
                self.apri(out, v);
            }
        } else if let Some(v) = self.righe.iter().find(|r| {
            let (ry, rx) = (r.y - self.giu, lw + 20 + r.x);
            r.va.is_some() && y >= ry - 4 && y < ry + r.fs as i32 + 8 && x >= rx - 4 && x < rx + self.m.largo(&r.s, r.fs as i32) + 4
        }) {
            let v = v.va.clone().unwrap_or_default();
            self.apri(out, v);
        }
    }

    /// Scorre la voce, o l'elenco se `x` è lì.
    fn scorri(&mut self, x: i32, d: i32) {
        let lw = self.largo();
        if (lw > 0 && x < lw) || (lw == 0 && !self.solo_voce()) {
            self.giu_lista = self.giu_lista.saturating_add_signed(d.signum() as isize * 3).min(self.lista.len().saturating_sub(1));
        } else {
            let fondo = self.righe.last().map_or(0, |r| r.y + 40 - self.m.h).max(0);
            self.giu = (self.giu + d * 40).clamp(0, fondo);
        }
    }

    fn muovi(&mut self, out: &mut Out, d: isize) {
        let mut i = self.scelta as isize;
        loop {
            i += d;
            let Some(v) = usize::try_from(i).ok().and_then(|i| self.lista.get(i)) else { return };
            if v.0 < 2 {
                let v = v.clone();
                self.scelta = i as usize;
                let righe = ((self.m.h - 12) / self.m.riga().max(30)).max(1) as usize;
                self.giu_lista = self.giu_lista.min(self.scelta.saturating_sub(1)).max((self.scelta + 1).saturating_sub(righe));
                if self.largo() > 0 {
                    self.mostra(out, v);
                }
                return;
            }
        }
    }

    fn tasto(&mut self, out: &mut Out, k: u32) {
        if k & K_SYS != 0 {
            if k & SYS_WHEEL != 0 && k & SYS_FONT == 0 {
                self.scorri((k >> 12 & 0xFFF) as i32, (k as u8 as i8) as i32);
            } else if k & (1 << 28) == 0 {
                self.m.misura(k);
                self.impagina(out);
            }
        } else if k & K_INCOLLA == K_INCOLLA {
            // Il sistema manda la parola di «Cerca nel Dizionario».
            match char::from_u32(k & !K_INCOLLA).filter(|&c| c != '\0') {
                Some(c) if self.incolla.len() < 64 => self.incolla.push(c),
                Some(_) => {}
                None => {
                    let t = core::mem::take(&mut self.incolla);
                    self.q = t.trim().trim_matches(|c: char| !c.is_alphanumeric()).to_string();
                    self.cerca(out);
                    if let Some(v) = self.lista.get(self.scelta).filter(|v| v.0 < 2).cloned() {
                        self.apri(out, v);
                    }
                }
            }
        } else if k & K_MENU != 0 {
            self.menu(out, k as u16);
        } else if k & CLICK != 0 {
            self.click(out, (k >> 12 & 0xFFF) as i32, (k & 0xFFF) as i32);
        } else if k & K_CTRL != 0 {
            match char::from_u32(k & 0x1F_FFFF) {
                Some('d' | 'D') => self.menu(out, M_STELLA),
                Some('r' | 'R') => self.menu(out, M_CASO),
                Some('+' | '=') => self.menu(out, M_PIU),
                Some('-') => self.menu(out, M_MENO),
                _ => {}
            }
        } else if k & (1 << 25) != 0 {
            // Alt + frecce.
            match k & 0x1F_FFFF {
                K_LEFT => self.passo(out, false),
                K_RIGHT => self.passo(out, true),
                _ => {}
            }
        } else {
            match k & 0x1F_FFFF {
                K_UP => self.muovi(out, -1),
                K_DOWN => self.muovi(out, 1),
                K_PGUP => self.scorri(self.m.w, -6),
                K_PGDN => self.scorri(self.m.w, 6),
                13 => {
                    self.cerca_se_nuova(out);
                    if let Some(v) = self.lista.get(self.scelta).filter(|v| v.0 < 2).cloned() {
                        self.apri(out, v);
                    }
                }
                8 => {
                    self.nuova |= self.q.pop().is_some();
                }
                27 => {
                    if self.solo_voce() {
                        (self.voce, self.righe) = (None, Vec::new());
                    } else if !self.q.is_empty() {
                        self.q.clear();
                        self.cerca(out);
                    }
                }
                c => {
                    if let Some(c) = char::from_u32(c).filter(|c| !c.is_control() && self.q.len() < 60) {
                        self.q.push(c);
                        self.nuova = true;
                    }
                }
            }
        }
    }
}

fn diz() -> &'static mut Diz {
    // SAFETY: un solo thread per app, e nessuno tiene il riferimento tra due chiamate.
    unsafe { &mut *core::ptr::addr_of_mut!(DIZ) }
}

/// I primi `n` byte di `s`, senza spezzare una lettera.
fn taglia(s: &str, n: usize) -> &[u8] {
    let mut n = n.min(s.len());
    while !s.is_char_boundary(n) {
        n -= 1;
    }
    &s.as_bytes()[..n]
}

/// Se la voce è solo la forma di un'altra parola, quale: l'ultima del primo significato.
fn lemma(testo: &str) -> Option<String> {
    let tipi = testo.lines().filter_map(|r| r.strip_prefix('P'));
    if testo.starts_with('T') || tipi.clone().next().is_none() || !tipi.clone().all(|t| t.starts_with("voce") || t.starts_with("forma")) {
        return None;
    }
    let d = testo.lines().find_map(|r| r.strip_prefix('D'))?;
    let w = d.rsplit([' ', '\'']).next()?.trim_matches(|c: char| !c.is_alphanumeric());
    (!w.is_empty()).then(|| w.into())
}

/// Impaginazione di una voce in righe.
struct Pagina {
    m: Metrics,
    fs: i32,
    w: i32,
    y: i32,
    righe: Vec<Riga>,
}

impl Pagina {
    fn riga(&mut self, x: i32, fs: i32, c: u8, st: u8, s: &str, va: Option<(usize, String)>) {
        if self.righe.len() < 400 {
            self.righe.push(Riga { fs: fs as u8, c, st, x, y: self.y, s: s.into(), va });
        }
    }
    fn alto(&self, fs: i32) -> i32 {
        fs * 3 / 2 + 1
    }
    fn para(&mut self, x: i32, fs: i32, c: u8, st: u8, s: &str) {
        for r in self.m.a_capo(s, (self.w - x).max(80), fs) {
            self.riga(x, fs, c, st, r, None);
            self.y += self.alto(fs);
        }
    }
    /// Parole una dopo l'altra, ognuna porta alla sua voce; `(contesto):` resta grigio.
    fn parole(&mut self, x: i32, t: usize, s: &str) {
        let fs = self.fs;
        let (s, mut cx) = match s.split_once(':') {
            Some((c, r)) => {
                self.para(x, fs - 2, T_TEXT2, 0, c.trim());
                (r, x)
            }
            None => (s, x),
        };
        for p in s.split([',', ';']).map(str::trim).filter(|p| !p.is_empty()) {
            let l = self.m.largo(p, fs);
            if cx > x && cx + l > self.w {
                (cx, self.y) = (x, self.y + self.alto(fs));
            }
            let va = (p.len() < 48 && !p.contains('(')).then(|| (t, String::from(p)));
            let c = if va.is_some() { T_ACCENT } else { T_TEXT };
            self.riga(cx, fs, c, 0, p, va);
            cx += l + 16;
        }
        self.y += self.alto(fs);
    }
    fn voce(&mut self, t: usize, parola: &str, testo: &str, prima: bool) {
        let (fs, grande) = (self.fs, self.fs * if prima { 9 } else { 7 } / 4);
        self.para(0, grande, T_TEXT, 16, parola);
        let (mut n, mut sezione) = (0, ' ');
        for r in testo.lines() {
            let mut c = r.chars();
            let Some(tag) = c.next() else { continue };
            let s = c.as_str();
            let nuova = tag != sezione;
            sezione = tag;
            match tag {
                'I' => self.para(0, fs - 1, T_TEXT2, 0, s),
                'T' => {
                    self.y += 10;
                    self.para(0, fs - 2, T_TEXT2, 1, if t == EN { "In italiano" } else { "In inglese" });
                    self.parole(0, 1 - t, s);
                }
                'P' => {
                    self.y += 12;
                    n = 0;
                    self.para(0, fs - 1, T_ACCENT, 1, s);
                }
                'D' => {
                    n += 1;
                    self.y += 4;
                    self.riga(0, fs, T_TEXT2, 0, &format!("{n}"), None);
                    self.para(24, fs, T_TEXT, 0, s);
                }
                'E' => self.para(36, fs - 1, T_TEXT2, 0, &format!("«{s}»")),
                'S' | 'A' => {
                    if nuova {
                        self.y += 12;
                        self.para(0, fs - 2, T_TEXT2, 1, if tag == 'S' { "Sinonimi" } else { "Contrari" });
                    }
                    self.parole(0, t, s);
                }
                'O' => {
                    self.y += 12;
                    self.para(0, fs - 2, T_TEXT2, 1, "Origine");
                    self.para(0, fs - 1, T_TEXT2, 0, s);
                }
                _ => {}
            }
        }
    }
}

#[no_mangle]
#[link_section = ".text._start"]
extern "C" fn _start() -> ! {
    // SAFETY: un solo thread; `OUT` è nella pagina dati dell'app.
    let out = unsafe { &mut *core::ptr::addr_of_mut!(OUT) };
    call(&WANT, &mut out.reply);
    let mut a = App {
        m: Metrics { w: 720, h: 500, adv64: 0, lh: 20, fs: 14, cells: false, dito: false },
        q: String::new(),
        lista: Vec::new(),
        scelta: 0,
        voce: None,
        righe: Vec::new(),
        prima: Vec::new(),
        dopo: Vec::new(),
        preferite: Vec::new(),
        recenti: Vec::new(),
        giu: 0,
        giu_lista: 0,
        piu: 0,
        c_e: false,
        incolla: String::new(),
        caso: 1,
        nuova: false,
    };
    a.c_e = diz().apri(&mut |x, b| leggi(out, x, b));
    a.carica(out);
    a.cerca(out);
    let mut dirty = true;
    loop {
        if dirty {
            a.disegna(out);
        }
        match next_key(&mut out.reply) {
            Some(k) => {
                a.tasto(out, k);
                dirty = true;
            }
            None if a.nuova => {
                a.cerca_se_nuova(out);
                dirty = true;
            }
            None => {
                call(&IDLE, &mut out.reply);
                dirty = false;
            }
        }
    }
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    loop {}
}
