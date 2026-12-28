//! Foto isolata (ring 3 / EL0): galleria della raccolta Immagini per mese, con visore. Vede la
//! raccolta solo col permesso «Immagini» (`File` op 6) e non tocca i pixel: ogni foto la disegna
//! il sistema per handle (comando 9). Scelta di Ivan (21/12/2026).
#![no_std]
#![no_main]

#[path = "../../kit.rs"]
mod kit;
use kit::*;

/// Area in punti: all'inizio quella della finestra (`iso::PROGS` meno barra e riga in fondo), poi
/// quella che manda il sistema (`K_SYS`), anche sugli schermi piccoli.
static mut AREA: (u16, u16) = (880, 528);
fn ww() -> u16 {
    // SAFETY: un solo thread per app.
    unsafe { (*core::ptr::addr_of!(AREA)).0 }
}
fn wh() -> u16 {
    // SAFETY: come sopra.
    unsafe { (*core::ptr::addr_of!(AREA)).1 }
}
/// Miniature più piccole sotto i 640 punti (telefono, PSP).
fn cell() -> u16 {
    // SAFETY: un solo thread per app.
    let z = unsafe { (*core::ptr::addr_of!(APP)).zoom };
    if z > 0 { z } else if ww() < 640 { 104 } else { 160 }
}
fn cols() -> usize {
    ((ww().saturating_sub(24)) / (cell() + GAP)).max(1) as usize
}
const K_SYS: u32 = 0x8000_0000;
const SYS_WHEEL: u32 = 1 << 25;
const F5: u32 = K_UP + 20;
const F9: u32 = K_UP + 24;
const GAP: u16 = 8;
const TOP: u16 = 12;
/// Altezza della striscia dei Ricordi in cima alla Libreria.
const STRIP: u16 = 156;
const HEAD: u16 = 36;
/// Quante foto tiene l'app (32 768: l'indice nel Cestino usa il bit 15).
const MAX: usize = 32768;
const MONTHS: [&str; 12] = ["Gennaio", "Febbraio", "Marzo", "Aprile", "Maggio", "Giugno", "Luglio", "Agosto", "Settembre", "Ottobre", "Novembre", "Dicembre"];
/// Viste: le prime tre, poi le Raccolte automatiche decise dal sistema (`fotocat::CATS`, stesso ordine).
const VIEWS: [&str; 12] = ["Libreria", "Album", "Preferiti", "Nascoste", "Schermate", "Video", "Panorami", "Verticali", "Quadrate", "Recenti", "Luoghi", "Persone"];
const ALBUMS: usize = 1;
const FAVS: usize = 2;
const HIDDEN: usize = 3;
const CATS0: usize = 4;
/// La pagina delle Raccolte (carte): dopo le viste.
const RACC: usize = 12;
const PEOPLE: usize = CATS0 + 7;
const M_PEOPLE: u32 = 33;
const M_BACK: u32 = 32;
/// Colonna dell'ispettore (`stile::ISPETTORE`), larghezza utile, prima riga dei ritocchi e passo.
const LATO: u16 = 280;
const PW: u16 = 240;
const RIGHE: u16 = TOP + 46;
const RIGA: u16 = 54;
/// Il nero del visore, a ogni ora.
const T_BUIO: u8 = 24;
/// Ritocchi (come la Foto della scrivania): nome, passo, minimo, massimo.
const EDITS: [(&str, i16, i16, i16); 6] = [("Ruota", 1, 0, 3), ("Esposizione", 50, -500, 500), ("Contrasto", 50, -500, 500), ("Saturazione", 50, -500, 500), ("Calore", 50, -500, 500), ("Filtro", 1, 0, 3)];
const GIRI: [&str; 4] = ["0°", "90°", "180°", "270°"];
const LOOKS: [&str; 4] = ["Originale", "B/N", "Seppia", "Vivido"];
/// Voci del ☰ oltre le viste.
const M_EDIT: u32 = 20;
const M_RESET: u32 = 21;
const M_HIDE: u32 = 22;
const M_SEND: u32 = 23;
const M_FACES: u32 = 24;
const M_FAV: u32 = 25;
const M_INFO: u32 = 26;
const M_TRASH: u32 = 27;
const M_UNDO: u32 = 28;
const M_SLIDE: u32 = 29;
const M_SCEGLI: u32 = 30;
const M_LASCIA: u32 = 31;
/// La casella di Cerca nel titolo prende (bit 0) o lascia i tasti.
const SYS_CERCA: u32 = 1 << 28;
/// Filtri della ricerca: parola, segno del sistema e raccolta (`cats`; 8 = le preferite). Poi i mesi che ci sono.
const FILTRI: [(&str, u8, u8); 5] = [("solo:preferiti", 16, 8), ("tipo:video", 32, 1), ("con:persone", 15, 7), ("tipo:schermate", 44, 0), ("tipo:panorami", 30, 2)];
/// Dal sistema: la persona ha dato la password (`File` op 7).
const K_UNLOCKED: u32 = K_MENU | 0xFFFF;
/// File dei ritocchi e delle nascoste nella cartella dell'app: righe «nome TAB sei numeri (+500), nascosta».
const FILE: &[u8] = b"ritocchi";

#[repr(C)]
struct Out {
    cmds: [u8; 16384],
    reply: [u8; 16],
}
/// Manifest: schermo, tasti e raccolta Immagini (`haiku-caps`). Nota ELF `Haiku`, tipo 1.
#[used]
#[link_section = ".note.haiku"]
static CAPS: [u32; 6] = [6, 4, 1, u32::from_le_bytes(*b"Haik"), u32::from_le_bytes(*b"u\0\0\0"), 0x03 | 1 << 9];
#[link_section = ".bss.app"]
static mut OUT: Out = Out { cmds: [0; 16384], reply: [0; 16] };

#[derive(Clone, Copy)]
struct Pic {
    h: u16,
    video: bool,
    fav: bool,
    secs: u16,
    /// Larghezza e altezza: la griglia tiene le proporzioni.
    wh: (u16, u16),
    min: u32,
    /// Mese (`mkey`), calcolato una volta: la griglia lo chiede di continuo.
    mese: u32,
    name: (u32, u8),
    /// Cartella (l'album), nello stesso deposito dei nomi.
    dir: (u32, u8),
    /// Ritocchi: quarti di giro, esposizione, contrasto, saturazione, calore, filtro.
    ed: [i16; 6],
    /// Nascosta: solo in Nascoste, dopo la password della persona.
    hid: bool,
    /// Raccolte (bit k = `VIEWS[CATS0 + k]`).
    cats: u8,
    /// Le persone nella foto (un bit ciascuna), se la persona ha acceso il raggruppamento.
    pers: u16,
    /// Nel Cestino (Ctrl+Z la rimette).
    gone: bool,
    /// Scelta con le altre.
    su: bool,
}
const NONE: Pic = Pic { h: 0, video: false, fav: false, secs: 0, wh: (0, 0), min: 0, mese: 0, name: (0, 0), dir: (0, 0), ed: [0; 6], hid: false, cats: 0, pers: 0, gone: false, su: false };
static mut PICS: [Pic; MAX] = [NONE; MAX];
static mut NAMES: [u8; NOMI] = [0; NOMI];
const NOMI: usize = 1 << 20;
static mut INFO: [u8; 4096] = [0; 4096];
/// Altezze delle righe della griglia (una per foto e una per mese, al più).
static mut ALTE: [u16; 2 * MAX] = [0; 2 * MAX];

struct App {
    n: usize,
    /// Indici di `PICS` nella vista, dal più recente.
    list: &'static mut [u16; MAX],
    shown: usize,
    view: usize,
    sel: usize,
    top: usize,
    open: bool,
    denied: bool,
    /// Pannello dei ritocchi aperto nel visore e riga scelta.
    edit: bool,
    row: usize,
    /// Nascoste aperte con la password in questa visita; `dirty` = da salvare.
    unlocked: bool,
    dirty: bool,
    /// Ricerca (si scrive direttamente nella griglia, Esc la toglie) e richieste al sistema.
    q: [u8; 96],
    qn: usize,
    /// La casella di Cerca ha i tasti; quante foto scelte e da quale si allarga con Maiusc.
    fuoco: bool,
    ns: usize,
    da: usize,
    send: bool,
    faces: bool,
    /// Raggruppa per persona: chiesto al sistema.
    persone: bool,
    /// Richiesta al sistema (`File` op 10-13) sulle foto scelte o su quella davanti, e foto mandate nel
    /// Cestino: il bit 15 segna la prima di un gruppo, che Ctrl+Z rimette intero.
    ask: u8,
    trashed: &'static mut [u16; MAX],
    nt: usize,
    /// Proprietà aperte (testi in `INFO`) e avviso nella riga in fondo.
    info: usize,
    note: [u8; 96],
    nn: usize,
    /// Mese scelto dai Ricordi (anno × 12 + mese + 1, 0 = tutti) e i Ricordi: mese e copertina.
    mon: u32,
    memo: [(u32, u16); 3],
    nmemo: usize,
    /// Presentazione: ms dell'ultimo cambio (0 = ferma).
    slide: u32,
    /// Album aperto (indice della foto che ne dà il nome; `usize::MAX` = elenco degli album)
    /// e, nell'elenco, gli album: copertina (indice in `list`) e quante foto.
    alb: usize,
    albs: [(u16, u16); 48],
    nalb: usize,
    /// Lato delle miniature scelto con Ctrl+più/meno (0 = secondo lo schermo).
    zoom: u16,
    /// Le carte delle Raccolte (vista, copertina, quante), lo scatto di rotella non ancora usato e
    /// l'inizio del dito nel visore.
    rac: [(u8, u16, u16); 9],
    nrac: usize,
    ruota: i32,
    dito: Option<(u16, u16)>,
    /// Dalla pagina delle Raccolte: Indietro ci torna.
    da_racc: bool,
    /// Visore: ingrandimento in centesimi (100 = intera) e spostamento dal centro; ora dell'ultimo
    /// clic al centro (due vicini ingrandiscono) e la foto a cui tutto questo si riferisce.
    z: u16,
    pan: (i32, i32),
    ora: u32,
    clic_a: u32,
    zfoto: u16,
}

