//! Accesso ai registri della scheda: controllore (MAC), banda base (BB, a +0x10000) e radio (RF, un
//! registro per volta attraverso la banda base), più le sequenze scritte come tabelle di `Op`.
//! I valori con maschera si danno già allineati al bit 0 della maschera.
use haiku_nicdrv::Hw;

/// Un passo di una sequenza: registro, maschera, valore (o registro e bit).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    W8(u32, u8),
    W16(u32, u16),
    W32(u32, u32),
    S8(u32, u8),
    C8(u32, u8),
    S32(u32, u32),
    C32(u32, u32),
    M8(u32, u8, u8),
    M16(u32, u16, u16),
    M32(u32, u32, u32),
    /// Registro, bit da togliere, bit da mettere.
    R32(u32, u32, u32),
    /// Registro del quarzo: maschera, valore.
    X(u8, u8, u8),
    /// Registro, maschera, valore atteso, tempo massimo in microsecondi.
    Until(u32, u32, u32, u32),
    /// Banda base, con maschera.
    P(u32, u32, u32),
    /// Banda base, parola intera.
    Pw(u32, u32),
    /// Radio del percorso A e del percorso B.
    A(u32, u32, u32),
    B(u32, u32, u32),
    /// Attesa in microsecondi.
    Us(u32),
}

const BB: u32 = 0x10000;
/// Tutti i 20 bit di un registro della radio.
pub const RF: u32 = 0xfffff;
pub const ALL: u32 = u32::MAX;

/// Le schede della famiglia scritte qui. Stesso controllore; cambiano alimentazione, memorie interne
/// e la parte radio.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Model {
    /// RTL8852BE.
    B,
    /// RTL8852BTE, la versione economica.
    Bt,
    /// RTL8851BE: un percorso radio solo.
    S,
}

impl Model {
    /// Il valore che tocca a questa scheda, nell'ordine di `Model`.
    pub fn pick<T>(self, b: T, bt: T, s: T) -> T {
        match self {
            Model::B => b,
            Model::Bt => bt,
            Model::S => s,
        }
    }
    /// Percorsi radio: antenne, e flussi di dati insieme.
    pub fn paths(self) -> usize {
        self.pick(2, 2, 1)
    }
}

pub struct Io<H: Hw> {
    pub hw: H,
    pub model: Model,
    /// Modello di radio montato, dalla memoria di fabbrica.
    pub rfe: u8,
    /// Versione del silicio scritta nella memoria di fabbrica: vale più di quella del registro.
    pub cut: Option<u8>,
}

impl Op {
    /// Scrive nello stesso posto di `o`? Allora ne prende il posto in una sequenza ritoccata.
    fn same_place(self, o: Op) -> bool {
        match (self, o) {
            (Op::W32(a, _), Op::W32(b, _))
            | (Op::S32(a, _), Op::S32(b, _))
            | (Op::C32(a, _), Op::C32(b, _))
            | (Op::R32(a, ..), Op::R32(b, ..))
            | (Op::S8(a, _), Op::S8(b, _))
            | (Op::C8(a, _), Op::C8(b, _))
            | (Op::M16(a, ..), Op::M16(b, ..)) => a == b,
            (Op::P(a, m, _), Op::P(b, n, _)) | (Op::M32(a, m, _), Op::M32(b, n, _)) => (a, m) == (b, n),
            _ => false,
        }
    }
}

