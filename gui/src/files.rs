//! File manager: navigazione nelle cartelle, vista a lista o a griglia, selezione multipla,
//! copia/taglia/incolla, rinomina, eliminazione con conferma, anteprima, percorso cliccabile.
//! Solo logica e layout (nessun disegno): `render.rs` disegna con le stesse misure.
use crate::input::{ch, Key};
use crate::layout::{Rect, FONT_W};
use crate::apps::LINE_H;
use sysapps::vfs::{FsError, Id, Vfs, NAME_MAX, ROOT};

/// Nodi del file system gestiti dal file manager: un bit per nodo nelle maschere.
pub const N: usize = crate::shell::FS_N;
const _: () = assert!(N <= 64, "le maschere di selezione sono u64");

/// Altezza della barra del percorso, di una riga della lista e della barra di stato.
pub const BAR_H: i32 = LINE_H + 3;
pub const ROW_H: i32 = LINE_H + 2;
/// Cella della griglia.
pub const CELL_W: i32 = 48;
pub const CELL_H: i32 = 30;
/// Larghezza minima della lista perché l'anteprima trovi posto a destra.
pub const PREVIEW_MIN: i32 = 200;
/// Lunghezza massima del messaggio di stato.
pub const MSG_MAX: usize = 40;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    Browse,
    /// Rinomina in corso dell'elemento `id`: testo e cursore.
    Rename { id: Id, buf: [u8; NAME_MAX], len: usize, cur: usize },
    /// Conferma di eliminazione degli elementi in `targets`; `yes` = pulsante scelto.
    Confirm { targets: u64, yes: bool },
    /// File aperto a tutta finestra, con scorrimento.
    View { id: Id, scroll: usize },
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Fm {
    pub dir: Id,
    /// Indice dell'elemento con il cursore nell'elenco ordinato.
    pub sel: usize,
    pub grid: bool,
    /// Prima riga visibile (righe della lista o della griglia).
    pub scroll: usize,
    /// Elementi segnati (bit = id del nodo).
    pub marks: u64,
    pub mode: Mode,
    /// Appunti: elementi copiati o tagliati (`cut`).
    pub clip: u64,
    pub cut: bool,
    msg: [u8; MSG_MAX],
    mlen: usize,
}

/// Misure del file manager dentro l'area del contenuto `a`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Layout {
    /// Barra in alto: pulsante "su", percorso, pulsante lista/griglia.
    pub bar: Rect,
    pub up: Rect,
    pub view: Rect,
    pub list: Rect,
    pub preview: Option<Rect>,
    pub status: Rect,
}

pub fn layout(a: Rect) -> Layout {
    let bar = Rect::new(a.x, a.y, a.w, BAR_H);
    let up = Rect::new(a.x, a.y, BAR_H, BAR_H - 1);
    let view = Rect::new(a.x + a.w - BAR_H, a.y, BAR_H, BAR_H - 1);
    let status = Rect::new(a.x, a.y + a.h - LINE_H, a.w, LINE_H);
    let body = Rect::new(a.x, a.y + BAR_H + 1, a.w, a.h - BAR_H - 1 - LINE_H - 1);
    let (list, preview) = if a.w >= PREVIEW_MIN + 60 {
        let pw = (a.w * 2 / 5).min(140);
        (Rect::new(body.x, body.y, body.w - pw - 2, body.h), Some(Rect::new(body.x + body.w - pw, body.y, pw, body.h)))
    } else {
        (body, None)
    };
    Layout { bar, up, view, list, preview, status }
}

/// Larghezza di un pezzo del percorso (misura fissa, uguale nel disegno e nel clic).
pub fn crumb_w(name: &str) -> i32 {
    name.len() as i32 * (FONT_W + 1) + 4
}

