//! Terminali: quello della finestra, e quelli che un programma si apre da solo (`/dev/ptmx`, `/dev/pts/N`) per farci girare
//! dentro una shell: xterm, GNOME Console, tmux, `script`.

use crate::sys::*;
use crate::*;

/// Terminale di fabbrica: a righe, con l'eco, Ctrl+C attivo.
const TERMIOS: [u8; 36] = {
    let mut t = [0; 36];
    let v = [0, 0x45, 0, 0, 5, 0, 0, 0, 0xBF, 0, 0, 0, 0x3B, 0x8A, 0, 0, 0, 3, 28, 127, 21, 4, 0, 1, 0, 17, 19, 26, 0, 18, 15, 23, 22];
    let mut i = 0;
    while i < v.len() {
        t[i] = v[i];
        i += 1;
    }
    t
};

pub struct Term {
    /// Colonne e righe. `None`: un terminale non c'è, l'uscita va in un file o in una pipe.
    pub tty: Option<(u16, u16)>,
    /// `struct termios`: come il programma lo vuole.
    pub(crate) termios: [u8; 36],
    /// Il gruppo in primo piano, che riceve Ctrl+C, e chi ha aperto la sessione.
    pub(crate) fg: i32,
    pub(crate) lead: i32,
    /// Scritto dai programmi e non ancora letto da chi mostra.
    pub out: Vec<u8>,
    /// Scritto dalla persona e pronto da leggere; `eof` = Ctrl+D.
    pub input: VecDeque<u8>,
    pub eof: bool,
    /// Riga ancora da finire; `push`: Ctrl+D l'ha consegnata senza a capo.
    line: Vec<u8>,
    push: bool,
}

/// Un terminale aperto da un programma. Chi lo mostra ha in mano il capo 0, chi ci scrive dentro il capo 1.
pub(crate) struct Pty {
    pub n: usize,
    pub term: RefCell<Term>,
    pub ends: RefCell<[alloc::rc::Weak<()>; 2]>,
    /// Il capo 1 è già stato aperto una volta. A pacchetti: ogni lettura comincia con un byte 0 (`TIOCPKT`).
    used: Cell<bool>,
    packets: Cell<bool>,
}

impl Term {
    pub fn new(tty: Option<(u16, u16)>, lead: i32) -> Term {
        Term { tty, termios: TERMIOS, fg: lead, lead, out: Vec::new(), input: VecDeque::new(), eof: false, line: Vec::new(), push: false }
    }

    /// Quello che arriva dai tasti, trattato come fa Linux: riga da correggere, eco, Ctrl+D; tasto per tasto se il programma vuole
    /// così (editor, `less`). Dà i segnali da mandare a chi è in primo piano (Ctrl+C).
    pub fn type_in(&mut self, b: &[u8]) -> Vec<u64> {
        let mut sig = Vec::new();
        for &c in b {
            let (input, local, key) = (self.termios[1], self.termios[12], |i: usize| self.termios[17 + i] == c && c != 0);
            let c = if c == 13 && input & 1 != 0 { 10 } else { c };
            let echo = local & 8 != 0 && self.tty.is_some();
            if local & 1 != 0 && (key(0) || key(1)) {
                self.line.clear();
                if echo {
                    self.out.extend([b'^', c + 64]);
                }
                sig.push(if key(0) { 2 } else { 3 });
            } else if local & 1 != 0 && key(10) {
                // Ctrl+Z: qui non si sospende niente.
            } else if local & 2 == 0 {
                self.input.push_back(c);
                if echo {
                    self.out.push(c);
                }
            } else if key(2) || c == 8 || key(3) || key(14) {
                // Un carattere, tutta la riga (Ctrl+U) o una parola (Ctrl+W).
                let (all, word) = (key(3), key(14));
                let mut seen = false;
                while let Some(&l) = self.line.last() {
                    if word && seen && l == b' ' {
                        break;
                    }
                    seen |= l != b' ';
                    self.line.pop();
                    if l & 0xC0 != 0x80 {
                        if echo {
                            self.out.extend(b"\x08 \x08");
                        }
                        if !all && !word {
                            break;
                        }
                    }
                }
            } else if key(4) {
                self.eof |= self.line.is_empty();
                self.input.extend(self.line.drain(..));
                // Ctrl+D dopo del testo: lo consegna senza a capo.
                self.push = true;
            } else {
                self.line.push(c);
                if echo {
                    self.out.extend((c == 10).then_some(13).into_iter().chain([c]));
                }
                if c == 10 {
                    self.input.extend(self.line.drain(..));
                }
            }
        }
        sig
    }