/// Fuori da `App`, che non è tutta a zero: dentro finirebbero nel programma invece che in memoria vuota.
static mut LIST: [u16; MAX] = [0; MAX];
static mut TRASHED: [u16; MAX] = [0; MAX];
static mut APP: App = App { n: 0, list: unsafe { &mut *core::ptr::addr_of_mut!(LIST) }, shown: 0, view: 0, sel: 0, top: 0, open: false, denied: false, edit: false, row: 0, unlocked: false, dirty: false, q: [0; 96], qn: 0, fuoco: false, ns: 0, da: 0, send: false, faces: false, persone: false, ask: 0, trashed: unsafe { &mut *core::ptr::addr_of_mut!(TRASHED) }, nt: 0, info: 0, note: [0; 96], nn: 0, mon: 0, memo: [(0, 0); 3], nmemo: 0, slide: 0, alb: usize::MAX, albs: [(0, 0); 48], nalb: 0, zoom: 0, rac: [(0, 0, 0); 9], nrac: 0, ruota: 0, dito: None, da_racc: false, z: 100, pan: (0, 0), ora: 0, clic_a: 0, zfoto: 0 };

fn pics() -> &'static mut [Pic; MAX] {
    // SAFETY: un solo thread per app.
    unsafe { &mut *core::ptr::addr_of_mut!(PICS) }
}
fn names() -> &'static mut [u8; NOMI] {
    // SAFETY: un solo thread per app.
    unsafe { &mut *core::ptr::addr_of_mut!(NAMES) }
}
/// Mese della foto: anno × 12 + mese + 1.
fn mkey(p: &Pic) -> u32 {
    p.mese
}
fn dir(p: &Pic) -> &'static [u8] {
    &names()[p.dir.0 as usize..p.dir.0 as usize + p.dir.1 as usize]
}
fn name(p: &Pic) -> &'static [u8] {
    &names()[p.name.0 as usize..p.name.0 as usize + p.name.1 as usize]
}

/// Mese (0-11), anno e giorno dai minuti dal 1/1/1970 (la data dello scatto).
fn month(min: u32) -> (usize, u32, u32) {
    let (mut d, mut y) = (min / 1440, 1970);
    loop {
        let n = if y % 4 == 0 && (y % 100 != 0 || y % 400 == 0) { 366 } else { 365 };
        if d < n {
            break;
        }
        d -= n;
        y += 1;
    }
    let feb = if y % 4 == 0 && (y % 100 != 0 || y % 400 == 0) { 29 } else { 28 };
    let mut m = 0;
    for len in [31, feb, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31] {
        if d < len {
            break;
        }
        d -= len;
        m += 1;
    }
    (m, y, d + 1)
}

/// Legge la raccolta a pezzi da 4 KB finché il sistema ne dà.
fn load(a: &mut App, out: &mut Out) {
    let (mut from, mut pool) = (0u32, 0usize);
    loop {
        let mut d = Cmds { b: &mut out.cmds, n: 0 };
        d.req16(6, 1, b"", from, &[], &mut out.reply);
        let Some(len) = d.file_wait(&mut out.reply) else {
            a.denied = from == 0;
            return;
        };
        let (b, mut i, before) = (&out.cmds[..len], 0, from);
        while i + 23 <= len {
            let u16_at = |k: usize| u16::from_le_bytes([b[k], b[k + 1]]);
            let (t, secs, min, fav) = (b[i + 2], u16_at(i + 7), u32::from_le_bytes([b[i + 9], b[i + 10], b[i + 11], b[i + 12]]), b[i + 17] & 1 != 0);
            let (h, cats) = (u16_at(i), b[i + 18]);
            let wh = (u16_at(i + 3), u16_at(i + 5));
            let pers = u16_at(i + 19);
            i += 21;
            let mut nm = [(0u32, 0u8); 2];
            for k in 0..if t == 3 { 5 } else { 2 } {
                let n = *b.get(i).unwrap_or(&0) as usize;
                if k < 2 && pool + n <= names().len() && i + 1 + n <= len {
                    names()[pool..pool + n].copy_from_slice(&b[i + 1..i + 1 + n]);
                    nm[k] = (pool as u32, n as u8);
                    pool += n;
                }
                i += 1 + n;
            }
            from += 1;
            if t != 3 && a.n < MAX {
                pics()[a.n] = Pic { h, video: t == 2, fav, secs, wh, min, mese: {
                    let (m, y, _) = month(min);
                    y * 12 + m as u32 + 1
                }, name: nm[0], dir: nm[1], ed: [0; 6], hid: false, cats, pers, gone: false, su: false };
                a.n += 1;
            }
        }
        if from == before {
            return;
        }
    }
}

/// Dal più recente, a parità nell'ordine d'arrivo: heapsort, senza memoria e veloce anche con decine di migliaia.
fn dal_recente(v: &mut [u16]) {
    let dopo = |a: u16, b: u16| (pics()[a as usize].min, b) < (pics()[b as usize].min, a);
    let giu = |v: &mut [u16], mut i: usize| loop {
        let mut c = 2 * i + 1;
        if c >= v.len() {
            break;
        }
        if c + 1 < v.len() && dopo(v[c + 1], v[c]) {
            c += 1;
        }
        if !dopo(v[c], v[i]) {
            break;
        }
        v.swap(i, c);
        i = c;
    };
    // Il mucchio tiene in cima la più vecchia: tolta una per volta va in fondo.
    for i in (0..v.len() / 2).rev() {
        giu(v, i);
    }
    for n in (1..v.len()).rev() {
        v.swap(0, n);
        giu(&mut v[..n], 0);
    }
}

