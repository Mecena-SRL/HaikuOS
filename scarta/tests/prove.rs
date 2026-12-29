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

/// Un programma che si apre da solo, come quello di 7-Zip: l'archivio `.7z` in coda, dopo un testo.
#[test]
fn sette_in_coda() {
    let (ciao, cromo) = (&include_bytes!("../../apps/bin/win-ciao-x86_64.exe")[..], &include_bytes!("prova-cromo.exe")[..]);
    let i = cromo.windows(6).position(|w| w == b"7z\xBC\xAF\x27\x1C").unwrap();
    let b = [ciao, b";!@Install@!UTF-8!\r\nRunProgram=\"setup.exe\"\r\n;!@InstallEnd@!", &cromo[i..]].concat();
    let (a, b) = (apri(cromo, 1 << 20).unwrap(), apri(&b, 1 << 20).unwrap());
    assert!(a.file == b.file && b.file.len() == 5);
}

/// Quel che lascia un setup che ha girato: il programma, il registro, il collegamento. Accanto a sé conta solo se non c'è altro.
#[test]
fn raccolto() {
    let ciao = include_bytes!("../../apps/bin/win-ciao-x86_64.exe").to_vec();
    let largo = |t: &str| t.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).map(|b| format!("{b:02x}")).collect::<String>();
    let k = "machine\\software\\microsoft\\windows\\currentversion\\uninstall\\mio";
    let reg = format!("+\t{k}\n=\t{k}\tDisplayName\t1\t{}\n=\t{k}\tDisplayVersion\t1\t{}\n", largo("Il mio"), largo("1.2"));
    let f = |p: &str, b: &[u8]| (p.to_string(), b.to_vec());
    let v = vec![f("Program Files/Mio/mio.exe", &ciao), f("Program Files/Mio/uninst.exe", &ciao), f("app/pezzi/setup2.exe", &ciao), f("home/user/.registro", reg.as_bytes()), f("Windows/Temp/x.dll", b"x")];
    let d = haiku_scarta::raccolto(v).unwrap();
    assert_eq!((&*d.nome, &*d.versione, d.radice), ("Il mio", "1.2", true));
    assert!(d.file.iter().map(|f| &*f.0).eq(["Program Files/Mio/mio.exe", "Program Files/Mio/uninst.exe", "home/user/.registro"]));
    let d = haiku_scarta::raccolto(vec![f("app/Mio/mio.exe", &ciao), f("home/user/.registro", b"")]).unwrap();
    assert!(d.file.iter().any(|f| f.0 == "Mio/mio.exe"));
    assert!(haiku_scarta::raccolto(vec![f("home/user/.registro", reg.as_bytes())]).is_none());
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

/// Un gruppo come quelli del Microsoft Store: si prende l'app per questo processore, coi file al loro posto e il registro pronto.
#[test]
fn msix() {
    let b = include_bytes!("prova.msixbundle");
    assert!(riconosci(b));
    let d = apri(b, 1 << 20).unwrap();
    assert_eq!((&*d.nome, &*d.versione, d.apre.join(" ")), ("Prova & C", "1.2.3.0", "prv pr2".into()));
    assert_eq!(d.menu, ["Program Files/Prova/finestra.exe"]);
    let nomi: Vec<&str> = d.file.iter().map(|f| &*f.0).collect();
    let casa = "Program Files/WindowsApps/Haiku.Prova_1.2.3.0/";
    for n in ["Program Files/Prova/finestra.exe", "Program Files/Prova/due parole.txt", "home/user/AppData/Roaming/Prova/scelte.ini", &format!("{casa}dati.txt")] { assert!(nomi.contains(&n), "{n}"); }
    assert!(!nomi.iter().any(|n| n.contains("Appx") && !n.ends_with("AppxManifest.xml")) && d.icona.is_some_and(|i| i.len() == 69));
    let reg = String::from_utf8(d.file.iter().find(|f| f.0 == "home/user/.registro").unwrap().1.clone()).unwrap();
    let hex = |t: &str| t.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).map(|b| format!("{b:02x}")).collect::<String>();
    for r in [format!("=\tHKLM\\SOFTWARE\\Prova\tCartella\t1\t{}", hex("C:\\Program Files\\Prova")), "=\tHKLM\\SOFTWARE\\Prova\tNumero\t4\t07000000".into(),
        format!("=\tHKLM\\SOFTWARE\\Prova\t\t1\t{}", hex("così 100%")), format!("=\tHKCU\\Software\\Prova\\Utente\tCasa\t2\t{}", hex(&format!("C:\\{}dati.txt", casa.replace('/', "\\")))),
        "+\tHKLM\\SOFTWARE\\Prova\\n59".into()] {
        assert!(reg.lines().any(|l| l == r), "{r}");
    }
    let lungo = reg.lines().find(|l| l.contains("\tLungo\t3\t")).unwrap();
    assert!(lungo.len() > 40000 && lungo.ends_with(&(9998..10000).map(|i| format!("{:02x}00", i % 7 + 65)).collect::<String>()));
    assert!(apri(b"EXBH0000", 1 << 20).unwrap_err().contains("protetta"));
    assert!(apri(b, 5000).is_err());
    let r = br#"<AppInstaller Uri="https://x.y/a.appinstaller" xmlns="http://schemas.microsoft.com/appx/appinstaller/2018"><MainBundle Name="A" Uri="https://x.y/a.msixbundle?a=1&amp;b=2"/></AppInstaller>"#;
    assert_eq!((haiku_scarta::rimando(r).as_deref(), haiku_scarta::rimando(b)), (Some("https://x.y/a.msixbundle?a=1&b=2"), None));
    // Rovinato in un punto qualunque, non ferma il sistema.
    let mut s = 7u32;
    for _ in 0..300 {
        let mut b = b.to_vec();
        for _ in 0..4 { s = s.wrapping_mul(1_664_525).wrapping_add(1_013_904_223); let at = (s >> 4) as usize % b.len(); b[at] = s as u8; }
        let _ = apri(&b, 1 << 20);
    }
}
