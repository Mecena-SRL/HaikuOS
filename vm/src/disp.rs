//! L'hardware finto: due 8259, l'8254, una seriale 16550 e il CMOS. Tutto a porte: nessuna istruzione
//! da decodificare.
const PIT_HZ: u64 = 1_193_182;

#[derive(Clone, Copy)]
struct Chip {
    irr: u8,
    isr: u8,
    imr: u8,
    base: u8,
    /// Quanti byte di avvio (ICW) mancano.
    icw: u8,
    leggi_isr: bool,
}

impl Chip {
    const fn new(base: u8) -> Self {
        Self { irr: 0, isr: 0, imr: 0xFF, base, icw: 0, leggi_isr: false }
    }

    /// La richiesta più urgente non coperta da una in servizio.
    fn pronta(&self) -> Option<u8> {
        let n = (self.irr & !self.imr).trailing_zeros() as u8;
        (n < 8 && n < self.isr.trailing_zeros() as u8).then_some(n)
    }

    fn scrivi(&mut self, dati: bool, v: u8) {
        if !dati {
            if v & 0x10 != 0 {
                *self = Self { icw: 3, imr: 0, ..Self::new(self.base) };
            } else if v & 0x18 == 0x08 {
                if v & 2 != 0 {
                    self.leggi_isr = v & 1 != 0;
                }
            } else if v & 0x20 != 0 {
                // Fine del servizio: di una precisa o della più urgente.
                self.isr &= if v & 0x40 != 0 { !(1 << (v & 7)) } else { self.isr.wrapping_sub(1) };
            }
        } else if self.icw > 0 {
            if self.icw == 3 {
                self.base = v & 0xF8;
            }
            self.icw -= 1;
        } else {
            self.imr = v;
        }
    }

    fn leggi(&self, dati: bool) -> u8 {
        if dati { self.imr } else if self.leggi_isr { self.isr } else { self.irr }
    }
}

pub struct Pic {
    a: Chip,
    b: Chip,
}

impl Pic {
    pub fn alza(&mut self, irq: u8) {
        if irq < 8 { self.a.irr |= 1 << irq } else { self.b.irr |= 1 << (irq - 8) }
    }

    fn cascata(&mut self) {
        self.a.irr = self.a.irr & !4 | if self.b.pronta().is_some() { 4 } else { 0 };
    }

    pub fn pronta(&mut self) -> Option<u8> {
        self.cascata();
        self.a.pronta()
    }

    /// Consegna la richiesta pronta: torna il vettore.
    pub fn prendi(&mut self) -> u8 {
        let n = self.pronta().unwrap_or(7);
        self.a.irr &= !(1 << n);
        self.a.isr |= 1 << n;
        if n != 2 {
            return self.a.base + n;
        }
        let m = self.b.pronta().unwrap_or(7);
        self.b.irr &= !(1 << m);
        self.b.isr |= 1 << m;
        self.b.base + m
    }
}

#[derive(Clone, Copy)]
struct Contatore {
    carico: u32,
    da: u64,
    modo: u8,
    accesso: u8,
    alto: bool,
    basso: u8,
    fermo: Option<u16>,
    /// Prossimo scatto del contatore 0 (µs); 0 = nessuno.
    scatto: u64,
}

impl Contatore {
    const fn new() -> Self {
        Self { carico: 0x10000, da: 0, modo: 0, accesso: 3, alto: false, basso: 0, fermo: None, scatto: 0 }
    }

    fn passati(&self, ora: u64) -> u64 {
        ora.saturating_sub(self.da) * PIT_HZ / 1_000_000
    }

    fn valore(&self, ora: u64) -> u16 {
        let p = self.passati(ora);
        let c = u64::from(self.carico);
        if self.modo & 2 != 0 { (c - p % c) as u16 } else { c.wrapping_sub(p) as u16 }
    }

    fn periodo_us(&self) -> u64 {
        (u64::from(self.carico) * 1_000_000 / PIT_HZ).max(100)
    }