impl<H: Hw> Io<H> {
    pub fn paths(&self) -> usize {
        self.model.paths()
    }
    pub fn r8(&mut self, a: u32) -> u8 {
        self.hw.r8(a)
    }
    pub fn r16(&mut self, a: u32) -> u16 {
        self.hw.r16(a)
    }
    pub fn r32(&mut self, a: u32) -> u32 {
        self.hw.r32(a)
    }
    pub fn w8(&mut self, a: u32, v: u8) {
        self.hw.w8(a, v)
    }
    pub fn w16(&mut self, a: u32, v: u16) {
        self.hw.w16(a, v)
    }
    pub fn w32(&mut self, a: u32, v: u32) {
        self.hw.w32(a, v)
    }
    pub fn set8(&mut self, a: u32, b: u8) {
        let v = self.r8(a);
        self.w8(a, v | b);
    }
    pub fn clr8(&mut self, a: u32, b: u8) {
        let v = self.r8(a);
        self.w8(a, v & !b);
    }
    pub fn set32(&mut self, a: u32, b: u32) {
        let v = self.r32(a);
        self.w32(a, v | b);
    }
    pub fn clr32(&mut self, a: u32, b: u32) {
        let v = self.r32(a);
        self.w32(a, v & !b);
    }
    pub fn mask8(&mut self, a: u32, m: u8, v: u8) {
        let o = self.r8(a);
        self.w8(a, o & !m | v << m.trailing_zeros() & m);
    }
    pub fn mask16(&mut self, a: u32, m: u16, v: u16) {
        let o = self.r16(a);
        self.w16(a, o & !m | v << m.trailing_zeros() & m);
    }
    pub fn mask32(&mut self, a: u32, m: u32, v: u32) {
        let o = self.r32(a);
        self.w32(a, o & !m | v << m.trailing_zeros() & m);
    }
    /// Aspetta al massimo `us` che i bit `m` di `a` valgano `v` (non allineato).
    pub fn poll(&mut self, a: u32, m: u32, v: u32, us: u64) -> bool {
        self.hw.wait(us, |h| h.r32(a) & m == v)
    }
    pub fn us(&mut self, us: u32) {
        self.hw.wait(us as u64, |_| false);
    }

    /// Legge un campo della banda base.
    pub fn p(&mut self, a: u32, m: u32) -> u32 {
        (self.r32(BB + a) & m) >> m.trailing_zeros()
    }
    pub fn pw(&mut self, a: u32, m: u32, v: u32) {
        self.mask32(BB + a, m, v)
    }
    pub fn pw32(&mut self, a: u32, v: u32) {
        self.w32(BB + a, v)
    }
    /// Aspetta che un campo della banda base valga `v`.
    pub fn ppoll(&mut self, a: u32, m: u32, v: u32, us: u64) -> bool {
        self.poll(BB + a, m, v << m.trailing_zeros(), us)
    }

    /// Legge un campo di un registro della radio. Con 0x10000 nell'indirizzo il registro è quello
    /// della copia digitale, visto direttamente nella banda base.
    pub fn rf(&mut self, path: usize, a: u32, m: u32) -> u32 {
        let m = m & RF;
        if a & 0x10000 != 0 {
            return self.p(direct(path, a), m);
        }
        self.serial_idle();
        self.pw(0x378, 0x7ff, (path as u32) << 8 | a & 0xff);
        self.us(2);
        if !self.ppoll(0x174c, 1 << 26, 1, 30) {
            return 0;
        }
        self.p(0x174c, m)
    }

    pub fn rfw(&mut self, path: usize, a: u32, m: u32, v: u32) {
        let m = m & RF;
        if a & 0x10000 != 0 {
            self.pw(direct(path, a), m, v);
            self.us(1);
            return;
        }
        self.serial_idle();
        let data = v << m.trailing_zeros() & RF;
        let mut masked = 0;
        if m != RF {
            masked = 1 << 31;
            self.pw(0x374, RF, m);
        }
        self.pw(0x370, ALL, masked | (path as u32) << 28 | (a & 0xff) << 20 | data);
    }

    /// Aspetta che il canale verso la radio sia libero (al massimo 30 µs, poi si prova lo stesso).
    fn serial_idle(&mut self) {
        self.ppoll(0x174c, 3 << 24, 0, 30);
    }

