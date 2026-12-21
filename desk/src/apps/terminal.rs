//! Terminale come Konsole (KDE): shell minima sul file system della scrivania (ls, cd, pwd, cat,
//! mkdir, touch, rm, mv, cp, open, echo, date, uname, whoami, clear, history), cronologia con le
//! frecce, completamento con Tab. Come Konsole: schede (Ctrl+Maiusc+T, fogli del fascicolo, Ctrl+PagSu
//! e PagGiù), vista divisa (Ctrl+( e Ctrl+)), scelta col mouse e appunti del sistema (Ctrl+Maiusc+C
//! e V), Cerca (Ctrl+Maiusc+F, F3), testo più grande (Ctrl + e −), Maiusc+PagSu e PagGiù per
//! scorrere. Colori del tema: carta di giorno, inchiostro di notte.
use crate::app::*;
use crate::fs::{human_size, Fs, Id, Kind};
use crate::geom::*;
use crate::icons::Sym;
use crate::input::{Key, Mods};
use crate::paint::Painter;
use crate::text::{Face, Weight};
use crate::theme::Theme;
use crate::ui::{self, TextField};
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec;
use alloc::vec::Vec;

/// Colori delle righe, presi dal tema.
const TEXT: u8 = 0;
const DIR: u8 = 1;
const OK: u8 = 2;
const ERR: u8 = 3;
const DIM: u8 = 4;

fn tint(th: &Theme, t: u8) -> Color {
    match t {
        DIR if th.dark => rgb(0x6CB6FF),
        DIR => rgb(0x2B5FB0),
        OK => th.green,
        ERR => th.red,
        DIM => th.text3,
        _ => th.text,
    }
}

/// `t` contiene `n` (minuscolo), senza badare alle maiuscole.
fn has(t: &str, n: &str) -> bool {
    !n.is_empty() && t.to_ascii_lowercase().contains(n)
}

/// Riga e colonna in caratteri; la riga `lines.len()` è quella del prompt.
type Pos = (usize, usize);

/// Una sessione della shell, una per vista: cartella, righe, riga in scrittura, cronologia.
pub struct Shell {
    pub cwd: Id,
    pub lines: Vec<(String, u8)>,
    pub input: TextField,
    hist: Vec<String>,
    hpos: usize,
    /// Righe scorse all'indietro dal fondo.
    scroll: i32,
    /// Dall'ultimo disegno: riquadro del testo, righe a schermo (riga, prima colonna; le lunghe
    /// vanno a capo), righe e colonne che ci stanno.
    pub area: Rect,
    pub vis: Vec<(usize, usize)>,
    rows: usize,
    cols: usize,
}

pub struct Terminal {
    pub views: Vec<Shell>,
    /// Vista col fuoco; divisa a sinistra e destra (vero) o in alto e in basso.
    pub at: usize,
    side: bool,
    /// Punti in più o in meno del testo (Ctrl + e Ctrl −).
    pub zoom: i32,
    /// Larghezza di 64 caratteri (un carattere in 64esimi di punto) e altezza di riga.
    pub cell: (i32, i32),
    /// Scelta col mouse: vista, inizio, fine.
    sel: Option<(usize, Pos, Pos)>,
    dragging: bool,
    /// Barra di Cerca: parola e riga trovata.
    pub find: Option<(TextField, Option<usize>)>,
    /// Pannello di File (F4): niente schede né finestre nuove.
    panel: bool,
}

impl Shell {
    fn new(cwd: Id) -> Shell {
        Shell { cwd, lines: Vec::new(), input: TextField::default(), hist: Vec::new(), hpos: 0, scroll: 0, area: Rect::default(), vis: Vec::new(), rows: 1, cols: 80 }
    }

    fn out(&mut self, s: &str, c: u8) {
        for l in s.split('\n') {
            self.lines.push((l.to_string(), c));
        }
        if self.lines.len() > 500 {
            self.lines.drain(..100);
        }
        self.scroll = 0;
    }

    fn prompt(&self, fs: &Fs) -> String {
        let p = fs.path(self.cwd);
        let home = fs.path(fs.home);
        let p = if p.starts_with(&home) { format!("~{}", &p[home.len()..]) } else { p };
        format!("{}@haiku {} %", fs.node(fs.home).name, p)
    }

