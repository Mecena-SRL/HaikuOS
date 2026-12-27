//! Registri iniziali di GR confrontati con `gf100_gr_init` di nouveau (funzioni `gp104_gr`,
//! `gp107_gr` e `gm200_gr`; quelle di `gp102_gr` sono le prime): stesse scritture nello stesso ordine, con
//! letture finte uguali nei due lati.
use haiku_nvgr::init::{ctxctl, gr, Bar, Sizes};
use haiku_nvgr::topo::{gpc_unit, Chip, Topo, GM200, GP104, GP107};

/// (TPC per GPC, numero di scritture del C, FNV-1a 64 del testo "(0xa, 0xv),\n" del C).
const CASES: &[(&[u32], usize, u64)] = &[
    (&[5, 5], 161, 0x06df03bab582c470),
    (&[5, 4], 152, 0x4b14f9bc0e4410a9),
    (&[4, 4, 4, 4], 227, 0xcf66e322a83b2368),
    (&[4, 4], 143, 0x0ddaafc4bb85a81e),
    (&[6, 6, 6, 6], 295, 0xba337bafc6f7e68a),
    (&[4, 4, 4, 4, 4, 4], 311, 0xf8a8f1c6ec4499c3),
    (&[5, 5, 5, 5, 5, 5], 365, 0xf7aa787e7846adab),
    (&[3], 93, 0x56c68f8f5ef56ce3),
    (&[1], 77, 0x00e42188d5aa03f6),
    (&[8, 8, 8, 8, 8, 8], 509, 0x628507e9c0bca21f),
    (&[2, 3], 119, 0x2b2c52701dc4212f),
    (&[3, 3, 3], 161, 0x8e390c3c6ef2d491),
    (&[3, 6], 152, 0x8622c369e98fec70),
    (&[8, 2, 1, 8, 5], 304, 0xa1cb7d77e81a694e),
    (&[4, 4, 8, 8, 7], 360, 0x5d7ff57dd1aba1da),
    (&[3, 4, 3, 7, 1, 2], 280, 0xdfc026ba31fc70ba),
    (&[1, 5], 128, 0x46f059ce4d604e4f),
    (&[5], 110, 0xaf33e2813826a227),
    (&[7, 7, 7, 8], 335, 0x55314b049db1be7a),
    (&[6, 2], 144, 0x5b92828fde0ed173),
    (&[3], 93, 0x56c68f8f5ef56ce3),
    (&[4, 5, 7, 5], 270, 0xfaf979cab8e1a1ac),
    (&[7, 6, 7, 4], 294, 0x276b30114dff7f19),
    (&[1, 5, 3], 162, 0xcd60250d2c29eb24),
    (&[6, 2, 4, 5, 5, 2], 314, 0x5790bc30070a3505),
    (&[8], 134, 0x2811e2fd39b05c4a),
    (&[8, 2, 6, 2, 7, 3], 346, 0xd79d7c8e0f5f63ef),
    (&[5], 110, 0xaf33e2813826a227),
    (&[7, 2, 1, 1], 188, 0xf09555bc8fd65834),
    (&[6, 5, 4, 1], 229, 0x78d8bfdda48087b8),
    (&[1, 2, 2], 129, 0xc5ae57f20ea62ccf),
    (&[1, 4, 7, 5, 5], 288, 0x9adb1115f1aeb1c0),
    (&[1, 6], 136, 0x58a1d873d8f820c6),
    (&[6, 3, 7], 219, 0xc72bb694b862d916),
    (&[8, 7, 2, 5], 278, 0x6e34fa77497fc2ca),
    (&[4, 5, 7, 5], 270, 0xfaf979cab8e1a1ac),
    (&[5, 6, 1, 7, 6], 313, 0x2aa02501fa4e7ef8),
    (&[7], 126, 0x840d282f46cc0f7f),
    (&[3, 1, 6, 8, 6], 304, 0x708b0c920e9629a2),
    (&[6, 5, 8, 1, 1, 1], 298, 0x5de550fe6a630a7b),
    (&[5, 8, 5], 236, 0xea8cec07ee4ded66),
    (&[6, 3, 6, 3, 6], 304, 0xe1cc72006e26119c),
    (&[5, 5, 7], 228, 0x32225444a6290979),
    (&[1], 77, 0x00e42188d5aa03f6),
    (&[3, 5, 4, 5, 4], 279, 0x3fa0fcbd8688a5b8),
    (&[3, 7, 2], 186, 0x4bb6815368a07c7c),
    (&[6], 118, 0xb65422fee1700e6c),
    (&[4, 8, 3], 210, 0xfe5aee8e47ae04ed),
    (&[6], 118, 0xb65422fee1700e6c),
    (&[4, 8, 5, 4, 2, 1], 313, 0xf2c5eb7079179402),
    (&[4, 6, 3, 5, 6], 304, 0x85a72fc15efe91f2),
    (&[2, 6, 3, 7, 5, 5], 347, 0x44e88658a7e55412),
    (&[6, 7, 5, 7], 303, 0xe06fa97b4ed6affc),
    (&[7, 1, 7, 3, 4], 287, 0xfdeed7891d156e69),
    (&[8], 134, 0x2811e2fd39b05c4a),
    (&[7, 4, 1, 8, 5], 312, 0x5a9e2cd1015a2c86),
    (&[6, 4, 2, 5, 2], 263, 0xda2a93514c847f40),
    (&[1, 1], 95, 0xfdcaeb937ba7db41),
    (&[4, 7, 1, 1, 8, 2], 305, 0xffa0509ba3ab0c22),
    (&[5, 4], 152, 0x4b14f9bc0e4410a9),
];

