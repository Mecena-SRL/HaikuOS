//! Musica isolata (ring 3 / EL0): album, artisti, brani e filmati della raccolta Musica (permesso
//! «Musica», `File` op 6). L'app tiene la coda e la posizione; copertine e fotogrammi li disegna
//! il sistema per handle; il player in fondo è del sistema (record 12): l'app gli dice cosa suona
//! (`File` op 14) e riceve i suoi tasti.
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
/// `K_SYS | SYS_VAI | centesimi`: il punto del brano scelto sul player.
const SYS_VAI: u32 = 1 << 29;
const ROW: u16 = 40;
/// Altezza della testata dell'album (copertina, nome, una riga, Riproduci e Casuale), e quando il foglio è basso.
const ALBUM: u16 = 252;
const BASSA: u16 = 76;
/// Titoli delle colonne, sopra i brani: un clic ordina, un altro rovescia. Dove comincia ognuna, in centesimi.
const TESTA: u16 = 34;
const COLONNE: [(&str, u16); 4] = [("Titolo", 0), ("Artista", 45), ("Album", 70), ("Durata", 100)];
const MAX: usize = 512;
/// Viste: Album, Artisti, Brani, Video, nel titolo coi loro segni (`SEGNI` del sistema, più 12).
const VIEWS: [(&str, u8); 4] = [("Album", 42), ("Artisti", 27), ("Brani", 43), ("Video", 44)];
const M_PLAY: u32 = 20;
const M_NEXT: u32 = 21;
const M_PREV: u32 = 22;
const M_SHUF: u32 = 23;
const M_REP: u32 = 24;
const M_BACK: u32 = 25;
// Tasti del player del sistema: `KEY_MENU | 0xFD00 | cmd` (1 play/pausa, 2 avanti, 3 indietro, 4 casuale, 5 ripeti).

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
    fn filter(&mut self) {
        self.shown = 0;
        let ordine = self.ordine.filter(|_| self.tabella());
        for i in 0..self.n {
            let t = &tracks()[i];
            if t.video != (self.view == 3) || self.album.is_some_and(|al| txt(t.album) != txt(al)) {
                continue;
            }
            let mut j = self.shown;
            while j > 0 && before(self.view, ordine, t, &tracks()[self.list[j - 1] as usize]) {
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
    /// Brani coi titoli delle colonne: fuori dagli album.
    fn tabella(&self) -> bool {
        self.view > 0 && self.album.is_none()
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
            (self.view, self.album) = (if tracks()[i].video { 3 } else { 2 }, None);
            self.filter();
            if let Some(p) = self.list[..self.shown].iter().position(|&j| j as usize == i) {
                self.sel = p;
                self.play(p);
            }
        }
    }
    /// Un tasto o un comando del sistema.
    fn key(&mut self, k: u32) {
        if k & K_SYS != 0 {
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
        let k = match k {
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
            // Alt+1..4: le viste.
            0x0200_0031..=0x0200_0034 => K_MENU | (k & 0xF),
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
            _ if k & K_MENU != 0 && (k & 0xFF) as usize <= VIEWS.len() && k & 0xFF > 0 => {
                (self.view, self.album, self.watching) = ((k & 0xFF) as usize - 1, None, false);
                self.filter();
            }
            9 => {
                (self.view, self.album) = ((self.view + 1) % VIEWS.len(), None);
                self.filter();
            }
            13 if self.items() > 0 => self.pick(self.sel),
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
    }
    /// Chiude il video, o torna agli album.
    fn back(&mut self) {
        if self.watching {
            (self.watching, self.playing, self.tell) = (false, false, true);
        } else if self.album.is_some() {
            self.album = None;
            self.filter();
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
        self.kbd = false;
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
        let (n, fit) = (self.items(), self.fit());
        let i = if self.cards() {
            let c = self.cell() + 16;
            self.top + ((y - y0) / (self.cell() + 48)) as usize * self.cols() + (x.saturating_sub(16) / c) as usize
        } else {
            self.top + ((y - y0) / ROW) as usize
        };
        if i < n && i < self.top + fit {
            self.sel = i;
            self.pick(i);
        }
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
    if y0 >= BASSA && a.shown > 0 {
        let (t, bassa) = (a.tr(0), y0 == BASSA);
        let [x, k] = if bassa { [16, 44] } else { [(ww() - 120) / 2, 120] };
        d.image(x, 12, k, k, t.h, 6, false);
        // Una riga sola: artista, quanti brani, quanto durano.
        let secs: u32 = (0..a.shown).map(|k| a.tr(k).secs as u32).sum();
        let (mut b, ar) = ([0u8; 160], txt(t.artist));
        let mut i = ar.len().min(100);
        while i < ar.len() && ar[i] & 0xC0 == 0x80 {
            i -= 1;
        }
        b[..i].copy_from_slice(&ar[..i]);
        i = scrivi(&mut b, i, " · ");
        i = num(&mut b, i, a.shown as u32, 1);
        i = scrivi(&mut b, i, " brani · ");
        i = num(&mut b, i, (secs + 30) / 60, 1);
        i = scrivi(&mut b, i, " min");
        d.testata(16, 12, ww() - 32, bassa, txt(t.album), &b[..i], &[(26, b"Riproduci"), (51, b"Casuale")]);
    }
    if a.denied {
        d.vuoto([0, y0, ww(), wh().saturating_sub(y0)], 25, "Musica non vede la tua musica", "Concedi «Musica» in Impostazioni › Privacy e permessi.");
    } else if a.items() == 0 {
        d.vuoto([0, y0, ww(), wh().saturating_sub(y0)], 31, "Niente qui", "");
    } else if a.cards() {
        let (c, cols) = (a.cell(), a.cols());
        for i in a.top..(a.top + a.fit()).min(a.items()) {
            let (r, col) = ((i - a.top) / cols, (i - a.top) % cols);
            let (x, y, t) = (16 + col as u16 * (c + 16), y0 + r as u16 * (c + 48), a.tr(a.item(i)));
            if i == a.sel && a.kbd {
                d.pezzo(7, [x, y, c, c], 6, 0);
            }
            d.image(x, y, c, c, t.h, 6, false);
            d.text_st(x, y + c + 6, c, 0, T_TEXT, 1 | 4 | 8, txt(t.album));
            d.text_st(x, y + c + 26, c, 12, T_TEXT2, 4 | 8, txt(t.artist));
        }
    } else {
        for (c, (nome, _)) in COLONNE.iter().enumerate().filter(|(c, _)| a.tabella() && (a.view < 3 || c % 3 == 0)) {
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
            if a.album.is_some() {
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
        for (i, v) in VIEWS.iter().enumerate() {
            d.verb(i as u16 + 1, if i == a.view { 2 } else { 0 }, v.1, &[b'A', b'l', b't', b' ', b'1' + i as u8], v.0.as_bytes());
        }
    }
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
            let (h, p) = (a.now().map_or(0, |t| t.h), a.playing as u8 | (a.shuffle as u8) << 1 | (a.repeat as u8) << 2);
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
                // Il tempo e il video li disegna il sistema, che lo sa ogni secondo.
                if ms.wrapping_sub(a.told) >= 1000 {
                    a.tell = true;
                }
            }
            continue;
        };
        if k & (K_SYS | CLICK | K_SHIFT) == CLICK | K_SHIFT {
            continue;
        } else if k & (K_SYS | CLICK) == CLICK {
            a.click(((k >> 12) & 0xFFF) as u16, (k & 0xFFF) as u16);
        } else {
            a.key(k);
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
