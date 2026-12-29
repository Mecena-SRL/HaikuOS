//! Parti del contesto di GR che dipendono dalla topologia, confrontate con l'originale C di
//! nouveau (`gf100_grctx_generate_floorsweep` con le funzioni `gp104_grctx`; tutto
//! `gf100_grctx_generate_main` anche con quelle degli altri chip).
use haiku_nvgr::ctx::{attrib_cb_size, floorsweep, main, Bufs};
use haiku_nvgr::init::Bar;
use haiku_nvgr::topo::{gpc_unit, Chip, Topo, GM200, GP102, GP104, GP107};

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
        Some(0)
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

/// Come `CASES`, per `gf100_grctx_generate_main` con liste finte.
const MAIN: &[(&[u32], usize, u64)] = &[
    (&[5, 5], 169, 0x9dca198ea2b0cc44),
    (&[5, 4], 159, 0xcbf377aa9e9d3079),
    (&[4, 4, 4, 4], 188, 0xaa57a6956a587b5d),
    (&[4, 4], 148, 0x7978c5cdfd213cf4),
    (&[6, 6, 6, 6], 242, 0x4a4328999992fb83),
    (&[4, 4, 4, 4, 4, 4], 228, 0x7589ba4f294b6273),
    (&[5, 5, 5, 5, 5, 5], 290, 0x0e5e272390ee00cd),
    (&[3], 125, 0xd7d22960fd5d00c5),
    (&[1], 119, 0x04c1202000fe80d4),
    (&[8, 8, 8, 8, 8, 8], 348, 0x1d160b608408067e),
    (&[2, 3], 139, 0x0d3ad680a8c2fea6),
    (&[3, 3, 3], 159, 0x3ed8f212a532ed25),
    (&[3, 6], 159, 0xaee86ab5cd0184ee),
    (&[8, 2, 1, 8, 5], 242, 0xf42daa4ab79fb7d5),
    (&[4, 4, 8, 8, 7], 265, 0x138124f58ab11bd7),
    (&[3, 4, 3, 7, 1, 2], 222, 0x2bced84840c2ef28),
    (&[1, 5], 149, 0xd691a2e486de2f6a),
    (&[5], 139, 0xab2a3ffaa3a0faac),
    (&[7, 7, 7, 8], 259, 0x6da1a0afab179d27),
    (&[6, 2], 155, 0x6cf585b8c5df6000),
    (&[3], 125, 0xd7d22960fd5d00c5),
    (&[4, 5, 7, 5], 226, 0xe9a48dd9eaef7825),
    (&[7, 6, 7, 4], 235, 0x1170b35265907886),
    (&[1, 5, 3], 166, 0xf2360c9fb33cd735),
    (&[6, 2, 4, 5, 5, 2], 249, 0x26644065842ee05f),
    (&[8], 148, 0x1d0ec07b45282fab),
    (&[8, 2, 6, 2, 7, 3], 262, 0xd3c1b770b92b8f0a),
    (&[5], 139, 0xab2a3ffaa3a0faac),
    (&[7, 2, 1, 1], 179, 0x5319debb6e90cbfe),
    (&[6, 5, 4, 1], 202, 0xa6d9a0dc0738f9b4),
    (&[1, 2, 2], 146, 0xaf2f1ccdfa7e539e),
    (&[1, 4, 7, 5, 5], 236, 0xe2d2c4e5e7cc895b),
    (&[1, 6], 152, 0x3102080dca1f4b49),
    (&[6, 3, 7], 195, 0x31efd984e1347539),
    (&[8, 7, 2, 5], 229, 0x416aea94b2bfb664),
    (&[4, 5, 7, 5], 226, 0xe9a48dd9eaef7825),
    (&[5, 6, 1, 7, 6], 253, 0x15d22f6d54fc348a),
    (&[7], 145, 0x5f8a1d88e76bd00d),
    (&[3, 1, 6, 8, 6], 242, 0xb78873624b64c661),
    (&[6, 5, 8, 1, 1, 1], 243, 0x53448a27a00b3705),
    (&[5, 8, 5], 209, 0xe98c0116da42437e),
    (&[6, 3, 6, 3, 6], 242, 0x4889b2b1adc5a970),
    (&[5, 5, 7], 206, 0x7ca64c339e76d3bc),
    (&[1], 119, 0x04c1202000fe80d4),
    (&[3, 5, 4, 5, 4], 226, 0x547dcc92857d164e),
    (&[3, 7, 2], 175, 0xac46caac5848a629),
    (&[6], 142, 0x979e5e77cf4cd9c0),
    (&[4, 8, 3], 185, 0x8d28bdc815cda9a3),
    (&[6], 142, 0x979e5e77cf4cd9c0),
    (&[4, 8, 5, 4, 2, 1], 242, 0xaac7cfd7b80c6c82),
    (&[4, 6, 3, 5, 6], 242, 0x4ae8e6e86884f851),
    (&[2, 6, 3, 7, 5, 5], 269, 0xde78486cb5807dfe),
    (&[6, 7, 5, 7], 246, 0x849ea544ee25455b),
    (&[7, 1, 7, 3, 4], 229, 0xf201ea91855274ab),
    (&[8], 148, 0x1d0ec07b45282fab),
    (&[7, 4, 1, 8, 5], 246, 0x0ab05ae67e8301d4),
    (&[6, 4, 2, 5, 2], 219, 0x609ec2ad56efd444),
    (&[1, 1], 129, 0x7abefd0960c779a0),
    (&[4, 7, 1, 1, 8, 2], 239, 0xd981d26a1c8c7c66),
    (&[5, 4], 159, 0xcbf377aa9e9d3079),
];

