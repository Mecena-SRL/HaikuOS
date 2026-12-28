//! Il lato «mani libere» di una cuffia finta: RFCOMM e comandi AT, scritti a parte dai nostri e severi.
use std::collections::VecDeque;

/// Com'è fatta.
#[derive(Clone)]
pub struct Voci {
    /// Chiama lei, o aspetta.
    pub calls: bool,
    /// Sa contare i pezzi (dopo il 1999), e che cosa sa fare (128: scegliere il codec, 256: la batteria).
    pub credits: bool,
    pub can: u32,
    pub codecs: &'static str,
    /// Quante volte la voce non riesce.
    pub fails: usize,
}

impl Default for Voci {
    fn default() -> Voci {
        Voci { calls: true, credits: true, can: 128 | 256 | 16, codecs: "1,2", fails: 0 }
    }
}

pub const PORT: u8 = 5;

pub struct Mani {
    pub k: Voci,
    /// Ha aperto lei la sessione.
    first: bool,
    up: bool,
    pub dlci: u8,
    open: bool,
    /// Segnali di linea: detti, e sentiti.
    ready: (bool, bool),
    size: usize,
    /// Pezzi che può mandare lei, e noi.
    credit: i32,
    given: i32,
    script: VecDeque<String>,
    waits: bool,
    line: String,
    pub said: Vec<String>,
    /// Comandi rifiutati.
    pub refused: Vec<String>,
    pub done: bool,
    pub codec: u8,
    pub call: bool,
    out: Vec<Vec<u8>>,
    /// Pezzi spediti in tutto.
    pub sent: usize,
}

/// Il controllo dei pezzi, un bit per volta.
pub fn sum(b: &[u8]) -> u8 {
    let mut c = 0xFFu8;
    for b in b {
        for i in 0..8 {
            let bit = (c ^ b >> i) & 1;
            c = c >> 1 ^ bit * 0xE0;
        }
    }
    0xFF - c
}

impl Mani {
    pub fn new(k: Voci) -> Mani {
        let mut script = vec![format!("AT+BRSF={}", k.can)];
        if k.can & 128 != 0 {
            script.push(format!("AT+BAC={}", k.codecs));
        }
        script.extend(["AT+CIND=?", "AT+CIND?", "AT+CMER=3, 0, 0, 1"].map(String::from));
        Mani {
            k, first: false, up: false, dlci: 0, open: false, ready: (false, false), size: 127, credit: 0, given: 0, script: script.into(), waits: false, line: String::new(),
            said: Vec::new(), refused: Vec::new(), done: false, codec: 0, call: false, out: Vec::new(), sent: 0,
        }
    }

    fn frame(&mut self, dlci: u8, kind: u8, command: bool, credit: Option<u8>, data: &[u8]) {
        // Chi ha aperto segna i suoi comandi e le risposte che riceve.
        let mark = if command { self.first } else { !self.first };
        let mut m = vec![dlci << 2 | (mark as u8) << 1 | 1, kind];
        if data.len() > 127 { m.extend([(data.len() << 1) as u8, (data.len() >> 7) as u8]) } else { m.push((data.len() << 1 | 1) as u8) }
        let s = sum(if kind & 0xEF == 0xEF { &m[..2] } else { &m });
        m.extend(credit);
        m.extend(data);
        m.push(s);
        self.out.push(m);
    }

    fn order(&mut self, t: u8, d: &[u8]) {
        self.frame(0, 0xEF, true, None, &[&[t, (d.len() << 1 | 1) as u8], d].concat());
    }

    /// Il canale è aperto: se tocca a lei, comincia.
    pub fn start(&mut self) -> Vec<Vec<u8>> {
        self.first = true;
        self.frame(0, 0x3F, true, None, &[]);
        std::mem::take(&mut self.out)
    }

    /// Dopo un po' ne accetta altri: due per volta, così ogni tanto aspettiamo.
    pub fn later(&mut self) -> Vec<Vec<u8>> {
        if self.open && self.k.credits && self.given == 0 {
            self.given = 2;
            self.frame(self.dlci, 0xFF, true, Some(2), &[]);
        }
        std::mem::take(&mut self.out)
    }

    pub fn type_(&mut self, s: &str) -> Vec<Vec<u8>> {
        self.script.push_back(s.into());
        self.go();
        std::mem::take(&mut self.out)
    }

    fn go(&mut self) {
        while self.open && self.ready == (true, true) && !self.waits && !self.script.is_empty() && (!self.k.credits || self.credit > 0) {
            self.waits = true;
            let s = self.script[0].clone() + "\r";
            // In due pezzi: una riga può arrivare così.
            let (a, b) = s.as_bytes().split_at(if self.credit > 1 { 4 } else { 0 });
            for x in [a, b].into_iter().filter(|x| !x.is_empty()) {
                self.credit -= 1;
                self.frame(self.dlci, 0xEF, true, None, x);
            }
        }
    }

    fn opened(&mut self) {
        self.open = true;
        self.ready = (false, false);
        self.order(0xE3, &[self.dlci << 2 | 3, 0x8D]);
    }