/// Pezzi del percorso da `dir` alla radice, disegnati da sinistra: `/`, `home`, `documenti`.
/// Se non entrano, si tengono gli ultimi. `each(rect, id, nome)` per ogni pezzo visibile.
pub fn crumbs<const M: usize>(fs: &Vfs<M>, dir: Id, bar: Rect, mut each: impl FnMut(Rect, Id, &str)) {
    let mut chain = [ROOT; 9];
    let mut n = 0;
    let mut cur = dir;
    loop {
        chain[n] = cur;
        n += 1;
        if cur == ROOT || n == chain.len() {
            break;
        }
        cur = fs.parent(cur);
    }
    let x0 = bar.x + BAR_H + 2;
    let room = bar.w - 2 * BAR_H - 4;
    // Dalla cartella corrente verso la radice finché c'è spazio.
    let (mut used, mut first) = (0, n);
    while first > 0 {
        let id = chain[first - 1];
        let w = crumb_w(if id == ROOT { "/" } else { fs.name(id) }) + 1;
        if used + w > room && first < n {
            break;
        }
        used += w;
        first -= 1;
    }
    let mut x = x0;
    for k in (0..n - first).rev() {
        let id = chain[k];
        let name = if id == ROOT { "/" } else { fs.name(id) };
        let w = crumb_w(name);
        each(Rect::new(x, bar.y, w, BAR_H - 1), id, name);
        x += w + 1;
    }
}

/// Colonne della griglia nella lista `list`.
pub fn grid_cols(list: Rect) -> usize {
    (list.w / CELL_W).max(1) as usize
}

/// Righe visibili (della lista o della griglia).
pub fn visible_rows(list: Rect, grid: bool) -> usize {
    (list.h / if grid { CELL_H } else { ROW_H }).max(1) as usize
}

/// Rettangolo dell'elemento `idx` (indice nell'elenco) con la prima riga visibile `scroll`.
pub fn item_rect(list: Rect, grid: bool, scroll: usize, idx: usize) -> Option<Rect> {
    let (row, col) = if grid { (idx / grid_cols(list), idx % grid_cols(list)) } else { (idx, 0) };
    if row < scroll || row >= scroll + visible_rows(list, grid) {
        return None;
    }
    let r = (row - scroll) as i32;
    Some(if grid {
        Rect::new(list.x + col as i32 * CELL_W, list.y + r * CELL_H, CELL_W, CELL_H)
    } else {
        Rect::new(list.x, list.y + r * ROW_H, list.w - 3, ROW_H)
    })
}

/// Riquadro di conferma e i suoi pulsanti (annulla, elimina).
pub fn confirm_rects(a: Rect) -> (Rect, Rect, Rect) {
    let (w, h) = ((a.w - 16).clamp(60, 190), 3 * LINE_H + 12);
    let b = Rect::new(a.x + (a.w - w) / 2, a.y + (a.h - h) / 2, w, h);
    let bw = (w - 12) / 2;
    let by = b.y + b.h - LINE_H - 6;
    (b, Rect::new(b.x + 4, by, bw, LINE_H + 2), Rect::new(b.x + 8 + bw, by, bw, LINE_H + 2))
}

impl Default for Fm {
    fn default() -> Self {
        Self::new()
    }
}

fn bit(id: Id) -> u64 {
    1u64 << (id as u32 % 64)
}

impl Fm {
    pub const fn new() -> Fm {
        Fm { dir: ROOT, sel: 0, grid: false, scroll: 0, marks: 0, mode: Mode::Browse, clip: 0, cut: false, msg: [0; MSG_MAX], mlen: 0 }
    }

    /// Messaggio di stato (errori, esito dell'ultima operazione), vuoto se nessuno.
    pub fn message(&self) -> &str {
        core::str::from_utf8(&self.msg[..self.mlen]).unwrap_or("")
    }

    fn say(&mut self, s: &str) {
        let n = s.len().min(MSG_MAX);
        self.msg[..n].copy_from_slice(&s.as_bytes()[..n]);
        self.mlen = n;
    }

    /// Elenco ordinato della cartella corrente in `out`; ritorna quanti.
    pub fn entries<const M: usize>(&self, fs: &Vfs<M>, out: &mut [Id; N]) -> usize {
        fs.list(self.dir, out)
    }

    /// Elemento sotto il cursore.
    pub fn current<const M: usize>(&self, fs: &Vfs<M>) -> Option<Id> {
        let mut ids = [ROOT; N];
        let n = self.entries(fs, &mut ids);
        (self.sel < n).then(|| ids[self.sel])
    }

