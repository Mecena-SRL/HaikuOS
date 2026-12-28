//! APFS: volumi vuoti di mkapfs (con le varianti dei nomi) e un volume con file composto da
//! `scarta/tests/mac.py`, a cui qui si mettono le somme di controllo. Nessuna immagine di macOS.
use haiku_macfs::{check_apfs, Apfs};
use haiku_vol::test::Mem;
use haiku_vol::{Disk, Error, Fs, Why};
use std::os::unix::fs::FileExt;
use std::process::Command;

fn temp(name: &str) -> String {
    let t = std::thread::current().name().unwrap_or("x").to_string();
    std::env::temp_dir().join(format!("haiku-apfs-{}-{t}-{name}", std::process::id())).to_str().unwrap().into()
}

const SIZE: u64 = 1 << 30;

/// Un'immagine letta a pezzi.
struct File(std::fs::File);
impl Disk for File {
    fn len(&self) -> u64 {
        self.0.metadata().unwrap().len()
    }
    fn read(&mut self, off: u64, buf: &mut [u8]) -> Result<(), Error> {
        self.0.read_exact_at(buf, off).map_err(|_| Error::Io)
    }
    fn write(&mut self, _: u64, _: &[u8]) -> Result<(), Error> {
        Err(Error::Io)
    }
    fn flush(&mut self) -> Result<(), Error> {
        Ok(())
    }
}

#[test]
fn di_mkapfs() {
    for (i, opts) in [&[][..], &["-s"], &["-z"], &["-s", "-z"]].iter().enumerate() {
        let p = temp(&format!("mk{i}"));
        std::fs::File::create(&p).unwrap().set_len(SIZE).unwrap();
        let out = Command::new("mkapfs").args(*opts).args(["-L", "Prova", &p]).output().expect("mkapfs");
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        let mut fs = Apfs::open(File(std::fs::File::open(&p).unwrap())).unwrap();
        std::fs::remove_file(&p).unwrap();
        let info = fs.info().unwrap();
        assert_eq!((info.kind, info.label.as_str(), info.total, info.read_only), ("APFS", "Prova", SIZE, None));
        assert_eq!(fs.list("/").unwrap(), vec![]);
        assert_eq!(fs.read("/x", 0, &mut [0; 1]), Err(Error::NotFound));
    }
}

fn seal(b: &mut [u8]) {
    const M: u64 = 0xFFFF_FFFF;
    let (mut a, mut c) = (0u64, 0u64);
    for w in b[8..].chunks_exact(4) {
        a = (a + u32::from_le_bytes(w.try_into().unwrap()) as u64) % M;
        c = (c + a) % M;
    }
    let low = M - (a + c) % M;
    let sum = (M - (a + low) % M) << 32 | low;
    b[..8].copy_from_slice(&sum.to_le_bytes());
}

/// I primi 40 blocchi sono strutture, dopo ci sono i dati.
fn seal_all(img: &mut [u8]) {
    for b in img[..40 * 4096].chunks_mut(4096) {
        if b.iter().any(|&c| c != 0) {
            seal(b);
        }
    }
}

fn composed() -> Vec<u8> {
    let p = temp("composto");
    let src = concat!(env!("CARGO_MANIFEST_DIR"), "/../../scarta/tests/mac.py");
    let code = "import runpy,sys; open(sys.argv[2],'wb').write(runpy.run_path(sys.argv[1])['apfs']())";
    let out = Command::new("python3").args(["-I", "-B", "-c", code, src, &p]).output().expect("python3");
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let mut v = std::fs::read(&p).unwrap();
    std::fs::remove_file(&p).unwrap();
    seal_all(&mut v);
    v
}

fn all(fs: &mut impl Fs, path: &str, step: usize) -> Vec<u8> {
    let mut out = Vec::new();
    let mut b = vec![0; step];
    loop {
        let n = fs.read(path, out.len() as u64, &mut b).unwrap();
        if n == 0 {
            return out;
        }
        out.extend(&b[..n]);
    }
}

#[test]
fn con_file() {
    let img = composed();
    let mut fs = Apfs::open(Mem::new(img.clone())).unwrap();
    let info = fs.info().unwrap();
    assert_eq!((info.label.as_str(), info.read_only), ("Prova", Some(Why::NotYet)));
    // Non fatto da noi né da mkapfs: non si tocca.
    assert_eq!(fs.mkdir("/x"), Err(Error::ReadOnly(Why::NotYet)));
    let mut root: Vec<(String, bool)> = fs.list("/").unwrap().into_iter().map(|e| (e.name, e.is_dir)).collect();
    root.sort();
    assert_eq!(root, [("Applicazioni".into(), false), ("Leggimi — così.txt".into(), false), ("Prova.app".into(), true)]);
    // Senza maiuscole, e accento scritto in due pezzi.
    assert_eq!(all(&mut fs, "/leggimi — COSI\u{300}.txt", 3), b"ciao\n");
    let text: String = (0..9000u32).map(|i| format!("riga {}\n", i * i)).collect();
    // In due pezzi sul disco.
    assert_eq!(all(&mut fs, "/Prova.app/Contents/Resources/testo.txt", 5000), text.as_bytes());
    assert_eq!(all(&mut fs, "/Applicazioni", 100), b"/Applications");
    assert_eq!(fs.read("/Prova.app/Contents/Info.plist", 0, &mut [0; 8]), Err(Error::Unsupported("file compresso da macOS")));
    assert_eq!(fs.read("/Prova.app", 0, &mut [0; 8]), Err(Error::IsDir));
    assert_eq!(fs.list("/Applicazioni"), Err(Error::NotDir));
    assert_eq!(fs.list_page("/", 1, 1).unwrap().len(), 1);

    // Cifrato: il volume (blocco 5) senza il segno "in chiaro".
    let mut x = img.clone();
    x[5 * 4096 + 264] = 0;
    seal_all(&mut x);
    assert_eq!(Apfs::open(Mem::new(x)).err(), Some(Error::ReadOnly(Why::Encrypted)));
    // Una somma che non torna.
    let mut x = img.clone();
    x[5 * 4096 + 100] ^= 1;
    assert_eq!(Apfs::open(Mem::new(x)).err(), Some(Error::Corrupt));
}

/// Byte a caso, con le somme rifatte per arrivare in fondo: errori sì, crolli e giri no.
#[test]
fn rotti() {
    let img = composed();
    let full: Vec<usize> = (0..40 * 8).filter(|i| img[i * 512..][..512].iter().any(|&c| c != 0)).collect();
    let mut s = 7u32;
    let mut rnd = move || {
        s = s.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (s >> 8) as usize
    };
    for turn in 0..3000 {
        let mut x = img.clone();
        for _ in 0..1 + turn % 5 {
            let at = full[rnd() % full.len()] * 512 + rnd() % if turn % 2 == 0 { 96 } else { 512 };
            x[at] = if turn % 3 == 0 { 0xFF } else { rnd() as u8 };
        }
        seal_all(&mut x);
        let _ = check_apfs(&mut Mem::new(x.clone()));
        if let Ok(mut fs) = Apfs::open(Mem::new(x)) {
            for p in ["/", "/Prova.app/Contents/Resources"] {
                for e in fs.list(p).unwrap_or_default().iter().take(5) {
                    let _ = fs.read(&format!("{p}/{}", e.name), 0, &mut [0; 20_000]);
                }
            }
        }
    }
}