    pub fn hear(&mut self, m: &[u8]) -> Vec<Vec<u8>> {
        assert_eq!(m[0] & 1, 1);
        let (dlci, mark, kind) = (m[0] >> 2, m[0] & 2 != 0, m[1]);
        let (n, head) = if m[2] & 1 == 1 { (m[2] as usize >> 1, 3) } else { (m[2] as usize >> 1 | (m[3] as usize) << 7, 4) };
        let has = (kind == 0xFF) as usize;
        assert_eq!(m.len(), head + has + n + 1);
        assert_eq!(*m.last().unwrap(), sum(if kind & 0xEF == 0xEF { &m[..2] } else { &m[..head] }), "controllo");
        let answer = matches!(kind, 0x73 | 0x1F);
        // Il segno di chi parla: noi abbiamo aperto se non l'ha fatto lei.
        if !(kind == 0x3F && dlci == 0) {
            assert_eq!(mark, if answer { self.first } else { !self.first }, "segno {m:02x?}");
        }
        let d = &m[head + has..m.len() - 1];
        match (kind, dlci) {
            (0x3F, 0) => {
                assert!(!self.up && mark);
                self.up = true;
                self.first = false;
                self.frame(0, 0x73, false, None, &[]);
            }
            (0x73, 0) => {
                self.up = true;
                // La porta del computer, per chi apre, è pari.
                self.dlci = 1 << 1;
                if self.k.credits { self.order(0x83, &[self.dlci, 0xF0, 7, 0, 200, 0, 0, 5]) } else { self.frame(self.dlci, 0x3F, true, None, &[]) }
            }
            (0x3F, x) if x == PORT << 1 => {
                assert!(self.up && self.dlci == x, "porta senza misure");
                self.frame(x, 0x73, false, None, &[]);
                self.opened();
            }
            (0x3F, x) => self.frame(x, 0x1F, false, None, &[]),
            (0x73, x) => {
                assert_eq!(x, self.dlci);
                self.opened();
            }
            (0xEF, 0) => self.orders(d),
            (0xEF | 0xFF, x) => {
                assert!(self.open && x == self.dlci && d.len() <= self.size, "{} {x} {} {}", self.open, self.dlci, d.len());
                assert!(self.k.credits || has == 0, "crediti a chi non li conosce");
                if has == 1 {
                    self.credit += m[head] as i32;
                    assert!(self.credit <= 7);
                }
                if !d.is_empty() && self.k.credits {
                    self.given -= 1;
                    assert!(self.given >= 0, "più pezzi del permesso");
                }
                self.sent += !d.is_empty() as usize;
                self.text(d);
            }
            (0x53, x) => {
                self.frame(x, 0x73, false, None, &[]);
                self.open = false;
            }
            _ => panic!("{m:02x?}"),
        }
        self.go();
        std::mem::take(&mut self.out)
    }

    fn orders(&mut self, d: &[u8]) {
        assert_eq!(d[1] as usize >> 1, d.len() - 2);
        let v = &d[2..];
        match d[0] {
            0x83 => {
                assert_eq!((v[0], v[1], v.len()), (PORT << 1, 0xF0, 8));
                self.dlci = v[0];
                let size = v[4] as u16 | (v[5] as u16) << 8;
                if self.k.credits {
                    self.size = size.min(100) as usize;
                    (self.credit, self.given) = (v[7] as i32, 3);
                    self.order(0x81, &[v[0], 0xE0, v[2], 0, self.size as u8, 0, 0, 3]);
                } else {
                    self.size = 127;
                    self.order(0x81, &[v[0], 0, v[2], 0, 127, 0, 0, 0]);
                }
            }
            0x81 => {
                assert_eq!((v[0], v[1], v[4], v[5]), (self.dlci, 0xE0, 200, 0));
                self.size = 200;
                (self.credit, self.given) = (v[7] as i32, 5);
                self.frame(self.dlci, 0x3F, true, None, &[]);
            }
            0xE3 => {
                assert_eq!(v[0], self.dlci << 2 | 3);
                self.ready.0 = true;
                self.order(0xE1, v);
            }
            0xE1 => {
                self.ready.1 = true;
                // Anche una domanda sulla velocità, e una che nessuno conosce.
                self.order(0x93, &[self.dlci << 2 | 3]);
                self.order(0x23, &[1, 2, 3]);
                self.order(0xF3, &[9]);
            }
            0x91 => assert_eq!(v.len(), 8),
            0x21 => assert_eq!(v, [1, 2, 3]),
            0x11 => assert_eq!(v, [0xF3]),
            _ => panic!("{d:02x?}"),
        }
    }

    fn text(&mut self, d: &[u8]) {
        for &c in d {
            if c != b'\n' || !self.line.ends_with('\r') {
                self.line.push(c as char);
                continue;
            }
            let l = std::mem::take(&mut self.line);
            let l = l.trim();
            match l {
                "" => {}
                "OK" | "ERROR" => {
                    assert!(self.waits, "risposta a niente");
                    self.waits = false;
                    let c = self.script.pop_front().unwrap();
                    self.done |= c.starts_with("AT+CMER");
                    if l == "ERROR" {
                        self.refused.push(c);
                    }
                }
                _ => {
                    if let Some(c) = l.strip_prefix("+BCS: ") {
                        assert!(self.k.can & 128 != 0 && self.done);
                        self.codec = c.parse().unwrap();
                        assert!(self.k.codecs.contains(c));
                        self.script.push_back(format!("AT+BCS={c}"));
                    }
                    if let Some(c) = l.strip_prefix("+CIEV: 2,") {
                        assert!(self.done);
                        self.call = c == "1";
                    }
                    self.said.push(l.into());
                }
            }
        }
    }
}