    pub fn is_marked(&self, id: Id) -> bool {
        self.marks & bit(id) != 0
    }

    pub fn marked_count(&self) -> u32 {
        self.marks.count_ones()
    }

    /// Elementi su cui agire: quelli segnati, altrimenti quello sotto il cursore.
    pub fn targets<const M: usize>(&self, fs: &Vfs<M>) -> u64 {
        if self.marks != 0 {
            self.marks
        } else {
            self.current(fs).map_or(0, bit)
        }
    }

    /// Esc deve arrivare al file manager (annulla rinomina, conferma, anteprima).
    pub fn captures_esc(&self) -> bool {
        self.mode != Mode::Browse || self.marks != 0
    }

    /// Entra nella cartella `dir` (cursore sul primo elemento, segni azzerati).
    pub fn go<const M: usize>(&mut self, fs: &Vfs<M>, dir: Id) {
        if !fs.is_dir(dir) {
            return;
        }
        let from = self.dir;
        self.dir = dir;
        self.marks = 0;
        self.scroll = 0;
        self.sel = 0;
        self.mode = Mode::Browse;
        self.mlen = 0;
        // Risalendo, il cursore torna sulla cartella da cui si arriva.
        if fs.parent(from) == dir {
            let mut ids = [ROOT; N];
            let n = fs.list(dir, &mut ids);
            if let Some(i) = ids[..n].iter().position(|&x| x == from) {
                self.sel = i;
            }
        }
    }

    pub fn up<const M: usize>(&mut self, fs: &Vfs<M>) {
        if self.dir != ROOT {
            self.go(fs, fs.parent(self.dir));
        }
    }

    /// Apre l'elemento sotto il cursore: entra nella cartella o mostra il file.
    pub fn open<const M: usize>(&mut self, fs: &Vfs<M>) {
        let Some(id) = self.current(fs) else { return };
        if fs.is_dir(id) {
            self.go(fs, id);
        } else {
            self.mode = Mode::View { id, scroll: 0 };
        }
    }

    pub fn toggle_mark<const M: usize>(&mut self, fs: &Vfs<M>) {
        if let Some(id) = self.current(fs) {
            self.marks ^= bit(id);
        }
    }

    pub fn mark_all<const M: usize>(&mut self, fs: &Vfs<M>) {
        let mut ids = [ROOT; N];
        let n = self.entries(fs, &mut ids);
        self.marks = ids[..n].iter().fold(0, |m, &i| m | bit(i));
    }

    /// Copia (o taglia) negli appunti gli elementi su cui agire.
    pub fn copy<const M: usize>(&mut self, fs: &Vfs<M>, cut: bool) {
        let t = self.targets(fs);
        if t == 0 {
            return;
        }
        self.clip = t;
        self.cut = cut;
        self.say(if cut { "tagliato: incolla con Ctrl+V" } else { "copiato: incolla con Ctrl+V" });
    }

    /// Incolla gli appunti nella cartella corrente: copia, o sposta se tagliati.
    pub fn paste<const M: usize>(&mut self, fs: &mut Vfs<M>) {
        if self.clip == 0 {
            self.say("appunti vuoti");
            return;
        }
        let mut done = 0u32;
        let mut err = None;
        for id in 0..64u8 {
            if self.clip & bit(id) == 0 || !fs.exists(id) {
                continue;
            }
            let r = if self.cut { fs.move_to(id, self.dir) } else { fs.copy_to(id, self.dir).map(|_| ()) };
            match r {
                Ok(()) => done += 1,
                Err(e) => err = Some(e),
            }
        }
        if self.cut {
            self.clip = 0;
        }
        self.marks = 0;
        match err {
            Some(e) => self.say(e.message()),
            None => self.say_count(done, if self.cut { " spostati" } else { " incollati" }),
        }
        self.clamp(fs);
    }