/// Lo stesso per `gp107_gr`: ogni disposizione possibile.
const SMALL: &[(&[u32], usize, u64)] = &[
    (&[1], 74, 0x6defab785bad39f6),
    (&[2], 82, 0x61e6f62d99b869e9),
    (&[3], 90, 0x2a5119d55c295191),
    (&[1, 1], 92, 0x177f8c8b370a1141),
    (&[1, 2], 100, 0x48f4674056547a29),
    (&[1, 3], 108, 0xe13dccb296224c99),
    (&[2, 1], 100, 0x28af6908a12eae6b),
    (&[2, 2], 108, 0x8bb5c883b35374df),
    (&[2, 3], 116, 0x7f64fd925b0b3d3b),
    (&[3, 1], 108, 0x61567c20da5f4ef5),
    (&[3, 2], 116, 0x42fa6741b32d1c47),
    (&[3, 3], 124, 0x69ea2179d5b86076),
];

/// Lo stesso per `gm200_gr`: GTX Titan X, 980 Ti, 980, 970, 960 e 950, poi a caso.
const MAXWELL: &[(&[u32], usize, u64)] = &[
    (&[4, 4, 4, 4, 4, 4], 317, 0x29ffcc81e35b7fe5),
    (&[4, 4, 4, 4, 3, 3], 301, 0xb0910aad60b83b5d),
    (&[4, 4, 4, 4], 231, 0xff95e67f51f63cb7),
    (&[4, 4, 4, 1], 206, 0xa26d308355f9d7e1),
    (&[3, 3, 3, 4], 207, 0x6d561ff952ebe667),
    (&[4, 4], 145, 0xefe59ca210148548),
    (&[3, 3], 129, 0xa55c44bdbd40b326),
    (&[4, 3], 137, 0x03b4eb81a648e6fb),
    (&[2], 85, 0xddb164eacd2073f5),
    (&[1], 77, 0x6f4b001aa1d4db5d),
    (&[1, 2, 2, 4], 172, 0x4d1c929435eadf15),
    (&[3, 1, 2, 3], 173, 0xa758c8f3ca8aac77),
    (&[1, 4, 1, 4], 181, 0x5f8f77d121fd7e54),
    (&[3, 2, 2, 2, 3, 2], 233, 0x957cf820c20505e9),
    (&[2, 3], 120, 0x46bfb7bc27da757b),
    (&[4, 2, 3, 3], 198, 0xfc6d7a1d7fea76d1),
    (&[4, 1], 120, 0xc6f6460548d1f944),
    (&[3, 1, 4, 4], 198, 0xe1d0a2100aea7e63),
    (&[2, 4, 3], 163, 0xb46c4f19221891b8),
    (&[4], 102, 0x49d801b91ce3ef8a),
    (&[2, 4, 4, 4, 3], 249, 0x3ad8458e1b1d028c),
    (&[4, 1, 3, 2, 1, 2], 225, 0x3d3bea1079a58119),
    (&[4, 1, 4, 3, 3], 233, 0xf169d5bf1ee269c1),
    (&[4, 1, 4], 163, 0x7e77bd8fa52dcb43),
];

struct Rec(String, usize);
impl Bar for Rec {
    fn rd(&mut self, a: u32) -> u32 {
        a.wrapping_mul(2_654_435_761) ^ a >> 7 ^ 0x5a5a_1234
    }
    fn wr(&mut self, a: u32, v: u32) {
        self.0 += &format!("({a:#x}, {v:#x}),\n");
        self.1 += 1;
    }
    fn wait_idle(&mut self) -> bool {
        true
    }
    fn poll(&mut self, _: u32, _: fn(u32) -> bool) -> Option<u32> {
        None
    }
}

