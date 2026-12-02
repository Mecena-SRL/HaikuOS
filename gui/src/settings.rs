//! Impostazioni: preferenze salvabili (`Prefs`, codifica fissa di 40 byte per lo storage del
//! kernel) e app a pannelli (schermo, lingua, fuso orario, utente, tema, sistema).
//! Solo logica e layout: `render.rs` disegna con le stesse misure.
use crate::apps::{num_str, LINE_H, THEMES, THEME_NAMES};
use crate::input::{ch, Key};
use crate::layout::Rect;

/// Fusi orari (nome tzdata come nel primo avvio, `setup::check_timezone`) e scarto in minuti.
/// Ora legale non gestita: lo scarto è quello invernale. **Da verificare** con l'utente.
pub const TZONES: [(&str, i16); 11] = [
    ("UTC", 0),
    ("Europe/London", 0),
    ("Europe/Rome", 60),
    ("Europe/Athens", 120),
    ("Europe/Moscow", 180),
    ("Asia/Kolkata", 330),
    ("Asia/Shanghai", 480),
    ("Asia/Tokyo", 540),
    ("Australia/Sydney", 600),
    ("America/Sao_Paulo", -180),
    ("America/New_York", -300),
];
/// Indice di Europe/Rome: fuso predefinito.
pub const TZ_DEFAULT: u8 = 2;
pub const LANGS: [&str; 2] = ["Italiano", "English"];
pub const USER_MAX: usize = 16;
/// Byte della codifica di `Prefs`.
pub const PREFS_LEN: usize = 40;
const MAGIC: &[u8; 4] = b"HSET";
const VERSION: u8 = 1;

/// Lingua dell'interfaccia. Oggi traduce solo le Impostazioni e la ricerca del menu.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Lang {
    It,
    En,
}

/// Testo nella lingua scelta.
pub fn tr(l: Lang, it: &'static str, en: &'static str) -> &'static str {
    match l {
        Lang::It => it,
        Lang::En => en,
    }
}

/// Preferenze salvate. Il tema resta in `Shell::theme` e viaggia nella codifica.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Prefs {
    pub lang: Lang,
    /// Indice in `TZONES`.
    pub tz: u8,
    /// Animazioni leggere (apertura finestre).
    pub anim: bool,
    /// Velocità del mouse 1..=4.
    pub mouse: u8,
    user: [u8; USER_MAX],
    ulen: u8,
    /// Avvii del sistema (il kernel lo incrementa a ogni avvio).
    pub boots: u32,
}

impl Default for Prefs {
    fn default() -> Self {
        Self::new()
    }
}