    fn lines(&self) -> bool {
        self.tty.is_some() && self.termios[12] & 2 != 0
    }

    pub(crate) fn typed(&self) -> bool {
        self.eof || if self.lines() { self.input.contains(&b'\n') || self.push && !self.input.is_empty() } else { !self.input.is_empty() }
    }

    /// Al massimo `n` byte; niente se bisogna aspettare.
    pub(crate) fn read(&mut self, n: usize) -> Option<Vec<u8>> {
        if !self.typed() {
            // VMIN 0: chi guarda senza aspettare.
            return (!self.lines() && self.tty.is_some() && self.termios[23] == 0).then(Vec::new);
        }
        let line = self.input.iter().position(|&c| c == b'\n').filter(|_| self.lines()).map_or(self.input.len(), |i| i + 1);
        if self.input.is_empty() && self.tty.is_some() {
            self.eof = false;
        }
        let v = self.input.drain(..line.min(n)).collect();
        self.push &= !self.input.is_empty();
        Some(v)
    }

    pub(crate) fn write(&mut self, b: &[u8]) {
        // `OPOST` e `ONLCR`: sul terminale l'a capo torna anche a inizio riga.
        if self.tty.is_some() && self.termios[4] & 5 == 5 {
            b.iter().for_each(|&c| if c == 10 { self.out.extend([13, 10]) } else { self.out.push(c) });
        } else {
            self.out.extend(b);
        }
    }

    /// Le domande e gli ordini uguali per tutti i terminali: `b` è quello che il programma dà, il risultato quello che riceve.
    fn ask(&mut self, req: u32, b: [u8; 36]) -> Result<Vec<u8>, i64> {
        let (cols, rows) = self.tty.unwrap_or_default();
        let n = |i: usize| u16::from_le_bytes([b[i], b[i + 1]]);
        Ok(match req {
            0x5401 => self.termios.to_vec(),
            // `termios2`: come sopra più le velocità.
            0x802C_542A => [&self.termios[..], &pack(&[(38400, 4), (38400, 4)])].concat(),
            0x5402..=0x5404 | 0x402C_542B..=0x402C_542D => {
                self.termios = b;
                // Fine della modalità a righe: quello già scritto si legge subito.
                if !self.lines() {
                    self.input.extend(self.line.drain(..));
                }
                Vec::new()
            }
            0x5413 => pack(&[(rows as u64, 2), (cols as u64, 2), (0, 4)]),
            0x5414 => {
                self.tty = Some((n(2), n(0)));
                Vec::new()
            }
            0x540F => self.fg.to_le_bytes().to_vec(),
            0x5410 => {
                self.fg = n(0) as i32 | (n(2) as i32) << 16;
                Vec::new()
            }
            0x5429 => self.lead.to_le_bytes().to_vec(),
            0x541B => (self.input.len() as u32).to_le_bytes().to_vec(),
            0x540B | 0x540E | 0x5409 | 0x5422 => Vec::new(),
            _ => return Err(EINVAL),
        })
    }
}

impl Pty {
    fn there(&self, end: usize) -> bool {
        self.ends.borrow()[end].strong_count() > 0
    }

    pub fn read(&self, show: bool, n: usize) -> Result<Option<Vec<u8>>, i64> {
        let mut t = self.term.borrow_mut();
        if !show {
            return Ok(if self.there(0) { t.read(n) } else { Some(Vec::new()) });
        }
        if t.out.is_empty() {
            return if self.used.get() && !self.there(1) { Err(EIO) } else { Ok(None) };
        }
        let head = self.packets.get() as usize;
        let k = t.out.len().min(n.saturating_sub(head));
        Ok(Some(core::iter::repeat_n(0, head).chain(t.out.drain(..k)).collect()))
    }

    /// Vero se è entrato.
    pub fn write(&self, b: &[u8]) -> Result<bool, i64> {
        let mut t = self.term.borrow_mut();
        if !self.there(0) {
            return Err(EIO);
        }
        let ok = t.out.len() < 65536;
        if ok {
            t.write(b);
        }
        Ok(ok)
    }