impl App {
    fn filter(&mut self) {
        self.shown = 0;
        self.lascia();
        if self.view != ALBUMS && self.view != PEOPLE {
            self.alb = usize::MAX;
        }
        if self.view != HIDDEN {
            self.unlocked = false;
        }
        for i in 0..self.n {
            let p = &pics()[i];
            let inview = match self.view {
                0 => true,
                FAVS => p.fav,
                ALBUMS => self.alb == usize::MAX || dir(p) == dir(&pics()[self.alb]),
                PEOPLE if self.alb < 16 => p.pers & 1 << self.alb != 0,
                PEOPLE => p.pers != 0 || p.cats & 1 << 7 != 0,
                v => v >= CATS0 && p.cats & 1 << (v - CATS0) != 0,
            };
            if !p.gone && if self.view == HIDDEN { p.hid } else { !p.hid && inview && self.found(p) && (self.mon == 0 || mkey(p) == self.mon) } {
                self.list[self.shown] = i as u16;
                self.shown += 1;
            }
        }
        dal_recente(&mut self.list[..self.shown]);
        (self.sel, self.top) = (0, 0);
        self.nrac = 0;
        if self.view == RACC {
            for v in (CATS0..VIEWS.len()).chain([HIDDEN]) {
                let c = v.wrapping_sub(CATS0);
                let mut it = pics()[..self.n].iter().filter(|p| !p.gone && if v == HIDDEN { p.hid } else { !p.hid && p.cats & 1 << c != 0 });
                let h = it.clone().max_by_key(|p| p.min).map_or(0, |p| p.h);
                let n = it.by_ref().count() as u16;
                // Le Nascoste ci sono sempre, senza copertina né numero.
                if v == HIDDEN || n > 0 {
                    self.rac[self.nrac] = (v as u8, h, n);
                    self.nrac += 1;
                }
            }
            self.shown = 0;
        }
        if self.cards() {
            self.albums();
        }
        // Ricordi: i tre mesi con più foto (almeno due), solo nella Libreria intera.
        self.nmemo = 0;
        if self.view == 0 && self.qn == 0 && self.mon == 0 {
            let mut k = 0;
            while k < self.shown {
                let m = mkey(self.pic(k));
                let n = (k..self.shown).take_while(|&j| mkey(self.pic(j)) == m).count();
                let c = (n as u32) << 16 | k as u32;
                if n >= 2 {
                    let at = self.memo[..self.nmemo].iter().position(|x| x.0 >> 16 < n as u32).unwrap_or(self.nmemo);
                    if at < 3 {
                        self.memo.copy_within(at..2, at + 1);
                        self.memo[at] = (c, self.pic(k).h);
                        self.nmemo = (self.nmemo + 1).min(3);
                    }
                }
                k += n;
            }
        }
    }
    /// Elenco degli album: si vede quando la vista è Album e non se ne è aperto uno.
    fn cards(&self) -> bool {
        (self.view == ALBUMS || self.view == PEOPLE && pics()[..self.n].iter().any(|p| p.pers != 0)) && self.alb == usize::MAX && self.qn == 0
    }
    /// Apre la carta `k`: un album prende il nome da una sua foto, una persona è il suo numero.
    fn apri_carta(&mut self, k: usize) {
        self.alb = if self.view == PEOPLE { self.albs[k].0 as usize >> 12 } else { self.list[self.albs[k].0 as usize] as usize };
        self.filter();
    }
    /// Gli album dalle foto della vista (dal più recente): una carta per cartella.
    fn albums(&mut self) {
        self.nalb = 0;
        if self.view == PEOPLE {
            // La copertina sta nei 12 bit bassi: fra le prime 4096 della vista, che sono le più recenti.
            for b in 0..16 {
                let mut suoi = (0..self.shown).filter(|&k| self.pic(k).pers & 1 << b != 0);
                if let Some(k) = suoi.next() {
                    self.albs[self.nalb] = ((b << 12 | k.min(4095)) as u16, 1 + suoi.count() as u16);
                    self.nalb += 1;
                }
            }
            return;
        }
        for k in 0..self.shown {
            let d = dir(self.pic(k));
            match self.albs[..self.nalb].iter().position(|a| dir(self.pic(a.0 as usize)) == d) {
                Some(j) => self.albs[j].1 += 1,
                None if self.nalb < self.albs.len() => {
                    self.albs[self.nalb] = (k as u16, 1);
                    self.nalb += 1;
                }
                None => {}
            }
        }
    }
    /// Inizio della griglia: sotto i Ricordi quando si vedono.
    fn grid0(&self) -> u16 {
        TOP + if self.top == 0 && self.nmemo > 0 { STRIP } else { 0 }
    }
    fn lascia(&mut self) {
        (self.ns, self.da) = (0, 0);
        pics()[..self.n].iter_mut().for_each(|p| p.su = false);
    }
    /// Sceglie o lascia la foto `k`; con Maiusc tutte da quella di prima fino a qui.
    fn scegli(&mut self, k: usize, fino: bool) {
        if fino {
            let da = self.da.min(self.shown.saturating_sub(1));
            self.lascia();
            if da != k {
                (da.min(k)..=da.max(k)).for_each(|j| pics()[self.list[j] as usize].su = true);
                self.ns = da.abs_diff(k) + 1;
            }
            self.da = da;
        } else {
            let p = &mut pics()[self.list[k] as usize];
            p.su = !p.su;
            (self.ns, self.da) = (if p.su { self.ns + 1 } else { self.ns - 1 }, k);
        }
        self.sel = k;
    }
    /// La foto risponde al filtro («tipo:video», «mese:novembre 2026»)?
    fn passa(p: &Pic, f: &[u8]) -> bool {
        if let Some(&(.., c)) = FILTRI.iter().find(|x| f.eq_ignore_ascii_case(x.0.as_bytes())) {
            return if c == 8 { p.fav } else { p.cats & 1 << c != 0 };
        }
        let mut b = [0u8; 32];
        let n = mese(&mut b, p.min);
        f.eq_ignore_ascii_case(&b[..n])
    }
    /// Quante foto fra quelle della vista (senza la ricerca) rispondono a `f`.
    fn conta(&self, f: &[u8]) -> usize {
        pics()[..self.n].iter().filter(|p| !p.gone && p.hid == (self.view == HIDDEN) && Self::passa(p, f)).count()
    }
    /// Ogni filtro in testa alla ricerca risponde; ogni altra parola è nel nome, nel mese, nell'anno o nel nome di una raccolta.
    fn found(&self, p: &Pic) -> bool {
        let (m, y, _) = month(p.min);
        // Una data assurda non deve fermare l'app: c'è posto per ogni anno.
        let mut yb = [0u8; 10];
        let ye = num(&mut yb, 0, y, 4);
        let parola = |w: &[u8]| {
            let has = |s: &[u8]| s.windows(w.len()).any(|x| x.eq_ignore_ascii_case(w));
            has(name(p)) || has(MONTHS[m].as_bytes()) || has(&yb[..ye]) || (0..8).any(|k| p.cats & 1 << k != 0 && has(VIEWS[CATS0 + k].as_bytes()))
        };
        // Un filtro vale quando lo chiude uno spazio: mentre lo si scrive è una parola come le altre.
        let q = &self.q[..self.qn];
        let (chiuse, resto) = q.split_at(q.iter().rposition(|&c| c == b' ').map_or(0, |i| i + 1));
        chiuse.split(|&c| c == b' ').filter(|w| !w.is_empty()).all(|w| if w.contains(&b':') { Self::passa(p, w) } else { parola(w) }) && (resto.is_empty() || parola(resto))
    }
    fn pic(&self, k: usize) -> &'static Pic {
        &pics()[self.list[k] as usize]
    }
    /// La riga che comincia dalla foto `k` (stesso mese): quante foto e quanto alta. Ognuna tiene
    /// le sue proporzioni; la riga piena si stringe quanto basta a stare nella larghezza.
    fn row(&self, k: usize) -> (usize, u16) {
        let (base, w) = (cell(), ww().saturating_sub(32) as u32);
        let m = self.pic(k).mese;
        let (mut n, mut sum) = (0, 0u32);
        while k + n < self.shown && self.pic(k + n).mese == m {
            sum += larga(self.pic(k + n), base) as u32;
            n += 1;
            let gaps = GAP as u32 * (n as u32 - 1);
            if sum + gaps >= w {
                return (n, (base as u32 * w.saturating_sub(gaps) / sum).min(base as u32) as u16);
            }
        }
        (n, base)
    }
    /// Righe della griglia: `(primo, quanti, altezza)`; le intestazioni dei mesi hanno 0 foto.
    fn rows(&self, mut f: impl FnMut(usize, usize, u16) -> bool) {
        let mut k = 0;
        while k < self.shown {
            if (k == 0 || self.pic(k - 1).mese != self.pic(k).mese) && !f(k, 0, HEAD) {
                return;
            }
            let (n, h) = self.row(k);
            if !f(k, n, h) {
                return;
            }
            k += n;
        }
    }
    /// La foto sopra o sotto quella scelta: la più vicina di lato.
    fn vert(&self, down: bool) -> usize {
        let centro = |k: usize, i: usize, h: u16| (k..i).map(|j| larga(self.pic(j), h) as u32 + GAP as u32).sum::<u32>() + larga(self.pic(i), h) as u32 / 2;
        let (mut prima, mut qui, mut dopo) = ((0, 0, 0), (0, 0, 0), (0, 0, 0));
        self.rows(|k, n, h| {
            if n == 0 {
                return true;
            }
            if qui.1 > 0 {
                dopo = (k, n, h);
                return false;
            }
            if (k..k + n).contains(&self.sel) {
                qui = (k, n, h);
            } else {
                prima = (k, n, h);
            }
            true
        });
        let (k, n, h) = if down { dopo } else { prima };
        if n == 0 {
            return self.sel;
        }
        let x = centro(qui.0, self.sel, qui.2);
        (k..k + n).min_by_key(|&i| centro(k, i, h).abs_diff(x)).unwrap_or(k)
    }
    /// La rotella, o il dito che tira la griglia: una riga a scatto.
    fn rotella(&mut self, d: i32) {
        self.ruota += d;
        while self.ruota.abs() >= 3 {
            let su = self.ruota > 0;
            self.ruota -= if su { 3 } else { -3 };
            if self.open {
                // Nel visore la rotella ingrandisce, come in Loupe.
                let z = self.z as i32;
                self.zoom_a(if su { z * 5 / 4 } else { z * 4 / 5 }, 0, 0);
            } else if self.cards() || self.view == RACC {
                let last = if self.view == RACC { self.nrac } else { self.nalb }.saturating_sub(1);
                self.sel = if su { self.sel.saturating_sub(cols()) } else { (self.sel + cols()).min(last) };
            } else {
                let (top, mut i, mut h, mut teste) = (self.top, 0, HEAD as u32, [false; 2]);
                let prossima = if su { top.saturating_sub(1) } else { top + 1 };
                self.rows(|_, n, rh| {
                    if i >= top {
                        h += rh as u32 + GAP as u32;
                    }
                    if i == prossima {
                        teste[0] = n == 0;
                    }
                    i += 1;
                    true
                });
                if su {
                    self.top = prossima.saturating_sub(teste[0] as usize);
                    if self.top == 1 && self.nmemo == 0 {
                        self.top = 0;
                    }
                } else if h > (wh() - self.grid0()) as u32 {
                    self.top = prossima + teste[0] as usize;
                }
            }
        }
    }
    /// La zona del visore e la foto intera dentro (larghezza e altezza).
    fn visore(&self) -> (i32, i32, i32, i32) {
        let side = if self.edit || self.info > 0 { LATO } else { 0 };
        let (w, h) = (ww().saturating_sub(96 + side).max(1) as i32, wh().saturating_sub(TOP + 52).max(1) as i32);
        let p = self.pic(self.sel);
        let (mut a, mut b) = (p.wh.0.max(1) as i32, p.wh.1.max(1) as i32);
        if p.ed[0] & 1 != 0 {
            (a, b) = (b, a);
        }
        if a * h > b * w { (w, h, w, w * b / a) } else { (w, h, h * a / b, h) }
    }
    /// Ingrandisce tenendo fermo il punto a `(dx, dy)` dal centro, e non lascia uscire la foto.
    fn zoom_a(&mut self, z: i32, dx: i32, dy: i32) {
        let (z, old) = (z.clamp(100, 400), self.z as i32);
        self.pan = (dx - (dx - self.pan.0) * z / old, dy - (dy - self.pan.1) * z / old);
        self.z = z as u16;
        self.sposta(0, 0);
    }
    fn sposta(&mut self, dx: i32, dy: i32) {
        let (w, h, fw, fh) = self.visore();
        let (mx, my) = ((fw * self.z as i32 / 100 - w).max(0) / 2, (fh * self.z as i32 / 100 - h).max(0) / 2);
        self.pan = ((self.pan.0 + dx).clamp(-mx, mx), (self.pan.1 + dy).clamp(-my, my));
    }
    fn key(&mut self, k: u32) {
        let last = if self.cards() { self.nalb } else { self.shown }.saturating_sub(1);
        if k & (K_SYS | SYS_CERCA) == K_SYS | SYS_CERCA {
            return self.fuoco = k & 1 != 0;
        }
        if k & K_SYS != 0 {
            if k & SYS_WHEEL != 0 {
                // Il pizzico (o Ctrl e rotella) ingrandisce soltanto: in griglia non scorre.
                if k & 1 << 8 != 0 && !self.open {
                    return;
                }
                return self.rotella(k as u8 as i8 as i32);
            }
            if k & 0x0F00_0000 == 0 {
                // SAFETY: un solo thread per app.
                unsafe { *core::ptr::addr_of_mut!(AREA) = (((k >> 12) & 0xFFF) as u16, (k & 0xFFF) as u16) };
            }
            return;
        }
        // Tasti come la Foto della scrivania: Alt+1-3 viste, «.» preferito, F9 Proprietà,
        // F5 presentazione, Ctrl+R ruota, Ctrl+più/meno miniature.
        let k = match k {
            0x0200_0031..=0x0200_0033 => K_MENU | (k & 0xF),
            0x0200_0034 => K_MENU | (RACC as u32 + 1),
            46 if self.open || self.ns > 0 && !self.fuoco => 102,
            F9 => 105,
            F5 => K_MENU | M_SLIDE,
            _ => k,
        };
        if k == K_CTRL | 114 && self.open {
            let i = self.list[self.sel] as usize;
            pics()[i].ed[0] = (pics()[i].ed[0] + 1) % 4;
            self.dirty = true;
            return;
        }
        if (k == K_CTRL | 43 || k == K_CTRL | 45) && !self.open {
            let c = cell() as i32 + if k & 0xFF == 43 { 30 } else { -30 };
            self.zoom = c.clamp(80, 240) as u16;
            return;
        }
        if self.edit && self.open {
            let i = self.list[self.sel] as usize;
            let (_, step, lo, hi) = EDITS[self.row];
            let v = &mut pics()[i].ed[self.row];
            match k {
                K_UP => self.row = self.row.saturating_sub(1),
                K_DOWN => self.row = (self.row + 1).min(EDITS.len() - 1),
                K_LEFT => *v = if self.row == 0 { (*v + 3) % 4 } else { (*v - step).max(lo) },
                K_RIGHT => *v = if self.row == 0 { (*v + 1) % 4 } else { (*v + step).min(hi) },
                8 | K_DEL => *v = 0,
                _ if k == K_MENU | M_RESET => pics()[i].ed = [0; 6],
                27 | 13 | 101 => self.edit = false,
                _ if k == K_MENU | M_EDIT => self.edit = false,
                _ => {}
            }
            return;
        }
        if k & 0xF800_0000 == K_OPEN {
            // «Apri con Foto»: il file dato dalla persona, se è nella raccolta.
            let h = (k & 0xFFFF) as u16;
            if let Some(i) = pics()[..self.n].iter().position(|p| p.h == h && !p.hid && !p.gone) {
                (self.view, self.qn, self.mon) = (0, 0, 0);
                self.filter();
                self.sel = self.list[..self.shown].iter().position(|&j| j as usize == i).unwrap_or(0);
                self.open = true;
            }
            return;
        }
        if k == K_UNLOCKED {
            self.unlocked = true;
            return;
        }
        if k == 104 && self.open || k == K_MENU | M_HIDE && (self.open || self.ns > 0) {
            // Nasconde (o rimette in Libreria) e passa alla foto dopo.
            let (sel, molte) = (self.sel, self.ns > 0 && !self.open);
            for j in 0..self.shown {
                let p = &mut pics()[self.list[j] as usize];
                p.hid ^= if molte { p.su } else { j == sel };
            }
            self.filter();
            (self.sel, self.dirty) = (sel.min(self.shown.saturating_sub(1)), true);
            self.open &= self.shown > 0;
            return;
        }
        if self.open && !self.edit && self.shown > 0 {
            // Più, meno e 0; da ingrandita le frecce spostano.
            let z = self.z as i32;
            match k {
                43 | 61 => return self.zoom_a(z * 5 / 4, 0, 0),
                45 => return self.zoom_a(z * 4 / 5, 0, 0),
                48 => return self.zoom_a(100, 0, 0),
                K_LEFT if z > 100 => return self.sposta(80, 0),
                K_RIGHT if z > 100 => return self.sposta(-80, 0),
                K_UP if z > 100 => return self.sposta(0, 80),
                K_DOWN if z > 100 => return self.sposta(0, -80),
                27 if z > 100 => return self.zoom_a(100, 0, 0),
                _ => {}
            }
        }
        self.nn = 0;
        if self.slide > 0 {
            // Un tasto qualunque ferma la presentazione.
            self.slide = 0;
            return;
        }
        if (k == 112 && self.open || k == K_MENU | M_SLIDE) && self.shown > 0 {
            (self.open, self.slide, self.edit, self.info) = (true, 1, false, 0);
            return;
        }
        if k == K_CTRL | 102 && !self.open {
            return self.fuoco = true;
        }
        if k == K_MENU | M_LASCIA || k == 27 && !self.open && self.ns > 0 && !self.fuoco {
            return self.lascia();
        }
        if !self.open && !self.cards() && self.shown > 0 {
            if k == K_MENU | M_SCEGLI {
                return self.scegli(self.sel, false);
            }
            if k == K_CTRL | 97 && !self.fuoco {
                self.lascia();
                (0..self.shown).for_each(|j| pics()[self.list[j] as usize].su = true);
                return self.ns = self.shown;
            }
        }
        let dentro = self.mon > 0 || (self.view == ALBUMS || self.view == PEOPLE) && self.alb != usize::MAX || self.da_racc && self.view != RACC;
        if (k == 27 && self.qn == 0 || k == K_MENU | M_BACK) && !self.open && dentro {
            if self.da_racc && self.view != RACC {
                self.view = RACC;
            }
            (self.mon, self.alb, self.da_racc) = (0, usize::MAX, false);
            return self.filter();
        }
        if k == K_MENU | M_BACK {
            (self.open, self.edit, self.info) = (false, false, 0);
            return;
        }
        if matches!(k, K_LEFT | K_RIGHT | 27) {
            self.info = 0;
        }
        let molte = self.ns > 0 && !self.open;
        match k {
            _ if k == K_CTRL | 122 || k == K_MENU | M_UNDO => return self.ask = 11,
            102 | K_DEL if !self.open && (!molte || self.fuoco) => {}
            105 if !self.open => {}
            _ if self.shown == 0 => {}
            102 => return self.ask = 12,
            _ if k == K_MENU | M_FAV => return self.ask = 12,
            K_DEL => return self.ask = 10,
            _ if k == K_MENU | M_TRASH => return self.ask = 10,
            105 if self.info > 0 => return self.info = 0,
            105 => return self.ask = 13,
            _ if k == K_MENU | M_INFO => return self.ask = 13,
            _ => {}
        }
        if k == K_MENU | M_SEND && self.open {
            self.send = true;
            return;
        }
        if k == K_MENU | M_PEOPLE {
            self.persone = true;
            return;
        }
        if k == K_MENU | M_FACES {
            self.faces = true;
            return;
        }
        if self.fuoco && k == 13 {
            return self.fuoco = false;
        }
        if !self.open && k < 0x11_0000 && (k >= 32 || k == 8 || k == 27 && (self.fuoco || self.qn > 0)) {
            // Ricerca: lettere nella casella o nella griglia, ⌫ toglie, Esc svuota.
            self.fuoco = k != 27;
            match char::from_u32(k) {
                _ if k == 27 => self.qn = 0,
                _ if k == 8 => {
                    while self.qn > 0 {
                        self.qn -= 1;
                        if self.q[self.qn] & 0xC0 != 0x80 {
                            break;
                        }
                    }
                }
                Some(c) if self.qn + c.len_utf8() <= self.q.len() => self.qn += c.encode_utf8(&mut self.q[self.qn..]).len(),
                _ => return,
            }
            return self.filter();
        }
        if self.view == RACC && !self.open {
            let last = self.nrac.saturating_sub(1);
            match k {
                13 if self.sel < self.nrac => {
                    (self.view, self.da_racc) = (self.rac[self.sel].0 as usize, true);
                    return self.filter();
                }
                K_LEFT => return self.sel = self.sel.saturating_sub(1),
                K_RIGHT => return self.sel = (self.sel + 1).min(last),
                K_UP => return self.sel = self.sel.saturating_sub(cols()),
                K_DOWN => return self.sel = (self.sel + cols()).min(last),
                _ => {}
            }
        }
        match k & !K_CTRL {
            101 if self.open => (self.edit, self.row) = (true, 1),
            _ if k == K_MENU | M_EDIT && self.open => (self.edit, self.row) = (true, 1),
            _ if k == K_MENU | M_RESET && self.open => pics()[self.list[self.sel] as usize].ed = [0; 6],
            13 if self.cards() && self.sel < self.nalb => self.apri_carta(self.sel),
            13 if self.shown > 0 => self.open = true,
            27 | 8 => self.open = false,
            9 => {
                (self.view, self.da_racc) = ((self.view + 1) % VIEWS.len(), false);
                self.filter();
            }
            K_LEFT => self.sel = self.sel.saturating_sub(1),
            K_RIGHT => self.sel = (self.sel + 1).min(last),
            K_UP | K_DOWN if !self.open && !self.cards() => self.sel = self.vert(k == K_DOWN),
            K_UP if !self.open => self.sel = self.sel.saturating_sub(cols()),
            K_DOWN if !self.open => self.sel = (self.sel + cols()).min(last),
            K_PGUP => self.sel = self.sel.saturating_sub(cols() * 3),
            K_PGDN => self.sel = (self.sel + cols() * 3).min(last),
            K_HOME => self.sel = 0,
            K_END => self.sel = last,
            _ if k & K_MENU != 0 && (k & 0xFF) as usize <= RACC + 1 => {
                self.view = (k & 0xFF) as usize - 1;
                (self.open, self.da_racc) = (false, false);
                self.filter();
            }
            _ => {}
        }
    }
    /// Il pannello dei ritocchi col puntatore: la riga presa resta quella finché si tira.
    fn ritocca(&mut self, x: i16, y: u16, tira: bool) {
        let (i, r) = (self.list[self.sel] as usize, (y / RIGA) as usize);
        if !tira && r >= EDITS.len() {
            return if x > PW as i16 / 2 { self.edit = false } else { pics()[i].ed = [0; 6] };
        }
        if !tira {
            self.row = r;
        }
        let v = &mut pics()[i].ed[self.row];
        *v = match self.row {
            0 | 5 => (x * 4 / PW as i16).min(3),
            k => EDITS[k].2 + (x as i32 * (EDITS[k].3 - EDITS[k].2) as i32 / PW as i32) as i16,
        };
    }
    /// Prima riga visibile tale che la foto scelta si veda (con la sua intestazione, se c'è).
    fn scroll(&mut self) {
        // Un giro solo sulle righe (con migliaia di foto conta): di ognuna l'altezza, 0 = un mese.
        // SAFETY: un solo thread per app.
        let alte = unsafe { &mut *core::ptr::addr_of_mut!(ALTE) };
        let (sel, mut row, mut first) = (self.sel, 0, 0);
        self.rows(|k, c, rh| {
            alte[row] = if c == 0 { 0 } else { rh };
            if c == 0 {
                first = row;
            }
            row += 1;
            c == 0 || !(k..k + c).contains(&sel)
        });
        let Some(row) = row.checked_sub(1) else { return self.top = 0 };
        let first = if first + 1 == row { first } else { row };
        self.top = self.top.min(first);
        // Da `row` all'insù finché ci sta, senza scendere sotto `self.top`.
        let avail = (wh() - self.grid0()) as u32;
        let (mut top, mut h) = (row, alte[row] as u32 + GAP as u32);
        while top > self.top {
            let su = if alte[top - 1] == 0 { 0 } else { alte[top - 1] as u32 + GAP as u32 };
            // La prima riga visibile ha sempre il suo mese sopra.
            let teste = alte[top..row].iter().filter(|&&a| a == 0).count() as u32 + (alte[top - 1] != 0) as u32;
            if h + su + teste * HEAD as u32 > avail {
                break;
            }
            (top, h) = (top - 1, h + su);
        }
        self.top = top;
    }
    /// Un clic, o il dito che tira (`tira`: conta solo sui cursori dei ritocchi).
    /// Nella griglia Maiusc, o tirare, sceglie fino a lì; con Ctrl (`una`) una alla volta.
    fn click(&mut self, x: u16, y: u16, tira: bool, una: bool) {
        let px = x as i32 - (ww() - LATO) as i32 - 20;
        if self.open && (self.edit || self.info > 0) && px >= -20 && (tira || y >= TOP) {
            if !tira && y < RIGHE && px > PW as i32 - 24 {
                (self.edit, self.info) = (false, 0);
            } else if self.edit {
                self.ritocca(px.clamp(0, PW as i32) as i16, y.saturating_sub(RIGHE), tira);
            }
            return;
        }
        if tira && !self.open && (self.dito.is_some() || self.cards() || y < self.grid0()) {
            return;
        }
        if !tira {
            self.dito = None;
        }
        if self.open {
            let w = ww() - if self.edit || self.info > 0 { LATO } else { 0 };
            if tira && self.z > 100 {
                // Da ingrandita si trascina la foto.
                if let Some((x0, y0)) = self.dito.filter(|d| d.0 != u16::MAX) {
                    self.sposta(x as i32 - x0 as i32, y as i32 - y0 as i32);
                    self.dito = Some((x, y));
                }
                return;
            }
            if tira {
                // Il dito: di lato cambia foto, in giù chiude. Uno scatto per tocco.
                if let Some((x0, y0)) = self.dito.filter(|d| d.0 != u16::MAX) {
                    let (dx, dy) = (x as i32 - x0 as i32, y as i32 - y0 as i32);
                    if dx.abs() > 80 || dy > 120 {
                        // Il resto del gesto non fa altro (nemmeno nella griglia sotto).
                        self.dito = Some((u16::MAX, 0));
                        if dy > 120 && dy > dx.abs() {
                            (self.open, self.edit, self.info) = (false, false, 0);
                        } else {
                            self.sel = if dx > 0 { self.sel.saturating_sub(1) } else { (self.sel + 1).min(self.shown - 1) };
                        }
                    }
                }
                return;
            }
            self.dito = Some((x, y));
            if x < w / 5 && self.z == 100 {
                self.sel = self.sel.saturating_sub(1);
            } else if x > w - w / 5 && self.z == 100 {
                self.sel = (self.sel + 1).min(self.shown - 1);
            } else if self.ora.wrapping_sub(self.clic_a) < 500 {
                // Due clic: ingrandisce lì, o torna intera.
                let (dx, dy) = (x as i32 - w as i32 / 2, y as i32 - (TOP + 8) as i32 - self.visore().1 / 2);
                self.zoom_a(if self.z > 100 { 100 } else { 250 }, dx, dy);
                self.clic_a = 0;
            } else {
                self.clic_a = self.ora;
            }
            return;
        }
        if self.view == RACC {
            let (c, n) = (cell() + GAP, cols());
            let k = ((y.saturating_sub(TOP)) / (c + 24)) as usize * n + (x.saturating_sub(16) / c) as usize;
            if k < self.nrac && !tira {
                (self.view, self.sel, self.da_racc) = (self.rac[k].0 as usize, 0, true);
                self.filter();
            }
            return;
        }
        if y < self.grid0() {
            // Un Ricordo: la Libreria di quel mese (Esc torna a tutte).
            let k = (x.saturating_sub(16) / 216) as usize;
            if k < self.nmemo {
                let i = (self.memo[k].0 & 0xFFFF) as usize;
                self.mon = mkey(self.pic(i));
                self.filter();
            }
            return;
        }
        if self.cards() {
            let (c, n) = (cell() + GAP, cols());
            let fit = ((wh() - TOP) / (c + 24)).max(1) as usize;
            let first = (self.sel / n + 1).saturating_sub(fit) * n;
            let k = first + ((y - TOP) / (c + 24)) as usize * n + (x.saturating_sub(16) / c) as usize;
            if k < self.nalb {
                self.sel = k;
                self.apri_carta(k);
            }
            return;
        }
        let (mut yy, mut row, top) = (self.grid0(), 0, self.top);
        let mut hit = None;
        let me = &*self;
        me.rows(|k, n, rh| {
            row += 1;
            if row <= top {
                return true;
            }
            if n > 0 && row == top + 1 {
                yy += HEAD;
            }
            if n > 0 && y >= yy && y < yy + rh {
                let mut xx = 16;
                hit = (k..k + n).find(|&j| {
                    xx += larga(me.pic(j), rh) + GAP;
                    x < xx
                });
                return false;
            }
            yy += if n == 0 { HEAD } else { rh + GAP };
            yy < wh()
        });
        match hit {
            Some(k) if tira || una || self.ns > 0 => self.scegli(k, tira),
            Some(k) => {
                self.open = self.sel == k;
                (self.sel, self.da) = (k, k);
            }
            None => self.lascia(),
        }
    }
}

