//! Musica isolata (ring 3 / EL0): album, artisti, brani e filmati della raccolta Musica (permesso
//! «Musica», `File` op 6). L'app tiene la coda e la posizione; copertine e fotogrammi li disegna
//! il sistema per handle e il brano in corso lo dice al Centro di controllo (`File` op 14).
#![no_std]
#![no_main]

#[path = "../../kit.rs"]
mod kit;
use kit::*;

/// Area in punti: all'inizio quella della finestra, poi quella che manda il sistema (`K_SYS`).
static mut AREA: (u16, u16) = (880, 528);
fn ww() -> u16 {
    // SAFETY: un solo thread per app.
    unsafe { (*core::ptr::addr_of!(AREA)).0 }
}
fn wh() -> u16 {
    // SAFETY: come sopra.
    unsafe { (*core::ptr::addr_of!(AREA)).1 }
}
const K_SYS: u32 = 0x8000_0000;
const TOP: u16 = 52;
const BAR: u16 = 72;
const ROW: u16 = 40;
const MAX: usize = 512;
/// Viste: Album, Artisti, Brani, Video.
const VIEWS: [&str; 4] = ["Album", "Artisti", "Brani", "Video"];
const M_PLAY: u32 = 20;
const M_NEXT: u32 = 21;
const M_PREV: u32 = 22;
const M_SHUF: u32 = 23;
const M_REP: u32 = 24;
// Comandi del Centro di controllo: `KEY_MENU | 0xFD00 | cmd` (1 play/pausa, 2 avanti, 3 indietro).

#[repr(C)]
struct Out {
    cmds: [u8; 16384],
    reply: [u8; 16],
}
/// Manifest: schermo, tasti e raccolta Musica (`haiku-caps`). Nota ELF `Haiku`, tipo 1.
#[used]
#[link_section = ".note.haiku"]
static CAPS: [u32; 6] = [6, 4, 1, u32::from_le_bytes(*b"Haik"), u32::from_le_bytes(*b"u\0\0\0"), 0x03 | 1 << 10];
#[link_section = ".bss.app"]
static mut OUT: Out = Out { cmds: [0; 16384], reply: [0; 16] };

/// Testo nel deposito dei nomi: posizione e lunghezza.
type Txt = (u16, u8);
#[derive(Clone, Copy)]
struct Track {
    h: u16,
    video: bool,
    secs: u16,
    title: Txt,
    artist: Txt,
    album: Txt,
}
const NONE: Track = Track { h: 0, video: false, secs: 0, title: (0, 0), artist: (0, 0), album: (0, 0) };
static mut TRACKS: [Track; MAX] = [NONE; MAX];
static mut NAMES: [u8; 24576] = [0; 24576];

fn tracks() -> &'static mut [Track; MAX] {
    // SAFETY: un solo thread per app.
    unsafe { &mut *core::ptr::addr_of_mut!(TRACKS) }
}
fn txt(t: Txt) -> &'static [u8] {
    // SAFETY: un solo thread per app.
    let n = unsafe { &*core::ptr::addr_of!(NAMES) };
    &n[t.0 as usize..t.0 as usize + t.1 as usize]
}

struct App {
    n: usize,
    /// Indici di `tracks()` nella vista, in ordine; `album` = album aperto.
    list: [u16; MAX],
    shown: usize,
    view: usize,
    sel: usize,
    top: usize,
    album: Option<Txt>,
    denied: bool,
    /// Coda (copia della vista al momento del clic), brano in corso e stato.
    queue: [u16; MAX],
    nq: usize,
    qi: usize,
    playing: bool,
    /// Posizione in ms, ultimo orologio, ultimo avviso al sistema.
    pos: u32,
    clock: u32,
    told: u32,
    shuffle: bool,
    repeat: bool,
    /// Il sistema va avvisato del brano.
    tell: bool,
    /// Un video aperto occupa tutta l'area sopra il player.
    watching: bool,
}