    pub fn ready(&self, show: bool) -> u64 {
        let t = self.term.borrow();
        if show {
            return 4 | !t.out.is_empty() as u64 | if self.used.get() && !self.there(1) { 17 } else { 0 };
        }
        t.typed() as u64 | if t.out.len() < 65536 { 4 } else { 0 } | if self.there(0) { 0 } else { 25 }
    }
}

impl Session {
    /// `/dev/ptmx` ne fa uno nuovo, `/dev/pts/N` apre l'altro capo.
    pub(crate) fn pty(&mut self, name: &str) -> Option<Obj> {
        if matches!(name, "ptmx" | "pts/ptmx") {
            let (n, end) = (self.ptys.iter().position(|p| p.strong_count() == 0).unwrap_or(self.ptys.len()), Rc::new(()));
            let p = Rc::new(Pty { n, term: RefCell::new(Term::new(Some((80, 24)), 0)), ends: RefCell::new([Rc::downgrade(&end), Default::default()]), used: Cell::new(false), packets: Cell::new(false) });
            if n == self.ptys.len() { self.ptys.push(Rc::downgrade(&p)) } else { self.ptys[n] = Rc::downgrade(&p) }
            return Some(Obj::Pty(p, end, true));
        }
        let p = self.ptys.get(name.strip_prefix("pts/")?.parse::<usize>().ok()?)?.upgrade()?;
        let end = p.ends.borrow()[1].upgrade().unwrap_or_default();
        p.ends.borrow_mut()[1] = Rc::downgrade(&end);
        Some(Obj::Pty(p, end, false))
    }

    /// Il terminale `p` diventa quello del processo, se è il primo che apre dopo `setsid`.
    pub(crate) fn take_tty(&mut self, t: usize, o: &Obj, force: bool) -> Result<(), i64> {
        let q = self.p(t)?;
        if let Obj::Pty(p, _, false) = o {
            if force || q.pid == q.group && q.own.as_ref().is_some_and(|o| o.strong_count() == 0) {
                q.own = Some(Rc::downgrade(p));
                let mut term = p.term.borrow_mut();
                (term.lead, term.fg) = (q.pid, q.group);
            }
        }
        Ok(())
    }

    /// `ioctl` di un terminale.
    pub(crate) fn tty_ctl(&mut self, t: usize, o: &Obj, req: u32, a: u64) -> Out {
        let mut b = [0; 36];
        let k = match req {
            0x5402..=0x5404 | 0x402C_542B..=0x402C_542D => 36,
            0x5414 => 8,
            0x5410 | 0x5420 => 4,
            _ => 0,
        };
        self.m(t)?.read(a, &mut b[..k])?;
        let v = match o {
            Obj::Pty(p, _, show) => match req {
                0x8004_5430 if *show => (p.n as u32).to_le_bytes().to_vec(),
                0x8004_5439 => vec![0; 4],
                0x4004_5431 => return Ok(0),
                0x5420 => {
                    p.packets.set(b[..4] != [0; 4]);
                    return Ok(0);
                }
                0x5441 if *show => {
                    let o = self.pty(&format!("pts/{}", p.n)).ok_or(EIO)?;
                    return self.open_tty(t, o, a);
                }
                0x540E => return Ok(self.take_tty(t, o, true).map(|_| 0)?),
                0x541B if *show => (p.term.borrow().out.len() as u32).to_le_bytes().to_vec(),
                _ => {
                    let old = p.term.borrow().tty;
                    let v = p.term.borrow_mut().ask(req, b)?;
                    let (now, fg) = { let t = p.term.borrow(); (t.tty, t.fg) };
                    if now != old {
                        self.front(fg, 28);
                    }
                    v
                }
            },
            // La misura della finestra la decide chi la mostra.
            _ if req == 0x5414 => return Ok(0),
            _ => self.term.ask(req, b)?,
        };
        self.m(t)?.write(a, &v)?;
        Ok(0)
    }

    pub(crate) fn open_tty(&mut self, t: usize, o: Obj, flags: u64) -> Out {
        if let Obj::Pty(p, _, show) = &o {
            if !show {
                p.used.set(true);
                if flags & 0x100 == 0 {
                    self.take_tty(t, &o, false)?;
                }
            }
        }
        self.add(t, o, flags)
    }
}