/// Nome utente valido (stesse regole di `setup::check_username`, più il limite di 16):
/// inizia con minuscola o `_`, poi minuscole, cifre, `_` o `-`; non `root`.
pub fn valid_user(s: &[u8]) -> bool {
    !s.is_empty()
        && s.len() <= USER_MAX
        && s != b"root"
        && (s[0].is_ascii_lowercase() || s[0] == b'_')
        && s[1..].iter().all(|&c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_' || c == b'-')
}

/// Checksum della codifica (somma di Fletcher a 16 bit).
fn sum(b: &[u8]) -> u16 {
    let (mut a, mut c) = (0u16, 0u16);
    for &x in b {
        a = (a + x as u16) % 255;
        c = (c + a) % 255;
    }
    (c << 8) | a
}

impl Prefs {
    pub const fn new() -> Prefs {
        let mut user = [0u8; USER_MAX];
        user[0] = b'u';
        user[1] = b't';
        user[2] = b'e';
        user[3] = b'n';
        user[4] = b't';
        user[5] = b'e';
        Prefs { lang: Lang::It, tz: TZ_DEFAULT, anim: true, mouse: 3, user, ulen: 6, boots: 0 }
    }

    pub fn user(&self) -> &str {
        core::str::from_utf8(&self.user[..self.ulen as usize]).unwrap_or("")
    }

    /// Cambia il nome utente se valido.
    pub fn set_user(&mut self, s: &[u8]) -> bool {
        if !valid_user(s) {
            return false;
        }
        self.user = [0; USER_MAX];
        self.user[..s.len()].copy_from_slice(s);
        self.ulen = s.len() as u8;
        true
    }

    /// Scarto del fuso in minuti.
    pub fn offset(&self) -> i16 {
        TZONES[self.tz as usize % TZONES.len()].1
    }

    /// Ora locale da ora UTC (ore, minuti).
    pub fn local(&self, h: u8, m: u8) -> (u8, u8) {
        let t = (h as i32 * 60 + m as i32 + self.offset() as i32).rem_euclid(24 * 60);
        ((t / 60) as u8, (t % 60) as u8)
    }

    /// Divisore del movimento del mouse (più alto = più lento): 4, 3, 2, 1 per velocità 1..4.
    pub fn mouse_div(&self) -> i32 {
        5 - self.mouse.clamp(1, 4) as i32
    }

    /// Codifica fissa: `HSET`, versione, tema, lingua, fuso, animazioni, mouse, nome (1+16),
    /// avvii (u32 LE), 8 byte riservati, checksum (u16 LE). Ritorna i byte scritti.
    pub fn encode(&self, theme: u8, out: &mut [u8; PREFS_LEN]) -> usize {
        *out = [0; PREFS_LEN];
        out[..4].copy_from_slice(MAGIC);
        out[4] = VERSION;
        out[5] = theme;
        out[6] = self.lang as u8;
        out[7] = self.tz;
        out[8] = self.anim as u8;
        out[9] = self.mouse;
        out[10] = self.ulen;
        out[11..11 + USER_MAX].copy_from_slice(&self.user);
        out[27..31].copy_from_slice(&self.boots.to_le_bytes());
        let s = sum(&out[..PREFS_LEN - 2]);
        out[PREFS_LEN - 2..].copy_from_slice(&s.to_le_bytes());
        PREFS_LEN
    }

    /// Decodifica: preferenze e tema, `None` se il formato o il checksum non tornano.
    /// Valori fuori campo tornano al predefinito invece di rifiutare tutto.
    pub fn decode(b: &[u8]) -> Option<(Prefs, u8)> {
        if b.len() < PREFS_LEN || &b[..4] != MAGIC || b[4] != VERSION {
            return None;
        }
        if sum(&b[..PREFS_LEN - 2]) != u16::from_le_bytes([b[PREFS_LEN - 2], b[PREFS_LEN - 1]]) {
            return None;
        }
        let mut p = Prefs::new();
        let theme = if b[5] < THEMES { b[5] } else { 0 };
        p.lang = if b[6] == 1 { Lang::En } else { Lang::It };
        p.tz = if (b[7] as usize) < TZONES.len() { b[7] } else { TZ_DEFAULT };
        p.anim = b[8] != 0;
        p.mouse = if (1..=4).contains(&b[9]) { b[9] } else { 3 };
        let ul = b[10] as usize;
        if ul <= USER_MAX {
            p.set_user(&b[11..11 + ul]);
        }
        p.boots = u32::from_le_bytes([b[27], b[28], b[29], b[30]]);
        Some((p, theme))
    }
}

/// Dati del sistema mostrati nel pannello SISTEMA (li passa il kernel).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct SysInfo {
    pub screen_w: i32,
    pub screen_h: i32,
    pub scale: i32,
    pub ram_mb: u32,
    pub cpu_mhz: u32,
    /// Disco con file system HAIKUFS1 letto all'avvio.
    pub disk: bool,
    /// Salvataggio disponibile (driver disco presente).
    pub storage: bool,
}

/// Pannelli, nell'ordine della colonna di sinistra.
pub const PANELS: [(&str, &str); 6] =
    [("Schermo", "Display"), ("Lingua", "Language"), ("Fuso orario", "Time zone"), ("Utente", "User"), ("Tema", "Theme"), ("Sistema", "System")];
pub const P_SCREEN: usize = 0;
pub const P_LANG: usize = 1;
pub const P_TZ: usize = 2;
pub const P_USER: usize = 3;
pub const P_THEME: usize = 4;
pub const P_SYS: usize = 5;

/// Larghezza della colonna dei pannelli e altezza di una riga.
pub const SIDE_W: i32 = 74;
pub const ROW_H: i32 = LINE_H + 3;

/// Tipo di riga di un pannello.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RowKind {
    /// Valore che cambia con Invio o frecce (sì/no, numeri).
    Value,
    /// Scelta esclusiva: `true` se è quella attiva.
    Choice(bool),
    /// Campo di testo (nome utente).
    Field,
    /// Solo lettura.
    Info,
}

/// Riga `i` del pannello: etichetta, valore (in `buf`) e tipo.
pub struct Row<'b> {
    pub label: &'static str,
    pub value: &'b str,
    pub kind: RowKind,
}

/// Righe del pannello.
pub fn rows(panel: usize) -> usize {
    match panel {
        P_SCREEN => 3,
        P_LANG => LANGS.len(),
        P_TZ => TZONES.len(),
        P_USER => 2,
        P_THEME => THEME_NAMES.len(),
        _ => 7,
    }
}

