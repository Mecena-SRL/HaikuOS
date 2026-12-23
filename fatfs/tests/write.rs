//! Scrittura: operazioni a caso contro un modello, e chiavetta tolta a ogni scrittura.
//! `tests/fsck.sh` fa controllare le immagini che escono da qui a fsck.vfat e fsck.exfat.
use haiku_fatfs::*;
use std::collections::BTreeMap;

const NOW: Date = Date { year: 2026, month: 12, day: 23, hour: 9, min: 30 };

#[derive(Clone)]
struct Mem {
    d: Vec<u8>,
    /// Scritture non ancora sul supporto: (settore, dati).
    pending: Vec<(usize, Vec<u8>)>,
    /// Come sta il supporto se la corrente manca adesso, senza `pending`.
    solid: Vec<u8>,
    track: bool,
    /// Scritture prima che la chiavetta venga tolta.
    left: usize,
}

impl Blocks for Mem {
    fn sector_size(&self) -> u32 {
        512
    }
    fn sectors(&self) -> u64 {
        self.d.len() as u64 / 512
    }
    fn read(&mut self, lba: u64, b: &mut [u8]) -> Result<(), Error> {
        if self.left == 0 {
            return Err(Error::Io);
        }
        let o = lba as usize * 512;
        b.copy_from_slice(&self.d[o..o + b.len()]);
        Ok(())
    }
}

impl BlocksMut for Mem {
    fn write(&mut self, lba: u64, b: &[u8]) -> Result<(), Error> {
        assert_eq!(b.len() % 512, 0);
        for (k, s) in b.chunks(512).enumerate() {
            self.left = self.left.saturating_sub(1);
            if self.left == 0 {
                return Err(Error::Io);
            }
            let o = (lba as usize + k) * 512;
            self.d[o..o + 512].copy_from_slice(s);
            if self.track {
                self.pending.push((o, s.to_vec()));
            }
        }
        Ok(())
    }
    fn flush(&mut self) -> Result<(), Error> {
        if self.left == 0 {
            return Err(Error::Io);
        }
        for (o, s) in self.pending.drain(..) {
            self.solid[o..o + 512].copy_from_slice(&s);
        }
        Ok(())
    }
}

fn unpack(s: &[u8]) -> Vec<u8> {
    let mut out = vec![0u8; u64::from_le_bytes(s[4..12].try_into().unwrap()) as usize];
    let mut i = 12;
    while i < s.len() {
        let k = u32::from_le_bytes(s[i..i + 4].try_into().unwrap()) as usize * 512;
        if s[i + 4] == 1 {
            out[k..k + 512].fill(s[i + 5]);
            i += 6;
        } else {
            out[k..k + 512].copy_from_slice(&s[i + 5..i + 517]);
            i += 517;
        }
    }
    out
}

const IMAGES: [(&str, &[u8]); 4] =
    [("fat12", include_bytes!("img/fat12.sec")), ("fat16", include_bytes!("img/fat16.sec")), ("fat32", include_bytes!("img/fat32.sec")), ("exfat", include_bytes!("img/exfat.sec"))];

fn disk(d: Vec<u8>) -> Disk<Mem> {
    Disk::new(Mem { solid: Vec::new(), d, pending: Vec::new(), track: false, left: usize::MAX }).unwrap()
}

fn open(d: &mut Disk<Mem>) -> Rw {
    let v = volumes(d).unwrap().into_iter().flatten().next().unwrap();
    v.writable(d).unwrap()
}

/// Tutto il volume: percorso → contenuto (`None` = cartella).
type Tree = BTreeMap<String, Option<Vec<u8>>>;

fn tree(d: &mut Disk<Mem>, v: &Volume) -> Result<Tree, Error> {
    let mut out = Tree::new();
    let mut todo = vec![(String::new(), v.root())];
    while let Some((p, e)) = todo.pop() {
        for x in v.list(d, &e)? {
            let q = format!("{p}/{}", x.name);
            let body = if x.is_dir { None } else { Some(v.read(d, &x, u32::MAX)?) };
            assert!(out.insert(q.clone(), body).is_none(), "due volte {q}");
            if x.is_dir {
                todo.push((q, x));
            }
        }
    }
    Ok(out)
}