    fn say_count(&mut self, n: u32, what: &str) {
        let mut b = [0u8; MSG_MAX];
        let mut k = 0;
        if n >= 10 {
            b[k] = b'0' + (n / 10 % 10) as u8;
            k += 1;
        }
        b[k] = b'0' + (n % 10) as u8;
        k += 1;
        let m = what.len().min(MSG_MAX - k);
        b[k..k + m].copy_from_slice(&what.as_bytes()[..m]);
        self.say(core::str::from_utf8(&b[..k + m]).unwrap_or(""));
    }

    /// Chiede conferma per eliminare gli elementi su cui agire.
    pub fn ask_delete<const M: usize>(&mut self, fs: &Vfs<M>) {
        let t = self.targets(fs);
        if t != 0 {
            self.mode = Mode::Confirm { targets: t, yes: false };
        }
    }

    /// Esegue la conferma corrente (se `yes`) o la annulla.
    pub fn answer<const M: usize>(&mut self, fs: &mut Vfs<M>, yes: bool) {
        let Mode::Confirm { targets, .. } = self.mode else { return };
        self.mode = Mode::Browse;
        if !yes {
            self.say("annullato");
            return;
        }
        let mut n = 0;
        for id in 0..64u8 {
            if targets & bit(id) != 0 && fs.exists(id) && fs.remove(id).is_ok() {
                n += 1;
            }
        }
        self.marks = 0;
        self.clip &= !targets;
        self.say_count(n, " eliminati");
        self.clamp(fs);
    }

    pub fn start_rename<const M: usize>(&mut self, fs: &Vfs<M>) {
        let Some(id) = self.current(fs) else { return };
        let name = fs.name(id);
        let mut buf = [0u8; NAME_MAX];
        buf[..name.len()].copy_from_slice(name.as_bytes());
        // Cursore prima dell'estensione, come nei file manager comuni.
        let cur = if fs.is_dir(id) { name.len() } else { name.rfind('.').filter(|&i| i > 0).unwrap_or(name.len()) };
        self.mode = Mode::Rename { id, buf, len: name.len(), cur };
    }

    /// Nuova cartella con nome libero, subito in rinomina.
    pub fn new_folder<const M: usize>(&mut self, fs: &mut Vfs<M>) {
        let mut b = [0u8; NAME_MAX];
        let name = match fs.free_name(self.dir, "nuova", &mut b) {
            Ok(n) => n,
            Err(e) => return self.say(e.message()),
        };
        let mut nb = [0u8; NAME_MAX];
        nb[..name.len()].copy_from_slice(name.as_bytes());
        let name = core::str::from_utf8(&nb[..name.len()]).unwrap_or("nuova");
        match fs.mkdir(self.dir, name) {
            Ok(id) => {
                self.select_id(fs, id);
                self.start_rename(fs);
            }
            Err(e) => self.say(e.message()),
        }
    }

    fn select_id<const M: usize>(&mut self, fs: &Vfs<M>, id: Id) {
        let mut ids = [ROOT; N];
        let n = self.entries(fs, &mut ids);
        if let Some(i) = ids[..n].iter().position(|&x| x == id) {
            self.sel = i;
        }
    }

    /// Riporta il cursore dentro l'elenco dopo cancellazioni e spostamenti.
    fn clamp<const M: usize>(&mut self, fs: &Vfs<M>) {
        let n = fs.count(self.dir);
        self.sel = self.sel.min(n.saturating_sub(1));
    }

    /// Tiene visibile il cursore nella lista `list`.
    pub fn follow(&mut self, list: Rect) {
        let row = if self.grid { self.sel / grid_cols(list) } else { self.sel };
        let rows = visible_rows(list, self.grid);
        if row < self.scroll {
            self.scroll = row;
        } else if row >= self.scroll + rows {
            self.scroll = row + 1 - rows;
        }
    }

