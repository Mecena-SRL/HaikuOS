//! Il processore x86 a 16 e 32 bit: modo reale e segmenti protetti. Solo il processore: memoria e porte le dà `Bus`,
//! tutto il resto (BIOS, DOS, schede) sta fuori. `step` esegue un'istruzione e dice quando serve chi lo ospita.
//! C'è il coprocessore (con 64 bit di precisione). Non ci sono: paginazione, istruzioni di sistema, controllo dei limiti.
#![no_std]

mod fpu;
mod ops;

pub use fpu::Fpu;

/// La memoria e le porte della macchina. Gli indirizzi sono lineari (base del segmento + posizione).
pub trait Bus {
    fn read(&mut self, a: u32) -> u8;
    fn write(&mut self, a: u32, v: u8);
    /// `size` byte in fila (1, 2 o 4), per chi sa prenderli in un colpo solo.
    fn load(&mut self, a: u32, size: u32) -> u32 { (0..size).fold(0, |v, i| v | (self.read(a.wrapping_add(i)) as u32) << (8 * i)) }
    fn store(&mut self, a: u32, size: u32, v: u32) { for i in 0..size { self.write(a.wrapping_add(i), (v >> (8 * i)) as u8); } }
    fn input(&mut self, _port: u16, _size: u32) -> u32 { u32::MAX }
    fn output(&mut self, _port: u16, _size: u32, _v: u32) {}
    /// Vero se l'ultimo accesso è fallito: le istruzioni ripetute si fermano senza contare quel giro.
    fn stopped(&self) -> bool { false }
}

/// Perché `step` chiede aiuto.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Stop {
    /// `INT n` (anche `INT3` e `INTO`): `ip` è già oltre. Chi ospita risponde da sé o chiama `Cpu::interrupt`.
    Int(u8),
    /// `HLT`: aspetta un'interruzione.
    Halt,
    /// Errore (0 divisione, 6 istruzione sconosciuta, 11 e 13 segmento): `ip` resta sull'istruzione.
    Fault(u8),
}
pub type Step = Result<(), Stop>;

pub const AX: usize = 0;
pub const CX: usize = 1;
pub const DX: usize = 2;
pub const BX: usize = 3;
pub const SP: usize = 4;
pub const BP: usize = 5;
pub const SI: usize = 6;
pub const DI: usize = 7;
pub const ES: usize = 0;
pub const CS: usize = 1;
pub const SS: usize = 2;
pub const DS: usize = 3;
pub const FS: usize = 4;
pub const GS: usize = 5;

pub const CF: u32 = 1;
pub const PF: u32 = 1 << 2;
pub const AF: u32 = 1 << 4;
pub const ZF: u32 = 1 << 6;
pub const SF: u32 = 1 << 7;
pub const TF: u32 = 1 << 8;
pub const IF: u32 = 1 << 9;
pub const DF: u32 = 1 << 10;
pub const OF: u32 = 1 << 11;

/// Un registro di segmento con quello che il processore si ricorda del suo descrittore.
#[derive(Clone, Copy, Debug, Default)]
pub struct Seg { pub sel: u16, pub base: u32, pub big: bool }

#[derive(Clone, Debug)]
pub struct Cpu {
    /// Nell'ordine di Intel: AX CX DX BX SP BP SI DI, a 32 bit.
    pub r: [u32; 8],
    /// ES CS SS DS FS GS.
    pub seg: [Seg; 6],
    pub ip: u32,
    pub flags: u32,
    /// Falso: modo reale (base = selettore × 16). Vero: i selettori indicano un descrittore in `gdt` o `ldt`.
    pub protected: bool,
    /// Dove stanno le tabelle dei descrittori e quanti byte sono lunghe.
    pub gdt: (u32, u32),
    pub ldt: (u32, u32),
    pub fpu: Fpu,
}

impl Default for Cpu {
    fn default() -> Self { Cpu { r: [0; 8], seg: [Seg::default(); 6], ip: 0, flags: 2, protected: false, gdt: (0, 0), ldt: (0, 0), fpu: Fpu::default() } }
}

impl Cpu {
    /// Carica un registro di segmento.
    pub fn load<B: Bus>(&mut self, b: &mut B, s: usize, sel: u16) -> Step {
        if !self.protected {
            self.seg[s] = Seg { sel, base: (sel as u32) << 4, big: false };
            return Ok(());
        }
        if sel & !3 == 0 {
            if s == CS || s == SS { return Err(Stop::Fault(13)); }
            self.seg[s] = Seg { sel, base: 0, big: false };
            return Ok(());
        }
        let d = self.descriptor(b, sel).ok_or(Stop::Fault(13))?;
        if d[5] & 0x80 == 0 { return Err(Stop::Fault(11)); }
        self.seg[s] = Seg { sel, base: u32::from_le_bytes([d[2], d[3], d[4], d[7]]), big: d[6] & 0x40 != 0 };
        Ok(())
    }

    /// Gli otto byte del descrittore di un selettore, se la sua tabella arriva fin lì.
    pub(crate) fn descriptor<B: Bus>(&self, b: &mut B, sel: u16) -> Option<[u8; 8]> {
        let (table, len) = if sel & 4 != 0 { self.ldt } else { self.gdt };
        let at = (sel & !7) as u32;
        if sel & !3 == 0 || at + 8 > len { return None; }
        Some(core::array::from_fn(|i| b.read(table + at + i as u32)))
    }

    /// Un'istruzione del coprocessore (D8-DF) per chi ha il processore suo e vuole solo quello: l'operando in memoria è
    /// all'indirizzo 0 di `b`. Flag e AX sono quelli di questa `Cpu`.
    pub fn x87<B: Bus>(&mut self, b: &mut B, op: u8, byte: u8) {
        let m = if byte >= 0xc0 { ops::Rm::Reg((byte & 7) as usize) } else { ops::Rm::Mem(DS, 0) };
        self.float(b, op, byte, (byte >> 3 & 7) as usize, m, 4);
    }

    /// Entra in un'interruzione del modo reale attraverso la tabella dei vettori.
    pub fn interrupt<B: Bus>(&mut self, b: &mut B, n: u8) {
        for v in [self.flags, self.seg[CS].sel as u32, self.ip] { self.push(b, 2, v); }
        self.flags &= !(IF | TF);
        let a = n as u32 * 4;
        self.ip = self.read(b, a, 2);
        let cs = self.read(b, a + 2, 2) as u16;
        self.seg[CS] = Seg { sel: cs, base: (cs as u32) << 4, big: false };
    }

    #[inline]
    pub fn read<B: Bus>(&self, b: &mut B, a: u32, size: u32) -> u32 { b.load(a, size) }
    #[inline]
    pub fn write<B: Bus>(&self, b: &mut B, a: u32, size: u32, v: u32) { b.store(a, size, v) }
    pub fn push<B: Bus>(&mut self, b: &mut B, size: u32, v: u32) {
        let m = if self.seg[SS].big { u32::MAX } else { 0xffff };
        let sp = self.r[SP].wrapping_sub(size) & m;
        self.r[SP] = self.r[SP] & !m | sp;
        self.write(b, self.seg[SS].base.wrapping_add(sp), size, v);
    }
    pub fn pop<B: Bus>(&mut self, b: &mut B, size: u32) -> u32 {
        let m = if self.seg[SS].big { u32::MAX } else { 0xffff };
        let sp = self.r[SP] & m;
        let v = self.read(b, self.seg[SS].base.wrapping_add(sp), size);
        self.r[SP] = self.r[SP] & !m | sp.wrapping_add(size) & m;
        v
    }
}
