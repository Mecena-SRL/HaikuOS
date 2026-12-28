//! Lettura di immagini scritte da strumenti veri (tests/make-images.sh), non dal nostro codice.
use haiku_fatfs::*;

struct Mem {
    d: Vec<u8>,
    ss: u32,
    /// Letture rimaste prima di un errore (chiavetta tolta).
    left: usize,
    read: usize,
}

impl Blocks for Mem {
    fn sector_size(&self) -> u32 {
        self.ss
    }
    fn sectors(&self) -> u64 {
        (self.d.len() / self.ss as usize) as u64
    }
    fn read(&mut self, lba: u64, buf: &mut [u8]) -> Result<(), Error> {
        assert_eq!(buf.len() % self.ss as usize, 0);
        self.left = self.left.checked_sub(1).ok_or(Error::Io)?;
        self.read += buf.len();
        let o = lba as usize * self.ss as usize;
        buf.copy_from_slice(&self.d[o..o + buf.len()]);
        Ok(())
    }
}

fn unpack(s: &[u8]) -> Vec<u8> {
    assert_eq!(&s[..4], b"SEC1");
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

fn disk(d: Vec<u8>, ss: u32) -> Disk<Mem> {
    Disk::new(Mem { d, ss, left: usize::MAX, read: 0 }).unwrap()
}

const IMAGES: [(&str, &[u8], Kind, &str); 4] = [
    ("fat12", include_bytes!("img/fat12.sec"), Kind::Fat12, "DISCHETTO"),
    ("fat16", include_bytes!("img/fat16.sec"), Kind::Fat16, "LOGICA"),
    ("fat32", include_bytes!("img/fat32.sec"), Kind::Fat32, "HAIKUUSB"),
    ("exfat", include_bytes!("img/exfat.sec"), Kind::ExFat, "Chiavetta è"),
];

fn find<'a>(v: &'a [Entry], n: &str) -> &'a Entry {
    v.iter().find(|e| e.name == n).unwrap_or_else(|| panic!("{n} non c'è in {v:?}"))
}

#[test]
fn volumi_veri() {
    for (name, sec, kind, label) in IMAGES {
        let mut d = disk(unpack(sec), 512);
        // La FAT16 sta in una partizione logica: prima c'è una primaria vuota, che non si legge.
        let vols = volumes(&mut d).unwrap();
        assert_eq!(vols.len(), if kind == Kind::Fat16 { 2 } else { 1 }, "{name}");
        assert!(vols.iter().rev().skip(1).all(|v| *v == Err(Error::Format)));
        let v = vols.last().unwrap().unwrap();
        assert_eq!(v.kind, kind, "{name}");
        assert_eq!(v.label(&mut d).unwrap().as_deref(), Some(label), "{name}");
        let root = v.list(&mut d, &v.root()).unwrap();
        let mut names: Vec<&str> = root.iter().map(|e| e.name.as_str()).collect();
        names.sort();
        assert_eq!(names, ["Cartella", "Leggimi.txt", "Un nome lungo con accenti è ù.txt", "grande.bin", "quadro.png", "vuoto.txt"], "{name}");
        let text = |d: &mut Disk<Mem>, e: &Entry| String::from_utf8(v.read(d, e, 1 << 20).unwrap()).unwrap();
        let e = find(&root, "Leggimi.txt");
        assert_eq!(text(&mut d, e), "Ciao dalla chiavetta.\nPerché no?\n");
        assert_eq!(e.modified, Some(Date { year: 2026, month: 12, day: 20, hour: 10, min: 30 }), "{name}");
        assert_eq!(text(&mut d, find(&root, "Un nome lungo con accenti è ù.txt")), "nome lungo\n");
        let e = find(&root, "vuoto.txt");
        assert_eq!((e.size, text(&mut d, e).as_str()), (0, ""));
        assert_eq!(e.hidden, kind != Kind::ExFat); // attributo messo solo con mtools
        // Un file a pezzi, che non finisce a fine settore.
        let e = find(&root, "grande.bin");
        let b = v.read(&mut d, e, 1 << 20).unwrap();
        assert_eq!(b.len(), 100_003);
        assert!(b.iter().enumerate().all(|(i, &x)| x == (i / 512 + 1) as u8), "{name}: contenuto");
        assert_eq!(v.read(&mut d, e, 100_002), Err(Error::TooBig));
        assert!(v.read(&mut d, find(&root, "quadro.png"), 1 << 20).unwrap().starts_with(b"\x89PNG"));
        // Sottocartelle.
        let c = find(&root, "Cartella");
        assert!(c.is_dir);
        assert_eq!(v.read(&mut d, c, 1), Err(Error::IsDir));
        // A pezzi vale quanto intero, anche oltre il confine di un cluster e oltre la fine (zeri).
        let e = find(&root, "grande.bin");
        let (tutto, map) = (v.read(&mut d, e, 1 << 20).unwrap(), v.map(&mut d, e).unwrap());
        let mut pezzo = [1u8; 9000];
        haiku_fatfs::read_from(&mut d, &map, 95_000, &mut pezzo).unwrap();
        assert_eq!(&pezzo[..5003], &tutto[95_000..]);
        assert!(pezzo[5003..].iter().all(|&b| b == 0));
        let sub = v.list(&mut d, c).unwrap();
        assert_eq!(text(&mut d, find(&sub, "conti.csv")), "voce;euro\npane;3\n");
        let deep = v.list(&mut d, find(&sub, "Sotto")).unwrap();
        assert_eq!(deep.len(), 1);
        assert_eq!(text(&mut d, &deep[0]), "in fondo\n");
        // Non si legge il volume intero.
        assert!(d.blocks.read < 1 << 20, "{name}: {} byte letti", d.blocks.read);
    }
}