fn join<'b>(buf: &'b mut [u8; 40], parts: &[&str]) -> &'b str {
    let mut n = 0;
    for p in parts {
        let m = p.len().min(buf.len() - n);
        buf[n..n + m].copy_from_slice(&p.as_bytes()[..m]);
        n += m;
    }
    core::str::from_utf8(&buf[..n]).unwrap_or("")
}

/// Scarto "UTC+5:30" del fuso `i`.
fn offset_label(i: usize, buf: &mut [u8; 40]) -> &str {
    let off = TZONES[i].1 as i32;
    let (sign, a) = if off < 0 { ("-", -off) } else { ("+", off) };
    let mut hb = [0u8; 21];
    let h = num_str((a / 60) as i64, &mut hb);
    let mut h2 = [0u8; 4];
    h2[..h.len()].copy_from_slice(h.as_bytes());
    let hl = h.len();
    let h = core::str::from_utf8(&h2[..hl]).unwrap_or("");
    let mins = [b'0' + (a % 60 / 10) as u8, b'0' + (a % 60 % 10) as u8];
    let m = core::str::from_utf8(&mins).unwrap_or("00");
    if a % 60 == 0 { join(buf, &["UTC", sign, h]) } else { join(buf, &["UTC", sign, h, ":", m]) }
}

pub fn row<'b>(p: &Prefs, theme: u8, sys: &SysInfo, panel: usize, i: usize, buf: &'b mut [u8; 40]) -> Row<'b> {
    let l = p.lang;
    let mut nb = [0u8; 21];
    match panel {
        P_SCREEN => match i {
            0 => Row { label: tr(l, "Animazioni", "Animations"), value: if p.anim { tr(l, "Si", "On") } else { tr(l, "No", "Off") }, kind: RowKind::Value },
            1 => Row { label: tr(l, "Velocita' mouse", "Mouse speed"), value: join(buf, &[num_str(p.mouse as i64, &mut nb), " / 4"]), kind: RowKind::Value },
            _ => {
                let mut wb = [0u8; 21];
                let mut sb = [0u8; 21];
                let w = num_str((sys.screen_w * sys.scale) as i64, &mut wb);
                let h = num_str((sys.screen_h * sys.scale) as i64, &mut nb);
                let sc = num_str(sys.scale as i64, &mut sb);
                Row { label: tr(l, "Risoluzione", "Resolution"), value: join(buf, &[w, "x", h, ", ", tr(l, "scala ", "scale "), sc]), kind: RowKind::Info }
            }
        },
        P_LANG => Row { label: LANGS[i % LANGS.len()], value: "", kind: RowKind::Choice(p.lang as usize == i) },
        P_TZ => Row { label: TZONES[i % TZONES.len()].0, value: offset_label(i % TZONES.len(), buf), kind: RowKind::Choice(p.tz as usize == i) },
        P_USER => match i {
            0 => Row { label: tr(l, "Nome", "Name"), value: join(buf, &[p.user()]), kind: RowKind::Field },
            _ => Row { label: tr(l, "Cartella", "Folder"), value: "/home", kind: RowKind::Info },
        },
        P_THEME => Row { label: THEME_NAMES[i % THEME_NAMES.len()], value: "", kind: RowKind::Choice(theme as usize == i) },
        _ => {
            let (label, value) = match i {
                0 => ("HaikuOS", "0.1 x86_64"),
                1 => (tr(l, "Processore", "CPU"), {
                    let v = num_str(sys.cpu_mhz as i64, &mut nb);
                    join(buf, &[v, " MHz"])
                }),
                2 => ("RAM", {
                    let v = num_str(sys.ram_mb as i64, &mut nb);
                    join(buf, &[v, " MB"])
                }),
                3 => (tr(l, "Schermo", "Screen"), {
                    let mut wb = [0u8; 21];
                    let w = num_str((sys.screen_w * sys.scale) as i64, &mut wb);
                    let h = num_str((sys.screen_h * sys.scale) as i64, &mut nb);
                    join(buf, &[w, "x", h])
                }),
                4 => (tr(l, "Disco", "Disk"), if sys.disk { "HAIKUFS1" } else { tr(l, "assente", "none") }),
                5 => (tr(l, "Avvii", "Boots"), {
                    let v = num_str(p.boots as i64, &mut nb);
                    join(buf, &[v])
                }),
                _ => (tr(l, "Salvataggio", "Storage"), if sys.storage { tr(l, "disco ATA", "ATA disk") } else { tr(l, "non disponibile", "unavailable") }),
            };
            Row { label, value, kind: RowKind::Info }
        }
    }
}

