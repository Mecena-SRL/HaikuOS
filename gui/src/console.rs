//! Terminale: scrollback, riga di comando con cursore, cronologia, completamento con Tab.
//! I comandi sono quelli di `sysapps::fscmd` sul file system della scrivania. No heap.
use crate::input::{ch, Key};
use sysapps::fscmd::{self, Done};
use sysapps::vfs::{Id, Vfs, ROOT};

/// Colonne di una riga memorizzata (le più lunghe vanno a capo).
pub const CW: usize = 64;
/// Righe di scrollback.
pub const SB: usize = 48;
/// Comandi in cronologia.
pub const HIST: usize = 16;
/// Righe di scorrimento con PagSu/PagGiù quando la finestra non dice quante ne mostra.
pub const PAGE: usize = 8;

#[derive(Clone, Copy)]
pub struct Console {
    lines: [[u8; CW]; SB],
    lens: [u8; SB],
    /// Indice della riga più vecchia nell'anello e numero di righe.
    head: usize,
    n: usize,
    input: [u8; CW],
    ilen: usize,
    /// Cursore nella riga di comando (0..=ilen).
    pub cur: usize,
    hist: [[u8; CW]; HIST],
    hlens: [u8; HIST],
    hn: usize,
    /// Voce di cronologia mostrata (None = riga nuova).
    hpos: Option<usize>,
    /// Righe di scorrimento verso l'alto rispetto al fondo.
    pub scroll: usize,
    /// Cartella corrente nel file system.
    pub cwd: Id,
}

impl Default for Console {
    fn default() -> Self {
        Self::new()
    }
}

impl Console {
    pub const fn new() -> Console {
        Console {
            lines: [[0; CW]; SB],
            lens: [0; SB],
            head: 0,
            n: 0,
            input: [0; CW],
            ilen: 0,
            cur: 0,
            hist: [[0; CW]; HIST],
            hlens: [0; HIST],
            hn: 0,
            hpos: None,
            scroll: 0,
            cwd: ROOT,
        }
    }

    /// Righe nello scrollback.
    pub fn len(&self) -> usize {
        self.n
    }

    pub fn is_empty(&self) -> bool {
        self.n == 0
    }

    /// Riga `k` dello scrollback, dalla più vecchia (0).
    pub fn line(&self, k: usize) -> &str {
        if k >= self.n {
            return "";
        }
        let i = (self.head + k) % SB;
        core::str::from_utf8(&self.lines[i][..self.lens[i] as usize]).unwrap_or("")
    }

    /// Riga di comando in corso.
    pub fn input(&self) -> &str {
        core::str::from_utf8(&self.input[..self.ilen]).unwrap_or("")
    }

    /// Comando `k` della cronologia (0 = il più vecchio).
    pub fn history(&self, k: usize) -> &str {
        if k >= self.hn {
            return "";
        }
        core::str::from_utf8(&self.hist[k][..self.hlens[k] as usize]).unwrap_or("")
    }

    pub fn history_len(&self) -> usize {
        self.hn
    }

    /// Aggiunge testo allo scrollback, andando a capo entro `CW` byte (sull'ultimo spazio se c'è).
    /// Solo ASCII stampabile. Il disegno manda poi a capo alla larghezza della finestra.
    pub fn print(&mut self, s: &str) {
        let b = s.as_bytes();
        if b.is_empty() {
            self.push_raw(&[]);
        }
        let mut rest = b;
        while !rest.is_empty() {
            // Al massimo CW byte, spezzando sull'ultimo spazio se la riga continua.
            let mut n = rest.len().min(CW);
            if n < rest.len() {
                if let Some(sp) = rest[..n].iter().rposition(|&c| c == b' ').filter(|&sp| sp > 0) {
                    n = sp + 1;
                }
            }
            self.push_raw(&rest[..n]);
            rest = &rest[n..];
        }
    }

    fn push_raw(&mut self, s: &[u8]) {
        let i = if self.n == SB {
            let i = self.head;
            self.head = (self.head + 1) % SB;
            i
        } else {
            self.n += 1;
            (self.head + self.n - 1) % SB
        };
        let mut k = 0;
        for &c in s {
            self.lines[i][k] = if (b' '..=b'~').contains(&c) { c } else { b'?' };
            k += 1;
        }
        self.lens[i] = k as u8;
        self.scroll = 0;
    }