#[test]
fn settori_da_4096() {
    // Il dischetto su un disco a settori da 4 KB: le posizioni restano in byte.
    let mut b = unpack(IMAGES[0].1);
    b.resize(b.len().next_multiple_of(4096), 0);
    let mut d = disk(b, 4096);
    let v = volumes(&mut d).unwrap()[0].unwrap();
    let root = v.list(&mut d, &v.root()).unwrap();
    assert_eq!(v.read(&mut d, find(&root, "grande.bin"), 1 << 20).unwrap().len(), 100_003);
}

/// Percorre tutto ciò che si riesce a leggere.
fn walk(d: &mut Disk<Mem>) {
    let Ok(vols) = volumes(d) else { return };
    for v in vols.into_iter().flatten() {
        let _ = v.label(d);
        let mut todo = vec![v.root()];
        let mut n = 0;
        while let Some(e) = todo.pop() {
            n += 1;
            if n > 200 {
                break;
            }
            if e.is_dir {
                todo.extend(v.list(d, &e).unwrap_or_default());
            } else {
                let _ = v.read(d, &e, 1 << 20);
            }
        }
    }
}

#[test]
fn volumi_rovinati_mai_un_panico() {
    // Byte cambiati a caso nelle strutture (non nei dati): errori sì, panico o cicli no.
    let mut seed = 0x1234_5678u32;
    let mut rnd = || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed as usize
    };
    for (_, sec, _, _) in IMAGES {
        let good = unpack(sec);
        let used: Vec<usize> = good.chunks(512).enumerate().filter(|(_, s)| s.iter().any(|&b| b != s[0])).map(|x| x.0).collect();
        let mut d = disk(good.clone(), 512);
        for _ in 0..300 {
            let mut undo = Vec::new();
            for _ in 0..1 + rnd() % 8 {
                let o = used[rnd() % used.len()] * 512 + rnd() % 512;
                undo.push((o, d.blocks.d[o]));
                d.blocks.d[o] = [0, 0xFF, rnd() as u8][rnd() % 3];
            }
            d = disk(std::mem::take(&mut d.blocks.d), 512);
            walk(&mut d);
            for (o, b) in undo.into_iter().rev() {
                d.blocks.d[o] = b;
            }
        }
        assert!(d.blocks.d == good);
    }
}

#[test]
fn chiavetta_tolta_a_meta() {
    for left in 0..40 {
        let mut d = disk(unpack(IMAGES[2].1), 512);
        d.blocks.left = left;
        walk(&mut d); // si ferma, senza panico
    }
    let mut d = disk(unpack(IMAGES[2].1), 512);
    d.blocks.left = 0;
    assert_eq!(volumes(&mut d), Err(Error::Io));
}

#[test]
fn dischi_che_non_sono_nostri() {
    assert_eq!(volumes(&mut disk(vec![0; 1 << 20], 512)), Ok(vec![]));
    assert_eq!(volumes(&mut disk(vec![0; 512], 512)), Ok(vec![]));
    assert_eq!(volumes(&mut disk(vec![], 512)), Err(Error::Corrupt));
    // NTFS senza partizioni.
    let mut b = vec![0; 1 << 20];
    b[3..11].copy_from_slice(b"NTFS    ");
    b[510..512].copy_from_slice(&[0x55, 0xAA]);
    assert_eq!(volumes(&mut disk(b, 512)), Ok(vec![]));
}

#[test]
fn cartella_ad_anello() {
    let mut b = unpack(IMAGES[2].1);
    let mut d = disk(b.clone(), 512);
    let v = volumes(&mut d).unwrap()[0].unwrap();
    // Primo cluster della cartella principale (2): la FAT dice che dopo il 2 viene il 2.
    let base = 1 << 20;
    let fat = base + 512 * u16::from_le_bytes([b[base + 14], b[base + 15]]) as usize;
    b[fat + 8..fat + 12].copy_from_slice(&2u32.to_le_bytes());
    let mut d = disk(b, 512);
    assert_eq!(v.list(&mut d, &v.root()), Err(Error::TooBig));
}