static mut APP: App = App {
    n: 0,
    list: [0; MAX],
    shown: 0,
    view: 0,
    sel: 0,
    top: 0,
    album: None,
    denied: false,
    queue: [0; MAX],
    nq: 0,
    qi: 0,
    playing: false,
    pos: 0,
    clock: 0,
    told: 0,
    shuffle: false,
    repeat: false,
    tell: false,
    watching: false,
};

/// Legge la raccolta a pezzi da 4 KB finché il sistema ne dà.
fn load(a: &mut App, out: &mut Out) {
    let (mut from, mut pool) = (0u32, 0usize);
    loop {
        let mut d = Cmds { b: &mut out.cmds, n: 0 };
        d.req16(6, 2, b"", from, &[], &mut out.reply);
        let Some(len) = d.file_wait(&mut out.reply) else {
            a.denied = from == 0;
            return;
        };
        let (b, mut i, before) = (&out.cmds[..len], 0, from);
        while i + 21 <= len {
            let u16_at = |k: usize| u16::from_le_bytes([b[k], b[k + 1]]);
            let (h, t, secs) = (u16_at(i), b[i + 2], u16_at(i + 7));
            i += 19;
            let mut tx = [(0u16, 0u8); 5];
            for k in 0..if t == 3 { 5 } else { 2 } {
                let n = *b.get(i).unwrap_or(&0) as usize;
                // SAFETY: un solo thread per app.
                let names = unsafe { &mut *core::ptr::addr_of_mut!(NAMES) };
                if pool + n <= names.len() && i + 1 + n <= len {
                    names[pool..pool + n].copy_from_slice(&b[i + 1..i + 1 + n]);
                    tx[k] = (pool as u16, n as u8);
                    pool += n;
                }
                i += 1 + n;
            }
            from += 1;
            if t != 1 && a.n < MAX {
                let tr = if t == 3 {
                    Track { h, video: false, secs, title: tx[2], artist: tx[3], album: tx[4] }
                } else {
                    // Filmato: titolo = nome senza «.mp4».
                    let nm = txt(tx[0]);
                    let cut = if nm.ends_with(b".mp4") { 4 } else { 0 };
                    Track { h, video: true, secs, title: (tx[0].0, tx[0].1 - cut), artist: (0, 0), album: (0, 0) }
                };
                tracks()[a.n] = tr;
                a.n += 1;
            }
        }
        if from == before {
            return;
        }
    }
}

/// Ordine delle viste: album e titolo (Album, Brani), artista, album e titolo (Artisti).
fn before(v: usize, x: &Track, y: &Track) -> bool {
    let key = |t: &Track| (if v == 1 { txt(t.artist) } else { b"" as &[u8] }, txt(t.album), txt(t.title));
    key(x) < key(y)
}

