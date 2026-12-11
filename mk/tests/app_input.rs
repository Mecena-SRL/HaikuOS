//! Tasti alle app: solo con `INPUT`, in ordine, `Ok` a coda vuota, coda limitata.
use haiku_caps::Caps;
use haiku_mk::bus::Bus;
use haiku_mk::ledger::{Ledger, Res};
use haiku_mk::sandbox::{input_with, AppManifest, Call, Deny, Keys, Reply, Sandboxes};
use haiku_mk::userland::Monolith;

struct Two(Vec<u32>);
impl Keys for Two {
    fn next(&mut self, _app: u8) -> Option<u32> {
        (!self.0.is_empty()).then(|| self.0.remove(0))
    }
}

fn launch(caps: Caps) -> Sandboxes<4> {
    let r = |c, ram| Res { cpu_threads: c, gpu_pct: 0, ram_kb: ram, vram_kb: 0 };
    let mut q = Ledger::<4>::new(r(8, 1 << 20), 10, Res::default());
    let mut bus = Bus::<4, 4>::new(4);
    let mut sb = Sandboxes::<4>::default();
    let m = AppManifest { name: "tasti", caps, min: r(1, 64), max: r(1, 64) };
    sb.launch(&mut q, &mut bus, 1, &m).unwrap();
    sb
}

#[test]
fn tasti_in_ordine_poi_ok() {
    let sb = launch(Caps::INPUT);
    let mut k = Two(vec![b'a' as u32, b'b' as u32]);
    assert_eq!(input_with(&sb, &mut k, 1), Reply::Key(b'a' as u32));
    assert_eq!(input_with(&sb, &mut k, 1), Reply::Key(b'b' as u32));
    assert_eq!(input_with(&sb, &mut k, 1), Reply::Ok);
}

#[test]
fn senza_permesso_niente_tasti() {
    let sb = launch(Caps::DISPLAY);
    let mut k = Two(vec![1]);
    assert_eq!(input_with(&sb, &mut k, 1), Reply::Denied(Deny::NoPerm));
    assert_eq!(k.0, vec![1]);
    assert_eq!(input_with(&sb, &mut k, 2), Reply::Denied(Deny::UnknownApp));
}

#[test]
fn codifica_round_trip() {
    assert_eq!(Call::decode(&Call::Input.encode()), Some(Call::Input));
    let r = Reply::Key(0x1F600);
    assert_eq!(Reply::decode(&r.encode()), Some(r));
}

#[test]
fn coda_limitata_e_svuotata() {
    let mut m = Monolith::new(Res { cpu_threads: 4, gpu_pct: 100, ram_kb: 1 << 16, vram_kb: 0 });
    assert!((0..16).all(|i| m.keys.push(1, i)));
    assert!(!m.keys.push(1, 99));
    assert_eq!(m.keys.next(1), Some(0));
    m.keys.clear(1);
    assert_eq!(m.keys.next(1), None);
    assert!(!m.keys.push(200, 1));
}

#[test]
fn ora_senza_permesso() {
    let r = |c, ram| Res { cpu_threads: c, gpu_pct: 0, ram_kb: ram, vram_kb: 0 };
    let mut m = Monolith::new(r(8, 1 << 20));
    m.clock = (1234, 3600);
    let man = AppManifest { name: "ora", caps: Caps::none(), min: r(1, 64), max: r(1, 64) };
    assert!(m.launch(1, &man));
    assert_eq!(Call::decode(&Call::Time.encode()), Some(Call::Time));
    let t = Reply::Time { ms: 1234, day_s: 3600 };
    assert_eq!(Reply::decode(&t.encode()), Some(t));
}