fn path(p: &str) -> (Vec<String>, String) {
    let mut v: Vec<String> = p.split('/').skip(1).map(String::from).collect();
    let n = v.pop().unwrap();
    (v, n)
}

struct Rng(u32);
impl Rng {
    fn next(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0 as usize % n
    }
}

fn name(r: &mut Rng) -> String {
    let k = r.next(40);
    match r.next(5) {
        0 => format!("CORTO{k}.TXT"),
        1 => format!("un nome abbastanza lungo da occupare più voci di cartella, numero {k}.testo"),
        2 => format!("Perché no {k}.md"),
        3 => format!("senza estensione {k}"),
        _ => format!("日本語 {k} 🎉.txt"),
    }
}

fn body(r: &mut Rng) -> Vec<u8> {
    let n = [0, 1, 511, 512, 513, 5000, 40_000][r.next(7)] + r.next(3);
    let k = r.next(256);
    (0..n).map(|i| (i * 7 + i / 512 + k) as u8).collect()
}

/// Una cartella a caso che c'è già ("" = la principale).
fn some_dir(t: &Tree, r: &mut Rng) -> String {
    let v: Vec<&String> = t.iter().filter(|x| x.1.is_none()).map(|x| x.0).collect();
    if v.is_empty() || r.next(3) == 0 { String::new() } else { v[r.next(v.len())].clone() }
}

/// Un'operazione a caso sul volume e sul modello; devono dare lo stesso esito.
fn step(rw: &mut Rw, d: &mut Disk<Mem>, t: &mut Tree, r: &mut Rng) {
    let lower = |s: &str| s.to_lowercase();
    let taken = |t: &Tree, p: &str| t.keys().find(|k| lower(k) == lower(p)).cloned();
    let dir = some_dir(t, r);
    let p = format!("{dir}/{}", name(r));
    let there = taken(t, &p);
    let any: Vec<String> = t.keys().cloned().collect();
    match r.next(10) {
        0..=4 => {
            let b = body(r);
            let (at, n) = path(&p);
            match rw.write(d, &at, &n, &b, NOW) {
                Ok(()) => {
                    t.insert(there.unwrap_or(p), Some(b));
                }
                Err(Error::NoSpace) => {}
                Err(Error::Exists) => assert!(t[&there.unwrap()].is_none(), "{p} è un file"),
                e => panic!("scrivi {p}: {e:?}"),
            }
        }
        5 => {
            let p = format!("{dir}/Cartella {}", r.next(12));
            let (at, n) = path(&p);
            match (taken(t, &p), rw.mkdir(d, &at, &n, NOW)) {
                (Some(_), e) => assert!(matches!(e, Err(Error::Exists | Error::NoSpace)), "{e:?}"),
                (None, Ok(())) => {
                    t.insert(p, None);
                }
                (None, e) => assert_eq!(e, Err(Error::NoSpace)),
            }
        }
        6 | 7 if !any.is_empty() => {
            let p = &any[r.next(any.len())];
            let (at, n) = path(p);
            let full = t.keys().any(|k| k.starts_with(&format!("{p}/")));
            match rw.remove(d, &at, &n) {
                Ok(()) => assert!(!full && t.remove(p).is_some()),
                e => assert!(full && e == Err(Error::NotEmpty), "{e:?}"),
            }
        }
        _ if !any.is_empty() => {
            let old = any[r.next(any.len())].clone();
            let ((a, an), (b, bn)) = (path(&old), path(&p));
            let inside = format!("{}/", lower(&p)).starts_with(&format!("{}/", lower(&old)));
            match rw.rename(d, &a, &an, &b, &bn) {
                Ok(()) => {
                    assert!(there.is_none() || there.as_ref() == Some(&old));
                    let moved: Vec<String> = t.keys().filter(|k| **k == old || k.starts_with(&format!("{old}/"))).cloned().collect();
                    for k in moved {
                        let v = t.remove(&k).unwrap();
                        t.insert(format!("{p}{}", &k[old.len()..]), v);
                    }
                }
                Err(Error::Exists) => assert!(there.is_some()),
                Err(Error::Name) => assert!(inside),
                e => assert_eq!(e, Err(Error::NoSpace)),
            }
        }
        _ => {}
    }
}