/// Misure dell'app nell'area `a`: colonna pannelli, righe del pannello, pulsante Salva, stato.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Layout {
    pub side: Rect,
    pub title: Rect,
    pub list: Rect,
    pub save: Rect,
    pub status: Rect,
}

pub fn layout(a: Rect) -> Layout {
    let side = Rect::new(a.x, a.y, SIDE_W.min(a.w / 3), a.h);
    let x = side.x + side.w + 4;
    let w = a.x + a.w - x;
    let title = Rect::new(x, a.y, w, ROW_H);
    let save = Rect::new(a.x + a.w - 44, a.y + a.h - ROW_H, 44, ROW_H);
    let status = Rect::new(x, save.y, save.x - x - 2, ROW_H);
    let list = Rect::new(x, a.y + ROW_H + 2, w, save.y - a.y - ROW_H - 4);
    Layout { side, title, list, save, status }
}

pub fn side_row(lay: &Layout, i: usize) -> Rect {
    Rect::new(lay.side.x, lay.side.y + i as i32 * ROW_H, lay.side.w, ROW_H)
}

/// Riga `i` del pannello con scorrimento `scroll`, se visibile.
pub fn list_row(lay: &Layout, scroll: usize, i: usize) -> Option<Rect> {
    let vis = (lay.list.h / ROW_H).max(1) as usize;
    (i >= scroll && i < scroll + vis).then(|| Rect::new(lay.list.x, lay.list.y + (i - scroll) as i32 * ROW_H, lay.list.w - 3, ROW_H))
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Settings {
    pub panel: usize,
    /// Fuoco sulle righe del pannello (altrimenti sulla colonna dei pannelli).
    pub inside: bool,
    pub row: usize,
    pub scroll: usize,
    /// Modifica del nome in corso: testo e cursore.
    pub edit: Option<([u8; USER_MAX], usize, usize)>,
    /// Modifiche non salvate.
    pub dirty: bool,
    /// Richiesta di salvataggio per il kernel (`Shell::take_save`).
    pub save_req: bool,
    /// Messaggio di stato: 0 nessuno, 1 salvato, 2 salvataggio fallito, 3 nome non valido.
    pub note: u8,
}

impl Default for Settings {
    fn default() -> Self {
        Self::new()
    }
}

/// Stato su cui agisce l'app: preferenze e tema della scrivania.
pub struct Target<'a> {
    pub prefs: &'a mut Prefs,
    pub theme: &'a mut u8,
}

impl Settings {
    pub const fn new() -> Settings {
        Settings { panel: 0, inside: false, row: 0, scroll: 0, edit: None, dirty: false, save_req: false, note: 0 }
    }

    pub fn captures_esc(&self) -> bool {
        self.inside || self.edit.is_some()
    }

    fn follow(&mut self, area: Rect) {
        let vis = (layout(area).list.h / ROW_H).max(1) as usize;
        if self.row < self.scroll {
            self.scroll = self.row;
        } else if self.row >= self.scroll + vis {
            self.scroll = self.row + 1 - vis;
        }
    }

    fn select_panel(&mut self, p: usize) {
        self.panel = p % PANELS.len();
        self.row = 0;
        self.scroll = 0;
        self.edit = None;
    }

    /// Attiva la riga corrente: cambia il valore, sceglie l'opzione o apre il campo.
    /// `dir` = +1 / -1 per i valori numerici (Invio = +1).
    pub fn activate(&mut self, t: &mut Target<'_>, dir: i32) {
        let before = (*t.prefs, *t.theme);
        match (self.panel, self.row) {
            (P_SCREEN, 0) => t.prefs.anim = !t.prefs.anim,
            (P_SCREEN, 1) => t.prefs.mouse = (t.prefs.mouse as i32 + dir).clamp(1, 4) as u8,
            (P_LANG, r) => t.prefs.lang = if r == 1 { Lang::En } else { Lang::It },
            (P_TZ, r) => t.prefs.tz = r as u8,
            (P_USER, 0) => {
                let mut b = [0u8; USER_MAX];
                let u = t.prefs.user();
                b[..u.len()].copy_from_slice(u.as_bytes());
                self.edit = Some((b, u.len(), u.len()));
            }
            (P_THEME, r) => *t.theme = r as u8 % THEMES,
            _ => {}
        }
        if (*t.prefs, *t.theme) != before {
            self.dirty = true;
            self.note = 0;
        }
    }