    /// Tasto di navigazione. `area` è l'area del contenuto (per colonne e righe visibili).
    pub fn key<const M: usize>(&mut self, k: Key, fs: &mut Vfs<M>, area: Rect) {
        let lay = layout(area);
        match &mut self.mode {
            Mode::Rename { len, cur, .. } => {
                match k {
                    Key::Left => *cur = cur.saturating_sub(1),
                    Key::Right => *cur = (*cur + 1).min(*len),
                    Key::Home => *cur = 0,
                    Key::End => *cur = *len,
                    _ => {}
                }
                return;
            }
            Mode::Confirm { yes, .. } => {
                if matches!(k, Key::Left | Key::Right) {
                    *yes = !*yes;
                }
                return;
            }
            Mode::View { id, scroll } => {
                let lines = fs.body(*id).lines().count();
                let page = visible_rows(Rect::new(0, 0, area.w, area.h - BAR_H), false).max(2) - 1;
                match k {
                    Key::Up => *scroll = scroll.saturating_sub(1),
                    Key::Down if *scroll + 1 < lines => *scroll += 1,
                    Key::PgUp => *scroll = scroll.saturating_sub(page),
                    Key::PgDn => *scroll = (*scroll + page).min(lines.saturating_sub(1)),
                    Key::Home => *scroll = 0,
                    Key::Left => self.mode = Mode::Browse,
                    _ => {}
                }
                return;
            }
            Mode::Browse => {}
        }
        let n = fs.count(self.dir);
        if n == 0 {
            if matches!(k, Key::Left) {
                self.up(fs);
            }
            return;
        }
        let cols = if self.grid { grid_cols(lay.list) } else { 1 };
        let page = visible_rows(lay.list, self.grid) * cols;
        match k {
            Key::Up => self.sel = self.sel.saturating_sub(cols),
            Key::Down => self.sel = (self.sel + cols).min(n - 1),
            Key::Left if self.grid => self.sel = self.sel.saturating_sub(1),
            Key::Right if self.grid => self.sel = (self.sel + 1).min(n - 1),
            Key::Left => self.up(fs),
            Key::Right => {
                if self.current(fs).is_some_and(|id| fs.is_dir(id)) {
                    self.open(fs);
                }
            }
            Key::Home => self.sel = 0,
            Key::End => self.sel = n - 1,
            Key::PgUp => self.sel = self.sel.saturating_sub(page),
            Key::PgDn => self.sel = (self.sel + page).min(n - 1),
            _ => {}
        }
        self.follow(layout(area).list);
    }

    /// Carattere. Navigazione: Invio apre, Backspace sale, Spazio segna, Canc elimina,
    /// Ctrl+A/C/X/V/N/R/G (tutti, copia, taglia, incolla, nuova cartella, rinomina, griglia),
    /// una lettera salta al primo nome che inizia così.
    pub fn text<const M: usize>(&mut self, c: u8, fs: &mut Vfs<M>, area: Rect) {
        self.mlen = 0;
        match self.mode {
            Mode::Rename { .. } => return self.rename_text(c, fs),
            Mode::Confirm { yes, .. } => {
                match c {
                    ch::CR => self.answer(fs, yes),
                    b's' | b'S' | b'y' | b'Y' => self.answer(fs, true),
                    ch::ESC | b'n' | b'N' => self.answer(fs, false),
                    _ => {}
                }
                return;
            }
            Mode::View { .. } => {
                if matches!(c, ch::ESC | ch::BS | ch::CR) {
                    self.mode = Mode::Browse;
                }
                return;
            }
            Mode::Browse => {}
        }
        match c {
            ch::CR => self.open(fs),
            ch::BS => self.up(fs),
            ch::ESC => self.marks = 0,
            b' ' => {
                self.toggle_mark(fs);
                let n = fs.count(self.dir);
                if self.sel + 1 < n {
                    self.sel += 1;
                }
            }
            ch::DEL => self.ask_delete(fs),
            0x01 => self.mark_all(fs),
            0x03 => self.copy(fs, false),
            0x18 => self.copy(fs, true),
            0x16 => self.paste(fs),
            0x0E => self.new_folder(fs),
            0x12 => self.start_rename(fs),
            0x07 => {
                self.grid = !self.grid;
                self.scroll = 0;
            }
            b'!'..=b'~' => {
                // Salta al prossimo elemento che inizia con la lettera (senza maiuscole).
                let mut ids = [ROOT; N];
                let n = self.entries(fs, &mut ids);
                let lc = c.to_ascii_lowercase();
                let hit = (1..=n).map(|d| (self.sel + d) % n).find(|&i| fs.name(ids[i]).bytes().next().map(|b| b.to_ascii_lowercase()) == Some(lc));
                if let Some(i) = hit {
                    self.sel = i;
                }
            }
            _ => {}
        }
        self.follow(layout(area).list);
    }