    /// La riga `i` come si vede, prompt compreso.
    fn line(&self, fs: &Fs, i: usize) -> String {
        match self.lines.get(i) {
            Some(l) => l.0.clone(),
            None => format!("{} {}", self.prompt(fs), self.input.text),
        }
    }

    /// Porta la riga `i` a metà della vista.
    fn reveal(&mut self, i: usize) {
        let below: usize = self.lines[i..].iter().map(|l| l.0.chars().count().max(1).div_ceil(self.cols)).sum();
        self.scroll = (below as i32 + 1 - self.rows as i32 / 2).max(0);
    }

    fn run(&mut self, cx: &mut Ctx, line: &str) {
        let pr = self.prompt(cx.fs);
        self.out(&format!("{} {}", pr, line), TEXT);
        let line = line.trim();
        if line.is_empty() {
            return;
        }
        self.hist.push(line.to_string());
        self.hpos = self.hist.len();
        let mut parts = line.split_whitespace();
        let cmd = parts.next().unwrap_or("");
        let args: Vec<&str> = parts.collect();
        let fs = &mut *cx.fs;
        match cmd {
            "help" => self.out("ls [-l] [dir]   cd dir   pwd   cat file   mkdir nome   touch nome\nrm file   mv da a   cp da a   open file   echo testo\ndate   uname   whoami   clear   history", DIM),
            "pwd" => {
                let p = fs.path(self.cwd);
                self.out(&p, TEXT)
            }
            "whoami" => {
                let n = fs.node(fs.home).name.clone();
                self.out(&n, TEXT)
            }
            "uname" => self.out("HaikuOS 0.4 x86_64 (microkernel per settore, monolite orizzontale)", TEXT),
            "date" => {
                let (d, m, y, h, mi) = crate::fs::date_of(cx.now_min);
                self.out(&format!("{} {} {} {:02}:{:02}", d, crate::fs::MONTHS_LONG[m as usize], y, h, mi), TEXT)
            }
            "clear" => self.lines.clear(),
            "history" => {
                let h: Vec<String> = self.hist.iter().enumerate().map(|(i, l)| format!("{:4}  {}", i + 1, l)).collect();
                for l in h {
                    self.out(&l, TEXT);
                }
            }
            "echo" => self.out(&args.join(" "), TEXT),
            "ls" => {
                let long = args.contains(&"-l");
                let target = args.iter().find(|a| !a.starts_with('-')).copied().unwrap_or(".");
                match fs.resolve(self.cwd, target) {
                    Some(d) if fs.node(d).is_dir() => {
                        let items = fs.sorted(d, crate::fs::Sort::Name, false);
                        if long {
                            for i in items {
                                let n = fs.node(i);
                                let size = if n.is_dir() { "-".into() } else { human_size(n.size) };
                                let l = format!("{}  {:>10}  {}", if n.is_dir() { "d" } else { "-" }, size, n.name);
                                self.out(&l, if n.is_dir() { DIR } else { TEXT });
                            }
                        } else {
                            let mut row = String::new();
                            for i in items {
                                let n = fs.node(i);
                                row.push_str(&n.name);
                                row.push_str(if n.is_dir() { "/   " } else { "   " });
                            }
                            self.out(&row, DIR);
                        }
                    }
                    Some(_) => self.out(target, TEXT),
                    None => self.out(&format!("ls: {}: file o cartella inesistente", target), ERR),
                }
            }
            "cd" => {
                let t = args.first().copied().unwrap_or("~");
                match fs.resolve(self.cwd, t) {
                    Some(d) if fs.node(d).is_dir() => self.cwd = d,
                    Some(_) => self.out(&format!("cd: {}: non è una cartella", t), ERR),
                    None => self.out(&format!("cd: {}: inesistente", t), ERR),
                }
            }
            "cat" => {
                for a in args {
                    match fs.resolve(self.cwd, a).map(|i| fs.node(i).kind.clone()) {
                        Some(Kind::Text(t)) | Some(Kind::Code(t)) => self.out(t.trim_end(), TEXT),
                        Some(Kind::Folder) => self.out(&format!("cat: {}: è una cartella", a), ERR),
                        Some(_) => self.out(&format!("cat: {}: file binario", a), ERR),
                        None => self.out(&format!("cat: {}: inesistente", a), ERR),
                    }
                }
            }
            "mkdir" => {
                for a in args {
                    let n = fs.free_name(self.cwd, a);
                    fs.add(self.cwd, &n, Kind::Folder, 0, cx.now_min);
                }
            }
            "touch" => {
                for a in args {
                    if fs.lookup(self.cwd, a).is_none() {
                        fs.add(self.cwd, a, Kind::Text(String::new()), 0, cx.now_min);
                    }
                }
            }
            "rm" => {
                for a in args.iter().filter(|a| !a.starts_with('-')) {
                    match fs.resolve(self.cwd, a) {
                        Some(i) => fs.trash_it(i),
                        None => self.out(&format!("rm: {}: inesistente", a), ERR),
                    }
                }
            }
            "mv" | "cp" if args.len() == 2 => {
                let (Some(src), dst) = (fs.resolve(self.cwd, args[0]), args[1]) else {
                    self.out(&format!("{}: {}: inesistente", cmd, args[0]), ERR);
                    return;
                };
                let res = match fs.resolve(self.cwd, dst) {
                    Some(d) if fs.node(d).is_dir() => {
                        if cmd == "mv" {
                            fs.move_to(src, d)
                        } else {
                            fs.copy_to(src, d, cx.now_min).map(|_| ())
                        }
                    }
                    _ => {
                        if cmd == "mv" {
                            fs.rename(src, dst)
                        } else {
                            let p = fs.node(src).parent;
                            fs.copy_to(src, p, cx.now_min).and_then(|n| fs.rename(n, dst))
                        }
                    }
                };
                if let Err(e) = res {
                    self.out(&format!("{}: {}", cmd, e), ERR);
                }
            }
            "open" => {
                for a in args {
                    match fs.resolve(self.cwd, a) {
                        Some(i) => cx.reqs.push(Req::Open(i)),
                        None => self.out(&format!("open: {}: inesistente", a), ERR),
                    }
                }
            }
            _ => self.out(&format!("{}: comando non trovato", cmd), ERR),
        }
    }

