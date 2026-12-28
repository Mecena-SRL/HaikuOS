//! Musica isolata (ring 3 / EL0): album, artisti, brani e filmati della raccolta Musica (permesso
//! «Musica», `File` op 6). L'app tiene la coda, la posizione e i preferiti (op 12); copertine e fotogrammi li disegna
//! il sistema per handle; il player in fondo è del sistema (record 12): l'app gli dice cosa suona
//! (`File` op 14) e riceve i suoi tasti.
#![no_std]
#![no_main]

#[path = "../../kit.rs"]
mod kit;
use core::cmp::Ordering::{Greater, Less};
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
/// `K_SYS | SYS_VAI | centesimi`: il punto del brano scelto sul player.
const SYS_VAI: u32 = 1 << 29;
const ROW: u16 = 40;
/// Altezza della testata dell'album (copertina, nome, una riga, Riproduci e Casuale), e quando il foglio è basso.
const ALBUM: u16 = 252;
const BASSA: u16 = 76;
/// Titoli delle colonne, sopra i brani: un clic ordina, un altro rovescia. Dove comincia ognuna, in centesimi.
const TESTA: u16 = 34;
const COLONNE: [(&str, u16); 4] = [("Titolo", 0), ("Artista", 45), ("Album", 70), ("Durata", 100)];
const MAX: usize = 4096;
/// Viste nel titolo coi loro segni (`SEGNI` del sistema, più 12; 6 = la stella).
const VIEWS: [(&str, u8); 5] = [("Album", 42), ("Artisti", 27), ("Brani", 43), ("Video", 44), ("Preferiti", 6)];
const ARTISTI: usize = 1;
const VIDEO: usize = 3;
const PREFERITI: usize = 4;
/// La casella di Cerca del titolo prende o lascia i tasti (`K_SYS`); la rotella.
const SYS_CERCA: u32 = 1 << 28;
const SYS_WHEEL: u32 = 1 << 25;
/// Cancellare una parola o tutto, nelle caselle (come `haiku_testo`).
const K_PAROLA: u32 = 23;
const K_TUTTO: u32 = 21;
/// Il tasto destro su una voce: la sceglie soltanto (poi il sistema apre il menu senza nome).
const DESTRO: u32 = 1 << 25 | K_SHIFT;
const M_PLAY: u32 = 20;
const M_NEXT: u32 = 21;
const M_PREV: u32 = 22;
const M_SHUF: u32 = 23;
const M_REP: u32 = 24;
const M_BACK: u32 = 25;
const M_DOPO: u32 = 26;
const M_CODA: u32 = 27;
const M_FAV: u32 = 28;
/// Vista, casuale e ripeti, brano e punto: si riprende da lì.
const STATO: &[u8] = b"stato";
// Tasti del player del sistema: `KEY_MENU | 0xFD00 | cmd` (1 play/pausa, 2 avanti, 3 indietro, 4 casuale, 5 ripeti).

#[repr(C)]
struct Out {
    cmds: [u8; 16384],
    reply: [u8; 16],
}
/// Manifest: schermo, tasti, raccolta Musica e sottofondo (ridotta, continua a passare i brani) (`haiku-caps`). Nota ELF `Haiku`, tipo 1.
#[used]
#[link_section = ".note.haiku"]
static CAPS: [u32; 6] = [6, 4, 1, u32::from_le_bytes(*b"Haik"), u32::from_le_bytes(*b"u\0\0\0"), 0x83 | 1 << 10];
#[link_section = ".bss.app"]
static mut OUT: Out = Out { cmds: [0; 16384], reply: [0; 16] };