    fn rename_text<const M: usize>(&mut self, c: u8, fs: &mut Vfs<M>) {
        let Mode::Rename { id, mut buf, mut len, mut cur } = self.mode else { return };
        match c {
            ch::ESC => {
                self.mode = Mode::Browse;
                return;
            }
            ch::CR => {
                let name = core::str::from_utf8(&buf[..len]).unwrap_or("");
                match fs.rename(id, name) {
                    Ok(()) => {
                        self.mode = Mode::Browse;
                        self.select_id(fs, id);
                    }
                    Err(e) => self.say(e.message()),
                }
                return;
            }
            ch::BS if cur > 0 => {
                buf.copy_within(cur..len, cur - 1);
                len -= 1;
                cur -= 1;
            }
            ch::DEL if cur < len => {
                buf.copy_within(cur + 1..len, cur);
                len -= 1;
            }
            b' '..=b'~' if c != b'/' && len < NAME_MAX => {
                buf.copy_within(cur..len, cur + 1);
                buf[cur] = c;
                len += 1;
                cur += 1;
            }
            _ => {}
        }
        self.mode = Mode::Rename { id, buf, len, cur };
    }

    /// Clic nel contenuto (coordinate relative all'area `area`, che parte da (0, 0)).
    pub fn tap<const M: usize>(&mut self, x: i32, y: i32, fs: &mut Vfs<M>, area: Rect) {
        let a = Rect::new(0, 0, area.w, area.h);
        let lay = layout(a);
        self.mlen = 0;
        match self.mode {
            Mode::Confirm { .. } => {
                let (_, no, yes) = confirm_rects(a);
                if no.contains(x, y) {
                    self.answer(fs, false);
                } else if yes.contains(x, y) {
                    self.answer(fs, true);
                }
                return;
            }
            Mode::View { .. } => {
                if lay.up.contains(x, y) {
                    self.mode = Mode::Browse;
                }
                return;
            }
            Mode::Rename { .. } => self.rename_text(ch::CR, fs),
            Mode::Browse => {}
        }
        if lay.up.contains(x, y) {
            return self.up(fs);
        }
        if lay.view.contains(x, y) {
            self.grid = !self.grid;
            self.scroll = 0;
            return;
        }
        if lay.bar.contains(x, y) {
            let mut to = None;
            crumbs(fs, self.dir, lay.bar, |r, id, _| {
                if r.contains(x, y) {
                    to = Some(id);
                }
            });
            if let Some(id) = to {
                if id != self.dir {
                    self.go(fs, id);
                }
            }
            return;
        }
        if lay.list.contains(x, y) {
            let n = fs.count(self.dir);
            for i in 0..n {
                if item_rect(lay.list, self.grid, self.scroll, i).is_some_and(|r| r.contains(x, y)) {
                    // Secondo clic sullo stesso elemento: apre.
                    if i == self.sel {
                        self.open(fs);
                    } else {
                        self.sel = i;
                    }
                    return;
                }
            }
        }
        // Barra di scorrimento della lista: metà alta = su, metà bassa = giù.
        let track = Rect::new(lay.list.x + lay.list.w - 3, lay.list.y, 3, lay.list.h);
        if track.contains(x, y) {
            let rows = visible_rows(lay.list, self.grid);
            if y < track.y + track.h / 2 {
                self.scroll = self.scroll.saturating_sub(rows);
            } else {
                let total = if self.grid { fs.count(self.dir).div_ceil(grid_cols(lay.list)) } else { fs.count(self.dir) };
                self.scroll = (self.scroll + rows).min(total.saturating_sub(rows));
            }
        }
    }

    /// Errore come messaggio di stato (usato dal menu dell'app).
    pub fn fail(&mut self, e: FsError) {
        self.say(e.message());
    }
}