/// Gli altri chip: TPC per GPC, scritture, impronta, e byte del buffer degli attributi.
type Case = (&'static [u32], usize, u64, u32);
const OTHERS: [(Chip, &[Case]); 3] = [
    (
        GM200,
        &[
            (&[4, 4, 4, 4, 4, 4], 235, 0xc0d510a0b9e087d0, 5898240),
            (&[4, 4, 4, 4, 3, 3], 229, 0xd4e73cb87c1c73b2, 5406720),
            (&[4, 4, 4, 4], 187, 0xa39a4a74a8f165e1, 3932160),
            (&[4, 4, 4, 1], 173, 0x007ff52c25c0528e, 3194880),
            (&[3, 3, 3, 4], 178, 0x5859fbffb1fd9fba, 3194880),
            (&[4, 4], 139, 0x12ebce993eb3fda3, 1966080),
            (&[3, 3], 133, 0x1f4509c7c983d000, 1474560),
            (&[4, 3], 136, 0x58376d220b913551, 1720320),
            (&[2], 104, 0x67e8a89ef33a1e89, 491520),
            (&[1], 101, 0x658e5a1262e3e380, 245760),
            (&[1, 2, 2, 4], 150, 0xccfbb53dd2edb60a, 2211840),
            (&[3, 1, 2, 3], 155, 0x8b5fb528d69484f5, 2211840),
            (&[1, 4, 1, 4], 158, 0xde9dcfe2c59a2038, 2457600),
            (&[3, 2, 2, 2, 3, 2], 183, 0x48981d756ff347b8, 3440640),
            (&[2, 3], 125, 0x26fa7f343afef92b, 1228800),
            (&[4, 2, 3, 3], 169, 0x1974a49d11f0327b, 2949120),
            (&[4, 1], 125, 0xc7b79c15ce6b8361, 1228800),
            (&[3, 1, 4, 4], 169, 0xe99c574bf2f51b02, 2949120),
            (&[2, 4, 3], 149, 0x98fbd809da70195b, 2211840),
            (&[4], 115, 0x222bf85fed413457, 983040),
            (&[2, 4, 4, 4, 3], 197, 0x6f2c3731cf152cfd, 4177920),
            (&[4, 1, 3, 2, 1, 2], 180, 0x9475eff8e94b8198, 3194880),
            (&[4, 1, 4, 3, 3], 190, 0xe719a9cdb7303eaf, 3686400),
            (&[4, 1, 4], 149, 0x23de71244ae19663, 2211840),
        ],
    ),
    (
        GP102,
        &[
            (&[5, 5, 5, 5, 5, 5], 291, 0x1f9e774fbd93bcf2, 9824256),
            (&[5, 5, 5, 5, 4, 4], 270, 0xf025c55e8770b228, 9627648),
            (&[5, 4, 5, 5, 5, 5], 281, 0x6a3fa2d192550cc1, 9725952),
            (&[5, 5, 5, 5, 5], 261, 0xeee39bb1eda02ac0, 8186880),
            (&[4, 5, 3, 5, 5], 237, 0xcbc846b259c8006c, 7891968),
        ],
    ),
    (
        GP107,
        &[
            (&[1], 119, 0x842cad58803f5aa4, 217728),
            (&[2], 122, 0x00eef02ef6ba96d9, 435456),
            (&[3], 125, 0x30fcb7fed58e4c00, 653184),
            (&[1, 1], 129, 0x66b49472d618a5b1, 435456),
            (&[1, 2], 132, 0xf5d804c37f615201, 772608),
            (&[1, 3], 135, 0xf43a4af6b8c2a2ac, 1109760),
            (&[2, 1], 132, 0x29afc5cb69a2dbb1, 772608),
            (&[2, 2], 135, 0xbe7b49be6f0c0052, 870912),
            (&[2, 3], 139, 0x323a887dec392789, 1208064),
            (&[3, 1], 135, 0xed1524ed7ff7e3f4, 1109760),
            (&[3, 2], 139, 0xcb3d3af5654d2461, 1208064),
            (&[3, 3], 142, 0x2c5d217e436dc04b, 1306368),
        ],
    ),
];

fn fnv(s: &str) -> u64 {
    s.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, c| (h ^ c as u64).wrapping_mul(0x100_0000_01b3))
}