#[test]
fn operazioni_a_caso_contro_un_modello() {
    let out = std::env::var("FATFS_OUT").ok();
    for (kind, sec) in IMAGES {
        for seed in 1..=3u32 {
            let mut d = disk(unpack(sec));
            let mut rw = open(&mut d);
            let mut t = tree(&mut d, &rw.v).unwrap();
            let mut r = Rng(seed * 7919);
            for k in 0..700 {
                step(&mut rw, &mut d, &mut t, &mut r);
                if k % 50 == 49 {
                    assert!(tree(&mut d, &rw.v).unwrap() == t, "{kind} {seed}: passo {k}");
                    rw.check(&mut d).unwrap();
                    // Riaperto da capo dice le stesse cose, spazio libero compreso.
                    let free = rw.free_bytes();
                    d = disk(std::mem::take(&mut d.blocks.d));
                    rw = open(&mut d);
                    assert_eq!(rw.free_bytes(), free, "{kind} {seed}: spazio");
                }
            }
            if let Some(o) = &out {
                std::fs::write(format!("{o}/{kind}-{seed}.img"), &d.blocks.d).unwrap();
            }
        }
    }
}

/// Un volume per prova: girano insieme.
macro_rules! tolta {
    ($($nome:ident $k:literal),*) => {$(#[test]
    fn $nome() {
        tolta_a_ogni_scrittura($k);
    })*};
}
tolta!(tolta_0 0, tolta_1 1, tolta_2 2, tolta_3 3);

fn tolta_a_ogni_scrittura(k: usize) {
    // Prima di ogni prova: qualche operazione. Poi una sola, interrotta a ogni settore scritto. Le
    // scritture non svuotate si perdono o no a caso, come in una chiavetta vera.
    {
        let (kind, sec) = IMAGES[k];
        let mut d = disk(unpack(sec));
        let mut rw = open(&mut d);
        let mut t = tree(&mut d, &rw.v).unwrap();
        let mut r = Rng(4242);
        for _ in 0..60 {
            step(&mut rw, &mut d, &mut t, &mut r);
        }
        for round in 0..12u32 {
            let start = d.blocks.d.clone();
            let before = t.clone();
            // L'esito voluto, da un'esecuzione senza interruzioni.
            let mut full = disk(start.clone());
            let mut rwf = open(&mut full);
            let mut want = before.clone();
            step(&mut rwf, &mut full, &mut want, &mut Rng(round * 31 + 99));
            let mut cuts = 0;
            for cut in 1.. {
                let mut c = disk(start.clone());
                let mut rw = open(&mut c);
                c.blocks.solid = start.clone();
                (c.blocks.track, c.blocks.left) = (true, cut);
                let mut after = before.clone();
                let mut r2 = Rng(round * 31 + 99);
                // `step` va in panico sull'errore del disco: è l'interruzione che vogliamo.
                let done = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| step(&mut rw, &mut c, &mut after, &mut r2))).is_ok() && c.blocks.left > 0;
                if done {
                    rw = open(&mut c);
                    assert!(tree(&mut c, &rw.v).unwrap() == after);
                    break;
                }
                cuts += 1;
                let mut lost = c.blocks.solid.clone();
                for (o, s) in &c.blocks.pending {
                    if r.next(2) == 0 {
                        lost[*o..o + 512].copy_from_slice(s);
                    }
                }
                let mut c = disk(lost);
                let v = volumes(&mut c).unwrap().into_iter().flatten().next().unwrap();
                let got = tree(&mut c, &v).unwrap_or_else(|e| panic!("{kind} giro {round} taglio {cut}: {e:?}"));
                // Ogni voce è com'era prima o come doveva diventare; quelle non toccate ci sono tutte.
                for (p, b) in &got {
                    assert!(before.get(p) == Some(b) || want.get(p) == Some(b), "{kind} giro {round} taglio {cut}: {p} mischiato");
                }
                for (p, b) in &before {
                    if want.get(p) == Some(b) {
                        assert!(got.get(p) == Some(b), "{kind} giro {round} taglio {cut}: {p} perso");
                    }
                }
                // Un file riscritto c'è sempre, vecchio o nuovo.
                for p in before.keys().filter(|p| want.contains_key(*p)) {
                    assert!(got.contains_key(p), "{kind} giro {round} taglio {cut}: {p} sparito");
                }
                // Si riapre in scrittura, tranne a metà di un cambio di nome (due voci, un file solo).
                if v.writable(&mut c).is_err() {
                    assert!(got.keys().any(|p| !before.contains_key(p)) && before.keys().any(|p| !want.contains_key(p)), "{kind} giro {round} taglio {cut}");
                }
            }
            step(&mut rw, &mut d, &mut t, &mut Rng(round * 31 + 99));
            assert!(cuts < 5000);
        }
    }
}