    fn complete(&mut self, fs: &Fs) {
        let text = self.input.text.clone();
        let (head, last) = match text.rfind(' ') {
            Some(i) => (&text[..=i], &text[i + 1..]),
            None => return,
        };
        let (dir_part, pre) = match last.rfind('/') {
            Some(i) => (&last[..=i], &last[i + 1..]),
            None => ("", last),
        };
        let Some(d) = fs.resolve(self.cwd, if dir_part.is_empty() { "." } else { dir_part }) else { return };
        let m: Vec<Id> = fs.children(d).into_iter().filter(|&c| fs.node(c).name.starts_with(pre)).collect();
        if m.len() == 1 {
            let n = fs.node(m[0]);
            let s = format!("{}{}{}{}", head, dir_part, n.name, if n.is_dir() { "/" } else { "" });
            self.input.set(&s);
        } else if m.len() > 1 {
            let names: Vec<String> = m.iter().map(|&c| fs.node(c).name.clone()).collect();
            self.out(&names.join("   "), DIM);
        }
    }
}

impl Terminal {
    pub fn new(fs: &Fs) -> Terminal {
        let mut s = Shell::new(fs.home);
        s.out("HaikuOS — terminale. Scrivi 'help' per i comandi.", DIM);
        Terminal { views: vec![s], at: 0, side: true, zoom: 0, cell: (512, 16), sel: None, dragging: false, find: None, panel: false }
    }

    /// Il pannello di File (F4), come quello di Dolphin, aperto nella cartella `dir`.
    pub fn panel(fs: &Fs, dir: Id) -> Terminal {
        let mut t = Terminal::new(fs);
        (t.views[0].cwd, t.panel) = (dir, true);
        t
    }

    /// La vista col fuoco va nella cartella `d` (il pannello segue File).
    pub fn cd(&mut self, d: Id) {
        self.views[self.at].cwd = d;
    }

    /// Scrive ed esegue una riga nella vista col fuoco (anche per i test).
    pub fn run(&mut self, cx: &mut Ctx, line: &str) {
        self.views[self.at].run(cx, line);
    }

    /// Vista divisa come Konsole: una seconda sessione nella stessa cartella (al massimo due).
    fn split(&mut self, side: bool) {
        if self.views.len() == 1 {
            self.views.push(Shell::new(self.views[0].cwd));
        }
        (self.side, self.at) = (side, self.views.len() - 1);
    }