impl App {
    fn filter(&mut self) {
        self.shown = 0;
        for i in 0..self.n {
            let t = &tracks()[i];
            if t.video != (self.view == 3) || self.album.is_some_and(|al| txt(t.album) != txt(al)) {
                continue;
            }
            let mut j = self.shown;
            while j > 0 && before(self.view, t, &tracks()[self.list[j - 1] as usize]) {
                self.list[j] = self.list[j - 1];
                j -= 1;
            }
            self.list[j] = i as u16;
            self.shown += 1;
        }
        (self.sel, self.top) = (0, 0);
    }
    fn tr(&self, k: usize) -> &'static Track {
        &tracks()[self.list[k] as usize]
    }
    fn now(&self) -> Option<&'static Track> {
        (self.nq > 0).then(|| &tracks()[self.queue[self.qi] as usize])
    }
    /// Album come copertine: vista Album fuori dalla scheda di un album.
    fn cards(&self) -> bool {
        self.view == 0 && self.album.is_none()
    }
    /// Voci visibili: album distinti (copertine) o brani.
    fn items(&self) -> usize {
        if !self.cards() {
            return self.shown;
        }
        (0..self.shown).filter(|&k| k == 0 || txt(self.tr(k).album) != txt(self.tr(k - 1).album)).count()
    }
    /// L'`i`-esima voce: indice in `list`.
    fn item(&self, i: usize) -> usize {
        if !self.cards() {
            return i;
        }
        let (mut n, mut k) = (0, 0);
        while k < self.shown {
            if k == 0 || txt(self.tr(k).album) != txt(self.tr(k - 1).album) {
                if n == i {
                    return k;
                }
                n += 1;
            }
            k += 1;
        }
        0
    }
    fn cell(&self) -> u16 {
        if ww() < 640 { 96 } else { 150 }
    }
    fn cols(&self) -> usize {
        ((ww().saturating_sub(24)) / (self.cell() + 16)).max(1) as usize
    }
    /// Quante voci stanno in vista (righe o file di copertine).
    fn fit(&self) -> usize {
        let h = wh() - TOP - BAR;
        if self.cards() {
            (h / (self.cell() + 48)).max(1) as usize * self.cols()
        } else {
            (h / ROW).max(1) as usize
        }
    }
    fn scroll(&mut self) {
        let step = if self.cards() { self.cols() } else { 1 };
        let fit = self.fit();
        if self.sel < self.top {
            self.top = self.sel / step * step;
        } else if self.sel >= self.top + fit {
            let end = self.sel / step * step + step;
            self.top = end.saturating_sub(fit).div_ceil(step) * step;
        }
    }
    /// Suona il brano `k` della vista con la vista come coda.
    fn play(&mut self, k: usize) {
        self.queue[..self.shown].copy_from_slice(&self.list[..self.shown]);
        (self.nq, self.qi, self.pos, self.playing, self.tell) = (self.shown, k, 0, true, true);
        self.watching = self.tr(k).video;
    }
    fn step(&mut self, d: i32) {
        if self.nq == 0 {
            return;
        }
        let n = self.nq as i32;
        let s = if self.shuffle && d > 0 { 1 + (self.clock as i32 / 7) % (n.max(2) - 1) } else { d };
        self.qi = (self.qi as i32 + s).rem_euclid(n) as usize;
        (self.pos, self.tell) = (0, true);
        self.watching &= tracks()[self.queue[self.qi] as usize].video;
    }
    fn toggle(&mut self) {
        if self.nq == 0 && self.shown > 0 {
            return self.play(if self.cards() { self.item(self.sel) } else { self.sel });
        }
        (self.playing, self.tell) = (!self.playing && self.nq > 0, true);
    }
    /// Un tasto o un comando del sistema.
    fn key(&mut self, k: u32) {
        if k & K_SYS != 0 {
            if k & 0x0F00_0000 == 0 {
                // SAFETY: un solo thread per app.
                unsafe { *core::ptr::addr_of_mut!(AREA) = (((k >> 12) & 0xFFF) as u16, (k & 0xFFF) as u16) };
            }
            return;
        }
        if k & 0xF800_0000 == K_OPEN {
            // File dato dal sistema: si ascolta, se è nella raccolta.
            let h = (k & 0xFFFF) as u16;
            if let Some(i) = tracks()[..self.n].iter().position(|t| t.h == h) {
                (self.view, self.album) = (if tracks()[i].video { 3 } else { 2 }, None);
                self.filter();
                if let Some(p) = self.list[..self.shown].iter().position(|&j| j as usize == i) {
                    (self.sel, self.top) = (p, p);
                    self.play(p);
                }
            }
            return;
        }
        let k = match k {
            0x4000_FD01 => K_MENU | M_PLAY,
            0x4000_FD02 => K_MENU | M_NEXT,
            0x4000_FD03 => K_MENU | M_PREV,
            32 => K_MENU | M_PLAY,
            110 => K_MENU | M_NEXT,
            112 => K_MENU | M_PREV,
            115 => K_MENU | M_SHUF,
            114 => K_MENU | M_REP,
            _ => k,
        };
        let last = self.items().saturating_sub(1);
        match k {
            _ if k == K_MENU | M_PLAY => self.toggle(),
            _ if k == K_MENU | M_NEXT => self.step(1),
            _ if k == K_MENU | M_PREV => self.step(-1),
            _ if k == K_MENU | M_SHUF => (self.shuffle, self.tell) = (!self.shuffle, true),
            _ if k == K_MENU | M_REP => (self.repeat, self.tell) = (!self.repeat, true),
            _ if k & K_MENU != 0 && (k & 0xFF) as usize <= VIEWS.len() && k & 0xFF > 0 => {
                (self.view, self.album) = ((k & 0xFF) as usize - 1, None);
                self.filter();
            }
            9 => {
                (self.view, self.album) = ((self.view + 1) % VIEWS.len(), None);
                self.filter();
            }
            13 if self.items() > 0 => self.pick(self.sel),
            27 => {
                if self.watching {
                    (self.watching, self.playing, self.tell) = (false, false, true);
                } else if self.album.is_some() {
                    self.album = None;
                    self.filter();
                }
            }
            K_LEFT => self.sel = self.sel.saturating_sub(1),
            K_RIGHT => self.sel = (self.sel + 1).min(last),
            K_UP => self.sel = self.sel.saturating_sub(if self.cards() { self.cols() } else { 1 }),
            K_DOWN => self.sel = (self.sel + if self.cards() { self.cols() } else { 1 }).min(last),
            K_PGUP => self.sel = self.sel.saturating_sub(self.fit()),
            K_PGDN => self.sel = (self.sel + self.fit()).min(last),
            K_HOME => self.sel = 0,
            K_END => self.sel = last,
            _ => {}
        }
    }
    /// Invio o clic: apre l'album, o suona il brano.
    fn pick(&mut self, i: usize) {
        let k = self.item(i);
        if self.cards() {
            self.album = Some(self.tr(k).album);
            self.filter();
        } else {
            self.play(k);
        }
    }
    fn click(&mut self, x: u16, y: u16) {
        if y < TOP {
            if let Some(v) = (x >= 12).then(|| ((x - 12) / 112) as usize).filter(|&v| v < VIEWS.len()) {
                (self.view, self.album, self.watching) = (v, None, false);
                self.filter();
            }
            return;
        }
        if y >= wh() - BAR {
            // Player: indietro, suona, avanti; la barra sposta la posizione.
            let (cx, w) = (ww() / 2, ww().saturating_sub(48));
            if y < wh() - BAR + 44 {
                match (x as i32 - cx as i32) / 48 {
                    -2 | -1 if x < cx - 24 => self.step(-1),
                    0 if x >= cx - 24 && x < cx + 24 => self.toggle(),
                    _ if x >= cx + 24 && x < cx + 72 => self.step(1),
                    _ => {}
                }
            } else if let Some(t) = self.now() {
                let f = (x.saturating_sub(24)).min(w) as u32;
                self.pos = (t.secs as u32 * 1000) / w.max(1) as u32 * f;
                self.tell = true;
            }
            return;
        }
        if self.watching {
            return;
        }
        let (n, fit) = (self.items(), self.fit());
        let i = if self.cards() {
            let c = self.cell() + 16;
            self.top + ((y - TOP) / (self.cell() + 48)) as usize * self.cols() + (x.saturating_sub(16) / c) as usize
        } else {
            self.top + ((y - TOP) / ROW) as usize
        };
        if i < n && i < self.top + fit {
            let again = self.sel == i;
            self.sel = i;
            if again || !self.cards() {
                self.pick(i);
            }
        }
    }
}

