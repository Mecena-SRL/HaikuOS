use kintsugi::service::{Files, Mode, PIECE};
use kintsugi::*;

#[test]
fn file_a_pezzi() {
    let d = Shared::new(64 * 256);
    let mut p = Pool::format(vec![Box::new(d.clone()) as Box<dyn BlockDevice>], b"seed").unwrap();
    let ds = p.find("root").unwrap();
    let mut f = Files::default();
    p.write_file(ds, "/a.bin", b"vecchio").unwrap();
    assert_eq!(f.open(&mut p, ds, "/a.bin", Mode::New), Err(Error::Exists));

    // Sostituisci e abbandona: resta il vecchio, nessun residuo.
    let h = f.open(&mut p, ds, "/a.bin", Mode::Replace).unwrap();
    f.write(&mut p, h, 0, b"nuovo").unwrap();
    assert_eq!(f.write(&mut p, h, 99, b"x"), Err(Error::Invalid));
    f.close(&mut p, h, false).unwrap();
    assert_eq!(p.read_file(ds, "/a.bin").unwrap(), b"vecchio");
    assert_eq!(p.readdir(ds, "/").unwrap().len(), 1);

    // Tre pezzi, poi il nome cambia tutto insieme.
    let piece = vec![7u8; PIECE];
    let h = f.open(&mut p, ds, "/a.bin", Mode::Replace).unwrap();
    for i in 0..3 {
        f.write(&mut p, h, (i * PIECE) as u64, &piece).unwrap();
    }
    assert_eq!(p.read_file(ds, "/a.bin").unwrap(), b"vecchio");
    f.close(&mut p, h, true).unwrap();
    let h = f.open(&mut p, ds, "/a.bin", Mode::Read).unwrap();
    assert_eq!(f.size(&mut p, h).unwrap(), 3 * PIECE as u64);
    assert_eq!(f.read(&mut p, h, 3 * PIECE as u64 - 2, 10).unwrap(), [7, 7]);
    assert_eq!(f.write(&mut p, h, 0, b"x"), Err(Error::ReadOnly));
    f.close(&mut p, h, true).unwrap();
    assert!(p.verify().unwrap().errors.is_empty());
}
