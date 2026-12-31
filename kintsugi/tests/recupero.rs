//! Recupero d'emergenza (`rescue`): pool rovinati in tanti modi; ciò che si recupera è vero, e i dischi non cambiano.
use kintsugi::argon2::Params;
use kintsugi::rescue::{Mended, Rescue};
use kintsugi::velo::SlotKind::Password;
use kintsugi::*;
use std::collections::BTreeMap;

const KDF: Params = Params { t: 1, m: 8, p: 1 };

fn boxed(d: &Shared) -> Box<dyn BlockDevice> {
    Box::new(d.clone())
}
fn some(d: &[Shared]) -> Vec<Option<Box<dyn BlockDevice>>> {
    d.iter().map(|d| Some(boxed(d))).collect()
}
fn text(n: usize, seed: u64) -> Vec<u8> {
    let mut x = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
    (0..n).map(|_| { x ^= x << 13; x ^= x >> 7; x ^= x << 17; x as u8 }).collect()
}
fn raw(d: &Shared) -> Vec<u8> {
    let mut d = d.clone();
    let mut b = vec![0; d.blocks() as usize * BS];
    d.read(0, &mut b).unwrap();
    b
}
fn put(d: &Shared, b: &[u8]) {
    let mut d = d.clone();
    d.write(0, b).unwrap();
    d.flush().unwrap();
}
struct Dice(u64);
impl Dice {
    fn roll(&mut self, n: u64) -> u64 {
        self.0 = self.0.wrapping_mul(0x5851_F42D_4C95_7F2D).wrapping_add(0x1405_7B7E_F767_814F);
        (self.0 >> 33) % n
    }
}

/// Tutto ciò che si legge del volume: percorso → (contenuto, byte persi).
fn copy(r: &mut Rescue, ds: DsId) -> BTreeMap<String, (Vec<u8>, u64)> {
    let mut out = BTreeMap::new();
    let mut todo = vec![String::from("/")];
    while let Some(dir) = todo.pop() {
        for e in r.pool.readdir(ds, &dir).unwrap() {
            let path = format!("{}/{}", dir.trim_end_matches('/'), e.name);
            if e.ftype == FileType::Dir {
                todo.push(path);
            } else if let Ok(st) = r.pool.stat(ds, e.ino) {
                out.insert(path, r.read(ds, e.ino, 0, st.size as usize).unwrap());
            }
        }
    }
    out
}

/// Un volume con cartelle, file piccoli e grandi, riscritti in più transazioni.
fn fill(p: &mut Pool, fs: DsId) -> BTreeMap<String, Vec<u8>> {
    let mut want = BTreeMap::new();
    for round in 0..4u64 {
        for i in 0..150u64 {
            if round > 0 && i % 9 != round {
                continue;
            }
            let path = format!("/c{}/d{}/f{i}", i % 5, i % 3);
            p.mkdir_all(fs, path.rsplit_once('/').unwrap().0).unwrap();
            let data = text(if i % 10 == 0 { 200_000 } else { 100 + i as usize * 40 }, i + round * 1000);
            p.write_file(fs, &path, &data).unwrap();
            want.insert(path, data);
        }
        p.sync().unwrap();
    }
    want
}

#[test]
fn a_healthy_pool_comes_out_whole_and_untouched() {
    let d = [Shared::new(8192), Shared::new(8192)];
    let mut p = Pool::format(d.iter().map(boxed).collect(), b"s").unwrap();
    let fs = p.find("root").unwrap();
    let want = fill(&mut p, fs);
    drop(p);
    let before = d.each_ref().map(raw);
    let mut r = Rescue::open(some(&d), None, b"r").unwrap();
    assert_eq!(r.mend(fs).unwrap(), Mended::default());
    let got = copy(&mut r, fs);
    assert!(got.values().all(|v| v.1 == 0));
    assert_eq!(got.into_iter().map(|(k, v)| (k, v.0)).collect::<BTreeMap<_, _>>(), want);
    drop(r);
    assert!(d.each_ref().map(raw) == before, "i dischi non si toccano");
}