/// «m:ss».
fn mmss(b: &mut [u8], ms: u32) -> usize {
    let s = ms / 1000;
    let i = num(b, 0, s / 60, 1);
    b[i] = b':';
    num(b, i + 1, s % 60, 2)
}

fn paint(d: &mut Cmds, a: &App) {
    for (i, v) in VIEWS.iter().enumerate() {
        d.button_h(12 + i as u16 * 112, 8, 104, 32, v.as_bytes(), i == a.view);
    }
    if let (Some(al), true) = (a.album, a.view == 0) {
        d.text_st(0, 16, ww() - 16, 0, T_TEXT, 2 | 4, txt(al));
    }
    let h = wh() - TOP - BAR;
    if a.denied {
        d.text(0, 200, ww(), 1, T_TEXT, true, b"Musica non vede la tua musica");
        d.text(0, 240, ww(), 0, T_TEXT2, false, "Concedi «Musica» in Impostazioni › Privacy e permessi.".as_bytes());
    } else if a.watching && a.now().is_some() {
        let t = a.now().unwrap_or(&NONE);
        let (vw, vh) = (ww() - 32, h - 16);
        let k = (vw as u32 * 9).min(vh as u32 * 16) / 16;
        let (w, hh) = ((k * 16 / 9) as u16, k as u16);
        d.rect((ww() - w) / 2 - 1, TOP + 7, w + 2, hh + 2, 8, T_TEXT);
        d.frame((ww() - w) / 2, TOP + 8, w, hh, t.h, 8, a.pos);
    } else if a.items() == 0 {
        d.text(0, 200, ww(), 1, T_TEXT2, false, b"Niente qui");
    } else if a.cards() {
        let (c, cols) = (a.cell(), a.cols());
        for i in a.top..(a.top + a.fit()).min(a.items()) {
            let (r, col) = ((i - a.top) / cols, (i - a.top) % cols);
            let (x, y, t) = (16 + col as u16 * (c + 16), TOP + r as u16 * (c + 48), a.tr(a.item(i)));
            if i == a.sel {
                d.rect(x - 4, y - 4, c + 8, c + 8, 12, T_ACCENT);
            }
            d.image(x, y, c, c, t.h, 6, false);
            d.text_st(x, y + c + 6, c, 0, T_TEXT, 1 | 4 | 8, txt(t.album));
            d.text_st(x, y + c + 26, c, 12, T_TEXT2, 4 | 8, txt(t.artist));
        }
    } else {
        for i in a.top..(a.top + a.fit()).min(a.shown) {
            let (y, t) = (TOP + (i - a.top) as u16 * ROW, a.tr(i));
            let on = a.now().is_some_and(|n| n.h == t.h);
            if i == a.sel {
                d.rect(6, y, ww() - 12, ROW - 2, 6, T_SEL);
            }
            d.image(14, y + 3, ROW - 8, ROW - 8, t.h, 3, false);
            let tc = if on { T_ACCENT } else { T_TEXT };
            d.text_st(ROW + 20, y + 10, ww() * 45 / 100 - ROW, 0, tc, 1 | 4 | 8, txt(t.title));
            d.text_st(ww() * 45 / 100 + 20, y + 11, ww() * 25 / 100, 12, T_TEXT2, 4 | 8, txt(t.artist));
            d.text_st(ww() * 70 / 100 + 20, y + 11, ww() * 20 / 100, 12, T_TEXT2, 4 | 8, txt(t.album));
            let mut b = [0u8; 8];
            let e = mmss(&mut b, t.secs as u32 * 1000);
            d.text_st(ww() - 60, y + 11, 0, 12, T_TEXT2, 0, &b[..e]);
        }
    }
    player(d, a);
}

