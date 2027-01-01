//! Dischi ostili: metadati sbagliati ma con le impronte giuste (`guasti`), e byte a caso. Kintsugi può
//! rifiutarli o dare errore; non può andare in panico, girare a vuoto o chiedere memoria senza limite.
//! Una chiavetta infilata nel PC non deve poter fermare il sistema.
//!
//! `KINTSUGI_FUZZ=20000 KINTSUGI_SEED=5 cargo test --release -p kintsugi --test ostile`

use kintsugi::argon2::Params;
use kintsugi::dev::{BlockDevice, MemDev, Shared, BS};
use kintsugi::fs::*;
use kintsugi::{guasti, send};
use std::alloc::{GlobalAlloc, Layout, System};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

/// La richiesta di memoria più grande vista finora.
struct Watch;
fn big(n: usize) {
    if n > ALLOC_MAX && BIGGEST.fetch_max(n, Relaxed) <= ALLOC_MAX {
        // Dice chi l'ha chiesta. Il panico ferma il giro prima che finisca la memoria della macchina.
        eprintln!("memoria chiesta: {n}\n{}", std::backtrace::Backtrace::force_capture());
        if n > 4 << 30 {
            panic!("memoria senza limite");
        }
    }
}
static BIGGEST: AtomicUsize = AtomicUsize::new(0);
unsafe impl GlobalAlloc for Watch {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        big(l.size());
        System.alloc(l)
    }
    unsafe fn alloc_zeroed(&self, l: Layout) -> *mut u8 {
        big(l.size());
        System.alloc_zeroed(l)
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, n: usize) -> *mut u8 {
        big(n);
        System.realloc(p, l, n)
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        System.dealloc(p, l)
    }
}
#[global_allocator]
static A: Watch = Watch;
/// Quanto può volere al massimo la password più costosa che si accetta (`argon2::Params::check`).
const ALLOC_MAX: usize = 256 << 20;

struct Rnd(u64);
impl Rnd {
    fn n(&mut self, m: usize) -> usize {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((z ^ (z >> 31)) % m.max(1) as u64) as usize
    }
}

const BLOCKS: u64 = 4 * 256;
const KDF: Option<Params> = Some(Params { t: 1, m: 8, p: 1 });

/// Un pool piccolo con un po' di tutto.
fn sample(kind: usize) -> Vec<Vec<u8>> {
    let devs: Vec<Shared> = (0..[1, 2, 4][kind]).map(|_| Shared::new(BLOCKS)).collect();
    let mut p = Pool::format(devs.iter().map(|d| Box::new(d.clone()) as Box<dyn BlockDevice>).collect(), b"ostile").unwrap();
    let props = [Props::default(), Props { copies: 2, dedup: true, ..Props::default() }, Props { parity: 1, ..Props::default() }][kind];
    let a = p.create_fs("a", FsOpts { props, ..Default::default() }).unwrap();
    let data: Vec<u8> = (0..150_000u32).map(|i| (i.wrapping_mul(2_654_435_761) >> 13) as u8).collect();
    p.write_file(a, "/grande", &data).unwrap();
    p.write_file(a, "/piccolo", b"ciao").unwrap();
    p.mkdir_all(a, "/d/e").unwrap();
    for i in 0..40 {
        p.write_file(a, &format!("/d/e/{i}"), &data[i..i + i * 40]).unwrap();
    }
    p.symlink(a, "/link", "/d/e/1").unwrap();
    p.link(a, "/piccolo", "/altro").unwrap();
    p.clone_file(a, "/grande", "/copia").unwrap();
    p.set_xattr(a, "/piccolo", "colore", b"rosso").unwrap();
    p.set_acl(a, "/d", &[kintsugi::acl::Ace::new(true, kintsugi::acl::Who::Everyone, 7)]).ok();
    p.set_limits(a, 3 << 20, 0).unwrap();
    // Un volume cifrato e una cassaforte: i costi della password si leggono prima di poterla provare.
    let c = p.create_fs("c", FsOpts { passphrase: Some(b"chiave"), kdf: KDF, ..Default::default() }).unwrap();
    p.write_file(c, "/nascosto", &data[..9000]).unwrap();
    p.mkdir(a, "/cassa").unwrap();
    p.seal(a, "/cassa", b"chiave", KDF).unwrap();
    p.write_file(a, "/cassa/dentro", &data[..9000]).unwrap();
    let s = p.snapshot(a, "s").unwrap();
    p.write_file(a, "/grande", &data[5..100_000]).unwrap();
    p.clone_snapshot(s, "b").unwrap();
    p.sync().unwrap();
    drop(p);
    devs.iter().map(image).collect()
}