    /// Testo scelto: righe intere in mezzo, colonne alle estremità.
    fn chosen(&self, fs: &Fs) -> Option<String> {
        let (k, a, b) = self.sel?;
        let (a, b) = (a.min(b), a.max(b));
        let mut out = String::new();
        for i in a.0..=b.0 {
            let l = self.views[k].line(fs, i);
            let x0 = if i == a.0 { a.1 } else { 0 };
            let x1 = if i == b.0 { b.1 } else { usize::MAX };
            out.extend(l.chars().skip(x0).take(x1.saturating_sub(x0)));
            if i < b.0 {
                out.push('\n');
            }
        }
        Some(out)
    }

    fn pos(&self, k: usize, x: i32, y: i32) -> Pos {
        let (v, (cw, lh)) = (&self.views[k], self.cell);
        let row = ((y - v.area.y).max(0) / lh.max(1)) as usize;
        let (i, c0) = v.vis.get(row).or(v.vis.last()).copied().unwrap_or_default();
        (i, c0 + (((x - v.area.x) * 64 + cw / 2).max(0) / cw.max(1)) as usize)
    }

    /// Cerca verso le righe vecchie (`back`) o verso le nuove, a partire da quella trovata.
    fn find_step(&mut self, back: bool) {
        let Some((f, hit)) = &mut self.find else { return };
        let (n, v) = (f.text.to_ascii_lowercase(), &mut self.views[self.at]);
        let from = hit.unwrap_or(v.lines.len());
        let i = if back { (0..from).rev().find(|&i| has(&v.lines[i].0, &n)) } else { (from + 1..v.lines.len()).find(|&i| has(&v.lines[i].0, &n)) };
        if let Some(i) = i {
            *hit = Some(i);
            v.reveal(i);
        }
    }

    fn view_rect(&self, body: Rect, k: usize) -> Rect {
        let (n, i) = (self.views.len() as i32, k as i32);
        if self.side {
            Rect::new(body.x + body.w * i / n, body.y, body.w / n, body.h)
        } else {
            Rect::new(body.x, body.y + body.h * i / n, body.w, body.h / n)
        }
    }

    /// Una vista: righe (le lunghe vanno a capo), prompt col cursore, scelta e parole trovate.
    fn draw_view(&mut self, cx: &mut Ctx, p: &mut Painter, k: usize, r: Rect, live: bool) {
        let th = *cx.th;
        let ((cw, lh), size) = (self.cell, (th.fs + self.zoom).max(8));
        let area = r.inset_xy(12, 8);
        let (rows, cols) = ((area.h / lh).max(1) as usize, (area.w * 64 / cw).max(8) as usize);
        let needle = self.find.as_ref().map(|f| f.0.text.to_ascii_lowercase()).unwrap_or_default();
        let hit = self.find.as_ref().and_then(|f| f.1).filter(|_| k == self.at);
        let sel = self.sel.filter(|s| s.0 == k).map(|(_, a, b)| (a.min(b), a.max(b)));
        let v = &mut self.views[k];
        let pl = v.prompt(cx.fs).chars().count() + 1;
        let mut vr = Vec::new();
        for i in 0..=v.lines.len() {
            let n = v.lines.get(i).map_or(pl + v.input.text.chars().count() + 1, |l| l.0.chars().count());
            vr.extend((0..n.max(1)).step_by(cols).map(|c| (i, c)));
        }
        v.scroll = v.scroll.min(vr.len().saturating_sub(rows) as i32);
        let start = vr.len().saturating_sub(rows + v.scroll as usize);
        (v.area, v.rows, v.cols, v.vis) = (area, rows, cols, vr[start..vr.len().min(start + rows)].to_vec());
        for (n, &(i, c0)) in v.vis.iter().enumerate() {
            let (y, t) = (area.y + n as i32 * lh, v.line(cx.fs, i));
            let col = |c: usize| area.x + (c.clamp(c0, c0 + cols) - c0) as i32 * cw / 64;
            let seg = |a: usize, b: usize| -> String { t.chars().skip(a.max(c0)).take(b.min(c0 + cols).saturating_sub(a.max(c0))).collect() };
            let mut band = |a: usize, b: usize, c: Color| {
                if b > a.max(c0) && a < c0 + cols {
                    p.fill(Rect::new(col(a), y, col(b) - col(a), lh), c);
                }
            };
            if let Some((a, b)) = sel.filter(|(a, b)| (a.0..=b.0).contains(&i)) {
                band(if i == a.0 { a.1 } else { 0 }, if i == b.0 { b.1 } else { usize::MAX }, fade(th.accent, 70));
            }
            let low = t.to_ascii_lowercase();
            for (b, _) in low.match_indices(&needle).filter(|_| !needle.is_empty()) {
                let c = low[..b].chars().count();
                band(c, c + needle.chars().count(), fade(th.yellow, if hit == Some(i) { 200 } else { 90 }));
            }
            if i < v.lines.len() {
                p.text_ex(area.x, y, size, &seg(0, usize::MAX), tint(&th, v.lines[i].1), Face::Mono, Weight::Regular);
                continue;
            }
            p.text_ex(area.x, y, size, &seg(0, pl), th.green, Face::Mono, Weight::Regular);
            p.text_ex(col(pl), y, size, &seg(pl, usize::MAX), th.text, Face::Mono, Weight::Regular);
            let cur = pl + v.input.cur;
            if (c0..c0 + cols).contains(&cur) && (!live || (cx.now_ms / 530).is_multiple_of(2)) {
                p.fill(Rect::new(col(cur), y + 1, (cw / 64).max(2), lh - 2), fade(th.text, if live { 170 } else { 60 }));
            }
        }
    }
}