    fn scrivi(&mut self, v: u8, ora: u64) {
        let n = match self.accesso {
            1 => u32::from(v),
            2 => u32::from(v) << 8,
            _ if !self.alto => {
                (self.basso, self.alto) = (v, true);
                return;
            }
            _ => u32::from(self.basso) | u32::from(v) << 8,
        };
        self.alto = false;
        self.carico = if n == 0 { 0x10000 } else { n };
        self.da = ora;
        self.scatto = ora + self.periodo_us();
    }

    fn leggi(&mut self, ora: u64) -> u8 {
        let v = self.fermo.unwrap_or_else(|| self.valore(ora));
        let alto = self.accesso == 2 || self.accesso == 3 && self.alto;
        if self.accesso == 3 {
            self.alto = !self.alto;
        }
        if self.accesso != 3 || !self.alto {
            self.fermo = None;
        }
        if alto { (v >> 8) as u8 } else { v as u8 }
    }
}

struct Seriale {
    ier: u8,
    lcr: u8,
    mcr: u8,
    scratch: u8,
    dll: [u8; 2],
    /// Il registro di trasmissione si è svuotato e l'ospite non l'ha ancora saputo.
    vuota: bool,
    dentro: [u8; 64],
    da: usize,
    n: usize,
}

/// Segna in coda i byte che vengono dal mouse (porta ausiliaria).
const AUX: u16 = 0x100;

/// Il controllore 8042 con tastiera e mouse PS/2. Traduce già in insieme 1: i codici entrano come sono.
struct Tastiera {
    coda: [u16; 64],
    da: usize,
    n: usize,
    ctr: u8,
    /// Comando del controllore o della tastiera che aspetta il suo dato.
    attesa: u8,
    /// Il mouse manda i suoi spostamenti (comando 0xF4).
    topo: bool,
}

impl Tastiera {
    fn metti(&mut self, b: u8) {
        self.metti_16(u16::from(b));
    }

    fn aux(&mut self, b: &[u8]) {
        b.iter().for_each(|&b| self.metti_16(AUX | u16::from(b)));
    }

    fn metti_16(&mut self, b: u16) {
        if self.n < self.coda.len() {
            self.coda[(self.da + self.n) % self.coda.len()] = b;
            self.n += 1;
        }
    }

    /// Un comando al mouse (o il suo dato: risponde «ricevuto» a tutto).
    fn al_topo(&mut self, v: u8) {
        self.aux(&[0xFA]);
        match v {
            0xFF => {
                self.topo = false;
                self.aux(&[0xAA, 0]);
            }
            0xF2 => self.aux(&[0]),
            0xE9 => self.aux(&[0, 2, 100]),
            0xEB => self.aux(&[8, 0, 0]),
            0xF4 => self.topo = true,
            0xF5 | 0xF6 => self.topo = false,
            _ => {}
        }
    }

    fn comando(&mut self, v: u8) {
        match v {
            0x20 => self.metti(self.ctr),
            0xAA => self.metti(0x55),
            0xAB | 0xA9 => self.metti(0),
            0xA7 => self.ctr |= 0x20,
            0xA8 => self.ctr &= !0x20,
            0xAD => self.ctr |= 0x10,
            0xAE => self.ctr &= !0x10,
            0x60 | 0xD1 | 0xD2 | 0xD3 | 0xD4 => self.attesa = v,
            _ => {}
        }
    }

    fn dato(&mut self, v: u8) {
        match core::mem::take(&mut self.attesa) {
            0x60 => self.ctr = v,
            0xD1 => {}
            // Il giro di prova della porta ausiliaria: il byte torna come dal mouse.
            0xD3 => self.aux(&[v]),
            0xD4 => self.al_topo(v),
            0xD2 => self.metti(v),
            // Il dato di un comando della tastiera.
            0xED | 0xF0 | 0xF3 => self.metti(0xFA),
            _ => {
                self.metti(0xFA);
                match v {
                    0xFF => self.metti(0xAA),
                    0xF2 => [0xAB, 0x41].into_iter().for_each(|b| self.metti(b)),
                    0xED | 0xF0 | 0xF3 => self.attesa = v,
                    _ => {}
                }
            }
        }
    }
}

