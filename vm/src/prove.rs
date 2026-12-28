use super::*;

struct Finta {
    ora: u64,
    uscita: Vec<u8>,
}

impl Casa for Finta {
    fn ora_us(&mut self) -> u64 {
        self.ora
    }
    fn scrive(&mut self, b: u8) {
        self.uscita.push(b);
    }
    fn cpuid(&mut self, _: u32, _: u32) -> [u32; 4] {
        [u32::MAX; 4]
    }
}

fn io(m: &mut Macchina, f: &mut Finta, porta: u16, entra: bool, v: u8) -> u8 {
    let mut s = Stato { uscita: U_IO, info: u64::from(porta) | 1 << 16 | u64::from(entra) << 24, lunga: 1, ..Stato::default() };
    s.r[RAX] = v.into();
    m.esce(&mut s, f);
    s.r[RAX] as u8
}

#[test]
fn orologio_e_seriale_interrompono() {
    let (mut m, mut f) = (Macchina::new(), Finta { ora: 0, uscita: Vec::new() });
    // Il PIC come lo mette Linux, poi il contatore 0 a 100 Hz.
    for (p, v) in [(0x20, 0x11), (0x21, 0x30), (0x21, 4), (0x21, 1), (0x21, 0xEE), (0x43, 0x34), (0x40, 0x9C), (0x40, 0x2E)] {
        io(&mut m, &mut f, p, false, v);
    }
    let mut s = Stato { accetta: 1, ..Stato::default() };
    f.ora = 9_000;
    m.prepara(&mut s, &mut f);
    assert_eq!(s.inietta, 0);
    f.ora = 10_100;
    s.accetta = 0;
    m.prepara(&mut s, &mut f);
    assert_eq!((s.inietta, s.vuole), (0, 1));
    s.accetta = 1;
    m.prepara(&mut s, &mut f);
    assert_eq!(s.inietta, 1 << 31 | 0x30);
    io(&mut m, &mut f, 0x20, false, 0x20);
    // La seriale: un byte esce, uno entra e fa l'interruzione 4.
    io(&mut m, &mut f, 0x3F8, false, b'a');
    assert_eq!(f.uscita, b"a");
    io(&mut m, &mut f, 0x3F9, false, 1);
    m.d.digita(b'z');
    s.accetta = 1;
    m.prepara(&mut s, &mut f);
    assert_eq!(s.inietta, 1 << 31 | 0x34);
    assert_eq!(io(&mut m, &mut f, 0x3F8, true, 0), b'z');
}

#[test]
fn niente_virtualizzazione_nell_ospite() {
    let (mut m, mut f) = (Macchina::new(), Finta { ora: 0, uscita: Vec::new() });
    let mut s = Stato { uscita: U_CPUID, lunga: 2, ..Stato::default() };
    s.r[RAX] = 0x8000_0001;
    m.esce(&mut s, &mut f);
    assert_eq!((s.r[RCX] & 4, s.rip), (0, 2));
}

#[test]
fn carica_un_bzimage() {
    let mut k = vec![0u8; 4096];
    k[0x1F1] = 1;
    k[0x201] = 0x66;
    k[0x202..0x206].copy_from_slice(b"HdrS");
    k[0x206..0x208].copy_from_slice(&0x20Fu16.to_le_bytes());
    k[0x236] = 1;
    k[0x22C..0x230].copy_from_slice(&0x7FFF_FFFFu32.to_le_bytes());
    k[0x238] = 255;
    k[1024] = 0xAA;
    let mut ram = vec![0u8; 64 << 20];
    let s = carica::linux(&mut ram, &k, b"rd", b"console=ttyS0").unwrap();
    assert_eq!((s.rip, ram[0x100_0000], &ram[0x2_0000..0x2_0007]), (0x100_0200, 0xAA, &b"console"[..]));
    assert!(carica::linux(&mut ram, &[0; 4096], b"", b"").is_err());
}