/// Testo nel deposito dei nomi: posizione e lunghezza.
type Txt = (u16, u8);
#[derive(Clone, Copy)]
struct Track {
    h: u16,
    video: bool,
    fav: bool,
    secs: u16,
    title: Txt,
    artist: Txt,
    album: Txt,
}
const NONE: Track = Track { h: 0, video: false, fav: false, secs: 0, title: (0, 0), artist: (0, 0), album: (0, 0) };
static mut TRACKS: [Track; MAX] = [NONE; MAX];
static mut NAMES: [u8; 196608] = [0; 196608];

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
    /// Indici di `tracks()` nella vista, in ordine; `album` = album (o artista) aperto.
    list: [u16; MAX],
    shown: usize,
    view: usize,
    sel: usize,
    top: usize,
    album: Option<Txt>,
    /// Dove comincia in `list` ogni copertina (album o artista), e quante sono.
    heads: [u16; MAX],
    nh: usize,
    /// Ricerca: la parola, e se la casella del titolo ha i tasti.
    q: [u8; 64],
    qn: usize,
    cerca: bool,
    ruota: i32,
    /// Ultimo stato salvato (orologio).
    saved: u32,
    /// Colonna che ordina i brani, più 4 se dal fondo (`None`: album e titolo).
    ordine: Option<u8>,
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
    /// Il brano scelto va messo o tolto dai preferiti.
    fav: bool,
    /// Il sistema va avvisato del brano.
    tell: bool,
    /// Un video aperto: lo mostra il sistema (record 13).
    watching: bool,
    /// Le frecce hanno scelto: la voce si vede.
    kbd: bool,
    /// Un file appena dato, da cercare nella raccolta riletta (0 = nessuno).
    open: u16,
}

