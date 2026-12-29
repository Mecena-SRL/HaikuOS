//! Pacchetti fatti da `tests/mac.py`: la stessa app in un disco HFS+, in uno APFS e in un `.pkg`, con tutti i modi di comprimere.
use super::*;
use alloc::borrow::ToOwned;
use alloc::format;
extern crate std;

const HFS: &[u8] = include_bytes!("../../tests/prova-hfs.dmg");
const APFS: &[u8] = include_bytes!("../../tests/prova-apfs.dmg");
const PKG: &[u8] = include_bytes!("../../tests/prova.pkg");
const PROG: &[u8] = include_bytes!("../../../apps/bin/mac-cpp-x86_64");
const POSTO: usize = 1 << 20;

fn file<'a>(r: &'a Roba, p: &str) -> &'a Cosa { &r.iter().find(|f| f.0 == p).unwrap_or_else(|| panic!("manca {p}")).1 }
fn prog() -> Cosa { Cosa::File { byte: PROG.into(), segni: 1 } }
fn testo() -> Cosa { Cosa::File { byte: (0..9000u32).map(|i| format!("riga {}\n", i * i)).collect::<String>().into(), segni: 0 } }

#[test]
fn dischi() {
    for (b, data) in [(HFS, Some(1_797_974_976)), (APFS, None)] {
        dmg::sciogli(b);
        let mut a = apri(b, POSTO).unwrap();
        for (_, c) in &mut a.roba {
            let Cosa::File { segni, .. } = c else { continue };
            assert_eq!(haiku_pkg::data(*segni), data);
            *segni &= 1;
        }
        assert_eq!((a.nome.as_str(), a.roba.len()), ("Prova", 7));
        assert_eq!(*file(&a.roba, "Prova.app/Contents/MacOS/prova"), prog());
        assert_eq!(*file(&a.roba, "Prova.app/Contents/Resources/testo.txt"), testo());
        assert_eq!(*file(&a.roba, "Leggimi — così.txt"), Cosa::File { byte: b"ciao\n".into(), segni: 0 });
        assert_eq!(*file(&a.roba, "Applicazioni"), Cosa::Link("/Applications".into()));
        let p = app::programma(a).unwrap();
        assert_eq!((p.nome.as_str(), p.versione.as_str(), p.prog.as_str(), p.finestre), ("Prova", "1.2.3", "Applications/Prova.app/Contents/MacOS/prova", false));
        assert_eq!((p.icona.as_deref(), p.roba.len()), (Some(&b"\x89PNG\r\n\x1a\nfinta"[..]), 5));
        assert_eq!(*file(&p.roba, "Applications/Prova.app/Contents/Resources/link"), Cosa::Link("testo.txt".into()));
        assert!(apri(b, 50_000).is_err());
    }
}

#[test]
fn pacchetto() {
    let a = apri(PKG, POSTO).unwrap();
    assert_eq!((a.nome.as_str(), a.versione.as_str()), ("Prova & altro", "4.5"));
    assert_eq!(*file(&a.roba, "usr/local/share/prova/testo.txt"), testo());
    let p = app::programma(a).unwrap();
    assert_eq!((p.nome.as_str(), &p.comandi[..], p.finestre), ("prova", &["usr/local/bin/prova".to_owned()][..], false));
    assert_eq!((file(&p.roba, "usr/local/bin/prova"), file(&p.roba, "usr/local/bin/altro"), p.roba.len()), (&prog(), &Cosa::Link("prova".into()), 3));
    assert!(apri(PKG, 50_000).is_err());
}

/// Un'app per Apple Silicon va bene com'è; di una per tutti e due si tiene la parte per Intel, e mai un po' dell'una e un po' dell'altra.
#[test]
fn processori() {
    let app = |byte: Vec<u8>| app::programma(Aperto { nome: "x".into(), roba: [("x".into(), Cosa::File { byte, segni: 1 })].into(), ..Aperto::default() });
    let mut arm = PROG.to_vec();
    arm[4] = 12;
    assert_eq!(app(arm.clone()).unwrap().roba[0].1, Cosa::File { byte: arm.clone(), segni: 1 });
    let mut vecchio = arm.clone();
    vecchio[4] = 18;
    assert!(app(vecchio).unwrap_err().contains("PowerPC"));
    let mut due = b"\xCA\xFE\xBA\xBE\0\0\0\x02".to_vec();
    for (tipo, at) in [(0x100_000Cu32, 4096), (0x100_0007, 4096 + arm.len() as u32)] { for x in [tipo, 0, at, arm.len() as u32, 12] { due.extend(x.to_be_bytes()); } }
    due.resize(4096, 0);
    due.extend(&arm);
    due.extend(PROG);
    assert_eq!(app(due.clone()).unwrap().roba[0].1, prog());
    // Il programma è solo per Apple Silicon, la sua libreria per tutti e due (e non deve vincere lei).
    for k in [4096, 4096 + arm.len()] { due[k + 12] = 6; }
    let mut lib = arm.clone();
    lib[12] = 6;
    let insieme = |byte: Vec<u8>| app::programma(Aperto { nome: "x".into(), roba: [("x".into(), Cosa::File { byte, segni: 1 }), ("lib".into(), Cosa::File { byte: due.clone(), segni: 0 })].into(), ..Aperto::default() }).unwrap().roba;
    assert_eq!(insieme(arm)[1].1, Cosa::File { byte: lib.clone(), segni: 1 });
    lib[4] = 7;
    assert_eq!(insieme(PROG.to_vec())[1].1, Cosa::File { byte: lib, segni: 1 });
    assert!(app(b"#!/bin/sh\n".to_vec()).is_err());
}

/// Un file rotto in ogni punto non ferma il sistema: compresso, e col disco sciolto per arrivare agli alberi dei file.
#[test]
fn rotti() {
    let mut s = 7u32;
    let mut caso = || { s = s.wrapping_mul(1_664_525).wrapping_add(1_013_904_223); (s >> 8) as usize };
    let (h, a) = (dmg::sciogli(HFS), dmg::sciogli(APFS));
    for b in [HFS, APFS, PKG, &h, &a] {
        // Dove c'è scritto qualcosa: gli zeri fra un pezzo e l'altro non dicono niente.
        let pieni: Vec<usize> = (0..b.len() / 512).filter(|i| b[i * 512..][..512].iter().any(|&c| c != 0)).collect();
        let mut buoni = 0;
        for giro in 0..400 {
            let mut b = b.to_vec();
            for _ in 0..1 + giro % 6 {
                let k = if giro % 2 == 0 { caso() % pieni.len().min(24) } else { caso() % pieni.len() };
                b[pieni[k] * 512 + caso() % 512] = if giro % 3 == 0 { 0xFF } else { caso() as u8 };
            }
            if let Ok(a) = apri(&b, POSTO) { buoni += 1; let _ = app::programma(a); }
        }
        std::println!("{} byte: {buoni} si aprono lo stesso", b.len());
        for n in 0..100 { let _ = apri(&b[..b.len() * n / 100], POSTO); }
    }
}

/// Immagini vere, controllate col loro CRC-32: `DMG='a.dmg b.dmg' cargo test --release crc -- --ignored --nocapture`.
#[test]
#[ignore]
fn crc() {
    for f in std::env::var("DMG").unwrap().split_whitespace() { std::println!("{f}: {} byte giusti", dmg::sciogli(&std::fs::read(f).unwrap()).len()); }
}
