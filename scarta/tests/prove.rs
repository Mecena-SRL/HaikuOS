//! I programmi di installazione fatti da `prova.nsi`, `prova.wxs`, `inno.py` e `cromo.py`: le stesse cose in otto formati, e in un RAR.
use haiku_scarta::{apri, riconosci};

const FILE: [&[u8]; 8] = [
    include_bytes!("prova.msi"),
    include_bytes!("prova-lzma.exe"),
    include_bytes!("prova-zlib.exe"),
    include_bytes!("prova-bzip2.exe"),
    include_bytes!("prova-inno5.exe"),
    include_bytes!("prova-inno6.exe"),
    include_bytes!("prova-cromo.exe"),
    include_bytes!("prova-edge.msi"),
];

const RAR: &[u8] = include_bytes!("prova.rar");

#[test]
fn otto_formati() {
    let (ciao, testo) = (&include_bytes!("../../apps/bin/win-ciao-x86_64.exe")[..], &include_bytes!("prova.wxs")[..]);
    for (i, b) in FILE.iter().enumerate() {
        assert!(riconosci(b));
        let mut d = apri(b, 1 << 20).unwrap();
        d.file.sort();
        let nomi: Vec<&str> = d.file.iter().map(|f| f.0.as_str()).collect();
        assert_eq!(nomi, ["System.txt", "bin/ciao.exe", "dati/Appunti.txt", "finestra.exe", "mia.dll"], "{i}");
        assert!(d.file.iter().all(|f| f.1 == if f.0.ends_with("exe") { ciao } else { testo }), "{i}");
        // Quelli come Chrome il menu lo fanno da sé.
        let menu = if i < 6 { &["finestra.exe".into()][..] } else { &[] };
        assert_eq!((d.nome.as_str(), d.versione.as_str(), &d.menu[..]), ("Prova Uno", "1.2.3", menu), "{i}");
        // Con meno memoria di quella che serve si ferma.
        assert!(apri(b, 5000).is_err());
    }
    assert!(!riconosci(ciao));
}

/// Un archivio «solido» fatto da RAR 7.23: ogni file continua il dizionario di quello prima. Uguale con un programma davanti.
#[test]
fn rar() {
    let (ciao, testo) = (&include_bytes!("../../apps/bin/win-ciao-x86_64.exe")[..], &include_bytes!("prova.wxs")[..]);
    for b in [RAR.to_vec(), [ciao, RAR].concat()] {
        assert!(riconosci(&b));
        let mut d = apri(&b, 1 << 20).unwrap();
        d.file.sort();
        let nomi: Vec<&str> = d.file.iter().map(|f| f.0.as_str()).collect();
        assert_eq!(nomi, ["System.txt", "bin/ciao.exe", "dati/Appunti.txt", "finestra.exe", "mia.dll"]);
        assert!(d.file.iter().all(|f| f.1 == if f.0.ends_with("exe") { ciao } else { testo }));
        assert!(apri(&b, 5000).is_err());
    }
}

/// Un file rotto in ogni punto non ferma il sistema.
#[test]
fn rotti() {
    let mut s = 7u32;
    for b in FILE.into_iter().chain([RAR]) {
        for giro in 0..600 {
            let mut b = b.to_vec();
            for _ in 0..1 + giro % 6 {
                s = s.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                // Più spesso in testa, dove stanno i posti e le misure; il programma che apre non si legge.
                let da = if b[0] == b'M' { b.windows(4).position(|w| w == b"\xEF\xBE\xAD\xDE").map_or(0, |p| p - 4) } else { 0 };
                let n = if giro % 2 == 0 { 600 } else { b.len() - da };
                let at = da + (s >> 8) as usize % n;
                b[at] = if giro % 3 == 0 { 0xFF } else { s as u8 };
            }
            let _ = apri(&b, 1 << 20);
        }
        for n in 0..200 {
            let _ = apri(&b[..b.len() * n / 200], 1 << 20);
        }
    }
}