    /// Esegue una sequenza. L'errore è il registro che non ha risposto in tempo.
    pub fn run(&mut self, ops: &[Op]) -> Result<(), u32> {
        for &o in ops {
            match o {
                Op::W8(a, v) => self.w8(a, v),
                Op::W16(a, v) => self.w16(a, v),
                Op::W32(a, v) => self.w32(a, v),
                Op::S8(a, b) => self.set8(a, b),
                Op::C8(a, b) => self.clr8(a, b),
                Op::S32(a, b) => self.set32(a, b),
                Op::C32(a, b) => self.clr32(a, b),
                Op::M8(a, m, v) => self.mask8(a, m, v),
                Op::M16(a, m, v) => self.mask16(a, m, v),
                Op::M32(a, m, v) => self.mask32(a, m, v),
                Op::R32(a, clr, set) => {
                    let v = self.r32(a);
                    self.w32(a, v & !clr | set);
                }
                Op::X(a, m, v) => {
                    if !self.xtal(a, m, v) {
                        return Err(0x270);
                    }
                }
                Op::Until(a, m, v, us) => {
                    if !self.poll(a, m, v, us as u64) {
                        return Err(a);
                    }
                }
                Op::P(a, m, v) => self.pw(a, m, v),
                Op::Pw(a, v) => self.pw32(a, v),
                Op::A(a, m, v) => self.rfw(0, a, m, v),
                Op::B(a, m, v) => self.rfw(1, a, m, v),
                Op::Us(n) => self.us(n),
            }
        }
        Ok(())
    }

    /// Filtro delle trame in arrivo. La lunghezza massima, in unità da 512 byte, è della scheda.
    pub fn filter(&mut self, v: u32) {
        self.w32(0xce20, v | self.model.pick(0x16_0000, 0x17_0000, 0x16_0000));
    }

    /// Come `run`, ma i passi di `mine` valgono al posto di quelli con lo stesso registro.
    pub fn run_or(&mut self, ops: &[Op], mine: &[Op]) -> Result<(), u32> {
        ops.iter().try_for_each(|&o| self.run(&[mine.iter().copied().find(|b| b.same_place(o)).unwrap_or(o)]))
    }

    /// Come `run_or` per le sequenze di sole scritture.
    pub fn put_or(&mut self, ops: &[Op], mine: &[Op]) {
        let _ = self.run_or(ops, mine);
    }

    /// Come `run` per le sequenze di sole scritture, che non possono fallire.
    pub fn put(&mut self, ops: &[Op]) {
        let _ = self.run(ops);
    }

    /// Scrive un registro del quarzo (bus interno a 8 bit).
    pub fn xtal(&mut self, reg: u8, m: u8, v: u8) -> bool {
        self.w32(0x270, 1 << 31 | (m as u32) << 16 | (v as u32) << 8 | reg as u32);
        self.poll(0x270, 1 << 31, 0, 50_000)
    }
    pub fn xtal_read(&mut self, reg: u8) -> Option<u8> {
        self.w32(0x270, 0x8100_0000 | reg as u32);
        self.poll(0x270, 1 << 31, 0, 50_000).then_some(())?;
        Some((self.r32(0x270) >> 8) as u8)
    }

    /// Registri della convivenza radio (LTE/Bluetooth), dietro una finestra a indirizzo.
    pub fn lte_read(&mut self, reg: u16) -> u32 {
        self.hw.wait(50_000, |h| h.r8(0xdaf3) & 0x20 != 0);
        self.w32(0xdaf0, 0x800f_0000 | reg as u32);
        self.r32(0xdaf8)
    }
    pub fn lte_write(&mut self, reg: u16, v: u32) {
        self.hw.wait(50_000, |h| h.r8(0xdaf3) & 0x20 != 0);
        self.w32(0xdaf4, v);
        self.w32(0xdaf0, 0xc00f_0000 | reg as u32);
    }
}

fn direct(path: usize, a: u32) -> u32 {
    0xe000 + ((path as u32) << 12) + (a & 0xff) * 4
}