impl App for Terminal {
    fn kind(&self) -> AppKind {
        AppKind::Terminal
    }
    fn title(&self, fs: &Fs) -> String {
        // La cartella: «· Terminale» lo aggiunge il sistema accanto (prima si ripeteva).
        fs.display_name(self.views[self.at].cwd)
    }
    fn size(&self) -> (i32, i32) {
        (720, 440)
    }
    fn typing(&self) -> bool {
        true
    }
    fn head(&self) -> Vec<MenuItem> {
        vec![
            MenuItem::new("Nuova scheda", "Ctrl Maiusc T", 702).sym(Sym::Plus),
            MenuItem::new("Dividi", "Ctrl (", 704).sym(Sym::Split).on(self.views.len() > 1),
            MenuItem::new("Cerca", "Ctrl Maiusc F", 708).sym(Sym::Search).on(self.find.is_some()),
        ]
    }

    fn draw(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, focus: bool) {
        let th = *cx.th;
        p.fill(r, th.window);
        let size = (th.fs + self.zoom).max(8);
        self.cell = (p.text_w_ex(size, &"M".repeat(64), Face::Mono, Weight::Regular).max(64), size + 5);
        // Barra di Cerca in fondo, come Konsole.
        let (bar, body) = if self.find.is_some() { r.split_bottom(th.row_h + 12) } else { (Rect::default(), r) };
        for k in 0..self.views.len() {
            let vr = self.view_rect(body, k);
            if k > 0 {
                p.fill(if self.side { Rect::new(vr.x, vr.y, 1, vr.h) } else { Rect::new(vr.x, vr.y, vr.w, 1) }, th.sep);
            }
            let live = focus && k == self.at && self.find.is_none();
            self.draw_view(cx, p, k, vr, live);
        }
        if let Some((f, hit)) = &self.find {
            p.fill(bar, th.toolbar);
            p.fill(Rect::new(bar.x, bar.y, bar.w, 1), th.sep);
            let fr = Rect::new(bar.x + 10, bar.y + 6, (bar.w / 2).min(320), bar.h - 12);
            ui::search_field(p, cx.icons, fr, &f.text, focus, "Cerca", &th);
            let t = match hit {
                Some(i) => format!("{} {}", crate::lang::say("riga", "line"), i + 1),
                None if f.text.is_empty() => String::new(),
                None => crate::lang::say("Invio cerca più su, Maiusc+Invio più giù", "Enter searches up, Shift+Enter down").into(),
            };
            p.text_fit(fr.r() + 12, bar.y + (bar.h - th.fs_small * 5 / 4) / 2, th.fs_small, &t, th.text2, bar.r() - fr.r() - 24, Weight::Regular);
        }
    }
    fn hover(&mut self, _x: i32, _y: i32) -> Cursor {
        Cursor::Text
    }
    fn down(&mut self, cx: &mut Ctx, x: i32, y: i32, clicks: u8, _m: Mods) {
        let Some(k) = (0..self.views.len()).find(|&k| self.views[k].area.inset(-8).contains(x, y)) else { return };
        self.at = k;
        let (l, c) = self.pos(k, x, y);
        // Due clic: la parola; tre: la riga.
        let t: Vec<char> = self.views[k].line(cx.fs, l).chars().collect();
        let w = |c: char| c.is_alphanumeric() || "-_./~".contains(c);
        let (a, b) = match clicks {
            2 => {
                let (mut a, mut b) = (c.min(t.len()), c.min(t.len()));
                while a > 0 && w(t[a - 1]) {
                    a -= 1;
                }
                while b < t.len() && w(t[b]) {
                    b += 1;
                }
                (a, b)
            }
            3 => (0, t.len()),
            _ => (c, c),
        };
        (self.sel, self.dragging) = (Some((k, (l, a), (l, b))), clicks < 2);
    }
    fn drag(&mut self, _cx: &mut Ctx, x: i32, y: i32) {
        if let Some((k, a, _)) = self.sel.filter(|_| self.dragging) {
            self.sel = Some((k, a, self.pos(k, x, y)));
        }
    }
    fn up(&mut self, _cx: &mut Ctx, _x: i32, _y: i32) {
        self.dragging = false;
        if self.sel.is_some_and(|(_, a, b)| a == b) {
            self.sel = None;
        }
    }
    fn wheel(&mut self, _cx: &mut Ctx, _x: i32, _y: i32, d: i32) {
        let v = &mut self.views[self.at];
        v.scroll = (v.scroll + d).max(0);
    }
    /// Tasti di Konsole: con Ctrl+Maiusc i comandi del terminale (Ctrl da solo resta alla shell).
    fn key(&mut self, cx: &mut Ctx, k: Key, m: Mods) -> bool {
        let lower = match k {
            Key::Char(c) => Key::Char(c.to_ascii_lowercase()),
            k => k,
        };
        let id = match lower {
            Key::Char('t') if m.ctrl && m.shift => 702,
            Key::Char('w') if m.ctrl && m.shift => 703,
            Key::Char('(') if m.ctrl => 704,
            Key::Char(')') if m.ctrl => 705,
            Key::Char('x') if m.ctrl && m.shift => 706,
            Key::Char('c') if m.ctrl && m.shift => 710,
            Key::Char('v') if m.ctrl && m.shift => 711,
            Key::Char('a') if m.ctrl && m.shift => 712,
            Key::Char('f') if m.ctrl && m.shift => 708,
            Key::Char('k') if m.ctrl && m.shift => 701,
            Key::Char('n') if m.ctrl && m.shift => 700,
            Key::Char('+') if m.ctrl => 714,
            Key::Char('-') if m.ctrl => 715,
            Key::Char('0') if m.ctrl => 716,
            Key::Tab if m.ctrl => 707,
            Key::F(3) => 709 + m.shift as u16 * 10,
            _ => return self.type_key(cx, k, m),
        };
        self.menu(cx, id);
        true
    }
    /// Clic destro come in Konsole: Copia e Incolla (nella fila di segni), poi cartella, Cerca e vista.
    fn context(&mut self, cx: &mut Ctx, _x: i32, _y: i32) -> Option<Vec<MenuItem>> {
        let all: Vec<MenuItem> = self.menus(cx.fs).into_iter().flat_map(|m| m.1).collect();
        let mut v: Vec<MenuItem> = [710, 711, 713, 708, 704, 701].iter().filter_map(|&id| all.iter().find(|i| i.id == id).cloned()).collect();
        v.insert(2, MenuItem::sep());
        Some(v)
    }
    fn menus(&self, _fs: &Fs) -> Vec<Menu> {
        let two = self.views.len() > 1;
        vec![
            (
                "Archivio",
                vec![
                    MenuItem::new("Nuova scheda", "Ctrl Maiusc T", 702).sym(Sym::Plus),
                    MenuItem::new("Nuova finestra", "Ctrl Maiusc N", 700),
                    MenuItem::new("Apri la cartella", "", 713).sym(Sym::Folder),
                    MenuItem::sep(),
                    MenuItem::new("Chiudi la scheda", "Ctrl Maiusc W", 703),
                ],
            ),
            (
                "Modifica",
                vec![
                    MenuItem::new("Copia", "Ctrl Maiusc C", 710).sym(Sym::Copy).enabled(self.sel.is_some()),
                    MenuItem::new("Incolla", "Ctrl Maiusc V", 711).sym(Sym::Paste),
                    MenuItem::new("Seleziona tutto", "Ctrl Maiusc A", 712),
                    MenuItem::sep(),
                    MenuItem::new("Cerca", "Ctrl Maiusc F", 708).sym(Sym::Search),
                ],
            ),
            (
                "Vista",
                vec![
                    MenuItem::new("Dividi a sinistra e destra", "Ctrl (", 704).sym(Sym::Split),
                    MenuItem::new("Dividi in alto e in basso", "Ctrl )", 705),
                    MenuItem::new("Vista successiva", "Ctrl Tab", 707).enabled(two),
                    MenuItem::new("Chiudi la vista", "Ctrl Maiusc X", 706).enabled(two),
                    MenuItem::sep(),
                    MenuItem::new("Testo più grande", "Ctrl +", 714),
                    MenuItem::new("Testo più piccolo", "Ctrl -", 715),
                    MenuItem::new("Testo normale", "Ctrl 0", 716),
                    MenuItem::new("Pulisci", "Ctrl Maiusc K", 701),
                ],
            ),
        ]
    }
    fn menu(&mut self, cx: &mut Ctx, id: u16) {
        let fs = &*cx.fs;
        match id {
            700 | 702 | 703 if self.panel => {}
            700 => cx.reqs.push(Req::Launch(AppKind::Terminal)),
            701 => self.views[self.at].lines.clear(),
            702 => cx.reqs.push(Req::Tab(AppKind::Terminal, String::new())),
            703 => cx.reqs.push(Req::CloseMe),
            704 | 705 => self.split(id == 704),
            706 if self.views.len() > 1 => {
                self.views.remove(self.at);
                (self.at, self.sel) = (0, None);
            }
            707 => self.at = (self.at + 1) % self.views.len(),
            708 => self.find = if self.find.is_some() { None } else { Some((TextField::default(), None)) },
            709 | 719 => self.find_step(id == 709),
            710 => {
                if let Some(t) = self.chosen(fs) {
                    *cx.clip = t;
                }
            }
            711 => {
                let clip = cx.clip.clone();
                let v = &mut self.views[self.at];
                for c in clip.chars().take_while(|&c| c != '\n') {
                    v.input.key(Key::Char(c), Mods::NONE);
                }
            }
            712 => {
                let v = &self.views[self.at];
                self.sel = Some((self.at, (0, 0), (v.lines.len(), usize::MAX / 2)));
            }
            713 => cx.reqs.push(Req::Open(self.views[self.at].cwd)),
            714..=716 => self.zoom = if id == 716 { 0 } else { (self.zoom + if id == 714 { 2 } else { -2 }).clamp(-6, 16) },
            _ => {}
        }
    }
}

