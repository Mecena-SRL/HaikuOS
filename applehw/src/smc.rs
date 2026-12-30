//! SMC: il controller che regola ventole, temperature, carica e luci. Si interroga a chiavi di quattro
//! lettere, ordinate; ognuna ha una lunghezza e un tipo.
//!
//! Le ventole le regola da sé, e così resta: qui si legge e basta, salvo la luce dei tasti.
use crate::{wait, Regs};

/// Tempo per un passo (microsecondi). L'SMC quando è occupato può farsi aspettare.
const WAIT: u64 = 250_000;
/// Dopo quanto un comando finito senza dati vuol dire che la chiave non c'è.
const ABSENT: u64 = 5000;
/// Tentativi a vuoto di fila prima di lasciarlo perdere.
const DEAD: u8 = 4;
const READ: u8 = 0x10;
const WRITE: u8 = 0x11;
const NAME: u8 = 0x12;
const INFO: u8 = 0x13;

// Sulle porte: dati, e stato (dato pronto, ingresso pieno, comando in corso).
const DATA: u32 = 0;
const STATE: u32 = 4;
const FULL: u8 = 2;
const BUSY: u8 = 4;
// In memoria.
const KEY: u32 = 0x78;
const LEN: u32 = 0x7d;
const UNIT: u32 = 0x7e;
const GO: u32 = 0x7f;
const DONE: u32 = 0x4005;
/// Quanta memoria deve dichiarare per usarla.
pub const MEMORY: u64 = 0x4006;

pub type Key = [u8; 4];

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Fan {
    /// Giri al minuto: adesso, il meno e il più che fa.
    pub now: u32,
    pub min: u32,
    pub max: u32,
}

/// Cosa misura un sensore, dalle lettere della chiave.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    Cpu,
    Gpu,
    Memory,
    Battery,
    Other,
}

pub fn place(k: &Key) -> Place {
    match k[1] {
        b'C' => Place::Cpu,
        b'G' => Place::Gpu,
        b'M' | b'm' => Place::Memory,
        b'B' => Place::Battery,
        _ => Place::Other,
    }
}

pub struct Smc<R> {
    r: R,
    memory: bool,
    fails: u8,
}

/// Un valore secondo il suo tipo: interi, frazioni a virgola fissa (`fp` senza segno, `sp` con; le due
/// cifre esadecimali sono i bit prima e dopo la virgola), numeri con la virgola.
fn number(kind: &Key, b: &[u8]) -> Option<f32> {
    Some(match (kind, b) {
        (b"flt ", &[a, b, c, d]) => f32::from_le_bytes([a, b, c, d]),
        (b"ui8 ", &[a]) => a as f32,
        (b"si8 ", &[a]) => a as i8 as f32,
        (b"ui16", &[a, b]) => u16::from_be_bytes([a, b]) as f32,
        (b"si16", &[a, b]) => i16::from_be_bytes([a, b]) as f32,
        (&[s @ (b'f' | b's'), b'p', _, frac], &[a, b]) => {
            let v = u16::from_be_bytes([a, b]);
            let v = if s == b's' { v as i16 as f32 } else { v as f32 };
            v / (1u32 << (frac as char).to_digit(16)?) as f32
        }
        _ => return None,
    })
}

impl<R: Regs> Smc<R> {
    /// L'SMC sulle porte, se risponde.
    pub fn ports(r: R) -> Option<Smc<R>> {
        let mut s = Smc { r, memory: false, fails: 0 };
        s.info(b"REV ").or_else(|| s.read(b"REV ", &mut [0; 6]).then_some((6, *b"{rev")))?;
        Some(s)
    }
    /// L'SMC in memoria (T2): solo se il protocollo è almeno il secondo.
    pub fn memory(mut r: R) -> Option<Smc<R>> {
        if r.r8(DONE) == 0xff {
            return None;
        }
        let mut s = Smc { r, memory: true, fails: 0 };
        let mut v = [0];
        (s.read(b"LDKN", &mut v) && v[0] >= 2).then_some(s)
    }
    pub fn in_memory(&self) -> bool {
        self.memory
    }

    fn state(&mut self, mask: u8, want: u8) -> bool {
        wait(&mut self.r, WAIT, |r| r.r8(STATE) & mask == want)
    }
    fn send(&mut self, b: u8) -> bool {
        // Due attese: «occupato» si guarda solo dopo che l'ingresso si è liberato.
        let ok = self.state(FULL, 0) && self.state(BUSY, BUSY);
        if ok {
            self.r.w8(DATA, b);
        }
        ok
    }
    fn command(&mut self, c: u8) -> bool {
        let ok = self.state(FULL, 0);
        if ok {
            self.r.w8(STATE, c);
        }
        ok
    }

    /// Aspetta un byte di risposta. Falso anche se il comando è finito senza darne.
    fn ready(&mut self) -> bool {
        let (mut over, mut full) = (None, false);
        wait(&mut self.r, WAIT, |r| {
            let v = r.r8(STATE) & (BUSY | 1);
            full = v == BUSY | 1;
            if v & BUSY != 0 {
                over = None;
                return full;
            }
            let now = r.now_us();
            now - *over.get_or_insert(now) > ABSENT
        });
        full
    }