#[test]
fn volume_pieno_e_nomi() {
    for (kind, sec) in IMAGES {
        let mut d = disk(unpack(sec));
        let mut rw = open(&mut d);
        let p = vec!["Cartella".to_string()];
        let t = tree(&mut d, &rw.v).unwrap();
        let free = rw.free_bytes();
        assert_eq!(rw.write(&mut d, &p, "troppo.bin", &vec![1; free as usize + 1], NOW), Err(Error::NoSpace));
        assert_eq!(rw.free_bytes(), free);
        for bad in ["", "a/b", "a:b", "fine.", "fine ", "c\n", &"x".repeat(256)] {
            assert_eq!(rw.write(&mut d, &p, bad, b"", NOW), Err(Error::Name), "{bad:?}");
        }
        assert_eq!(rw.write(&mut d, &["Manca".into()], "a", b"", NOW), Err(Error::NotFound));
        assert_eq!(rw.write(&mut d, &p, "sotto", b"", NOW), Err(Error::Exists), "{kind}: è una cartella");
        assert_eq!(rw.remove(&mut d, &[], "CARTELLA"), Err(Error::NotEmpty));
        assert_eq!(rw.rename(&mut d, &[], "Cartella", &["cartella".into(), "Sotto".into()], "x"), Err(Error::Name));
        assert!(tree(&mut d, &rw.v).unwrap() == t);
        // Riempito fino all'ultimo cluster, poi svuotato. La voce nuova può volere un cluster suo.
        let n = free as usize - 8192;
        rw.write(&mut d, &p, "pieno.bin", &vec![7; n], NOW).unwrap();
        assert!(rw.free_bytes() <= 8192);
        rw.remove(&mut d, &p, "pieno.bin").unwrap();
        assert_eq!(rw.free_bytes(), free);
        // Solo maiuscole e minuscole: è lo stesso file.
        rw.rename(&mut d, &[], "Leggimi.txt", &[], "LEGGIMI.TXT").unwrap();
        assert!(tree(&mut d, &rw.v).unwrap().contains_key("/LEGGIMI.TXT"));
    }
}

#[test]
fn volume_non_in_ordine_non_si_scrive() {
    // Due file sugli stessi cluster, e volume segnato aperto: si legge, non si scrive.
    let mut d = disk(unpack(IMAGES[2].1));
    let base = 1usize << 20;
    let b = &mut d.blocks.d;
    let fat = base + 512 * u16::from_le_bytes([b[base + 14], b[base + 15]]) as usize;
    let k = b.windows(11).position(|w| w == b"LEGGIMI TXT").unwrap();
    let g = b.windows(11).position(|w| w == b"GRANDE  BIN").unwrap();
    let c = [b[g + 26], b[g + 27]];
    b[k + 26..k + 28].copy_from_slice(&c);
    b[fat + 7] &= !8;
    let v = volumes(&mut d).unwrap()[0].unwrap();
    assert!(v.list(&mut d, &v.root()).is_ok());
    assert!(matches!(v.writable(&mut d), Err(Error::Corrupt)));
}