#[test]
fn main_come_nouveau() {
    let ctx = [(0x40_4000, 0x11), (0x41_8800, 0x22), (0x50_4698, 0x33)];
    let bundle = [(0x1000, 7), (0x1004, 7), (0xe100, 0), (0x2_e100, 0), (0x1008, 9)];
    let m = |m: u32, class: u32, d: u32| (m << 14 | class, d);
    let method = [m(0x200, 0xc1c0, 5), m(0x204, 0xc1c0, 5), m(0x208, 0xc1c0, 6), m(0x300, 0xc197, 6), m(0x304, 0xc197, 8)];
    let bufs = Bufs { pagepool: 0x1_2345_6000, bundle: 0x1_0020_0000, attrib: 0x2_fff0_0000, extra: 0 };
    let others = OTHERS.iter().flat_map(|(c, l)| l.iter().map(|l| (*c, l.0, l.1, l.2)));
    for (chip, tpc, n, h) in MAIN.iter().map(|m| (GP104, m.0, m.1, m.2)).chain(others) {
        let mut b = Rec(String::new(), 0);
        main(&mut b, &topo(chip, tpc), &bufs, ctx.into_iter(), bundle.into_iter(), core::iter::empty(), core::iter::empty(), method.into_iter()).unwrap();
        assert_eq!((b.1, fnv(&b.0)), (n, h), "{tpc:?}\n{}", b.0);
    }
}

#[test]
fn misure() {
    for (chip, list) in OTHERS {
        list.iter().for_each(|l| assert_eq!(attrib_cb_size(&topo(chip, l.0)), l.3, "{:?}", l.0));
    }
}

#[test]
fn come_nouveau() {
    for &(tpc, n, h) in CASES {
        let mut b = Rec(String::new(), 0);
        floorsweep(&mut b, &topo(GP104, tpc));
        let fnv = b.0.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, c| (h ^ c as u64).wrapping_mul(0x100_0000_01b3));
        assert_eq!((b.1, fnv), (n, h), "{tpc:?}\n{}", b.0);
    }
}

/// FECS che risponde sempre `stat` in `0x409800`.
struct Stat(u32, Vec<(u32, u32)>);
impl Bar for Stat {
    fn rd(&mut self, _: u32) -> u32 {
        !0
    }
    fn wr(&mut self, a: u32, v: u32) {
        self.1.push((a, v));
    }
    fn wait_idle(&mut self) -> bool {
        true
    }
    fn poll(&mut self, _: u32, ok: fn(u32) -> bool) -> Option<u32> {
        Some(self.0).filter(|&s| ok(s))
    }
}

#[test]
fn bind_e_save() {
    use haiku_nvgr::ctx::{bind, save};
    let mut b = Stat(0x10, Vec::new());
    assert_eq!(bind(&mut b, 0x8000_0123), Ok(()));
    assert_eq!(b.1, [(0x40_9800, !0x30), (0x40_9500, 0x8000_0123), (0x40_9504, 3)]);
    assert!(bind(&mut Stat(0x30, Vec::new()), 1).is_err());
    assert!(bind(&mut Stat(0, Vec::new()), 1).is_err());
    let mut b = Stat(1, Vec::new());
    assert_eq!(save(&mut b, 0x8000_0123), Ok(()));
    assert_eq!(b.1, [(0x40_9800, !3), (0x40_9500, 0x8000_0123), (0x40_9504, 9), (0x40_9b00, 0x7fff_ffff)]);
    assert!(save(&mut Stat(3, Vec::new()), 1).is_err());
}