fn topo(chip: Chip, tpc: &[u32]) -> Topo {
    Topo::read(chip, |r| match r {
        0x40_9604 => tpc.len() as u32,
        0x12_006c => 4,
        _ => (0..tpc.len())
            .find_map(|g| match r - gpc_unit(g, 0).min(r) {
                0x2608 => Some(tpc[g]),
                0x0c30 if chip == GM200 => Some((1 << tpc[g].min(2)) - 1),
                0x0c34 if chip == GM200 => Some(((1 << tpc[g]) - 1) & !3),
                0x0c30 => Some((1 << tpc[g].min(4)) - 1),
                0x0c34 => Some(((1 << tpc[g]) - 1) >> 4),
                _ => None,
            })
            .unwrap_or(0),
    })
    .unwrap()
}

#[test]
fn come_nouveau() {
    let nonctx = [(0x40_0804, 0x11), (0x40_6500, 0x22), (0x41_8800, 0x33)];
    let all = [(GP104, CASES), (GP107, SMALL), (GM200, MAXWELL)];
    for (chip, &(tpc, n, h)) in all.iter().flat_map(|(c, l)| l.iter().map(|l| (*c, l))) {
        let mut b = Rec(String::new(), 0);
        gr(&mut b, &topo(chip, tpc), nonctx.into_iter()).unwrap();
        let fnv = b.0.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, c| (h ^ c as u64).wrapping_mul(0x100_0000_01b3));
        assert_eq!((b.1, fnv), (n, h), "{tpc:?}\n{}", b.0);
    }
}

#[test]
fn occupato() {
    struct Busy;
    impl Bar for Busy {
        fn rd(&mut self, _: u32) -> u32 { 0 }
        fn wr(&mut self, _: u32, _: u32) {}
        fn wait_idle(&mut self) -> bool { false }
        fn poll(&mut self, _: u32, _: fn(u32) -> bool) -> Option<u32> { None }
    }
    assert!(gr(&mut Busy, &topo(GP104, &[5, 5]), core::iter::empty()).is_err());
}

/// FECS finto: pronto dopo l'avvio, risponde ai metodi di misura in `0x409800`.
struct Fecs(Vec<(u32, u32)>, u32);
impl Bar for Fecs {
    fn rd(&mut self, a: u32) -> u32 {
        if a == 0x40_9100 { 0x40 } else { 0 }
    }
    fn wr(&mut self, a: u32, v: u32) {
        self.0.push((a, v));
        self.1 = match (a, v) {
            (0x40_9130, 2) => 1,
            (0x40_9504, 0x10) => 0x4_0000,
            (0x40_9504, 0x16) => 0x1000,
            (0x40_9504, 0x25) => 0x200,
            (0x40_9800, 0) => 0,
            _ => self.1,
        };
    }
    fn wait_idle(&mut self) -> bool {
        true
    }
    fn poll(&mut self, a: u32, ok: fn(u32) -> bool) -> Option<u32> {
        assert_eq!(a, 0x40_9800);
        Some(self.1).filter(|&v| ok(v))
    }
}

#[test]
fn avvio_fecs() {
    let mut b = Fecs(Vec::new(), 0);
    assert_eq!(ctxctl(&mut b), Ok(Sizes { image: 0x4_0000, zcull: 0x1000, pm: 0x200 }));
    // GPCCS senza alias (0x100), FECS con alias (0x130), come `nvkm_falcon_v1_start`.
    let w = &b.0;
    assert_eq!(w[..6], [(0x40_9800, 0), (0x41_a10c, 0), (0x40_910c, 0), (0x41_a100, 2), (0x40_9130, 2), (0x40_9800, 0)]);
    assert_eq!(w[6..8], [(0x40_9500, 0x7fff_ffff), (0x40_9504, 0x21)]);
    assert_eq!(w.len(), 8 + 9);
    // FECS che non parte.
    struct Morto;
    impl Bar for Morto {
        fn rd(&mut self, _: u32) -> u32 { 0 }
        fn wr(&mut self, _: u32, _: u32) {}
        fn wait_idle(&mut self) -> bool { true }
        fn poll(&mut self, _: u32, _: fn(u32) -> bool) -> Option<u32> { None }
    }
    assert!(ctxctl(&mut Morto).is_err());
}