const ESC: &[u8] = " · Esc".as_bytes();

/// Larghezza di una foto alta `h`, fra metà e due volte e mezzo (le panoramiche si ritagliano).
fn larga(p: &Pic, h: u16) -> u16 {
    let (mut w, mut a) = p.wh;
    if p.ed[0] & 1 != 0 {
        (w, a) = (a, w);
    }
    ((h as u32 * w.max(1) as u32 / a.max(1) as u32) as u16).clamp(h / 2, h * 5 / 2)
}

/// Le Raccolte: una carta per ognuna che ha qualcosa, e le Nascoste col lucchetto.
fn racc(d: &mut Cmds, a: &App) {
    let (c, n) = (cell() + GAP, cols());
    for (k, &(v, h, quante)) in a.rac[..a.nrac].iter().enumerate() {
        let (x, y) = (16 + (k % n) as u16 * c, TOP + (k / n) as u16 * (c + 24));
        if k == a.sel {
            d.pezzo(7, [x, y, cell(), cell()], 8, 0);
        }
        let v = v as usize;
        if v == HIDDEN {
            d.rect(x, y, cell(), cell(), 8, T_WINDOW);
            d.sym(x + cell() / 2 - 16, y + cell() / 2 - 16, 32, 25, T_TEXT2);
        } else {
            d.image(x, y, cell(), cell(), h, 8, false);
            let mut b = [0u8; 8];
            let e = num(&mut b, 0, quante as u32, 1);
            d.text_st(x, y + cell() + 4, cell(), 12, T_TEXT2, 2, &b[..e]);
        }
        d.text_st(x, y + cell() + 4, cell(), 0, T_TEXT, 1 | 8, VIEWS[v].as_bytes());
    }
}