/// Barra in fondo: copertina, titolo, comandi, posizione.
fn player(d: &mut Cmds, a: &App) {
    let y = wh() - BAR;
    d.rect(0, y, ww(), 1, 0, T_SEP);
    let Some(t) = a.now() else {
        return d.text(0, y + 28, ww(), 0, T_TEXT2, false, "Scegli un brano".as_bytes());
    };
    d.image(14, y + 6, 40, 40, t.h, 4, false);
    d.text_st(64, y + 8, ww() / 2 - 130, 0, T_TEXT, 1 | 4 | 8, txt(t.title));
    d.text_st(64, y + 28, ww() / 2 - 130, 12, T_TEXT2, 4 | 8, txt(t.artist));
    let cx = ww() / 2;
    d.sym(cx - 72, y + 8, 28, 18, T_TEXT);
    d.sym(cx - 14, y + 8, 28, if a.playing { 13 } else { 26 }, T_ACCENT);
    d.sym(cx + 44, y + 8, 28, 23, T_TEXT);
    let w = ww() - 48;
    d.rect(24, y + 52, w, 4, 2, T_SEP);
    let dur = (t.secs as u32 * 1000).max(1);
    d.rect(24, y + 52, (w as u32 * a.pos.min(dur) / dur) as u16, 4, 2, T_ACCENT);
    let mut b = [0u8; 8];
    let e = mmss(&mut b, a.pos);
    d.text(24, y + 58, 0, 12, T_TEXT3, false, &b[..e]);
    let e = mmss(&mut b, dur);
    d.text_st(ww() - 24 - 40, y + 58, 0, 12, T_TEXT3, 0, &b[..e]);
}