pub struct Dispositivi {
    t: Tastiera,
    pub pic: Pic,
    pit: [Contatore; 3],
    /// Porta 0x61: cancello del contatore 2 e altoparlante.
    p61: u8,
    s: Seriale,
    cmos: u8,
}

impl Dispositivi {
    pub const fn new() -> Self {
        Self {
            t: Tastiera { coda: [0; 64], da: 0, n: 0, ctr: 0x65, attesa: 0, topo: false },
            pic: Pic { a: Chip::new(8), b: Chip::new(0x70) },
            pit: [Contatore::new(); 3],
            p61: 0,
            s: Seriale { ier: 0, lcr: 0, mcr: 0, scratch: 0, dll: [1, 0], vuota: true, dentro: [0; 64], da: 0, n: 0 },
            cmos: 0,
        }
    }

    /// Byte scritto nella seriale dell'ospite; falso se la coda è piena.
    pub fn digita(&mut self, b: u8) -> bool {
        let s = &mut self.s;
        if s.n == s.dentro.len() {
            return false;
        }
        s.dentro[(s.da + s.n) % s.dentro.len()] = b;
        s.n += 1;
        self.irq_seriale();
        true
    }

    /// Codice di un tasto premuto o lasciato (insieme 1).
    pub fn tasto(&mut self, b: u8) {
        if self.t.ctr & 0x10 == 0 {
            self.t.metti(b);
            self.irq_tastiera();
        }
    }

    /// Spostamento (y in giù) e pulsanti del mouse: sinistro 1, destro 2, centrale 4.
    pub fn topo(&mut self, pulsanti: u8, dx: i8, dy: i8) {
        let t = &mut self.t;
        if t.topo && t.ctr & 0x20 == 0 && t.n + 3 <= t.coda.len() {
            let (x, y) = (i16::from(dx), -i16::from(dy));
            t.aux(&[8 | pulsanti & 7 | u8::from(x < 0) << 4 | u8::from(y < 0) << 5, x as u8, y as u8]);
            self.irq_tastiera();
        }
    }

    fn irq_tastiera(&mut self) {
        let t = &self.t;
        if t.n > 0 {
            let (bit, irq) = if t.coda[t.da] & AUX != 0 { (2, 12) } else { (1, 1) };
            if t.ctr & bit != 0 {
                self.pic.alza(irq);
            }
        }
    }

    fn irq_seriale(&mut self) {
        if self.s.ier & 1 != 0 && self.s.n > 0 || self.s.ier & 2 != 0 && self.s.vuota {
            self.pic.alza(4);
        }
    }

    /// Scatti dell'orologio dovuti fino a `ora`.
    pub fn tempo(&mut self, ora: u64) {
        let c = &mut self.pit[0];
        if c.scatto != 0 && ora >= c.scatto {
            // Scatti persi: se ne consegna uno solo.
            c.scatto = if c.modo & 2 != 0 { (c.scatto + c.periodo_us()).max(ora) } else { 0 };
            self.pic.alza(0);
        }
    }