fn image(d: &Shared) -> Vec<u8> {
    let mut b = vec![0; d.blocks() as usize * BS];
    d.clone().read(0, &mut b).unwrap();
    b
}

fn load(img: &[Vec<u8>]) -> Vec<Shared> {
    img.iter()
        .map(|b| {
            let mut d = MemDev::new((b.len() / BS) as u64);
            d.write(0, b).unwrap();
            Shared::from(d)
        })
        .collect()
}

fn mount(d: &[Shared]) -> Option<Pool> {
    Pool::mount(d.iter().map(|d| Some(Box::new(d.clone()) as Box<dyn BlockDevice>)).collect(), b"m").ok()
}

/// Cambia qualche byte, o ci mette un numero estremo.
fn spoil(r: &mut Rnd, b: &mut Vec<u8>) {
    for _ in 0..1 + r.n(3) {
        if b.is_empty() {
            return;
        }
        // Metà delle volte vicino all'inizio: lì stanno i conteggi.
        let at = if r.n(3) == 0 { r.n(b.len().min(24)) } else { r.n(b.len()) };
        match r.n(6) {
            0 => b[at] ^= 1 << r.n(8),
            1 => b[at] = r.n(256) as u8,
            2 => {
                let v = [0u64, 1, u64::MAX, u64::MAX - 1, i64::MAX as u64, 1 << 63, 1 << 32, 1 << 48, u32::MAX as u64][r.n(9)].to_le_bytes();
                let n = [1, 2, 4, 8][r.n(4)].min(b.len() - at);
                b[at..at + n].copy_from_slice(&v[..n]);
            }
            3 => {
                // Un pezzo copiato da un'altra parte dello stesso nodo.
                let (from, n) = (r.n(b.len()), 1 + r.n(80));
                let n = n.min(b.len() - at).min(b.len() - from);
                b.copy_within(from..from + n, at);
            }
            4 => b[at] = b[at].wrapping_add(1),
            _ => b[at] = b[at].wrapping_sub(1),
        }
    }
}

fn visit(p: &mut Pool, ds: DsId, dir: &str, depth: usize, out: &mut Vec<(String, FileType)>) {
    if depth > 6 || out.len() > 300 {
        return;
    }
    for e in p.readdir(ds, dir).unwrap_or_default() {
        let path = format!("{}/{}", dir.trim_end_matches('/'), e.name);
        out.push((path.clone(), e.ftype));
        if e.ftype == FileType::Dir {
            visit(p, ds, &path, depth + 1, out);
        }
    }
}

/// Il recupero d'emergenza, che non si fida di niente.
fn salvage(d: &[Shared]) {
    let devs = d.iter().map(|d| Some(Box::new(d.clone()) as Box<dyn BlockDevice>)).collect();
    let Ok(mut r) = kintsugi::rescue::Rescue::open(devs, None, b"r") else { return };
    for ds in r.pool.datasets().iter().take(8).map(|i| i.id) {
        let _ = r.pool.load_key(ds, b"chiave");
        let _ = r.mend(ds);
        let _ = r.pool.unlock(ds, "/cassa", b"chiave");
        let mut all = Vec::new();
        visit(&mut r.pool, ds, "/", 0, &mut all);
        for (path, _) in &all {
            if let Ok(ino) = r.pool.lookup(ds, path) {
                let size = r.pool.stat(ds, ino).map_or(0, |s| s.size);
                let _ = r.read(ds, ino, 0, 200_000);
                let _ = r.read(ds, ino, size.saturating_sub(10), 100);
                let _ = r.read(ds, ino, u64::MAX - 5, 100);
            }
        }
    }
}

