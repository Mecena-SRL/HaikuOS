//! Terminale con font a spaziatura fissa: shell minima sul file system della scrivania
//! (ls, cd, pwd, cat, mkdir, touch, rm, mv, cp, open, echo, date, uname, clear, help),
//! cronologia con frecce, completamento con Tab.
use crate::app::*;
use crate::fs::{human_size, Fs, Id, Kind};
use crate::geom::*;
use crate::input::{Key, Mods};
use crate::paint::Painter;
use crate::text::{Face, Weight};
use crate::ui::TextField;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec;
use alloc::vec::Vec;

pub struct Terminal {
    pub cwd: Id,
    pub lines: Vec<(String, u32)>,
    pub input: TextField,
    hist: Vec<String>,
    hpos: usize,
    scroll: i32,
}

const C_TEXT: u32 = 0xE6E6E6;
const C_DIR: u32 = 0x6CB6FF;
const C_OK: u32 = 0x5BF29B;
const C_ERR: u32 = 0xFF6B6B;
const C_DIM: u32 = 0x8A8F98;

impl Terminal {
    pub fn new(fs: &Fs) -> Terminal {
        let mut t = Terminal { cwd: fs.home, lines: Vec::new(), input: TextField::default(), hist: Vec::new(), hpos: 0, scroll: 0 };
        t.out("HaikuOS — terminale. Scrivi 'help' per i comandi.", C_DIM);
        t
    }

    fn out(&mut self, s: &str, c: u32) {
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
        format!("utente@haiku {} %", p)
    }

    pub fn run(&mut self, cx: &mut Ctx, line: &str) {
        let pr = self.prompt(cx.fs);
        self.out(&format!("{} {}", pr, line), C_TEXT);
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
            "help" => self.out("ls [-l] [dir]   cd dir   pwd   cat file   mkdir nome   touch nome\nrm file   mv da a   cp da a   open file   echo testo\ndate   uname   whoami   clear   history", C_DIM),
            "pwd" => {
                let p = fs.path(self.cwd);
                self.out(&p, C_TEXT)
            }
            "whoami" => self.out("utente", C_TEXT),
            "uname" => self.out("HaikuOS 0.4 x86_64 (microkernel per settore, monolite orizzontale)", C_TEXT),
            "date" => {
                let (d, m, y, h, mi) = crate::fs::date_of(cx.now_min);
                self.out(&format!("{} {} {} {:02}:{:02}", d, crate::fs::MONTHS_LONG[m as usize], y, h, mi), C_TEXT)
            }
            "clear" => self.lines.clear(),
            "history" => {
                let h: Vec<String> = self.hist.iter().enumerate().map(|(i, l)| format!("{:4}  {}", i + 1, l)).collect();
                for l in h {
                    self.out(&l, C_TEXT);
                }
            }
            "echo" => self.out(&args.join(" "), C_TEXT),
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
                                self.out(&l, if n.is_dir() { C_DIR } else { C_TEXT });
                            }
                        } else {
                            let mut row = String::new();
                            for i in items {
                                let n = fs.node(i);
                                row.push_str(&n.name);
                                row.push_str(if n.is_dir() { "/   " } else { "   " });
                            }
                            self.out(&row, C_DIR);
                        }
                    }
                    Some(_) => self.out(target, C_TEXT),
                    None => self.out(&format!("ls: {}: file o cartella inesistente", target), C_ERR),
                }
            }
            "cd" => {
                let t = args.first().copied().unwrap_or("~");
                match fs.resolve(self.cwd, t) {
                    Some(d) if fs.node(d).is_dir() => self.cwd = d,
                    Some(_) => self.out(&format!("cd: {}: non è una cartella", t), C_ERR),
                    None => self.out(&format!("cd: {}: inesistente", t), C_ERR),
                }
            }
            "cat" => {
                for a in args {
                    match fs.resolve(self.cwd, a).map(|i| fs.node(i).kind.clone()) {
                        Some(Kind::Text(t)) | Some(Kind::Code(t)) => self.out(t.trim_end(), C_TEXT),
                        Some(Kind::Folder) => self.out(&format!("cat: {}: è una cartella", a), C_ERR),
                        Some(_) => self.out(&format!("cat: {}: file binario", a), C_ERR),
                        None => self.out(&format!("cat: {}: inesistente", a), C_ERR),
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
                        None => self.out(&format!("rm: {}: inesistente", a), C_ERR),
                    }
                }
            }
            "mv" | "cp" if args.len() == 2 => {
                let (Some(src), dst) = (fs.resolve(self.cwd, args[0]), args[1]) else {
                    self.out(&format!("{}: {}: inesistente", cmd, args[0]), C_ERR);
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
                    self.out(&format!("{}: {}", cmd, e), C_ERR);
                }
            }
            "open" => {
                for a in args {
                    match fs.resolve(self.cwd, a) {
                        Some(i) => cx.reqs.push(Req::Open(i)),
                        None => self.out(&format!("open: {}: inesistente", a), C_ERR),
                    }
                }
            }
            _ => self.out(&format!("{}: comando non trovato", cmd), C_ERR),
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
            self.out(&names.join("   "), C_DIM);
        }
    }
}