    pub fn leggi(&mut self, porta: u16, ora: u64) -> u32 {
        u32::from(match porta {
            0x20 | 0x21 => self.pic.a.leggi(porta & 1 != 0),
            0xA0 | 0xA1 => self.pic.b.leggi(porta & 1 != 0),
            0x40..=0x42 => self.pit[usize::from(porta - 0x40)].leggi(ora),
            0x60 => {
                let t = &mut self.t;
                let b = t.coda[t.da];
                if t.n > 0 {
                    (t.da, t.n) = ((t.da + 1) % t.coda.len(), t.n - 1);
                }
                self.irq_tastiera();
                b as u8
            }
            0x64 => {
                let t = &self.t;
                let pieno = t.n > 0;
                0x14 | u8::from(pieno) | u8::from(pieno && t.coda[t.da] & AUX != 0) << 5
            }
            0x61 => {
                let c = &self.pit[2];
                let fuori = self.p61 & 1 != 0 && c.passati(ora) >= u64::from(c.carico);
                self.p61 & 3 | u8::from(fuori) << 5 | ((ora / 15) as u8 & 1) << 4
            }
            0x71 => match self.cmos {
                0x0A => 0x26,
                0x0B => 0x06,
                0x0D => 0x80,
                _ => 0,
            },
            0x3F8..=0x3FF => {
                let dlab = self.s.lcr & 0x80 != 0;
                match porta - 0x3F8 {
                    0 if dlab => self.s.dll[0],
                    1 if dlab => self.s.dll[1],
                    0 => {
                        let s = &mut self.s;
                        let b = if s.n > 0 { s.dentro[s.da] } else { 0 };
                        if s.n > 0 {
                            (s.da, s.n) = ((s.da + 1) % s.dentro.len(), s.n - 1);
                        }
                        self.irq_seriale();
                        b
                    }
                    1 => self.s.ier,
                    2 if self.s.ier & 1 != 0 && self.s.n > 0 => 0xC4,
                    2 if self.s.ier & 2 != 0 && self.s.vuota => {
                        self.s.vuota = false;
                        0xC2
                    }
                    2 => 0xC1,
                    3 => self.s.lcr,
                    4 => self.s.mcr,
                    5 => 0x60 | u8::from(self.s.n > 0),
                    6 => 0xB0,
                    _ => self.s.scratch,
                }
            }
            // Nessun altro c'è: il bus libero legge tutti uno.
            _ => return u32::MAX,
        })
    }

    /// Torna il byte uscito dalla seriale, se è uscito.
    pub fn scrivi(&mut self, porta: u16, v: u32, ora: u64) -> Option<u8> {
        let v = v as u8;
        match porta {
            0x20 | 0x21 => self.pic.a.scrivi(porta & 1 != 0, v),
            0xA0 | 0xA1 => self.pic.b.scrivi(porta & 1 != 0, v),
            0x40..=0x42 => self.pit[usize::from(porta - 0x40)].scrivi(v, ora),
            0x43 if v >> 6 < 3 => {
                let c = &mut self.pit[usize::from(v >> 6)];
                if v & 0x30 == 0 {
                    c.fermo = Some(c.valore(ora));
                } else {
                    (c.accesso, c.modo, c.alto, c.scatto) = (v >> 4 & 3, v >> 1 & 7, false, 0);
                }
            }
            0x61 => {
                if v & 1 != 0 && self.p61 & 1 == 0 {
                    self.pit[2].da = ora;
                }
                self.p61 = v;
            }
            0x60 => {
                self.t.dato(v);
                self.irq_tastiera();
            }
            0x64 => {
                self.t.comando(v);
                self.irq_tastiera();
            }
            0x70 => self.cmos = v & 0x7F,
            0x3F8..=0x3FF => {
                let dlab = self.s.lcr & 0x80 != 0;
                match porta - 0x3F8 {
                    0 if dlab => self.s.dll[0] = v,
                    1 if dlab => self.s.dll[1] = v,
                    0 => {
                        // In anello (`mcr` bit 4) il byte torna indietro: è la prova della porta.
                        if self.s.mcr & 0x10 != 0 {
                            self.digita(v);
                            return None;
                        }
                        self.s.vuota = true;
                        self.irq_seriale();
                        return Some(v);
                    }
                    1 => {
                        if v & 2 != 0 && self.s.ier & 2 == 0 {
                            self.s.vuota = true;
                        }
                        self.s.ier = v & 15;
                        self.irq_seriale();
                    }
                    3 => self.s.lcr = v,
                    4 => self.s.mcr = v,
                    7 => self.s.scratch = v,
                    _ => {}
                }
            }
            _ => {}
        }
        None
    }
}

impl Default for Dispositivi {
    fn default() -> Self {
        Self::new()
    }
}