    pub fn clear(&mut self) {
        self.head = 0;
        self.n = 0;
        self.scroll = 0;
    }

    /// Prompt: nome della cartella corrente e `> ` (la radice è `/`).
    pub fn prompt<'b, const N: usize>(&self, fs: &Vfs<N>, buf: &'b mut [u8; 24]) -> &'b str {
        let name = if self.cwd == ROOT { "/" } else { fs.name(self.cwd) };
        let n = name.len().min(buf.len() - 2);
        buf[..n].copy_from_slice(&name.as_bytes()[..n]);
        buf[n..n + 2].copy_from_slice(b"> ");
        core::str::from_utf8(&buf[..n + 2]).unwrap_or("> ")
    }

    fn set_input(&mut self, s: &[u8]) {
        let n = s.len().min(CW);
        self.input[..n].copy_from_slice(&s[..n]);
        self.ilen = n;
        self.cur = n;
    }

    fn insert(&mut self, c: u8) {
        if self.ilen == CW {
            return;
        }
        self.input.copy_within(self.cur..self.ilen, self.cur + 1);
        self.input[self.cur] = c;
        self.ilen += 1;
        self.cur += 1;
    }

    /// Tasto di navigazione: cursore, cronologia, scorrimento. `rows` = righe visibili.
    pub fn key(&mut self, k: Key, rows: usize) {
        let page = if rows > 1 { rows - 1 } else { PAGE };
        match k {
            Key::Left => self.cur = self.cur.saturating_sub(1),
            Key::Right => self.cur = (self.cur + 1).min(self.ilen),
            Key::Home => self.cur = 0,
            Key::End => self.cur = self.ilen,
            Key::Up if self.hn > 0 => {
                let p = match self.hpos {
                    None => self.hn - 1,
                    Some(p) => p.saturating_sub(1),
                };
                self.hpos = Some(p);
                let (h, l) = (self.hist[p], self.hlens[p] as usize);
                self.set_input(&h[..l]);
            }
            Key::Down => match self.hpos {
                Some(p) if p + 1 < self.hn => {
                    self.hpos = Some(p + 1);
                    let (h, l) = (self.hist[p + 1], self.hlens[p + 1] as usize);
                    self.set_input(&h[..l]);
                }
                Some(_) => {
                    self.hpos = None;
                    self.set_input(&[]);
                }
                None => {}
            },
            Key::PgUp => self.scroll = (self.scroll + page).min(self.n),
            Key::PgDn => self.scroll = self.scroll.saturating_sub(page),
            _ => {}
        }
    }

    /// Carattere: stampabile, Backspace, Canc, Invio, Tab, Ctrl+C (annulla), Ctrl+L (pulisci),
    /// Ctrl+U (cancella la riga).
    pub fn text<const N: usize>(&mut self, c: u8, fs: &mut Vfs<N>) {
        match c {
            ch::BS if self.cur > 0 => {
                self.input.copy_within(self.cur..self.ilen, self.cur - 1);
                self.ilen -= 1;
                self.cur -= 1;
            }
            ch::DEL if self.cur < self.ilen => {
                self.input.copy_within(self.cur + 1..self.ilen, self.cur);
                self.ilen -= 1;
            }
            ch::CR => self.enter(fs),
            ch::TAB => self.complete(fs),
            0x03 => {
                let mut row = [0u8; CW];
                let n = self.ilen.min(CW - 2);
                row[..n].copy_from_slice(&self.input[..n]);
                row[n..n + 2].copy_from_slice(b"^C");
                self.echo(fs, &row[..n + 2]);
                self.set_input(&[]);
                self.hpos = None;
            }
            0x0C => self.clear(),
            0x15 => self.set_input(&[]),
            b' '..=b'~' => {
                self.insert(c);
                self.scroll = 0;
            }
            _ => {}
        }
    }

    /// Scrive nello scrollback il prompt seguito da `s`.
    fn echo<const N: usize>(&mut self, fs: &Vfs<N>, s: &[u8]) {
        let mut pb = [0u8; 24];
        let p = self.prompt(fs, &mut pb);
        let mut row = [0u8; CW * 2];
        let pl = p.len();
        row[..pl].copy_from_slice(p.as_bytes());
        let n = s.len().min(row.len() - pl);
        row[pl..pl + n].copy_from_slice(&s[..n]);
        self.print(core::str::from_utf8(&row[..pl + n]).unwrap_or(""));
    }

    /// Invio: eco del comando, cronologia, esecuzione, uscita nello scrollback.
    pub fn enter<const N: usize>(&mut self, fs: &mut Vfs<N>) {
        let mut cmd = [0u8; CW];
        let n = self.ilen;
        cmd[..n].copy_from_slice(&self.input[..n]);
        self.echo(fs, &cmd[..n]);
        self.set_input(&[]);
        self.hpos = None;
        let text = core::str::from_utf8(&cmd[..n]).unwrap_or("").trim();
        if text.is_empty() {
            return;
        }
        if self.hn == 0 || self.history(self.hn - 1) != text {
            if self.hn == HIST {
                self.hist.copy_within(1..HIST, 0);
                self.hlens.copy_within(1..HIST, 0);
                self.hn -= 1;
            }
            self.hist[self.hn][..text.len()].copy_from_slice(text.as_bytes());
            self.hlens[self.hn] = text.len() as u8;
            self.hn += 1;
        }
        let mut cwd = self.cwd;
        let mut lines = [[0u8; CW]; 24];
        let mut lens = [0usize; 24];
        let mut k = 0;
        let r = fscmd::exec(text, fs, &mut cwd, &mut |s: &str| {
            // L'uscita si raccoglie a parte: durante `exec` `fs` è in prestito mutabile.
            if k < lines.len() {
                let m = s.len().min(CW);
                lines[k][..m].copy_from_slice(&s.as_bytes()[..m]);
                lens[k] = m;
                k += 1;
            }
        });
        self.cwd = cwd;
        for i in 0..k {
            self.print(core::str::from_utf8(&lines[i][..lens[i]]).unwrap_or(""));
        }
        match r {
            Ok(Done::Ok) => {}
            Ok(Done::Clear) => self.clear(),
            Ok(Done::History) => {
                for i in 0..self.hn {
                    let mut row = [0u8; CW + 4];
                    let d = (i + 1) as u8;
                    row[0] = if d >= 10 { b'0' + d / 10 } else { b' ' };
                    row[1] = b'0' + d % 10;
                    row[2] = b' ';
                    let h = self.hlens[i] as usize;
                    row[3..3 + h].copy_from_slice(&self.hist[i][..h]);
                    self.print(core::str::from_utf8(&row[..3 + h]).unwrap_or(""));
                }
            }
            Err(msg) => self.print(msg),
        }
    }

    /// Tab: completa comando o percorso; con più candidati li elenca sotto il prompt.
    pub fn complete<const N: usize>(&mut self, fs: &Vfs<N>) {
        // Si completa la parola prima del cursore; il resto della riga resta dopo.
        let before = core::str::from_utf8(&self.input[..self.cur]).unwrap_or("");
        let mut cands = [[0u8; 20]; 12];
        let mut clens = [0usize; 12];
        let mut k = 0;
        let c = fscmd::complete(before, fs, self.cwd, &mut |s: &str| {
            if k < cands.len() {
                let m = s.len().min(20);
                cands[k][..m].copy_from_slice(&s.as_bytes()[..m]);
                clens[k] = m;
                k += 1;
            }
        });
        for &b in c.text().as_bytes() {
            self.insert(b);
        }
        if c.count > 1 && c.len == 0 {
            // Elenco su una riga (come le shell): eco della riga, poi i candidati.
            let mut cur = [0u8; CW];
            let n = self.ilen;
            cur[..n].copy_from_slice(&self.input[..n]);
            self.echo(fs, &cur[..n]);
            let mut row = [0u8; CW];
            let mut m = 0;
            for i in 0..k {
                if m + clens[i] + 1 > CW {
                    self.print(core::str::from_utf8(&row[..m]).unwrap_or(""));
                    m = 0;
                }
                row[m..m + clens[i]].copy_from_slice(&cands[i][..clens[i]]);
                m += clens[i];
                row[m] = b' ';
                m += 1;
            }
            if m > 0 {
                self.print(core::str::from_utf8(&row[..m - 1]).unwrap_or(""));
            }
        }
    }
}