    fn by_ports(&mut self, c: u8, key: &Key, out: &mut [u8]) -> bool {
        // Un comando lasciato a metà si chiude cominciandone un altro.
        if !self.state(BUSY, 0) && !(self.command(READ) && self.state(BUSY, 0)) {
            return false;
        }
        if !(self.command(c) && key.iter().all(|&b| self.send(b)) && self.send(out.len() as u8)) {
            return false;
        }
        for b in out.iter_mut() {
            if c == WRITE {
                if !self.send(*b) {
                    return false;
                }
            } else {
                if !self.ready() {
                    return false;
                }
                *b = self.r.r8(DATA);
            }
        }
        // I modelli dal 2012 mandano il valore intero anche se se ne chiede meno.
        for _ in 0..32 {
            if !wait(&mut self.r, 16, |r| r.r8(STATE) & 1 != 0) {
                break;
            }
            self.r.r8(DATA);
        }
        self.state(BUSY, 0)
    }
    fn by_memory(&mut self, c: u8, key: &Key, out: &mut [u8]) -> bool {
        if self.r.r8(DONE) != 0 {
            self.r.w8(DONE, 0);
        }
        // Le lettere vanno in ordine di indirizzo.
        self.r.w32(KEY, u32::from_le_bytes(*key));
        if c == WRITE {
            for (i, &b) in out.iter().enumerate() {
                self.r.w8(i as u32, b);
            }
            self.r.w8(LEN, out.len() as u8);
        }
        self.r.w8(UNIT, 0);
        self.r.w8(GO, c);
        if !wait(&mut self.r, WAIT, |r| r.r8(DONE) & 0x20 != 0) || self.r.r8(GO) != 0 {
            return false;
        }
        if c != WRITE {
            for (i, b) in out.iter_mut().enumerate() {
                *b = self.r.r8(i as u32);
            }
        }
        true
    }
    fn run(&mut self, c: u8, key: &Key, out: &mut [u8]) -> bool {
        if self.fails >= DEAD {
            return false;
        }
        let start = self.r.now_us();
        let ok = if self.memory { self.by_memory(c, key, out) } else { self.by_ports(c, key, out) };
        // Un no detto subito (chiave che manca) non è un guasto.
        self.fails = if ok || self.r.now_us() - start < WAIT { 0 } else { self.fails + 1 };
        ok
    }

    pub fn read(&mut self, key: &Key, out: &mut [u8]) -> bool {
        self.run(READ, key, out)
    }
    /// Lunghezza e tipo di una chiave, se c'è.
    pub fn info(&mut self, key: &Key) -> Option<(usize, Key)> {
        let mut b = [0u8; 7];
        let ok = self.run(INFO, key, if self.memory { &mut b } else { &mut b[..6] });
        let (len, kind) = if self.memory { (b[5], &b[..4]) } else { (b[0], &b[1..5]) };
        (ok && len != 0).then_some((len as usize, kind.try_into().ok()?))
    }
    /// Scrive `v` in una chiave che c'è ed è lunga così.
    fn write(&mut self, key: &Key, v: &mut [u8]) -> bool {
        self.run(WRITE, key, v)
    }
    fn value(&mut self, key: &Key) -> Option<f32> {
        let (n, kind) = self.info(key)?;
        let mut b = [0; 4];
        let b = b.get_mut(..n)?;
        if !self.read(key, b) {
            return None;
        }
        number(&kind, b)
    }

    /// Luce dei tasti: c'è?
    pub fn has_keys(&mut self) -> bool {
        self.info(b"LKSB").is_some_and(|i| i.0 == 2)
    }
    pub fn keys(&mut self, level: u8) -> bool {
        self.write(b"LKSB", &mut [level, 0])
    }

    pub fn fans(&mut self) -> usize {
        let mut n = [0];
        if self.read(b"FNum", &mut n) { n[0].min(9) as usize } else { 0 }
    }
    pub fn fan(&mut self, i: usize) -> Option<Fan> {
        let mut get = |a, b| self.value(&[b'F', b'0' + i as u8, a, b]).filter(|v| (0.0..20_000.0).contains(v)).map(|v| v as u32);
        Some(Fan { now: get(b'A', b'c')?, min: get(b'M', b'n').unwrap_or(0), max: get(b'M', b'x').unwrap_or(0) })
    }

    fn count(&mut self) -> u32 {
        let mut b = [0; 4];
        if self.read(b"#KEY", &mut b) { u32::from_be_bytes(b).min(0xffff) } else { 0 }
    }
    fn name(&mut self, i: u32) -> Option<Key> {
        let mut k = [0; 4];
        self.run(NAME, &i.to_be_bytes(), &mut k).then_some(k)
    }
    /// La prima chiave che non viene prima di `k`.
    fn first(&mut self, k: &Key, count: u32) -> Option<u32> {
        let (mut a, mut b) = (0, count);
        while a < b {
            let m = (a + b) / 2;
            if self.name(m)? < *k { a = m + 1 } else { b = m }
        }
        Some(a)
    }
    /// Un sensore di temperatura che dà un valore credibile.
    pub fn degrees(&mut self, k: &Key) -> Option<i32> {
        let v = self.value(k)?;
        (5.0..130.0).contains(&v).then_some(v as i32)
    }
    /// Cerca i sensori di temperatura che danno un valore credibile, al più quanti ne stanno in `out`.
    pub fn sensors(&mut self, out: &mut [Key]) -> usize {
        let count = self.count();
        let (Some(a), Some(b)) = (self.first(b"T\0\0\0", count), self.first(b"U\0\0\0", count)) else { return 0 };
        let mut n = 0;
        for i in a..b {
            let Some(k) = self.name(i) else { break };
            if n < out.len() && self.degrees(&k).is_some() {
                out[n] = k;
                n += 1;
            }
        }
        n
    }
}
