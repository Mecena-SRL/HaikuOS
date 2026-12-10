//! Parti del contesto di GR che dipendono dalla topologia, confrontate con l'originale C di
//! nouveau (`gf100_grctx_generate_floorsweep` con le funzioni `gp104_grctx`).
use haiku_nvgr::ctx::floorsweep;
use haiku_nvgr::init::Bar;
use haiku_nvgr::topo::{gpc_unit, Topo};

/// (TPC per GPC, numero di scritture del C, FNV-1a 64 del testo "(0xa, 0xv),\n" del C).
const CASES: &[(&[u32], usize, u64)] = &[
    (&[5, 5], 90, 0x47e860146b8b6fc8),
    (&[5, 4], 87, 0xb9e2e5f40593b767),
    (&[4, 4, 4, 4], 109, 0x13977aa29d122812),
    (&[4, 4], 83, 0x6584e3e0fb8ce8de),
    (&[6, 6, 6, 6], 135, 0xcf48570811e0cb66),
    (&[4, 4, 4, 4, 4, 4], 135, 0x84c16cc9e1054a95),
    (&[5, 5, 5, 5, 5, 5], 155, 0xc4d721cff0a5361d),
    (&[3], 67, 0x178c2478918c3188),
    (&[1], 61, 0x1a8c6ab549493912),
    (&[8, 8, 8, 8, 8, 8], 213, 0xf194dbeba185db5b),
    (&[2, 3], 74, 0x0a8fe35b96bec139),
    (&[3, 3, 3], 87, 0x9d575ba1faead6be),
    (&[3, 6], 87, 0x3c9dddc05cbe1016),
    (&[8, 2, 1, 8, 5], 135, 0xe9419d7ab7154e67),
    (&[4, 4, 8, 8, 7], 158, 0x465038e11aeeb1e5),
    (&[3, 4, 3, 7, 1, 2], 122, 0x7120d78aacf8361f),
    (&[1, 5], 77, 0x86359e75abea4e6e),
    (&[5], 74, 0xe89d07e9ec017a6f),
    (&[7, 7, 7, 8], 152, 0x729145353d2b35ff),
    (&[6, 2], 83, 0x08360eaab00ac85b),
    (&[3], 67, 0x178c2478918c3188),
    (&[4, 5, 7, 5], 126, 0x41c79e4729796bcf),
    (&[7, 6, 7, 4], 135, 0x865766c5e60d8c49),
    (&[1, 5, 3], 87, 0xd7ff02c4584a1a34),
    (&[6, 2, 4, 5, 5, 2], 135, 0xcb5db9eabeb9765e),
    (&[8], 83, 0xc54da99fbaa26b9e),
    (&[8, 2, 6, 2, 7, 3], 148, 0x50aa92a251ed811a),
    (&[5], 74, 0xe89d07e9ec017a6f),
    (&[7, 2, 1, 1], 93, 0xf0b9b64b2e264914),
    (&[6, 5, 4, 1], 109, 0x0c2b46801b4561e0),
    (&[1, 2, 2], 74, 0x2cb6ece81bb49a52),
    (&[1, 4, 7, 5, 5], 129, 0xcfd657c2d744b9d5),
    (&[1, 6], 80, 0xa53e0158a7b56f4b),
    (&[6, 3, 7], 109, 0x9609b863f4803787),
    (&[8, 7, 2, 5], 129, 0xfcfa5e5d215849b1),
    (&[4, 5, 7, 5], 126, 0x41c79e4729796bcf),
    (&[5, 6, 1, 7, 6], 139, 0x02a6070491fa2289),
    (&[7], 80, 0x0850bafc2789f8db),
    (&[3, 1, 6, 8, 6], 135, 0xafc59ada2a58af88),
    (&[6, 5, 8, 1, 1, 1], 129, 0x0560b92a99bf2166),
    (&[5, 8, 5], 116, 0xbc7905af1dd991e7),
    (&[6, 3, 6, 3, 6], 135, 0x18c6f96720427903),
    (&[5, 5, 7], 113, 0x4eaf4825d24249db),
    (&[1], 61, 0x1a8c6ab549493912),
    (&[3, 5, 4, 5, 4], 126, 0x248f1b2a60c26127),
    (&[3, 7, 2], 96, 0xce00ffa75133a9b8),
    (&[6], 77, 0x5d1a48d6a17f6d49),
    (&[4, 8, 3], 106, 0x7ae2d8077bc26814),
    (&[6], 77, 0x5d1a48d6a17f6d49),
    (&[4, 8, 5, 4, 2, 1], 135, 0xdf714edf9068f1e1),
    (&[4, 6, 3, 5, 6], 135, 0xa98e0aa5c85e15af),
    (&[2, 6, 3, 7, 5, 5], 148, 0x90d6f1b3eddb1fdc),
    (&[6, 7, 5, 7], 139, 0x987fe7b4d776f337),
    (&[7, 1, 7, 3, 4], 129, 0x9af5f400a0c6656d),
    (&[8], 83, 0xc54da99fbaa26b9e),
    (&[7, 4, 1, 8, 5], 139, 0xe2cae9042aeb83d4),
    (&[6, 4, 2, 5, 2], 119, 0xa4cc56e837e9138d),
    (&[1, 1], 64, 0x9f7bc5d5e9be7192),
    (&[4, 7, 1, 1, 8, 2], 132, 0x8e1a663a4ff5d363),
    (&[5, 4], 87, 0xb9e2e5f40593b767),
];

struct Rec(String, usize);
impl Bar for Rec {
    fn rd(&mut self, _: u32) -> u32 {
        0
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

fn topo(tpc: &[u32]) -> Topo {
    Topo::read(|r| match r {
        0x40_9604 => tpc.len() as u32,
        0x12_006c => 4,
        _ => (0..tpc.len())
            .find_map(|g| match r - gpc_unit(g, 0).min(r) {
                0x2608 => Some(tpc[g]),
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
    for &(tpc, n, h) in CASES {
        let mut b = Rec(String::new(), 0);
        floorsweep(&mut b, &topo(tpc));
        let fnv = b.0.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, c| (h ^ c as u64).wrapping_mul(0x100_0000_01b3));
        assert_eq!((b.1, fnv), (n, h), "{tpc:?}\n{}", b.0);
    }
}
