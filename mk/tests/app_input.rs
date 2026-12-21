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
    m.clock = (1234, 3600, [26, 12, 11]);
    let man = AppManifest { name: "ora", caps: Caps::none(), min: r(1, 64), max: r(1, 64) };
    assert!(m.launch(1, &man));
    assert_eq!(Call::decode(&Call::Time.encode()), Some(Call::Time));
    let t = Reply::Time { ms: 1234, day_s: 3600, date: [26, 12, 11] };
    assert_eq!(Reply::decode(&t.encode()), Some(t));
}

#[test]
fn comandi_di_disegno() {
    use haiku_mk::sandbox::draw_with_data;
    let r = |c, ram| Res { cpu_threads: c, gpu_pct: 0, ram_kb: ram, vram_kb: 0 };
    let mut m = Monolith::new(r(8, 1 << 20));
    let man = |caps| AppManifest { name: "disegno", caps, min: r(1, 64), max: r(1, 64) };
    assert!(m.launch(1, &man(Caps::DISPLAY)));
    assert!(m.launch(2, &man(Caps::none())));
    let page = [7u8; 64];
    let p = Call::Paint { len: 5 };
    assert_eq!(Call::decode(&p.encode()), Some(p));
    assert_eq!(draw_with_data(&m.sb, &mut m.win, 1, p, &page), Reply::Ok);
    assert_eq!(&m.win.0[1][..7], &[5, 0, 7, 7, 7, 7, 7]);
    assert_eq!(draw_with_data(&m.sb, &mut m.win, 2, p, &page), Reply::Denied(Deny::NoPerm));
    assert_eq!(draw_with_data(&m.sb, &mut m.win, 1, Call::Paint { len: 65 }, &page), Reply::Denied(Deny::BadCall));
    assert_eq!(draw_with_data(&m.sb, &mut m.win, 1, Call::Paint { len: 0 }, &page), Reply::Denied(Deny::BadCall));
}

#[test]
fn misure_dal_file() {
    use haiku_mk::userland::layout;
    // Codice dall'inizio, dati dalla pagina dopo: le misure vengono dall'ELF.
    let (c, d) = layout(include_bytes!("../../apps/bin/calendario-x86_64.elf"), haiku_elfload::EM_X86_64).unwrap();
    assert!(c >= 1 && d >= 2, "{c} {d}");
    assert_eq!(layout(include_bytes!("../../apps/bin/calendario-x86_64.elf"), haiku_elfload::EM_AARCH64), None);
    assert!(layout(&[0; 64], haiku_elfload::EM_X86_64).is_none());
}

#[test]
fn dichiarazione_dopo_i_comandi() {
    use haiku_mk::sandbox::draw_with_data;
    use haiku_mk::userland::DECL_AT;
    let r = |c, ram| Res { cpu_threads: c, gpu_pct: 0, ram_kb: ram, vram_kb: 0 };
    let mut m = Monolith::new(r(8, 1 << 20));
    assert!(m.launch(1, &AppManifest { name: "voci", caps: Caps::DISPLAY, min: r(1, 64), max: r(1, 64) }));
    let page = [9u8; 64];
    let d = Call::Declare { len: 3 };
    assert_eq!(Call::decode(&d.encode()), Some(d));
    assert_eq!(draw_with_data(&m.sb, &mut m.win, 1, d, &page), Reply::Ok);
    assert_eq!(&m.win.0[1][DECL_AT..DECL_AT + 5], &[3, 0, 9, 9, 9]);
    assert_eq!(draw_with_data(&m.sb, &mut m.win, 1, Call::Declare { len: 4097 }, &page), Reply::Denied(Deny::BadCall));
}

#[test]
fn file_servito_dal_kernel() {
    use haiku_mk::sandbox::KEY_FILE;
    let r = |c, ram| Res { cpu_threads: c, gpu_pct: 0, ram_kb: ram, vram_kb: 0 };
    let mut m = Monolith::new(r(8, 1 << 20));
    assert!(m.launch(1, &AppManifest { name: "file", caps: Caps::none(), min: r(1, 64), max: r(1, 64) }));
    let c = Call::File { op: 2, h: 0, off: 7, len: 300 };
    assert_eq!(Call::decode(&c.encode()), Some(c));
    let c = Call::File { op: 6, h: 0x1234, off: 0, len: 0 };
    assert_eq!(Call::decode(&c.encode()), Some(c), "handle a 16 bit");
    assert!(m.file_req(1).is_none());
    m.files[1].req = (1, 0, 5);
    m.files[1].n = 2;
    assert_eq!(m.file_req(1), Some((1, 0, 5, &[0u8, 0][..])));
    assert!(m.file_req(1).is_none(), "una richiesta si serve una volta");
    m.file_answer(1, Some(b"ciao"));
    m.file_answer(1, None);
    use haiku_mk::sandbox::Keys;
    assert_eq!((m.keys.next(1), m.keys.next(1)), (Some(KEY_FILE | 4), Some(KEY_FILE | 0xFFFF)));
}