/// Album come carte: copertina, nome della cartella e numero di foto.
fn cards(d: &mut Cmds, a: &App) {
    let (c, n) = (cell() + GAP, cols());
    let fit = ((wh() - TOP) / (c + 24)).max(1) as usize;
    let first = (a.sel / n + 1).saturating_sub(fit) * n;
    for k in first..a.nalb {
        let (x, y) = (16 + (k % n) as u16 * c, TOP + ((k - first) / n) as u16 * (c + 24));
        if y + c > wh() {
            break;
        }
        let persona = a.view == PEOPLE;
        let p = a.pic(a.albs[k].0 as usize & if persona { 0xFFF } else { 0xFFFF });
        if k == a.sel {
            d.pezzo(7, [x, y, cell(), cell()], 8, 0);
        }
        d.image(x, y, cell(), cell(), p.h, 8, false);
        let mut nome = *b"Persona    ";
        let fine = num(&mut nome, 8, (a.albs[k].0 >> 12) as u32 + 1, 1);
        d.text_st(x, y + cell() + 4, cell(), 0, T_TEXT, 1 | 8, if persona { &nome[..fine] } else { dir(p) });
        let mut b = [0u8; 8];
        let e = num(&mut b, 0, a.albs[k].1 as u32, 1);
        d.text_st(x, y + cell() + 4, cell(), 12, T_TEXT2, 2, &b[..e]);
    }
}

