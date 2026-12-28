//! Archivi fatti da zip, 7-Zip, rar (WinRAR) e tar veri, letti e confrontati coi file di partenza; poi i
//! nostri scritti e riletti, e gli stessi rovinati a caso: mai un panico, mai byte sbagliati.
use haiku_arc::*;
use std::collections::BTreeMap;
use std::fs;

const MAX: usize = 1 << 20;

fn byte(n: &str) -> Vec<u8> {
    fs::read(format!("tests/fixtures/{n}")).unwrap()
}

fn mem(b: Vec<u8>) -> Dati {
    std::rc::Rc::new(b)
}

fn dati(n: &str) -> Dati {
    mem(byte(n))
}

fn leggi(b: Dati, nome: &str, pass: Option<&str>) -> Esito<BTreeMap<String, Vec<u8>>> {
    let mut a = Archivio::apri(b, nome, pass)?;
    let voci: Vec<Voce> = a.voci().to_vec();
    voci.iter().enumerate().filter(|v| !v.1.cartella).map(|(i, v)| Ok((v.nome.clone(), a.estrai(i, MAX)?))).collect()
}

fn atteso() -> BTreeMap<String, Vec<u8>> {
    let mut m = leggi(dati("corpo.atteso"), "x.tar", None).unwrap();
    assert_eq!(m.len(), 6);
    m.values_mut().for_each(|v| v.shrink_to_fit());
    m
}

#[test]
fn archivi_veri() {
    let atteso = atteso();
    let mut rotti = Vec::new();
    for e in fs::read_dir("tests/fixtures").unwrap() {
        let n = e.unwrap().file_name().into_string().unwrap();
        if n.starts_with("testo.txt.") {
            assert_eq!(leggi(dati(&n), &n, None).unwrap()["testo.txt"], atteso["testo.txt"], "{n}");
            continue;
        }
        let chiuso = ["zipcrypto.zip", "aes.zip", "enc.7z", "v5pw.rar", "v5hp.rar", "v4pw.rar", "v4hp.rar"].contains(&n.as_str());
        match leggi(dati(&n), &n, chiuso.then_some("segreta")) {
            Ok(m) if m == atteso => {}
            // RAR 4 solido: un file vuoto in mezzo si porta via le tabelle (limite di `compcol`), qui non c'è.
            Ok(m) if n == "v4solido.rar" && m.len() == 5 && m.iter().all(|(k, v)| atteso.get(k) == Some(v)) => {}
            Ok(m) => rotti.push(format!("{n}: file diversi {:?}", m.iter().map(|(k, v)| (k, v.len())).collect::<Vec<_>>())),
            Err(e) => rotti.push(format!("{n}: {e:?}")),
        }
        if chiuso {
            for p in [None, Some("sbagliata")] {
                match leggi(dati(&n), &n, p) {
                    Err(Errore::Password) => {}
                    r => rotti.push(format!("{n} con {p:?}: {:?}", r.map(|m| m.len()))),
                }
            }
        }
    }
    assert!(rotti.is_empty(), "{rotti:#?}");
}

fn file<'a>(m: &'a BTreeMap<String, Vec<u8>>) -> Vec<File<'a>> {
    let mut v: Vec<File> = m.iter().map(|(n, d)| File { nome: n, cartella: false, dati: d, mtime: 1_800_000_000 }).collect();
    v.push(File { nome: "cartella vuota", cartella: true, dati: &haiku_arc::NIENTE, mtime: 1_800_000_000 });
    v
}

fn nostri() -> Vec<(String, Vec<u8>, Option<&'static str>)> {
    let m = atteso();
    let mut out = Vec::new();
    for (come, est) in [(Crea::Origami, "ori"), (Crea::Zip, "zip"), (Crea::SetteZ, "7z"), (Crea::Tar, "tar"), (Crea::TarGz, "tar.gz"), (Crea::TarXz, "tar.xz"), (Crea::TarZst, "tar.zst")] {
        for pass in [None, Some("segreta")] {
            if let Ok(b) = crea(come, &file(&m), pass, &[7; 32]) {
                out.push((format!("{}.{est}", if pass.is_some() { "chiuso" } else { "a" }), b, pass));
            }
        }
    }
    assert_eq!(out.len(), 10);
    out
}

#[test]
fn andata_e_ritorno() {
    let atteso = atteso();
    for (n, b, pass) in nostri() {
        // Da controllare anche coi programmi veri: HAIKU_ARC_FUORI=cartella.
        if let Ok(d) = std::env::var("HAIKU_ARC_FUORI") {
            fs::write(format!("{d}/{n}"), &b).unwrap();
        }
        assert_eq!(leggi(mem(b.clone()), &n, pass).unwrap_or_else(|e| panic!("{n}: {e:?}")), atteso, "{n}");
        if pass.is_some() {
            // Senza password, niente nomi: né in chiaro nei byte, né dall'elenco (ZIP li lascia, per formato).
            assert!(leggi(mem(b.clone()), &n, None).is_err(), "{n}");
            if !n.ends_with("zip") {
                assert!(Archivio::apri(mem(b.clone()), &n, None).is_err(), "{n}");
                assert!(!b.windows(8).any(|w| w == b"cartella"), "{n}");
            }
        }
    }
}