/// Tutto ciò che il sistema fa con un pool: leggere, scrivere, controllare, spostare.
fn exercise(d: &[Shared], r: &mut Rnd) -> bool {
    salvage(d);
    let Some(mut p) = mount(d) else { return false };
    let sets: Vec<(DsId, DsKind)> = p.datasets().into_iter().map(|i| (i.id, i.kind)).collect();
    for &(ds, kind) in sets.iter().take(8) {
        let _ = p.load_key(ds, b"chiave");
        let _ = p.unlock(ds, "/cassa", b"chiave");
        let mut all = Vec::new();
        visit(&mut p, ds, "/", 0, &mut all);
        for (path, t) in &all {
            if let Ok(ino) = p.lookup(ds, path) {
                let size = p.stat(ds, ino).map(|s| s.size).unwrap_or(0);
                let _ = p.read(ds, ino, 0, 200_000);
                let _ = p.read(ds, ino, size.saturating_sub(10), 100);
                let _ = p.read(ds, ino, u64::MAX - 5, 100);
            }
            if *t == FileType::Symlink {
                let _ = p.readlink(ds, path);
            }
            let _ = p.acl(ds, path);
            for x in p.list_xattr(ds, path).unwrap_or_default() {
                let _ = p.get_xattr(ds, path, &x);
            }
        }
        if kind == DsKind::Snapshot {
            continue;
        }
        for (path, t) in &all {
            match r.n(9) {
                0 => drop(p.unlink(ds, path)),
                1 => drop(p.rename(ds, path, "/nuovo nome")),
                2 if *t == FileType::File => drop(p.write_file(ds, path, &[7; 5000])),
                3 => {
                    if let Ok(i) = p.lookup(ds, path) {
                        let _ = p.write(ds, i, r.n(200_000) as u64, b"scritto");
                        let _ = p.truncate(ds, i, r.n(100_000) as u64);
                    }
                }
                4 => drop(p.clone_file(ds, path, "/clone")),
                5 => drop(p.rmdir(ds, path)),
                6 => drop(p.set_xattr(ds, path, "x", b"y")),
                _ => {}
            }
        }
        let _ = p.write_file(ds, "/ultimo", &[3; 70_000]);
        let _ = p.set_nocase(ds, true);
        let _ = p.sync();
    }
    // Dopo un errore in chiusura si rimonta, come fa il sistema.
    drop(p);
    let Some(mut p) = mount(d) else { return true };
    let _ = p.scrub();
    let _ = p.verify();
    let _ = p.maintain(50);
    let mut st = Default::default();
    for _ in 0..50 {
        if !p.defrag_step(&mut st).unwrap_or(false) {
            break;
        }
    }
    for &(ds, kind) in &sets {
        if kind == DsKind::Snapshot {
            let _ = send::send(&mut p, None, ds);
        }
    }
    let _ = p.gc();
    let _ = p.trim();
    let _ = p.sync();
    if d.len() > 1 {
        let _ = p.remove_device(0);
    }
    for &(ds, _) in sets.iter().rev() {
        let _ = p.destroy(ds);
    }
    let _ = p.sync();
    let _ = p.verify();
    true
}

fn rounds(n: usize) -> usize {
    std::env::var("KINTSUGI_FUZZ").ok().and_then(|v| v.parse().ok()).unwrap_or(n)
}
fn seed() -> u64 {
    std::env::var("KINTSUGI_SEED").ok().and_then(|v| v.parse().ok()).unwrap_or(1)
}

/// Esegue `f` per ogni giro; alla fine elenca i giri andati in panico o con troppa memoria.
fn run(name: &str, n: usize, mut f: impl FnMut(&mut Rnd) -> bool) {
    let mut bad = Vec::new();
    let mut open = 0;
    for i in 0..n {
        let s = seed().wrapping_mul(1_000_003) + i as u64;
        BIGGEST.store(0, Relaxed);
        let t = std::time::Instant::now();
        let ok = catch_unwind(AssertUnwindSafe(|| f(&mut Rnd(s))));
        guasti::set(None);
        let (big, ms) = (BIGGEST.load(Relaxed), t.elapsed().as_millis());
        open += matches!(ok, Ok(true)) as usize;
        if ok.is_err() || big > ALLOC_MAX || ms > 10_000 {
            bad.push((s, ok.is_err(), big, ms));
        }
    }
    println!("{name}: {n} dischi, {open} montati, {} difetti", bad.len());
    assert!(bad.is_empty(), "giri (seme, panico, memoria, ms): {:?}", &bad[..bad.len().min(20)]);
}