/// Il filtro di un mese: «mese:novembre 2026», con lo spazio che non va a capo.
fn mese(b: &mut [u8], min: u32) -> usize {
    let (m, y, _) = month(min);
    let n = 5 + MONTHS[m].len();
    b[..5].copy_from_slice(b"mese:");
    b[5..n].copy_from_slice(MONTHS[m].as_bytes());
    b[5] |= 32;
    b[n..n + 2].copy_from_slice("\u{a0}".as_bytes());
    num(b, n + 2, y, 4)
}

/// «Novembre 2026» in `b`; restituisce la fine.
fn month_name(b: &mut [u8], min: u32) -> usize {
    let (m, y, _) = month(min);
    b[..MONTHS[m].len()].copy_from_slice(MONTHS[m].as_bytes());
    b[MONTHS[m].len()] = b' ';
    num(b, MONTHS[m].len() + 1, y, 4)
}

fn paint(d: &mut Cmds, a: &App) {
    if a.view == HIDDEN && !a.unlocked {
        d.vuoto([0, 0, ww(), wh()], 25, "Nascoste", "Scrivi la tua password per vederle.");
        return;
    }
    if a.denied {
        d.vuoto([0, 0, ww(), wh()], 25, "Foto non vede le tue immagini", "Concedi «Immagini» in Impostazioni › Privacy e permessi.");
        return;
    }
    if a.view == RACC && !a.open {
        return racc(d, a);
    }
    if a.shown == 0 {
        let (k, t, f) = match a.view {
            _ if a.qn > 0 => (17, "Nessuna foto trovata", "Prova con un'altra parola."),
            0 => (30, "Nessuna foto", "Quelle che metti in Immagini stanno qui."),
            v if v == CATS0 + 7 => (15, "Niente qui", "Vista › Raggruppa per persona, tutto sul dispositivo."),
            _ => (30, "Niente qui", ""),
        };
        d.vuoto([0, 0, ww(), wh()], k, t, f);
        return;
    }
    if a.open {
        let p = a.pic(a.sel);
        let side = if a.edit || a.info > 0 { LATO } else { 0 };
        d.rect(0, TOP, ww(), wh() - TOP, 0, T_BUIO);
        let (vw, vh, fw, fh) = a.visore();
        if a.z <= 100 {
            d.image_ed(48, TOP + 8, vw as u16, vh as u16, p.h, 0, true, p.ed);
        } else {
            // La foto più grande della zona, ritagliata a quella: la posizione può essere negativa.
            let zona = [0, TOP, ww() - side, wh() - TOP - 44];
            let (w, h) = (fw * a.z as i32 / 100, fh * a.z as i32 / 100);
            let (x, y) = (48 + (vw - w) / 2 + a.pan.0, (TOP + 8) as i32 + (vh - h) / 2 + a.pan.1);
            d.zona(zona);
            d.image_ed(x as u16, y as u16, w as u16, h as u16, p.h, 0, true, p.ed);
            d.zona([0, 0, 0, zona[3]]);
        }
        // Le frecce ai lati: indicano dove toccare.
        let y = TOP + (wh() - TOP - 44) / 2;
        for (x, seg, c) in [(8, 18, a.sel > 0), (ww() - side - 40, 23, a.sel + 1 < a.shown)] {
            if c {
                d.sym(x + 4, y, 24, seg, T_WHITE);
            }
        }
        if a.edit {
            edits(d, a, p);
        }
        let mut b = [0u8; 160];
        let n = name(p).len().min(100);
        b[..n].copy_from_slice(&name(p)[..n]);
        d.text_st(16, wh() - 36, 0, 0, T_WHITE, 4, &b[..n]);
        if p.fav {
            d.sym(16 + 8 * n as u16 + 16, wh() - 36, 18, 16, T_ACCENT);
        }
        if a.info > 0 {
            info(d, a);
        }
        let (m, y, day) = month(p.min);
        let mut i = num(&mut b, 0, day, 1);
        b[i] = b' ';
        i += 1;
        b[i..i + MONTHS[m].len()].copy_from_slice(MONTHS[m].as_bytes());
        i += MONTHS[m].len();
        b[i] = b' ';
        i = num(&mut b, i + 1, y, 4);
        d.text_st(0, wh() - 36, ww() - 16 - side, 0, T_WHITE, 2, &b[..i]);
        return;
    }
    if a.cards() {
        return cards(d, a);
    }
    if a.grid0() > TOP {
        d.text(16, TOP + 4, 0, 18, T_TEXT, true, b"Ricordi");
        for k in 0..a.nmemo {
            let (x, i) = (16 + k as u16 * 216, (a.memo[k].0 & 0xFFFF) as usize);
            d.image(x, TOP + 32, 204, 110, a.memo[k].1, 12, false);
            let mut b = [0u8; 24];
            let e = month_name(&mut b, a.pic(i).min);
            d.rect(x, TOP + 112, 204, 30, 0, T_BUIO);
            d.text(x + 10, TOP + 117, 0, 0, T_WHITE, true, &b[..e]);
        }
    }
    if a.view == ALBUMS && a.alb != usize::MAX && a.qn == 0 {
        let mut b = [0u8; 72];
        let n = dir(&pics()[a.alb]).len().min(60);
        b[..n].copy_from_slice(&dir(&pics()[a.alb])[..n]);
        let e = n + ESC.len();
        b[n..e].copy_from_slice(ESC);
        d.text_st(0, 16, ww() - 16, 0, T_TEXT, 2 | 4, &b[..e]);
    }
    if a.mon > 0 && a.qn == 0 {
        let mut b = [0u8; 32];
        let e = month_name(&mut b, a.pic(0).min);
        b[e..e + ESC.len()].copy_from_slice(ESC);
        d.text_st(0, 16, ww() - 16, 0, T_TEXT, 2, &b[..e + ESC.len()]);
    }
    let (mut y, mut row) = (a.grid0(), 0);
    a.rows(|k, n, rh| {
        row += 1;
        if row <= a.top {
            return true;
        }
        if n == 0 || row == a.top + 1 {
            let mut b = [0u8; 24];
            let e = month_name(&mut b, a.pic(k).min);
            d.text(16, y + 4, 0, 18, T_TEXT, true, &b[..e]);
            y += HEAD;
        }
        if n > 0 {
            let mut xx = 16;
            for c in 0..n {
                let p = a.pic(k + c);
                let (x, w) = (xx, larga(p, rh).min(ww().saturating_sub(16 + xx)));
                xx += w + GAP;
                if if a.ns > 0 { p.su } else { k + c == a.sel } {
                    d.pezzo(7, [x, y, w, rh], 8, 0);
                }
                d.image_ed(x, y, w, rh, p.h, 8, false, p.ed);
                if a.ns > 0 {
                    // Mentre si sceglie, il tondo su ogni foto: vuoto o con la spunta.
                    let x = x + w - 17;
                    d.circle(x, y + 17, 11, T_WHITE);
                    d.circle(x, y + 17, 9, if p.su { T_ACCENT } else { T_SEP });
                    if p.su {
                        d.sym(x - 6, y + 11, 12, 22, 34);
                    }
                }
                if p.video {
                    let mut b = [0u8; 8];
                    let mut i = num(&mut b, 0, p.secs as u32 / 60, 1);
                    b[i] = b':';
                    i = num(&mut b, i + 1, p.secs as u32 % 60, 2);
                    d.rect(x + w - 52, y + rh - 28, 44, 20, 6, T_BUIO);
                    d.text(x + w - 52, y + rh - 26, 44, 12, T_WHITE, false, &b[..i]);
                }
            }
            y += rh + GAP;
        }
        // L'ultima fila può restare a metà: dice che sotto ce ne sono altre.
        y + HEAD < wh()
    });
}

