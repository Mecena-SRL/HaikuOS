//! La cartuccia: il formato iNES e le schede che scambiano i banchi di programma e di grafica.
use alloc::vec;
use alloc::vec::Vec;

#[derive(Clone, Copy)]
enum Specchio { Orizzontale, Verticale, Primo, Secondo }

pub struct Cart {
    prg: Vec<u8>,
    chr: Vec<u8>,
    chr_ram: bool,
    ram: Vec<u8>,
    batteria: bool,
    dirty: bool,
    mapper: u8,
    /// Dove comincia ognuna delle quattro finestre da 8 KB e delle otto da 1 KB.
    pb: [usize; 4],
    cb: [usize; 8],
    mirror: Specchio,
    /// MMC1: registro a scorrimento; MMC1 e MMC3: registri interni.
    shift: u8,
    reg: [u8; 8],
    sel: u8,
    irq_reload: u8,
    irq_count: u8,
    irq_on: bool,
    pub irq: bool,
}

impl Cart {
    pub fn new(rom: Vec<u8>) -> Result<Cart, &'static str> {
        if rom.len() < 16 || &rom[..4] != b"NES\x1a" { return Err("Non è una cartuccia NES."); }
        let (np, nc, f6, f7) = (rom[4] as usize * 0x4000, rom[5] as usize * 0x2000, rom[6], rom[7]);
        let start = 16 + if f6 & 4 != 0 { 512 } else { 0 };
        let mapper = f6 >> 4 | f7 & 0xf0;
        if !matches!(mapper, 0..=4 | 7 | 11 | 66) { return Err("Questa scheda di cartuccia NES non c'è ancora."); }
        if np == 0 || rom.len() < start + np + nc { return Err("La cartuccia NES è incompleta."); }
        let chr_ram = nc == 0;
        let chr = if chr_ram { vec![0; 0x2000] } else { rom[start + np..][..nc].to_vec() };
        let mut c = Cart {
            prg: rom[start..start + np].to_vec(), chr, chr_ram, ram: vec![0; 0x2000], batteria: f6 & 2 != 0, dirty: false, mapper,
            pb: [0; 4], cb: [0; 8], mirror: if f6 & 1 != 0 { Specchio::Verticale } else { Specchio::Orizzontale },
            shift: 0x10, reg: [0x0c, 0, 0, 0, 0, 0, 0, 1], sel: 0, irq_reload: 0, irq_count: 0, irq_on: false, irq: false,
        };
        let ultimo = c.prg.len() / 0x2000;
        c.prg8(0, 0);
        c.prg8(1, 1);
        c.prg8(2, ultimo - 2);
        c.prg8(3, ultimo - 1);
        for i in 0..8 { c.chr1(i, i); }
        if mapper == 7 || mapper == 11 || mapper == 66 { c.prg32(0); }
        Ok(c)
    }

    fn prg8(&mut self, w: usize, bank: usize) { self.pb[w] = bank * 0x2000 % self.prg.len(); }
    fn prg16(&mut self, w: usize, bank: usize) { self.prg8(w * 2, bank * 2); self.prg8(w * 2 + 1, bank * 2 + 1); }
    fn prg32(&mut self, bank: usize) { self.prg16(0, bank * 2); self.prg16(1, bank * 2 + 1); }
    fn chr1(&mut self, w: usize, bank: usize) { self.cb[w] = bank * 0x400 % self.chr.len(); }
    fn chr8(&mut self, bank: usize) { for i in 0..8 { self.chr1(i, bank * 8 + i); } }

    pub fn read(&self, a: u16) -> Option<u8> {
        match a {
            0x8000.. => Some(self.prg[self.pb[(a >> 13 & 3) as usize] + (a & 0x1fff) as usize]),
            0x6000..=0x7fff => Some(self.ram[a as usize & 0x1fff]),
            _ => None,
        }
    }
    pub fn chr(&self, a: u16) -> u8 { self.chr[self.cb[(a >> 10 & 7) as usize] + (a & 0x3ff) as usize] }
    pub fn chr_write(&mut self, a: u16, v: u8) {
        if self.chr_ram { let i = self.cb[(a >> 10 & 7) as usize] + (a & 0x3ff) as usize; self.chr[i] = v; }
    }
    /// Il posto di un indirizzo di mappa nei 2 KB della macchina.
    pub fn mirror(&self, a: u16) -> usize {
        let (t, o) = ((a >> 10 & 3) as usize, (a & 0x3ff) as usize);
        o + 0x400 * match self.mirror { Specchio::Orizzontale => t >> 1, Specchio::Verticale => t & 1, Specchio::Primo => 0, Specchio::Secondo => 1 }
    }

    pub fn write(&mut self, a: u16, v: u8) {
        if (0x6000..0x8000).contains(&a) {
            self.ram[a as usize & 0x1fff] = v;
            self.dirty = true;
        }
        if a < 0x8000 { return; }
        match self.mapper {
            1 => self.mmc1(a, v),
            2 => self.prg16(0, v as usize),
            3 => self.chr8(v as usize),
            4 => self.mmc3(a, v),
            7 => {
                self.prg32(v as usize & 7);
                self.mirror = if v & 16 != 0 { Specchio::Secondo } else { Specchio::Primo };
            }
            11 => { self.prg32(v as usize & 3); self.chr8(v as usize >> 4); }
            66 => { self.prg32(v as usize >> 4 & 3); self.chr8(v as usize & 3); }
            _ => {}
        }
    }

    fn mmc1(&mut self, a: u16, v: u8) {
        if v & 0x80 != 0 {
            self.shift = 0x10;
            self.reg[0] |= 0x0c;
        } else {
            // Cinque scritture da un bit fanno un registro.
            let pieno = self.shift & 1 != 0;
            self.shift = self.shift >> 1 | (v & 1) << 4;
            if !pieno { return; }
            self.reg[(a >> 13 & 3) as usize] = self.shift;
            self.shift = 0x10;
        }
        let [ctrl, c0, c1, p] = [self.reg[0], self.reg[1], self.reg[2], self.reg[3]].map(usize::from);
        self.mirror = [Specchio::Primo, Specchio::Secondo, Specchio::Verticale, Specchio::Orizzontale][ctrl & 3];
        // Con 512 KB il bit alto del banco sta nel registro della grafica.
        let alto = if self.prg.len() > 0x4_0000 { c0 & 16 } else { 0 };
        let p = p & 15 | alto;
        match ctrl >> 2 & 3 {
            2 => { self.prg16(0, alto); self.prg16(1, p); }
            3 => { self.prg16(0, p); let u = alto | (self.prg.len() / 0x4000 - 1) & 15; self.prg16(1, u); }
            _ => self.prg32(p >> 1),
        }
        let (a0, a1) = if ctrl & 16 != 0 { (c0, c1) } else { (c0 & !1, c0 | 1) };
        for i in 0..4 { self.chr1(i, a0 * 4 + i); self.chr1(4 + i, a1 * 4 + i); }
    }

    fn mmc3(&mut self, a: u16, v: u8) {
        match a & 0xe001 {
            0x8000 => self.sel = v,
            0x8001 => self.reg[(self.sel & 7) as usize] = v,
            0xa000 => self.mirror = if v & 1 != 0 { Specchio::Orizzontale } else { Specchio::Verticale },
            0xc000 => self.irq_reload = v,
            0xc001 => self.irq_count = 0,
            0xe000 => { self.irq_on = false; self.irq = false; }
            0xe001 => self.irq_on = true,
            _ => {}
        }
        if a >= 0xa000 { return; }
        let r = self.reg.map(usize::from);
        let n = self.prg.len() / 0x2000;
        let (p0, p2) = if self.sel & 0x40 != 0 { (n - 2, r[6]) } else { (r[6], n - 2) };
        self.prg8(0, p0);
        self.prg8(1, r[7]);
        self.prg8(2, p2);
        self.prg8(3, n - 1);
        let inv = if self.sel & 0x80 != 0 { 4 } else { 0 };
        for (i, b) in [r[0] & !1, r[0] | 1, r[1] & !1, r[1] | 1, r[2], r[3], r[4], r[5]].into_iter().enumerate() {
            self.chr1(i ^ inv, b);
        }
    }

    /// MMC3: conta le righe disegnate.
    pub fn scanline(&mut self) {
        if self.mapper != 4 { return; }
        if self.irq_count == 0 { self.irq_count = self.irq_reload; } else { self.irq_count -= 1; }
        if self.irq_count == 0 && self.irq_on { self.irq = true; }
    }

    pub fn save(&mut self) -> Option<&[u8]> {
        (core::mem::take(&mut self.dirty) && self.batteria).then_some(&self.ram[..])
    }
    pub fn restore(&mut self, d: &[u8]) {
        let n = d.len().min(self.ram.len());
        self.ram[..n].copy_from_slice(&d[..n]);
    }
}
