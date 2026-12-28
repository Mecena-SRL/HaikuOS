//! Un programma intero in modo reale, e i segmenti del modo protetto.
use x86cpu::*;

struct Ram(Vec<u8>);
impl Bus for Ram {
    fn read(&mut self, a: u32) -> u8 { self.0[a as usize] }
    fn write(&mut self, a: u32, v: u8) { self.0[a as usize] = v; }
}

#[test]
fn modo_reale() {
    let mut ram = Ram(vec![0; 1 << 20]);
    let code = include_bytes!("prova.bin");
    ram.0[0x10100..0x10100 + code.len()].copy_from_slice(code);
    let mut c = Cpu::default();
    for s in [CS, SS, DS, ES] { c.load(&mut ram, s, 0x1000).unwrap(); }
    (c.ip, c.r[SP]) = (0x100, 0xfffe);
    for _ in 0..1_000_000 {
        match c.step(&mut ram) {
            Ok(()) => {}
            Err(Stop::Int(n)) => c.interrupt(&mut ram, n),
            Err(Stop::Halt) => {
                assert_eq!(c.r[BX], 1229 + 1 + 10);
                assert_eq!(c.r[AX], 5050);
                assert_eq!(c.read(&mut ram, 0x13000, 4), 5050);
                assert_eq!((c.seg[ES].sel, c.r[DI], c.r[SP]), (0x5678, 0x1234, 0xfffe));
                return;
            }
            Err(e) => panic!("{e:?} a {:x}", c.ip),
        }
    }
    panic!("non finisce");
}

#[test]
fn modo_protetto() {
    let mut ram = Ram(vec![0; 0x3000]);
    // descrittore 1: codice a 16 bit a 0x1000; descrittore 2: dati a 32 bit a 0x2000
    ram.0[8..16].copy_from_slice(&[0xff, 0xff, 0x00, 0x10, 0, 0x9a, 0, 0]);
    ram.0[16..24].copy_from_slice(&[0xff, 0xff, 0x00, 0x20, 0, 0x92, 0x40, 0]);
    // mov ax,10h; mov ds,ax; mov byte [5],42; mov ax,28h; mov ds,ax
    let code = [0xb8, 0x10, 0, 0x8e, 0xd8, 0xc6, 0x06, 5, 0, 42, 0xb8, 0x28, 0, 0x8e, 0xd8];
    ram.0[0x1000..0x1000 + code.len()].copy_from_slice(&code);
    let mut c = Cpu { protected: true, gdt: (0, 24), ..Cpu::default() };
    c.load(&mut ram, CS, 8).unwrap();
    for _ in 0..4 { c.step(&mut ram).unwrap(); }
    assert_eq!(ram.0[0x2005], 42);
    // un selettore fuori dalla tabella è un errore e non sposta `ip`
    assert_eq!((c.step(&mut ram), c.ip), (Err(Stop::Fault(13)), 13));
}