/// L'ispettore del sistema a destra del visore, col titolo; torna dove cominciano le righe, larghe `PW`.
fn pannello(d: &mut Cmds, t: &str) -> u16 {
    let x = ww() - LATO;
    d.rect(x, TOP, LATO, wh() - TOP, 0, T_WINDOW);
    d.pezzo(4, [x, TOP, LATO, wh() - TOP], 0, 0);
    d.text(x + 20, TOP + 16, 0, 18, T_TEXT, true, t.as_bytes());
    x + 20
}

/// Proprietà della foto (dal sistema, `File` op 13): etichetta sopra il valore.
fn info(d: &mut Cmds, a: &App) {
    let (x, mut y) = (pannello(d, "Proprietà"), TOP + 16);
    y += 36;
    // SAFETY: un solo thread per app.
    let b = unsafe { &*core::ptr::addr_of!(INFO) };
    let (mut i, mut lab) = (0, true);
    while i < a.info && y + 40 < wh() {
        let n = b[i] as usize;
        let t = &b[(i + 1).min(a.info)..(i + 1 + n).min(a.info)];
        if lab {
            d.text(x, y, 0, 12, T_TEXT3, false, t);
            y += 18;
        } else {
            d.text_st(x, y, PW, 0, T_TEXT, 8 | 4, t);
            y += 30;
        }
        (i, lab) = (i + 1 + n, !lab);
    }
}

/// Pannello dei ritocchi a destra del visore: frecce su e giù per la riga, sinistra e destra per il valore.
fn edits(d: &mut Cmds, a: &App, p: &Pic) {
    let x = pannello(d, "Ritocchi");
    for (i, &(name, _, lo, hi)) in EDITS.iter().enumerate() {
        let (y, v) = (RIGHE + i as u16 * RIGA, p.ed[i]);
        d.pezzo(3, [x - 8, y, PW + 16, RIGA - 2], 255, (i == a.row) as u8);
        d.text(x, y + 5, 0, 0, T_TEXT, false, name.as_bytes());
        match i {
            0 | 5 => d.segments(x, y + 24, PW, 24, v as usize & 3, &if i == 0 { GIRI } else { LOOKS }.map(str::as_bytes)),
            _ => d.pezzo(6, [x, y + 24, PW, 24], ((v - lo) as u32 * 1000 / (hi - lo) as u32) as u16, 0),
        }
    }
    let y = RIGHE + EDITS.len() as u16 * RIGA + 8;
    d.button(x, y, PW / 2 - 4, b"Ripristina", false);
    d.button(x + PW / 2 + 4, y, PW / 2 - 4, b"Fatto", true);
}

/// Ritocchi salvati: per nome di file.
fn load_edits(a: &App, out: &mut Out) {
    let mut d = Cmds { b: &mut out.cmds, n: 0 };
    d.file(false, FILE, 0, &[], &mut out.reply);
    let Some(n) = d.file_wait(&mut out.reply) else { return };
    for l in out.cmds[..n].split(|&b| b == b'\n') {
        let Some(t) = l.iter().position(|&b| b == b'\t') else { continue };
        let (nm, mut v, mut ed) = (&l[..t], l[t + 1..].split(|&b| b == b' '), [0i16; 6]);
        for e in ed.iter_mut() {
            *e = v.next().map_or(500, |s| s.iter().fold(0i16, |a, &c| a * 10 + (c.wrapping_sub(b'0') as i16 % 10))) - 500;
        }
        (ed[0], ed[5]) = ((ed[0] + 500) & 3, (ed[5] + 500) & 3);
        let hid = v.next() == Some(b"1");
        if let Some(p) = pics()[..a.n].iter_mut().find(|p| name(p) == nm) {
            (p.ed, p.hid) = (ed, hid);
        }
    }
}

/// Righe da scrivere: fuori dallo stack (una pagina sola).
static mut SAVE: [u8; 4096] = [0; 4096];

fn save_edits(a: &App, out: &mut Out) {
    // SAFETY: un solo thread per app.
    let buf = unsafe { &mut *core::ptr::addr_of_mut!(SAVE) };
    let mut i = 0;
    for p in pics()[..a.n].iter().filter(|p| p.ed != [0; 6] || p.hid) {
        let nm = name(p);
        if i + nm.len() + 32 > buf.len() {
            break;
        }
        buf[i..i + nm.len()].copy_from_slice(nm);
        i += nm.len();
        for (k, &e) in p.ed.iter().enumerate() {
            buf[i] = if k == 0 { b'\t' } else { b' ' };
            i = num(buf, i + 1, (e + 500) as u32, 1);
        }
        buf[i..i + 3].copy_from_slice(if p.hid { b" 1\n" } else { b" 0\n" });
        i += 3;
    }
    let mut d = Cmds { b: &mut out.cmds, n: 0 };
    d.file(true, FILE, 0, &buf[..i], &mut out.reply);
    d.file_wait(&mut out.reply);
}

fn declare(d: &mut Cmds, a: &App) {
    d.sys();
    // Nel titolo: le viste; dentro a qualcosa «Indietro», e nel visore i comandi della foto.
    if a.open && a.shown > 0 {
        let p = a.pic(a.sel);
        d.page(name(p));
        d.verb(M_BACK as u16, 0, 4, b"Esc", b"Indietro");
        d.verb(M_FAV as u16, if p.fav { 2 } else { 0 }, 6, b"F", b"Preferito");
        d.verb(M_EDIT as u16, if a.edit { 2 } else { 0 }, 11, b"E", b"Ritocca");
        // Nel titolo anche «Manda a…»: è da qui che passa la graffetta di Messaggi. 48 = segno Invia.
        d.verb(M_SEND as u16, 0, 48, b"", "Manda a…".as_bytes());
        d.verb(M_INFO as u16, if a.info > 0 { 2 } else { 0 }, 31, b"I", "Proprietà".as_bytes());
        d.verb(M_TRASH as u16, 0, 5, b"Canc", b"Nel Cestino");
    } else if a.da_racc || a.mon > 0 || (a.view == ALBUMS || a.view == PEOPLE) && a.alb != usize::MAX {
        d.verb(M_BACK as u16, 0, 4, b"Esc", b"Indietro");
    } else {
        for (i, (v, seg)) in [(0, 42), (ALBUMS, 45), (FAVS, 6), (RACC, 59)].into_iter().enumerate() {
            let su = a.view == v || v == RACC && a.view >= HIDDEN && a.view != RACC;
            d.verb(v as u16 + 1, if su { 2 } else { 0 }, seg, &[b'A', b'l', b't', b' ', b'1' + i as u8], VIEWS.get(v).map_or(b"Raccolte".as_slice(), |s| s.as_bytes()));
        }
    }
    d.menu(b"Vista");
    for (i, v) in VIEWS.iter().enumerate() {
        if i == CATS0 {
            d.sep();
        }
        d.item(i as u16 + 1, if i == a.view { 2 } else { 0 }, b"", v.as_bytes());
    }
    d.sep();
    let (off, sola) = (!(a.open || a.ns > 0) as u8, !a.open as u8);
    d.item(M_SCEGLI as u16, (a.open || a.cards() || a.shown == 0) as u8, "Ctrl clic".as_bytes(), b"Seleziona");
    d.item(M_EDIT as u16, sola | if a.edit { 2 } else { 0 }, b"E", b"Ritocca");
    d.item(M_RESET as u16, sola, b"", b"Ripristina");
    d.item(M_SLIDE as u16, (a.shown == 0) as u8, b"P", b"Presentazione");
    d.item(M_FAV as u16, off, b"F", b"Preferito");
    d.item(M_INFO as u16, sola | if a.info > 0 { 2 } else { 0 }, b"I", "Proprietà".as_bytes());
    d.item(M_SEND as u16, sola, b"", "Manda a…".as_bytes());
    d.item(M_TRASH as u16, off, b"Canc", b"Nel Cestino");
    d.item(M_UNDO as u16, (a.nt == 0) as u8, b"Ctrl+Z", b"Annulla");
    d.item(M_FACES as u16, 0, b"", b"Trova volti");
    d.item(M_PEOPLE as u16, 0, b"", "Raggruppa per persona (s\u{ec}/no)".as_bytes());
    d.item(M_HIDE as u16, off, b"H", if a.view == HIDDEN { b"Mostra in Libreria" } else { b"Nascondi" });
    if a.ns > 0 && !a.open {
        d.scelti(a.ns, M_LASCIA as u16, [0, 0, ww(), wh()]);
        d.della_scelta(M_FAV as u16, 6, b".", b"Preferito");
        d.della_scelta(M_HIDE as u16, 12 + 25, b"", if a.view == HIDDEN { b"Mostra in Libreria" } else { b"Nascondi" });
        d.della_scelta(M_TRASH as u16, 5, b"Canc", b"Nel Cestino");
    }
    let mut b = [0u8; 32];
    let i = num(&mut b, 0, a.shown as u32, 1);
    if !a.open && a.view != RACC {
        // La casella nel titolo; i filtri che servono appena la si tocca, i mesi dal più recente.
        b[i..i + 8].copy_from_slice(b" trovate");
        let s: &[u8] = match a.shown {
            _ if a.qn == 0 => b"",
            0 => b"Nessun risultato",
            1 => b"1 trovata",
            _ => &b[..i + 8],
        };
        d.cerca(a.fuoco, &a.q[..a.qn], s);
        if a.fuoco || a.qn > 0 {
            FILTRI.iter().for_each(|&(f, s, _)| d.filtro(s, a.conta(f.as_bytes()), f.as_bytes()));
            let (mut fatti, mut m) = (0, u32::MAX);
            while let Some(p) = pics()[..a.n].iter().filter(|p| mkey(p) < m && !p.gone && !p.hid).max_by_key(|p| mkey(p)).filter(|_| fatti < 12) {
                let mut b = [0u8; 32];
                let e = mese(&mut b, p.min);
                d.filtro(20, a.conta(&b[..e]), &b[..e]);
                (fatti, m) = (fatti + 1, mkey(p));
            }
        }
    }
    b[i..i + 5].copy_from_slice(b" foto");
    d.status(if a.nn > 0 { &a.note[..a.nn] } else { &b[..i + 5] });
}