#[test]
fn rovinati() {
    let atteso = atteso();
    let mut tutti = nostri();
    for e in fs::read_dir("tests/fixtures").unwrap() {
        let n = e.unwrap().file_name().into_string().unwrap();
        tutti.push((n.clone(), byte(&n), Some("segreta")));
    }
    let mut seme = 1u64;
    let mut caso = move |n: usize| {
        seme ^= seme << 13;
        seme ^= seme >> 7;
        seme ^= seme << 17;
        (seme % n as u64) as usize
    };
    let giri: usize = std::env::var("HAIKU_ARC_GIRI").ok().and_then(|g| g.parse().ok()).unwrap_or(40);
    for (n, b, pass) in &tutti {
        for giro in 0..giri {
            let mut x = b.clone();
            if giro % 4 == 0 {
                x.truncate(caso(x.len()));
            } else {
                for _ in 0..1 + caso(4) {
                    let at = caso(x.len());
                    x[at] ^= 1 << caso(8);
                }
            }
            // Le chiavi lente (RAR 4, 7z cifrati) solo qualche volta.
            if (n.contains("v4hp") || n.contains("v4pw") || n.contains("enc.7z") || n.starts_with("chiuso")) && giro % 8 != 1 {
                continue;
            }
            let r = std::panic::catch_unwind(|| leggi(mem(x.clone()), n, *pass));
            let r = r.unwrap_or_else(|_| {
                fs::write("/tmp/arc-panico", &x).unwrap();
                panic!("{n} giro {giro}")
            });
            // Il tar non ha somme sui dati: il resto o è giusto o è un errore.
            if let (Ok(m), false) = (r, n.contains("tar") || n.contains(".txt.") || n.contains("atteso")) {
                for (k, v) in &m {
                    assert!(atteso.get(k).is_none_or(|a| a == v), "{n} giro {giro}: {k} cambiato in silenzio");
                }
            }
        }
    }
}

#[test]
fn percorsi_e_bombe() {
    let zeri = vec![0u8; 1 << 22];
    let f = [File { nome: "../../etc/passwd", cartella: false, dati: &vec![b'x'], mtime: 0 }, File { nome: "C:\\zeri", cartella: false, dati: &zeri, mtime: 0 }];
    for come in [Crea::Origami, Crea::Zip, Crea::SetteZ, Crea::Tar] {
        let b = crea(come, &f, None, &[0; 32]).unwrap();
        let mut a = Archivio::apri(std::rc::Rc::new(b), "a", None).unwrap();
        let mut nomi: Vec<&str> = a.voci().iter().map(|v| v.nome.as_str()).collect();
        nomi.sort();
        assert_eq!(nomi, ["etc/passwd", "zeri"], "{come:?}");
        let i = a.voci().iter().position(|v| v.nome == "zeri").unwrap();
        assert_eq!(a.estrai(i, MAX), Err(Errore::Troppo), "{come:?}");
    }
    // Un flusso compresso si scorre senza gonfiarlo in memoria: la misura si vede prima di estrarre.
    let b = crea(Crea::TarGz, &f, None, &[0; 32]).unwrap();
    let mut a = Archivio::apri(std::rc::Rc::new(b), "a.tar.gz", None).unwrap();
    let i = a.voci().iter().position(|v| v.nome == "zeri").unwrap();
    assert_eq!(a.estrai(i, MAX), Err(Errore::Troppo));
    assert_eq!(a.estrai(i, 8 * MAX).unwrap(), zeri);
}

/// Più grande dei tetti di Archivi: entra ed esce a pezzi, anche cifrato.
#[test]
fn grandi_a_pezzi() {
    // Metà testo ripetuto, metà rumore (come una foto).
    let mut x = 1u64;
    let grande: Vec<u8> = (0..40u32 << 20)
        .map(|i| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            if i < 20 << 20 { b"una riga di testo\n"[i as usize % 18] } else { x as u8 }
        })
        .collect();
    let f = [File { nome: "grande.bin", cartella: false, dati: &grande, mtime: 1_800_000_000 }];
    for (come, est) in [(Crea::Origami, "ori"), (Crea::Zip, "zip"), (Crea::SetteZ, "7z"), (Crea::TarGz, "tar.gz"), (Crea::TarXz, "tar.xz"), (Crea::TarZst, "tar.zst")] {
        for pass in [None, Some("segreta")] {
            if pass.is_some() && est.starts_with("tar") {
                continue;
            }
            let (mut b, mut pezzo_max) = (Vec::new(), 0);
            let testa = haiku_arc::crea_su(come, &f, pass, &[9; 32], &mut |d| {
                pezzo_max = pezzo_max.max(d.len());
                b.extend_from_slice(d);
                Ok(())
            })
            .unwrap();
            if let Some(t) = testa {
                b[..32].copy_from_slice(&t);
            }
            // tar si scrive ancora tutto insieme (l'app non lo crea).
            assert!(pezzo_max <= 8 << 20 || est.starts_with("tar"), "{est}: pezzo da {pezzo_max}");
            if let Ok(d) = std::env::var("HAIKU_ARC_FUORI") {
                fs::write(format!("{d}/grande{}.{est}", if pass.is_some() { "-chiuso" } else { "" }), &b).unwrap();
            }
            let mut a = Archivio::apri(std::rc::Rc::new(b), "g", pass).unwrap();
            let mut o = Vec::new();
            a.estrai_su(0, &mut |d| {
                o.extend_from_slice(d);
                Ok(())
            })
            .unwrap();
            assert!(o == grande, "{est} {pass:?}");
        }
    }
}