fn declare(d: &mut Cmds, a: &App) {
    d.sys();
    d.menu(b"Vista");
    for (i, v) in VIEWS.iter().enumerate() {
        d.item(i as u16 + 1, if i == a.view { 2 } else { 0 }, b"", v.as_bytes());
    }
    d.sep();
    d.item(M_PLAY as u16, (a.shown == 0 && a.nq == 0) as u8, b"Spazio", if a.playing { b"Pausa" } else { b"Riproduci" });
    d.item(M_NEXT as u16, (a.nq == 0) as u8, b"N", b"Successivo");
    d.item(M_PREV as u16, (a.nq == 0) as u8, b"P", b"Precedente");
    d.item(M_SHUF as u16, if a.shuffle { 2 } else { 0 }, b"S", b"Casuale");
    d.item(M_REP as u16, if a.repeat { 2 } else { 0 }, b"R", b"Ripeti");
    let mut b = [0u8; 24];
    let i = num(&mut b, 0, a.n as u32, 1);
    b[i..i + 6].copy_from_slice(b" brani");
    d.status(&b[..i + 6]);
}

#[no_mangle]
#[link_section = ".text._start"]
extern "C" fn _start() -> ! {
    // SAFETY: un solo thread; `OUT` è nella pagina dati dell'app.
    let out = unsafe { &mut *core::ptr::addr_of_mut!(OUT) };
    // SAFETY: come sopra; lo stato sta nei dati, lo stack è di una pagina.
    let a = unsafe { &mut *core::ptr::addr_of_mut!(APP) };
    call(&WANT, &mut out.reply);
    load(a, out);
    a.filter();
    let mut dirty = true;
    loop {
        if dirty {
            a.scroll();
            let mut d = Cmds { b: &mut out.cmds, n: 0 };
            declare(&mut d, a);
            d.declare(&mut out.reply);
            paint(&mut d, a);
            d.send(&mut out.reply);
        }
        if a.tell {
            // Brano e stato al Centro di controllo (`File` op 14): h 0 = nessuno.
            a.tell = false;
            let (h, p) = (a.now().map_or(0, |t| t.h), a.playing as u8);
            let mut d = Cmds { b: &mut out.cmds, n: 0 };
            d.req16(14, h, b"", a.pos, &[p], &mut out.reply);
            d.file_wait(&mut out.reply);
            a.told = a.clock;
        }
        let Some(k) = next_key(&mut out.reply) else {
            call(&IDLE, &mut out.reply);
            // La posizione avanza con l'orologio; a fine brano si passa al prossimo.
            call(&TIME, &mut out.reply);
            let ms = u32_at(&out.reply, 1).max(1);
            let dt = if a.clock == 0 { 0 } else { ms.wrapping_sub(a.clock).min(500) };
            a.clock = ms;
            dirty = false;
            if a.playing && dt > 0 {
                a.pos += dt;
                let dur = a.now().map_or(0, |t| t.secs as u32 * 1000);
                if a.pos >= dur {
                    if a.repeat || a.qi + 1 < a.nq {
                        a.step(1);
                    } else {
                        (a.playing, a.pos, a.tell) = (false, 0, true);
                    }
                }
                // Si ridisegna ogni quarto di secondo (barra e barrette), il sistema lo sa ogni secondo.
                dirty = a.pos / 250 != (a.pos - dt) / 250 || a.watching;
                if ms.wrapping_sub(a.told) >= 1000 {
                    a.tell = true;
                }
            }
            continue;
        };
        if k & CLICK != 0 {
            a.click(((k >> 12) & 0xFFF) as u16, (k & 0xFFF) as u16);
        } else {
            a.key(k);
        }
        dirty = true;
    }
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    loop {}
}