static mut APP: App = App {
    n: 0,
    list: [0; MAX],
    shown: 0,
    view: 0,
    sel: 0,
    top: 0,
    album: None,
    heads: [0; MAX],
    nh: 0,
    q: [0; 64],
    qn: 0,
    cerca: false,
    ruota: 0,
    saved: 0,
    ordine: None,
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
    fav: false,
    tell: false,
    watching: false,
    kbd: false,
    open: 0,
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
            let (h, t, secs, fav) = (u16_at(i), b[i + 2], u16_at(i + 7), b[i + 17] != 0);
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
                    Track { h, video: false, fav, secs, title: tx[2], artist: tx[3], album: tx[4] }
                } else {
                    // Filmato: titolo = nome senza «.mp4».
                    let nm = txt(tx[0]);
                    let cut = if nm.ends_with(b".mp4") { 4 } else { 0 };
                    Track { h, video: true, fav, secs, title: (tx[0].0, tx[0].1 - cut), artist: (0, 0), album: (0, 0) }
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

/// Ordine delle viste: la colonna scelta, poi album e titolo (Album, Brani) o artista, album e titolo (Artisti).
fn before(v: usize, o: Option<u8>, x: &Track, y: &Track) -> bool {
    let col = |t: &Track| match o.map(|o| o & 3) {
        Some(0) => (txt(t.title), 0),
        Some(1) => (txt(t.artist), 0),
        Some(2) => (txt(t.album), 0),
        Some(_) => (b"" as &[u8], t.secs),
        None => (b"" as &[u8], 0),
    };
    let key = |t: &Track| (if v == 1 { txt(t.artist) } else { b"" as &[u8] }, txt(t.album), txt(t.title));
    let c = col(x).cmp(&col(y));
    if o.is_some_and(|o| o > 3) { c.reverse() } else { c }.then_with(|| key(x).cmp(&key(y))).is_lt()
}

impl App {
    /// Il nome che raggruppa le copertine della vista: artista o album.
    fn gruppo(&self, t: &Track) -> &'static [u8] {
        txt(if self.view == ARTISTI { t.artist } else { t.album })
    }
    fn filter(&mut self) {
        self.shown = 0;
        let ordine = self.ordine.filter(|_| self.tabella());
        let q = &self.q[..self.qn];
        let ha = |t: Txt| q.is_empty() || txt(t).windows(q.len()).any(|w| w.eq_ignore_ascii_case(q));
        for i in 0..self.n {
            let t = &tracks()[i];
            let vista = match self.view {
                PREFERITI => t.fav,
                v => t.video == (v == VIDEO),
            };
            if !vista || self.album.is_some_and(|al| self.gruppo(t) != txt(al)) || !(ha(t.title) || ha(t.artist) || ha(t.album)) {
                continue;
            }
            self.list[self.shown] = i as u16;
            self.shown += 1;
        }
        let v = self.view;
        self.list[..self.shown].sort_unstable_by(|&x, &y| {
            let (a, b) = (&tracks()[x as usize], &tracks()[y as usize]);
            if before(v, ordine, a, b) { Less } else if before(v, ordine, b, a) { Greater } else { x.cmp(&y) }
        });
        self.nh = 0;
        if self.cards() {
            for k in 0..self.shown {
                if k == 0 || self.gruppo(self.tr(k)) != self.gruppo(self.tr(k - 1)) {
                    self.heads[self.nh] = k as u16;
                    self.nh += 1;
                }
            }
        }
        (self.sel, self.top) = (0, 0);
    }
    fn tr(&self, k: usize) -> &'static Track {
        &tracks()[self.list[k] as usize]
    }
    fn now(&self) -> Option<&'static Track> {
        (self.nq > 0).then(|| &tracks()[self.queue[self.qi] as usize])
    }
    /// Copertine: viste Album e Artisti, fuori dalla scheda.
    fn cards(&self) -> bool {
        self.view <= ARTISTI && self.album.is_none()
    }
    /// Brani coi titoli delle colonne: fuori dalle copertine e dalle schede.
    fn tabella(&self) -> bool {
        self.view > ARTISTI && self.album.is_none()
    }
    /// Voci visibili: copertine o brani.
    fn items(&self) -> usize {
        if self.cards() { self.nh } else { self.shown }
    }
    /// L'`i`-esima voce: indice in `list`.
    fn item(&self, i: usize) -> usize {
        if self.cards() { self.heads[i] as usize } else { i }
    }
    fn cell(&self) -> u16 {
        if ww() < 640 { 96 } else { 150 }
    }
    fn cols(&self) -> usize {
        ((ww().saturating_sub(24)) / (self.cell() + 16)).max(1) as usize
    }
    /// Dove cominciano le voci: sotto l'intestazione dell'album, se è aperto.
    fn y0(&self) -> u16 {
        match (self.cards(), self.album.is_some(), wh()) {
            (true, ..) => 12,
            (_, true, 420..) => ALBUM,
            (_, true, 160..) => BASSA,
            (_, false, _) => TESTA,
            _ => 6,
        }
    }
    /// Quante voci stanno in vista (righe o file di copertine).
    fn fit(&self) -> usize {
        let h = wh() - self.y0();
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
    /// Il brano scelto subito dopo quello in corso, o in fondo alla coda.
    fn accoda(&mut self, subito: bool) {
        if self.cards() || self.sel >= self.shown {
            return;
        }
        if self.nq == 0 {
            return self.play(self.sel);
        }
        if self.nq < MAX {
            let dove = if subito { self.qi + 1 } else { self.nq };
            self.queue.copy_within(dove..self.nq, dove + 1);
            self.queue[dove] = self.list[self.sel];
            self.nq += 1;
        }
    }
    /// La rotella scorre senza spostare la scelta.
    fn rotella(&mut self, d: i32) {
        self.ruota += d;
        let (passo, step) = (self.ruota / 3, if self.cards() { self.cols() } else { 1 });
        self.ruota %= 3;
        let max = self.items().saturating_sub(self.fit()).div_ceil(step) * step;
        self.top = (self.top as i32 - passo * step as i32).clamp(0, max as i32) as usize;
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
    /// Ascolta (o guarda) il file dato dal sistema.
    fn listen(&mut self, h: u16) {
        if let Some(i) = tracks()[..self.n].iter().position(|t| t.h == h) {
            (self.view, self.album, self.qn) = (if tracks()[i].video { VIDEO } else { 2 }, None, 0);
            self.filter();
            if let Some(p) = self.list[..self.shown].iter().position(|&j| j as usize == i) {
                self.sel = p;
                self.play(p);
                self.scroll();
            }
        }
    }
    /// Un tasto o un comando del sistema.
    fn key(&mut self, k: u32) {
        if k & (K_SYS | SYS_CERCA | SYS_VAI) == K_SYS | SYS_CERCA {
            return self.cerca = k & 1 != 0;
        }
        if k & K_SYS != 0 {
            if k & SYS_WHEEL != 0 && k & SYS_VAI == 0 {
                return self.rotella(k as u8 as i8 as i32);
            }
            if k & SYS_VAI != 0 {
                (self.pos, self.tell) = ((k & 0xFF_FFFF) * 10, true);
            } else if k & 0x0F00_0000 == 0 {
                // SAFETY: un solo thread per app.
                unsafe { *core::ptr::addr_of_mut!(AREA) = (((k >> 12) & 0xFFF) as u16, (k & 0xFFF) as u16) };
            }
            return;
        }
        if k & 0xF800_0000 == K_OPEN {
            self.open = (k & 0xFFFF) as u16;
            return;
        }
        if self.cerca && k < 0x11_0000 && k != 13 && k != 9 {
            // Si scrive nella casella: ⌫ toglie, Esc svuota e lascia.
            match k {
                27 => (self.qn, self.cerca) = (0, false),
                8 => {
                    while self.qn > 0 {
                        self.qn -= 1;
                        if self.q[self.qn] & 0xC0 != 0x80 {
                            break;
                        }
                    }
                }
                K_PAROLA | K_TUTTO => self.qn = 0,
                _ => match char::from_u32(k) {
                    Some(c) if k >= 32 && self.qn + c.len_utf8() <= self.q.len() => self.qn += c.encode_utf8(&mut self.q[self.qn..]).len(),
                    _ => return,
                },
            }
            return self.filter();
        }
        const F: u32 = K_CTRL | b'f' as u32;
        const AVANTI: u32 = K_CTRL | K_RIGHT;
        const INDIETRO: u32 = K_CTRL | K_LEFT;
        let k = match k {
            F => return (self.cerca, self.watching) = (true, false),
            AVANTI => K_MENU | M_NEXT,
            INDIETRO => K_MENU | M_PREV,
            46 => K_MENU | M_FAV,
            97 => K_MENU | M_CODA,
            100 => K_MENU | M_DOPO,
            0x4000_FD01 => K_MENU | M_PLAY,
            0x4000_FD02 => K_MENU | M_NEXT,
            0x4000_FD03 => K_MENU | M_PREV,
            0x4000_FD04 => K_MENU | M_SHUF,
            0x4000_FD05 => K_MENU | M_REP,
            32 => K_MENU | M_PLAY,
            110 => K_MENU | M_NEXT,
            112 => K_MENU | M_PREV,
            115 => K_MENU | M_SHUF,
            114 => K_MENU | M_REP,
            // Alt+1..5: le viste.
            0x0200_0031..=0x0200_0035 => K_MENU | (k & 0xF),
            _ => k,
        };
        let last = self.items().saturating_sub(1);
        self.kbd |= matches!(k, K_LEFT | K_RIGHT | K_UP | K_DOWN | K_PGUP | K_PGDN | K_HOME | K_END);
        match k {
            _ if k == K_MENU | M_PLAY => self.toggle(),
            _ if k == K_MENU | M_NEXT => self.step(1),
            _ if k == K_MENU | M_PREV => self.step(-1),
            _ if k == K_MENU | M_SHUF => (self.shuffle, self.tell) = (!self.shuffle, true),
            _ if k == K_MENU | M_REP => (self.repeat, self.tell) = (!self.repeat, true),
            _ if k == K_MENU | M_BACK => self.back(),
            _ if k == K_MENU | M_FAV => self.fav = !self.cards() && self.sel < self.shown,
            _ if k == K_MENU | M_DOPO => self.accoda(true),
            _ if k == K_MENU | M_CODA => self.accoda(false),
            _ if k & K_MENU != 0 && (k & 0xFF) as usize <= VIEWS.len() && k & 0xFF > 0 => {
                (self.view, self.album, self.watching) = ((k & 0xFF) as usize - 1, None, false);
                self.filter();
            }
            9 => {
                (self.view, self.album) = ((self.view + 1) % VIEWS.len(), None);
                self.filter();
            }
            13 if self.items() > 0 => {
                self.cerca = false;
                self.pick(self.sel);
            }
            27 => self.back(),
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
        if matches!(k, K_LEFT | K_RIGHT | K_UP | K_DOWN | K_PGUP | K_PGDN | K_HOME | K_END) {
            self.scroll();
        }
    }
    /// Chiude il video, o torna agli album.
    fn back(&mut self) {
        if self.watching {
            (self.watching, self.playing, self.tell) = (false, false, true);
        } else if self.album.is_some() {
            self.album = None;
            self.filter();
        } else if self.qn > 0 {
            self.qn = 0;
            self.filter();
        }
    }
    /// Invio o clic: apre l'album, o suona il brano.
    fn pick(&mut self, i: usize) {
        let k = self.item(i);
        if self.cards() {
            let t = self.tr(k);
            (self.album, self.qn) = (Some(if self.view == ARTISTI { t.artist } else { t.album }), 0);
            self.filter();
        } else {
            self.play(k);
        }
    }
    /// La voce sotto il punto.
    fn sotto(&self, x: u16, y: u16) -> Option<usize> {
        let y = y.checked_sub(self.y0())?;
        let i = if self.cards() {
            let col = (x.saturating_sub(16) / (self.cell() + 16)) as usize;
            self.top + (y / (self.cell() + 48)) as usize * self.cols() + col.min(self.cols() - 1)
        } else {
            self.top + (y / ROW) as usize
        };
        (i < self.items() && i < self.top + self.fit()).then_some(i)
    }
    fn click(&mut self, x: u16, y: u16) {
        (self.kbd, self.cerca) = (false, false);
        let y0 = self.y0();
        if y < y0 && self.tabella() {
            // Le colonne: la stessa rovescia l'ordine.
            let c = (0..4).rev().find(|&c| x >= dove(c)).unwrap_or(0) as u8;
            self.ordine = Some(if self.ordine == Some(c) { c + 4 } else { c });
            return self.filter();
        }
        if y < y0 {
            // I tondi della testata: Riproduci dal primo e in ordine, Casuale da uno a caso e mescola.
            let (da, passo) = if y0 == ALBUM { ((ww() / 2).saturating_sub(72), 72) } else { (ww().saturating_sub(16 + 2 * 54), 54) };
            if y0 >= BASSA && self.shown > 0 && (y0 == BASSA || y > 180) && (da..da + 2 * passo).contains(&x) {
                self.shuffle = x >= da + passo;
                self.play(if self.shuffle { self.clock as usize / 7 % self.shown } else { 0 });
            }
            return;
        }
        if let Some(i) = self.sotto(x, y) {
            self.sel = i;
            self.pick(i);
        }
    }
    /// Preferito sì o no per il brano scelto (`File` op 12: lo tiene il sistema col file).
    fn preferito(&mut self, d: &mut Cmds, reply: &mut [u8; 16]) {
        let i = self.list[self.sel] as usize;
        d.req16(12, tracks()[i].h, b"", 0, &[], reply);
        if d.file_wait(reply).is_some_and(|n| n > 0) {
            tracks()[i].fav = d.b[0] != 0;
            if self.view == PREFERITI {
                let (sel, top) = (self.sel, self.top);
                self.filter();
                (self.sel, self.top) = (sel.min(self.shown.saturating_sub(1)), top.min(self.shown.saturating_sub(1)));
            }
        }
    }
    /// Scrive vista, casuale, ripeti, brano e punto nella cartella dell'app.
    fn salva(&mut self, d: &mut Cmds, reply: &mut [u8; 16]) {
        let mut b = [0u8; 520];
        let p = self.pos.to_le_bytes();
        b[..6].copy_from_slice(&[self.view as u8, self.shuffle as u8 | (self.repeat as u8) << 1, p[0], p[1], p[2], p[3]]);
        let mut n = 6;
        for s in self.now().map_or([&[][..]; 2], |t| [txt(t.title), txt(t.album)]) {
            b[n] = s.len() as u8;
            b[n + 1..n + 1 + s.len()].copy_from_slice(s);
            n += 1 + s.len();
        }
        d.file(true, STATO, 0, &b[..n], reply);
        d.file_wait(reply);
        self.saved = self.clock;
    }
    /// Riprende da dove si era: stessa vista, stesso brano, in pausa.
    fn riprendi(&mut self, d: &mut Cmds, reply: &mut [u8; 16]) {
        d.file(false, STATO, 0, &[], reply);
        let Some(len) = d.file_wait(reply) else { return };
        let b = &d.b[..len];
        if len < 8 || b[0] as usize >= VIEWS.len() || len < 8 + b[6] as usize || len < 8 + b[6] as usize + b[7 + b[6] as usize] as usize {
            return;
        }
        let (titolo, album) = (&b[7..7 + b[6] as usize], &b[8 + b[6] as usize..][..b[7 + b[6] as usize] as usize]);
        (self.view, self.shuffle, self.repeat) = (b[0] as usize, b[1] & 1 != 0, b[1] & 2 != 0);
        let pos = u32::from_le_bytes([b[2], b[3], b[4], b[5]]);
        let Some(i) = tracks()[..self.n].iter().position(|t| txt(t.title) == titolo && txt(t.album) == album) else { return };
        // La coda è l'album del brano.
        let t = tracks()[i];
        let (view, ordine) = (self.view, self.ordine.take());
        (self.view, self.album) = (if t.video { VIDEO } else { 0 }, (!t.video).then_some(t.album));
        self.filter();
        if let Some(k) = self.list[..self.shown].iter().position(|&j| j as usize == i) {
            self.play(k);
            (self.pos, self.playing, self.watching) = (pos, false, false);
        }
        (self.view, self.album, self.ordine) = (view, None, ordine);
    }
}

/// Dove comincia la colonna `c`: la durata sta in fondo a destra.
fn dove(c: usize) -> u16 {
    match c {
        0 => ROW + 20,
        3 => ww() - 76,
        _ => ww() * COLONNE[c].1 / 100 + 20,
    }
}

fn scrivi(b: &mut [u8], i: usize, s: &str) -> usize {
    b[i..i + s.len()].copy_from_slice(s.as_bytes());
    i + s.len()
}

/// «m:ss».
fn mmss(b: &mut [u8], ms: u32) -> usize {
    let s = ms / 1000;
    let i = num(b, 0, s / 60, 1);
    b[i] = b':';
    num(b, i + 1, s % 60, 2)
}

fn paint(d: &mut Cmds, a: &App) {
    if a.watching && a.now().is_some() {
        return; // Il video lo mostra il sistema.
    }
    let y0 = a.y0();
    if a.album.is_some() && y0 >= BASSA && a.shown > 0 {
        let (t, bassa) = (a.tr(0), y0 == BASSA);
        let [x, k] = if bassa { [16, 44] } else { [(ww() - 120) / 2, 120] };
        let artista = a.view == ARTISTI;
        d.image(x, 12, k, k, t.h, if artista { (k / 2) as u8 } else { 6 }, false);
        // Una riga sola: artista, quanti brani, quanto durano.
        let secs: u32 = (0..a.shown).map(|k| a.tr(k).secs as u32).sum();
        let (mut b, ar) = ([0u8; 160], if artista { b"" as &[u8] } else { txt(t.artist) });
        let mut i = ar.len().min(100);
        while i < ar.len() && ar[i] & 0xC0 == 0x80 {
            i -= 1;
        }
        b[..i].copy_from_slice(&ar[..i]);
        if !artista {
            i = scrivi(&mut b, i, " · ");
        }
        i = num(&mut b, i, a.shown as u32, 1);
        i = scrivi(&mut b, i, " brani · ");
        i = num(&mut b, i, (secs + 30) / 60, 1);
        i = scrivi(&mut b, i, " min");
        d.testata(16, 12, ww() - 32, bassa, a.gruppo(t), &b[..i], &[(26, b"Riproduci"), (51, b"Casuale")]);
    }
    if a.denied {
        d.vuoto([0, y0, ww(), wh().saturating_sub(y0)], 25, "Musica non vede la tua musica", "Concedi «Musica» in Impostazioni › Privacy e permessi.");
    } else if a.items() == 0 {
        let (titolo, frase) = match a.view {
            _ if a.qn > 0 => ("Nessun risultato", ""),
            PREFERITI => ("Nessun preferito", "Scegli un brano e premi il punto."),
            _ => ("Niente qui", ""),
        };
        d.vuoto([0, y0, ww(), wh().saturating_sub(y0)], 31, titolo, frase);
    } else if a.cards() {
        let (c, cols) = (a.cell(), a.cols());
        for i in a.top..(a.top + a.fit()).min(a.items()) {
            let (r, col) = ((i - a.top) / cols, (i - a.top) % cols);
            let (x, y, t) = (16 + col as u16 * (c + 16), y0 + r as u16 * (c + 48), a.tr(a.item(i)));
            let artista = a.view == ARTISTI;
            let rad = if artista { (c / 2) as u8 } else { 6 };
            if i == a.sel && a.kbd {
                d.pezzo(7, [x, y, c, c], rad as u16, 0);
            }
            d.image(x, y, c, c, t.h, rad, false);
            d.text_st(x, y + c + 6, c, 0, T_TEXT, 1 | 4 | 8, a.gruppo(t));
            if !artista {
                d.text_st(x, y + c + 26, c, 12, T_TEXT2, 4 | 8, txt(t.artist));
            }
        }
    } else {
        for (c, (nome, _)) in COLONNE.iter().enumerate().filter(|(c, _)| a.tabella() && (a.view != VIDEO || c % 3 == 0)) {
            let (x, su) = (dove(c), a.ordine.filter(|o| o & 3 == c as u8));
            d.text_st(x, 10, 0, 12, if su.is_some() { T_TEXT } else { T_TEXT2 }, su.is_some() as u8, nome.as_bytes());
            if let Some(o) = su {
                d.sym(x + 7 * nome.len() as u16 + 4, 13, 10, 52 + (o > 3) as u8, T_TEXT2);
            }
            d.rect(6, TESTA - 4, ww() - 12, 1, 0, T_SEP);
        }
        for i in a.top..(a.top + a.fit()).min(a.shown) {
            let (y, t) = (y0 + (i - a.top) as u16 * ROW, a.tr(i));
            let on = a.now().is_some_and(|n| n.h == t.h);
            d.pezzo(3, [6, y, ww() - 12, ROW - 2], 255, (i == a.sel && a.kbd) as u8);
            let tc = if on { T_ACCENT } else { T_TEXT };
            let mut b = [0u8; 8];
            if t.fav {
                d.sym(ww() - 100, y + 13, 13, 16, T_ACCENT);
            }
            if a.album.is_some() && a.view == 0 {
                // Nella scheda dell'album copertina e artista sono già in alto: qui il numero.
                let e = num(&mut b, 0, i as u32 + 1, 1);
                d.text_st(14, y + 11, ROW - 8, 12, T_TEXT3, 4, &b[..e]);
                d.text_st(ROW + 20, y + 10, ww() - ROW - 100, 0, tc, 4 | 8, txt(t.title));
            } else {
                d.image(14, y + 3, ROW - 8, ROW - 8, t.h, 6, false);
                d.text_st(ROW + 20, y + 10, ww() * 45 / 100 - ROW, 0, tc, 4 | 8, txt(t.title));
                d.text_st(dove(1), y + 11, ww() * 25 / 100, 12, T_TEXT2, 4 | 8, txt(t.artist));
                d.text_st(dove(2), y + 11, ww() * 20 / 100, 12, T_TEXT2, 4 | 8, txt(t.album));
            }
            let e = mmss(&mut b, t.secs as u32 * 1000);
            d.text_st(dove(3), y + 11, 0, 12, T_TEXT2, 0, &b[..e]);
        }
    }
}

fn declare(d: &mut Cmds, a: &App) {
    d.sys();
    d.player();
    if a.watching {
        d.watch();
    }
    // Nel titolo quel che suona, o l'album aperto.
    if let Some(t) = a.now().filter(|_| a.playing || a.watching) {
        d.page(txt(t.title));
    } else if let Some(al) = a.album {
        d.page(txt(al));
    }
    // Nel titolo le viste; dentro un album o un video, «Indietro».
    if a.watching || a.album.is_some() {
        d.verb(M_BACK as u16, 0, 4, b"Esc", b"Indietro");
    } else {
        // Nel titolo ne stanno quattro: l'ultima è Preferiti, o Video mentre si guardano (Alt+4, ☰ › Vista).
        for i in [0, 1, 2, if a.view == VIDEO { VIDEO } else { PREFERITI }] {
            let v = VIEWS[i];
            d.verb(i as u16 + 1, if i == a.view { 2 } else { 0 }, v.1, &[b'A', b'l', b't', b' ', b'1' + i as u8], v.0.as_bytes());
        }
    }
    let (sel, coda) = (!a.cards() && a.sel < a.shown, a.nq == 0);
    let fav = if sel && a.tr(a.sel).fav { 2 } else { (!sel) as u8 };
    if !a.watching {
        // La casella di Cerca nel titolo.
        let mut b = [0u8; 24];
        let i = num(&mut b, 0, a.items() as u32, 1);
        let i = scrivi(&mut b, i, " trovati");
        let stato: &[u8] = match a.items() {
            _ if a.qn == 0 => b"",
            0 => b"Nessun risultato",
            1 => b"1 trovato",
            _ => &b[..i],
        };
        d.cerca(a.cerca, &a.q[..a.qn], stato);
    }
    // Il menu del tasto destro (senza nome).
    d.menu(b"");
    d.item(M_DOPO as u16, (!sel) as u8, b"D", b"Riproduci dopo");
    d.item(M_CODA as u16, (!sel) as u8, b"A", b"Aggiungi alla coda");
    d.item(M_FAV as u16, fav, b".", b"Preferito");
    d.menu(b"Vista");
    for (i, v) in VIEWS.iter().enumerate() {
        d.item(i as u16 + 1, if i == a.view { 2 } else { 0 }, &[b'A', b'l', b't', b' ', b'1' + i as u8], v.0.as_bytes());
    }
    d.sep();
    d.item(M_PLAY as u16, (a.shown == 0 && a.nq == 0) as u8, b"Spazio", if a.playing { b"Pausa" } else { b"Riproduci" });
    d.item(M_NEXT as u16, (a.nq == 0) as u8, b"N", b"Successivo");
    d.item(M_PREV as u16, (a.nq == 0) as u8, b"P", b"Precedente");
    d.item(M_SHUF as u16, if a.shuffle { 2 } else { 0 }, b"S", b"Casuale");
    d.item(M_REP as u16, if a.repeat { 2 } else { 0 }, b"R", b"Ripeti");
    d.sep();
    d.item(M_DOPO as u16, (!sel || coda) as u8, b"D", b"Riproduci dopo");
    d.item(M_CODA as u16, (!sel || coda) as u8, b"A", b"Aggiungi alla coda");
    d.item(M_FAV as u16, fav, b".", b"Preferito");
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
    a.riprendi(&mut Cmds { b: &mut out.cmds, n: 0 }, &mut out.reply);
    a.filter();
    let mut dirty = true;
    loop {
        if dirty {
            let mut d = Cmds { b: &mut out.cmds, n: 0 };
            declare(&mut d, a);
            d.declare(&mut out.reply);
            paint(&mut d, a);
            d.send(&mut out.reply);
        }
        if a.tell {
            // Brano e stato al Centro di controllo (`File` op 14): h 0 = nessuno.
            a.tell = false;
            let (h, p) = (a.now().map_or(0, |t| t.h), a.playing as u8 | (a.shuffle as u8) << 1 | (a.repeat as u8) << 2);
            let mut d = Cmds { b: &mut out.cmds, n: 0 };
            d.req16(14, h, b"", a.pos, &[p], &mut out.reply);
            d.file_wait(&mut out.reply);
            // Cambiato brano, pausa o modo: subito; mentre suona ogni 10 s.
            if !a.playing || a.pos == 0 || a.clock.wrapping_sub(a.saved) >= 10_000 {
                a.salva(&mut d, &mut out.reply);
            }
            a.told = a.clock;
        }
        let Some(k) = next_key(&mut out.reply) else {
            call(&IDLE, &mut out.reply);
            // La posizione avanza con l'orologio; a fine brano si passa al prossimo.
            call(&TIME, &mut out.reply);
            let ms = u32_at(&out.reply, 1).max(1);
            let dt = if a.clock == 0 { 0 } else { ms.wrapping_sub(a.clock).min(5000) };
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
                // Il tempo e il video li disegna il sistema, che lo sa ogni secondo.
                if ms.wrapping_sub(a.told) >= 1000 {
                    a.tell = true;
                }
            }
            continue;
        };
        if k & (K_SYS | CLICK) == CLICK && k & DESTRO == DESTRO {
            (a.kbd, a.cerca) = (true, false);
            a.sel = a.sotto(((k >> 12) & 0xFFF) as u16, (k & 0xFFF) as u16).unwrap_or(a.sel);
        } else if k & (K_SYS | CLICK | K_SHIFT) == CLICK | K_SHIFT {
            continue;
        } else if k & (K_SYS | CLICK) == CLICK {
            a.click(((k >> 12) & 0xFFF) as u16, (k & 0xFFF) as u16);
        } else {
            a.key(k);
        }
        if core::mem::take(&mut a.fav) {
            a.preferito(&mut Cmds { b: &mut out.cmds, n: 0 }, &mut out.reply);
        }
        if a.open != 0 {
            // Può stare fuori dalla cartella Musica: la raccolta si rilegge con lui dentro.
            a.n = 0;
            load(a, out);
            let h = core::mem::take(&mut a.open);
            a.listen(h);
        }
        dirty = true;
    }
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    loop {}
}
