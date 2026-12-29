//! Prova lo Z80 con `zexdoc.com` (CP/M): `cargo run --release --example zex -- zexdoc.com`.
use retro::z80::{Bus, Cpu};
use std::io::Write;

struct M(Vec<u8>);
impl Bus for M {
    fn read(&mut self, a: u16) -> u8 { self.0[a as usize] }
    fn write(&mut self, a: u16, v: u8) { self.0[a as usize] = v; }
    fn input(&mut self, _: u16) -> u8 { 0xff }
    fn output(&mut self, _: u16, _: u8) {}
}

fn main() {
    let mut m = M(vec![0; 0x10000]);
    let p = std::fs::read(std::env::args().nth(1).unwrap()).unwrap();
    m.0[0x100..0x100 + p.len()].copy_from_slice(&p);
    // Le chiamate al sistema passano dall'indirizzo 5: un RET, e in 6-7 la cima della memoria.
    m.0[5] = 0xc9;
    m.0[7] = 0xf0;
    let mut c = Cpu::default();
    c.pc = 0x100;
    while c.pc != 0 {
        if c.pc == 5 {
            let out = std::io::stdout();
            let mut o = out.lock();
            if c.r[1] == 2 { o.write_all(&[c.r[3]]).unwrap(); }
            if c.r[1] == 9 {
                let mut a = u16::from_be_bytes([c.r[2], c.r[3]]) as usize;
                while m.0[a] != b'$' { o.write_all(&[m.0[a]]).unwrap(); a += 1; }
            }
            o.flush().unwrap();
        }
        c.step(&mut m);
    }
}