/// Nodi alterati e poi firmati con l'impronta giusta.
#[test]
fn forged_metadata() {
    let img: Vec<_> = (0..3).map(sample).collect();
    run("metadati falsi", rounds(1500), |r| {
        let d = load(&img[r.n(3)]);
        let mut p = mount(&d).unwrap();
        // Qualche scrittura, così i nodi si rifanno: uno, o tutti, passano dalle mani sbagliate.
        let ds = p.find("a").unwrap();
        for _ in 0..1 + r.n(4) {
            let _ = p.write_file(ds, &format!("/d/e/{}", r.n(45)), &[1; 3000][..r.n(3000)]);
        }
        let (mut skip, only) = (r.n(6), r.n(4) != 0);
        let (sb, mut q) = (r.n(8) == 0, Rnd(r.n(usize::MAX) as u64));
        guasti::set(Some(Box::new(move |kind, _, b| {
            if (kind == guasti::SUPER) != sb {
                return;
            }
            if skip > 0 {
                skip -= 1;
                return;
            }
            skip = if only { usize::MAX } else { q.n(3) };
            // Del superblocco non si toccano marchio e versione: sarebbe solo un disco sconosciuto.
            if sb {
                let mut t = b.split_off(12);
                t.truncate(400);
                spoil(&mut q, &mut t);
                b.extend_from_slice(&t);
                b.resize(BS - 32, 0);
            } else {
                spoil(&mut q, b);
            }
        })));
        let _ = p.sync();
        guasti::set(None);
        drop(p);
        exercise(&d, r)
    });
}

/// Voci del registro dei salvataggi alterate e poi firmate: si riapplicano al montaggio, senza chiedere niente.
#[test]
fn forged_log() {
    let img: Vec<_> = (0..3).map(sample).collect();
    run("registri falsi", rounds(1000), |r| {
        let d = load(&img[r.n(3)]);
        let mut p = mount(&d).unwrap();
        let ds = p.find("a").unwrap();
        // Il primo salvataggio può chiudere una transazione: il registro comincia dopo.
        let _ = p.save();
        let mut q = Rnd(r.n(usize::MAX) as u64);
        let mut skip = r.n(3);
        guasti::set(Some(Box::new(move |kind, _, b| {
            if kind == guasti::LOG {
                if skip == 0 {
                    // Marchio, transazione, numero e lunghezza restano: se no la voce si scarta e basta.
                    let mut t = b.split_off(24);
                    spoil(&mut q, &mut t);
                    b.extend_from_slice(&t);
                }
                skip = skip.wrapping_sub(1);
            }
        })));
        for _ in 0..3 {
            let _ = p.write_file(ds, &format!("/d/e/{}", r.n(45)), &[1; 9000][..r.n(9000)]);
            let _ = p.unlink(ds, &format!("/d/e/{}", r.n(45)));
            let _ = p.rename(ds, &format!("/d/e/{}", r.n(45)), "/spostato");
            assert!(p.save().is_ok());
        }
        guasti::set(None);
        drop(p);
        exercise(&d, r)
    });
}

/// Byte cambiati direttamente sul disco: le impronte li devono fermare tutti.
#[test]
fn random_damage() {
    let img: Vec<_> = (0..3).map(sample).collect();
    run("byte a caso", rounds(300), |r| {
        let mut img = img[r.n(3)].clone();
        for _ in 0..1 + r.n(200) {
            let d = r.n(img.len());
            let (at, n) = (r.n(img[d].len() - 600), 1 + r.n(600));
            for x in &mut img[d][at..at + n] {
                *x = r.n(256) as u8;
            }
        }
        exercise(&load(&img), r)
    });
}

/// Flussi di replica alterati, con l'impronta in coda rifatta.
#[test]
fn forged_stream() {
    let d = load(&sample(0));
    let mut p = mount(&d).unwrap();
    let snap = p.datasets().into_iter().find(|i| i.kind == DsKind::Snapshot).unwrap().id;
    let good = send::send(&mut p, None, snap).unwrap();
    drop(p);
    run("flussi falsi", rounds(600), |r| {
        let mut s = good[..good.len() - 32].to_vec();
        spoil(r, &mut s);
        let h = kintsugi::blake3::hash(&s);
        s.extend_from_slice(&h);
        let d: Vec<Shared> = vec![Shared::new(BLOCKS)];
        let mut p = Pool::format(vec![Box::new(d[0].clone())], b"r").unwrap();
        let _ = send::receive(&mut p, "ricevuto", &s);
        let _ = p.sync();
        drop(p);
        exercise(&d, r)
    });
}