impl Terminal {
    /// Tasti della shell e della barra di Cerca.
    fn type_key(&mut self, cx: &mut Ctx, k: Key, m: Mods) -> bool {
        if let Some((f, hit)) = &mut self.find {
            match k {
                Key::Esc => self.find = None,
                Key::Enter => self.find_step(!m.shift),
                _ => {
                    *hit = None;
                    return f.key(k, m);
                }
            }
            return true;
        }
        let v = &mut self.views[self.at];
        match k {
            Key::Enter => {
                let l = core::mem::take(&mut v.input.text);
                v.input.cur = 0;
                v.run(cx, &l);
            }
            Key::PgUp | Key::PgDn | Key::Up | Key::Down if m.shift => {
                let d = if matches!(k, Key::PgUp | Key::PgDn) { v.rows as i32 - 1 } else { 1 };
                v.scroll = (v.scroll + if matches!(k, Key::PgUp | Key::Up) { d } else { -d }).max(0);
            }
            Key::Up if v.hpos > 0 => {
                v.hpos -= 1;
                let h = v.hist[v.hpos].clone();
                v.input.set(&h);
            }
            Key::Down if v.hpos + 1 < v.hist.len() => {
                v.hpos += 1;
                let h = v.hist[v.hpos].clone();
                v.input.set(&h);
            }
            Key::Down => {
                v.hpos = v.hist.len();
                v.input.set("");
            }
            Key::Tab => v.complete(cx.fs),
            Key::Char('l') if m.ctrl => v.lines.clear(),
            Key::Char('c') if m.ctrl => {
                let pr = v.prompt(cx.fs);
                v.out(&format!("{} {}^C", pr, v.input.text), TEXT);
                v.input.set("");
            }
            _ if m.cmd() => return false,
            _ => {
                v.input.key(k, m);
                v.scroll = 0;
                self.sel = None;
            }
        }
        true
    }
}