/// Blocchi a caso distrutti, sempre di più: ciò che ha ancora il suo nome ed è dato per intero è vero (questa
/// versione o una precedente), e i dischi restano com'erano.
#[test]
fn what_comes_out_of_a_wreck_is_true() {
    let (mut whole, mut wrecks) = (0, 0);
    for seed in 0..24u64 {
        let d = Shared::new(8192);
        let mut p = Pool::format(vec![boxed(&d)], &seed.to_le_bytes()).unwrap();
        let fs = p.find("root").unwrap();
        let want = fill(&mut p, fs);
        drop(p);
        let mut b = raw(&d);
        let used: Vec<usize> = (16..8192 - 16).filter(|i| b[i * BS..][..BS].iter().any(|x| *x != 0)).collect();
        let mut dice = Dice(seed + 1);
        for _ in 0..used.len() * (seed as usize % 8 + 1) / 20 {
            let i = used[dice.roll(used.len() as u64) as usize];
            b[i * BS..][..BS].fill(0xA5);
        }
        put(&d, &b);
        wrecks += Pool::mount(some(&[d.clone()]), b"m").is_err() as usize;
        put(&d, &b);
        let mut r = Rescue::open(some(&[d.clone()]), None, b"r").unwrap();
        let m = r.mend(fs).unwrap();
        let got = copy(&mut r, fs);
        for (path, (data, lost)) in &got {
            let Some(i) = path.rsplit_once("/f").and_then(|x| x.1.parse::<u64>().ok()).filter(|_| *lost == 0) else { continue };
            whole += 1;
            assert!(want.get(path) == Some(data) || (0..4).any(|r| text(data.len(), i + r * 1000) == *data), "{path} di {seed}: falso");
        }
        assert!(got.len() + m.gone > 0 || seed % 8 > 3, "{seed}: niente, {m:?}");
        assert!(raw(&d) == b);
    }
    println!("{whole} file interi su {}, {wrecks} pool su 24 non si montavano più", 24 * 150);
    assert!(whole > 24 * 150 / 2);
}

/// Tutto l'albero di adesso distrutto: si torna a quello di uno snapshot.
#[test]
fn a_snapshot_fills_what_the_volume_lost() {
    let d = Shared::new(8192);
    let mut p = Pool::format(vec![boxed(&d)], b"s").unwrap();
    let fs = p.find("root").unwrap();
    let want = fill(&mut p, fs);
    p.snapshot(fs, "ieri").unwrap();
    p.sync().unwrap();
    let old = raw(&d);
    // Dopo lo snapshot si riscrive ogni file, con le transazioni che bastano a dimenticare quelle di prima.
    for n in 0..10 {
        for path in want.keys() {
            p.write_file(fs, path, &text(500, n + 77)).unwrap();
        }
        p.sync().unwrap();
    }
    drop(p);
    let mut b = raw(&d);
    for i in 16..8192 - 16 {
        // I blocchi nati dopo lo snapshot, tranne quelli dell'albero dei volumi (l'ultima transazione).
        if b[i * BS..][..BS] != old[i * BS..][..BS] && i % 4 != 0 {
            b[i * BS..][..BS].fill(0);
        }
    }
    put(&d, &b);
    let mut r = Rescue::open(some(&[d.clone()]), None, b"r").unwrap();
    let m = r.mend(fs).unwrap();
    println!("{m:?}");
    let got = copy(&mut r, fs);
    let good = want.iter().filter(|(k, v)| got.get(*k).is_some_and(|g| g.1 == 0 && (g.0 == **v || g.0.len() == 500))).count();
    let back = want.iter().filter(|(k, v)| got.get(*k).is_some_and(|g| g.0 == **v)).count();
    println!("{good} su {}, {back} dallo snapshot", want.len());
    assert!(good * 2 > want.len() && back > 0);
}

#[test]
fn covered_pools_and_locked_volumes_too() {
    let d = Shared::new(8192);
    let mut p = Pool::format_covered(vec![boxed(&d)], &[(Password, b"disco")], KDF, b"s", b"").unwrap();
    let fs = p.create_fs("chiuso", FsOpts { passphrase: Some(b"volume"), kdf: Some(KDF), ..Default::default() }).unwrap();
    let want = fill(&mut p, fs);
    drop(p);
    let err = |r: Result<Rescue, Error>| r.err().unwrap();
    assert_eq!(err(Rescue::open(some(&[d.clone()]), None, b"r")), Error::Locked);
    assert_eq!(err(Rescue::open(some(&[d.clone()]), Some(b"no"), b"r")), Error::BadKey);
    assert_eq!(err(Rescue::open(some(&[Shared::new(1024)]), None, b"r")), Error::NotFound);
    let mut r = Rescue::open(some(&[d.clone()]), Some(b"disco"), b"r").unwrap();
    assert_eq!(r.mend(fs), Err(Error::Locked));
    r.pool.load_key(fs, b"volume").unwrap();
    r.mend(fs).unwrap();
    assert!(copy(&mut r, fs).into_iter().all(|(k, v)| want[&k] == v.0 && v.1 == 0));
}