impl App for Terminal {
    fn kind(&self) -> AppKind {
        AppKind::Terminal
    }
    fn title(&self, fs: &Fs) -> String {
        format!("utente — {}", fs.display_name(self.cwd))
    }
    fn size(&self) -> (i32, i32) {
        (720, 440)
    }
    fn typing(&self) -> bool {
        true
    }
    fn has_toolbar(&self) -> bool {
        true
    }
    fn toolbar(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect) {
        let t = self.title(cx.fs);
        p.text_center(r, cx.th.fs, &t, cx.th.text2, Weight::Medium);
    }
    fn draw(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, focus: bool) {
        let th = cx.th;
        p.fill(r, rgb(0x1B1D22));
        let fs = th.fs;
        let lh = fs + 5;
        let area = r.inset_xy(12, 8);
        let rows = (area.h / lh).max(1) as usize;
        let prompt = self.prompt(cx.fs);
        let total = self.lines.len() + 1;
        let start = total.saturating_sub(rows + self.scroll as usize);
        let mut y = area.y;
        for i in start..total.min(start + rows) {
            if i < self.lines.len() {
                let (l, c) = &self.lines[i];
                p.text_ex(area.x, y, fs, l, rgb(*c), Face::Mono, Weight::Regular);
            } else {
                let w = p.text_ex(area.x, y, fs, &prompt, rgb(C_OK), Face::Mono, Weight::Regular);
                let x = area.x + w + 8;
                p.text_ex(x, y, fs, &self.input.text, rgb(C_TEXT), Face::Mono, Weight::Regular);
                let pre: String = self.input.text.chars().take(self.input.cur).collect();
                let cw = p.text_w_ex(fs, &pre, Face::Mono, Weight::Regular);
                let blink = (cx.now_ms / 530) % 2 == 0 || !focus;
                if blink {
                    p.fill(Rect::new(x + cw, y + 1, fs * 6 / 10, lh - 2), if focus { rgba(0xE6E6E6, 200) } else { rgba(0xE6E6E6, 80) });
                }
            }
            y += lh;
        }
    }
    fn hover(&mut self, _x: i32, _y: i32) -> Cursor {
        Cursor::Text
    }
    fn wheel(&mut self, _cx: &mut Ctx, _x: i32, _y: i32, d: i32) {
        self.scroll = (self.scroll + d).clamp(0, self.lines.len() as i32);
    }
    fn key(&mut self, cx: &mut Ctx, k: Key, m: Mods) -> bool {
        match k {
            Key::Enter => {
                let l = core::mem::take(&mut self.input.text);
                self.input.cur = 0;
                self.run(cx, &l);
            }
            Key::Up => {
                if self.hpos > 0 {
                    self.hpos -= 1;
                    let h = self.hist[self.hpos].clone();
                    self.input.set(&h);
                }
            }
            Key::Down => {
                if self.hpos + 1 < self.hist.len() {
                    self.hpos += 1;
                    let h = self.hist[self.hpos].clone();
                    self.input.set(&h);
                } else {
                    self.hpos = self.hist.len();
                    self.input.set("");
                }
            }
            Key::Tab => self.complete(cx.fs),
            Key::Char('l') if m.ctrl => self.lines.clear(),
            Key::Char('c') if m.ctrl => {
                let pr = self.prompt(cx.fs);
                self.out(&format!("{} {}^C", pr, self.input.text), C_TEXT);
                self.input.set("");
            }
            Key::Char('k') if m.cmd() => self.lines.clear(),
            _ if m.cmd() && !m.ctrl => return false,
            _ => {
                self.input.key(k, m);
            }
        }
        true
    }
    fn tick(&mut self, _cx: &mut Ctx) -> bool {
        false
    }
    fn menus(&self, _fs: &Fs) -> Vec<Menu> {
        vec![("Shell", vec![MenuItem::new("Nuova finestra", "Ctrl N", 700), MenuItem::new("Pulisci", "Ctrl K", 701)])]
    }
    fn menu(&mut self, cx: &mut Ctx, id: u16) {
        match id {
            700 => cx.reqs.push(Req::Launch(AppKind::Terminal)),
            701 => self.lines.clear(),
            _ => {}
        }
    }
}