#[no_mangle]
#[link_section = ".text._start"]
extern "C" fn _start() -> ! {
    // SAFETY: un solo thread; `OUT` è nella pagina dati dell'app.
    let out = unsafe { &mut *core::ptr::addr_of_mut!(OUT) };
    call(&WANT, &mut out.reply);
    // SAFETY: un solo thread; lo stato sta nei dati, lo stack è di una pagina.
    let a = unsafe { &mut *core::ptr::addr_of_mut!(APP) };
    load(a, out);
    load_edits(a, out);
    a.filter();
    let (mut dirty, mut segui) = (true, true);
    loop {
        if dirty {
            // La griglia segue la foto scelta, ma non quando è la rotella a muoverla.
            if segui {
                a.scroll();
            }
            let mut d = Cmds { b: &mut out.cmds, n: 0 };
            declare(&mut d, a);
            d.declare(&mut out.reply);
            paint(&mut d, a);
            d.send(&mut out.reply);
        }
        let Some(k) = next_key(&mut out.reply) else {
            call(&IDLE, &mut out.reply);
            dirty = false;
            if a.slide > 0 {
                // Presentazione: una foto ogni 3 secondi, poi da capo.
                call(&TIME, &mut out.reply);
                let ms = u32_at(&out.reply, 1).max(1);
                if a.slide == 1 {
                    a.slide = ms;
                } else if ms.wrapping_sub(a.slide) >= 3000 {
                    (a.sel, a.slide, dirty) = ((a.sel + 1) % a.shown.max(1), ms, true);
                }
            }
            continue;
        };
        let (was, prima) = (a.edit, a.view);
        segui = k & (K_SYS | SYS_WHEEL) != K_SYS | SYS_WHEEL;
        if a.open && k & CLICK != 0 {
            call(&TIME, &mut out.reply);
            a.ora = u32_at(&out.reply, 1);
        }
        if k & CLICK != 0 {
            a.click(((k >> 12) & 0xFFF) as u16, (k & 0xFFF) as u16, k & K_SHIFT != 0, k & K_CTRL != 0);
        } else {
            a.key(k);
        }
        // Cambiata foto o chiuso il visore: torna intera.
        let ora = if a.open && a.shown > 0 { a.pic(a.sel).h } else { 0 };
        if ora != a.zfoto {
            (a.zfoto, a.z, a.pan) = (ora, 100, (0, 0));
        }
        let op = core::mem::take(&mut a.ask);
        if op > 0 {
            // Cestino, rimetti, preferito, Proprietà: li fa il sistema sui file della raccolta.
            let (molte, sel, prima) = (a.ns > 0 && !a.open, a.sel, a.nt);
            let accende = molte && (0..a.shown).any(|j| a.pic(j).su && !a.pic(j).fav);
            let mut j = 0;
            loop {
                let i = if op == 11 {
                    // Tutto l'ultimo gruppo, dalla fine.
                    if a.nt == 0 || j > 0 && a.trashed[a.nt] >> 15 != 0 {
                        break;
                    }
                    a.nt -= 1;
                    j = 1;
                    (a.trashed[a.nt] & 0x7FFF) as usize
                } else {
                    let Some(k) = (j..a.shown).find(|&k| if molte { a.pic(k).su && !(op == 12 && accende && a.pic(k).fav) } else { k == sel }) else { break };
                    j = k + 1;
                    a.list[k] as usize
                };
                let mut d = Cmds { b: &mut out.cmds, n: 0 };
                d.req16(op, pics()[i].h, b"", 0, &[], &mut out.reply);
                let n = d.file_wait(&mut out.reply).unwrap_or(0);
                let yes = n > 0 && out.cmds[0] == 1;
                let p = &mut pics()[i];
                match op {
                    10 if yes => {
                        p.gone = true;
                        if a.nt == a.trashed.len() {
                            a.trashed.copy_within(1.., 0);
                            a.nt -= 1;
                        }
                        a.trashed[a.nt] = i as u16 | if a.nt == prima { 1 << 15 } else { 0 };
                        a.nt += 1;
                        // Il nome, o quante.
                        let mut m = name(p).len().min(48);
                        a.note[..m].copy_from_slice(&name(p)[..m]);
                        if a.nt > prima + 1 {
                            m = num(&mut a.note, 0, (a.nt - prima) as u32, 1);
                            a.note[m..m + 5].copy_from_slice(b" foto");
                            m += 5;
                        }
                        let tail = " nel Cestino · Ctrl+Z annulla".as_bytes();
                        a.note[m..m + tail.len()].copy_from_slice(tail);
                        a.nn = m + tail.len();
                    }
                    11 => p.gone = false,
                    12 => p.fav = yes,
                    13 => {
                        // SAFETY: un solo thread per app.
                        let b = unsafe { &mut *core::ptr::addr_of_mut!(INFO) };
                        b[..n].copy_from_slice(&out.cmds[..n]);
                        a.info = n;
                    }
                    _ => {}
                }
            }
            if op != 13 {
                a.info = 0;
                a.filter();
                a.sel = sel.min(a.shown.saturating_sub(1));
                a.open &= a.shown > 0;
            }
        }
        if a.send {
            a.send = false;
            let h = a.pic(a.sel).h;
            let mut d = Cmds { b: &mut out.cmds, n: 0 };
            d.req16(8, h, b"", 0, &[], &mut out.reply);
            d.file_wait(&mut out.reply);
        }
        if a.persone {
            a.persone = false;
            let mut d = Cmds { b: &mut out.cmds, n: 0 };
            d.req16(9, 1, b"", 0, &[], &mut out.reply);
            let stato = d.file_wait(&mut out.reply).map_or(2, |_| out.cmds[0] as usize);
            let testo = ["Persone spente: impronte dei volti cancellate", "Persone accese: le impronte restano nella tua casa cifrata", "Manca il modello dei volti"][stato.min(2)];
            a.nn = testo.len();
            a.note[..a.nn].copy_from_slice(testo.as_bytes());
            rileggi(a, out);
        }
        if a.faces {
            // Il sistema cerca i volti; poi si rilegge la raccolta (le Persone sono cambiate).
            a.faces = false;
            let mut d = Cmds { b: &mut out.cmds, n: 0 };
            d.req16(9, 0, b"", 0, &[], &mut out.reply);
            d.file_wait(&mut out.reply);
            rileggi(a, out);
        }
        // Entrando in Persone si rilegge: il sistema guarda le foto in sottofondo.
        if a.view == PEOPLE && prima != PEOPLE {
            rileggi(a, out);
        }
        if was && !a.edit || a.dirty {
            save_edits(a, out);
            a.dirty = false;
        }
        if a.view == HIDDEN && !a.unlocked && k != K_UNLOCKED && (k & CLICK != 0 || k & K_MENU != 0 || k == 9) {
            // Appena entrati in Nascoste: il sistema chiede la password (o apre se non c'è).
            let mut d = Cmds { b: &mut out.cmds, n: 0 };
            d.req16(7, 0, b"", 0, &[], &mut out.reply);
            a.unlocked = d.file_wait(&mut out.reply).is_some_and(|n| n > 0 && out.cmds[0] == 1);
        }
        dirty = true;
    }
}

/// Rilegge la raccolta dal sistema.
fn rileggi(a: &mut App, out: &mut Out) {
    a.n = 0;
    load(a, out);
    load_edits(a, out);
    a.filter();
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    loop {}
}
