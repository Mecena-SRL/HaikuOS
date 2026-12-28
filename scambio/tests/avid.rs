//! Un contenitore .avb scritto con pyavb: nastro → file → master → montaggio con dissolvenza, mezza velocità e un segno.
use haiku_moviola::film::{Passaggio, Pezzo, Ripresa, Segno, Serie, Titolo};
use haiku_scambio::leggi;

const T: i64 = 254_016_000_000 / 25;

fn campione() -> Vec<u8> {
    // Dieci byte di testa del gzip, scritto senza nome.
    let gz = std::fs::read("tests/campioni/pyavb.avb.gz").unwrap();
    miniz_oxide::inflate::decompress_to_vec(&gz[10..]).unwrap()
}

#[test]
fn avb_al_fotogramma() {
    let l = leggi("prova.avb", &campione(), None).unwrap();
    let f = &l.film;
    let s = f.get::<Serie>(f.tutti::<Titolo>().next().unwrap().1.serie).unwrap();
    assert_eq!((s.nome.as_str(), s.fps.n, s.tc / T), ("Montaggio", 25, 900_000));
    let mut p: Vec<_> = f.tutti::<Pezzo>().map(|x| (x.1.a / T, x.1.lungo / T, x.1.da / T, x.1.quando(x.1.fine()) / T)).collect();
    p.sort();
    assert_eq!(p, [(0, 44, 100, 144), (44, 36, 404, 440), (80, 20, 700, 710)]);
    let r = f.tutti::<Ripresa>().next().unwrap().1;
    assert_eq!((r.nome.as_str(), r.file.as_str(), r.bobina.as_str()), ("Scena perché", "/ripresa/Città.mxf", "BOBINA7"));
    assert_eq!((r.tc / T, r.lunga / T), (91_000, 5000));
    let t = f.tutti::<Passaggio>().next().unwrap().1;
    assert_eq!((t.tipo.as_str(), t.avanti / T, t.dopo / T), ("dissolvenza", 4, 6));
    let m = f.tutti::<Segno>().next().unwrap().1;
    assert_eq!((m.nome.as_str(), m.colore.as_str(), m.a / T), ("guarda qui", "Red", 43));
}

#[test]
fn avb_rovinato() {
    let intero = campione();
    let mut x = 0x6a09_e667_f3bc_c908u64;
    let mut caso = move |n: usize| {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        (x % n.max(1) as u64) as usize
    };
    for i in 0..intero.len() {
        let _ = leggi("a.avb", &intero[..i], None);
    }
    for _ in 0..30_000 {
        let mut b = intero.clone();
        for _ in 0..=caso(8) {
            let i = caso(b.len());
            match caso(4) {
                0 => b[i] = caso(8) as u8,
                1 => b[i] = caso(256) as u8,
                2 => b[i] = 0xff,
                _ => drop(b.drain(i..(i + caso(8)).min(b.len()))),
            }
        }
        let _ = leggi("a.avb", &b, None);
    }
}

/// Contenitori scritti da Avid: devono dare gli stessi tagli degli AAF dello stesso montaggio.
#[test]
fn avb_di_avid_come_aaf() {
    let tagli = |nome: &str| {
        let gz = std::fs::read(format!("tests/campioni/{nome}.gz")).unwrap();
        let byte = miniz_oxide::inflate::decompress_to_vec(&gz[10..]).unwrap();
        let f = leggi(nome, &byte, None).unwrap().film;
        let s = f.tutti::<Titolo>().next().unwrap().1.serie;
        let mut v = Vec::new();
        for (tr, t) in f.tracce(s) {
            v.extend(f.fila(tr).iter().map(|(_, p)| (t.specie.clone(), t.posto, p.a, p.lungo, p.da, p.spento)));
        }
        v.sort();
        assert!(!v.is_empty(), "{nome}");
        v
    };
    for n in ["2997fps-DFTC", "trims", "transitions", "utf8", "test_muted_clip"] {
        assert_eq!(tagli(&format!("{n}.avb")), tagli(&format!("{n}.aaf")), "{n}");
    }
}