    pub fn save(&mut self) {
        self.save_req = true;
    }

    /// Esito del salvataggio (dal kernel).
    pub fn saved(&mut self, ok: bool) {
        self.note = if ok { 1 } else { 2 };
        if ok {
            self.dirty = false;
        }
    }

    pub fn key(&mut self, k: Key, t: &mut Target<'_>, area: Rect) {
        if let Some((_, len, cur)) = &mut self.edit {
            match k {
                Key::Left => *cur = cur.saturating_sub(1),
                Key::Right => *cur = (*cur + 1).min(*len),
                Key::Home => *cur = 0,
                Key::End => *cur = *len,
                _ => {}
            }
            return;
        }
        if !self.inside {
            match k {
                Key::Up => self.select_panel((self.panel + PANELS.len() - 1) % PANELS.len()),
                Key::Down => self.select_panel(self.panel + 1),
                Key::Right => self.inside = true,
                _ => {}
            }
            return;
        }
        let n = rows(self.panel);
        match k {
            Key::Up if self.row > 0 => self.row -= 1,
            Key::Down if self.row + 1 < n => self.row += 1,
            Key::Home => self.row = 0,
            Key::End => self.row = n - 1,
            Key::Left if self.panel == P_SCREEN && self.row == 1 => self.activate(t, -1),
            Key::Right if self.panel == P_SCREEN && self.row == 1 => self.activate(t, 1),
            Key::Left => self.inside = false,
            _ => {}
        }
        self.follow(area);
    }

    /// Carattere: Invio attiva, Tab passa fra colonna e righe, Esc torna alla colonna,
    /// Ctrl+S salva. Nel campo del nome: testo, Invio conferma, Esc annulla.
    pub fn text(&mut self, c: u8, t: &mut Target<'_>, area: Rect) {
        if let Some((mut b, mut len, mut cur)) = self.edit {
            match c {
                ch::ESC => self.edit = None,
                ch::CR => {
                    if t.prefs.user().as_bytes() != &b[..len] {
                        if t.prefs.set_user(&b[..len]) {
                            self.dirty = true;
                            self.note = 0;
                        } else {
                            self.note = 3;
                            return;
                        }
                    }
                    self.edit = None;
                }
                ch::BS if cur > 0 => {
                    b.copy_within(cur..len, cur - 1);
                    len -= 1;
                    cur -= 1;
                    self.edit = Some((b, len, cur));
                }
                ch::DEL if cur < len => {
                    b.copy_within(cur + 1..len, cur);
                    len -= 1;
                    self.edit = Some((b, len, cur));
                }
                b'!'..=b'~' if len < USER_MAX => {
                    b.copy_within(cur..len, cur + 1);
                    b[cur] = c;
                    self.edit = Some((b, len + 1, cur + 1));
                }
                _ => {}
            }
            return;
        }
        match c {
            0x13 => self.save(),
            ch::TAB => self.inside = !self.inside,
            ch::ESC => self.inside = false,
            ch::CR | b' ' if self.inside => self.activate(t, 1),
            ch::CR => self.inside = true,
            _ => {}
        }
        self.follow(area);
    }

    /// Clic (coordinate relative all'area del contenuto, che parte da (0, 0)).
    pub fn tap(&mut self, x: i32, y: i32, t: &mut Target<'_>, area: Rect) {
        let lay = layout(Rect::new(0, 0, area.w, area.h));
        if self.edit.is_some() {
            self.text(ch::CR, t, area);
        }
        if lay.save.contains(x, y) {
            self.save();
            return;
        }
        for p in 0..PANELS.len() {
            if side_row(&lay, p).contains(x, y) {
                self.select_panel(p);
                self.inside = false;
                return;
            }
        }
        for i in 0..rows(self.panel) {
            if list_row(&lay, self.scroll, i).is_some_and(|r| r.contains(x, y)) {
                self.inside = true;
                self.row = i;
                // Sulla velocità del mouse: metà sinistra diminuisce, destra aumenta.
                let dir = if x < lay.list.x + lay.list.w / 2 { -1 } else { 1 };
                self.activate(t, dir);
                return;
            }
        }
    }

    /// Messaggio di stato nella lingua scelta.
    pub fn status(&self, l: Lang) -> &'static str {
        match self.note {
            1 => tr(l, "Salvato", "Saved"),
            2 => tr(l, "Salvataggio non riuscito", "Save failed"),
            3 => tr(l, "Nome non valido", "Invalid name"),
            _ if self.dirty => tr(l, "Modifiche non salvate", "Unsaved changes"),
            _ => "",
        }
    }
}
