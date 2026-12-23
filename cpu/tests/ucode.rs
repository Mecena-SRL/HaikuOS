//! Scelta del microcodice, sui file veri di `firmware/microcode/`.
use std::path::Path;

use haiku_cpu::{catalog, ucode};

const INTEL: &[u8; 12] = b"GenuineIntel";
const AMD: &[u8; 12] = b"AuthenticAMD";

fn word(d: &[u8], o: usize) -> u32 {
    u32::from_le_bytes(d[o..o + 4].try_into().unwrap())
}

/// ustar come lo fa mkiso.sh (nome, misura e tipo: il resto non si legge).
fn pack() -> Vec<u8> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../firmware/microcode");
    let mut tar = Vec::new();
    for dir in ["amd", "intel"] {
        let mut names: Vec<_> = std::fs::read_dir(root.join(dir)).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        names.sort();
        for n in names {
            let d = std::fs::read(root.join(dir).join(&n)).unwrap();
            let mut h = [0u8; 512];
            let name = format!("microcode/{dir}/{n}");
            h[..name.len()].copy_from_slice(name.as_bytes());
            h[124..135].copy_from_slice(format!("{:011o}", d.len()).as_bytes());
            h[156] = b'0';
            tar.extend_from_slice(&h);
            tar.extend_from_slice(&d);
            tar.resize(tar.len().next_multiple_of(512), 0);
        }
    }
    tar.resize(tar.len() + 1024, 0);
    tar
}

#[test]
fn intel_veri() {
    let t = pack();
    // Skylake portatile (06-4e-03, piattaforme 0xc0): revisione 0xf0, sulla 6 e sulla 7 e non sulle altre.
    let u = ucode::pick(&t, INTEL, 0x406e3, 6, 0x9e).unwrap();
    assert_eq!((u.rev, u.data.len(), word(u.data, 12)), (0xf0, 106496, 0x406e3));
    assert_eq!(ucode::pick(&t, INTEL, 0x406e3, 7, 0x9e), Some(u));
    assert_eq!(ucode::pick(&t, INTEL, 0x406e3, 1, 0x9e), None);
    // Già aggiornata o più avanti: niente. Altro produttore o firma mai vista: niente.
    assert_eq!(ucode::pick(&t, INTEL, 0x406e3, 6, 0xf0), None);
    assert_eq!(ucode::pick(&t, INTEL, 0x406e3, 6, 0x100), None);
    assert_eq!(ucode::pick(&t, AMD, 0x406e3, 6, 0), None);
    assert_eq!(ucode::pick(&t, INTEL, 0x12345, 0, 0), None);
    // Più piattaforme nello stesso file: ognuna ha il suo.
    let (a, b) = (ucode::pick(&t, INTEL, 0x10661, 0, 0).unwrap(), ucode::pick(&t, INTEL, 0x10661, 7, 0).unwrap());
    assert_eq!((a.rev, b.rev), (0x43, 0x44));
    // Firma solo nella tabella estesa: Raptor Lake 06-bf-02 nel file di Alder Lake.
    let u = ucode::pick(&t, INTEL, 0xb06f2, 0, 0).unwrap();
    assert_ne!(word(u.data, 12), 0xb06f2);
}

/// Il catalogo dice "la più nuova che si conosce": l'archivio deve averla, o essere tra gli esclusi per grandezza.
#[test]
fn intel_come_il_catalogo() {
    let t = pack();
    let mut n = 0;
    for (name, d) in ucode::files(&t).filter(|f| f.0.starts_with(b"microcode/intel/")) {
        let sig = word(d, 12);
        let known = catalog::microcode("Intel", sig).unwrap();
        let ours = (0..8).filter_map(|p| ucode::pick(&t, INTEL, sig, p, 0)).map(|u| u.rev).max().unwrap();
        assert!(ours >= known, "{}: {ours:x} e il catalogo {known:x}", String::from_utf8_lossy(name));
        n += 1;
    }
    assert!(n > 90, "{n} file");
}

#[test]
fn amd_veri() {
    let t = pack();
    // Zen 2 (Matisse): un solo aggiornamento.
    let u = ucode::pick(&t, AMD, 0x870f10, 0, 0x0870_1021).unwrap();
    assert_eq!((u.rev, u.data.len(), word(u.data, 4)), (0x0870_1034, 3200, 0x0870_1034));
    assert_eq!(ucode::pick(&t, AMD, 0x870f10, 0, 0x0870_1034), None);
    // Milan: col BIOS vecchio l'ultimo firmato come prima, col nuovo quello nuovo; mai quello che la CPU rifiuta.
    assert_eq!(ucode::pick(&t, AMD, 0xa00f11, 0, 0x0a00_1173).unwrap().rev, 0x0a00_11d5);
    assert_eq!(ucode::pick(&t, AMD, 0xa00f11, 0, 0x0a00_11d9).unwrap().rev, 0x0a00_11e1);
    assert_eq!(ucode::pick(&t, AMD, 0xa00f11, 0, 0x0a00_11d5), None);
    // Zen 5: sotto la minima niente.
    assert_eq!(ucode::pick(&t, AMD, 0xb40f40, 0, 0x0b40_4023), None);
    assert_eq!(ucode::pick(&t, AMD, 0xb40f40, 0, 0x0b40_4032).unwrap().rev, 0x0b40_4035);
}

/// Ogni aggiornamento AMD che chiede una revisione minima sta nella tabella: due per la stessa CPU, o Zen 5.
#[test]
fn amd_minime() {
    let t = pack();
    for (name, d) in ucode::files(&t).filter(|f| f.0.starts_with(b"microcode/amd/")) {
        let (mut o, mut all) = (12 + word(d, 8) as usize, Vec::new());
        while o < d.len() && word(d, o) == 1 {
            all.push((word(d, o + 12), word(d, o + 8 + 24) as u16));
            o += 8 + word(d, o + 4) as usize;
        }
        for &(rev, id) in &all {
            let newer = all.iter().any(|&(r, i)| i == id && r < rev);
            if newer || rev >> 24 == 0xb {
                let sig = (0..).step_by(16).map(|k| (word(d, 12 + k), word(d, 24 + k) as u16)).find(|e| e.1 == id).unwrap().0;
                let from_zero = ucode::amd(d, sig, 1);
                assert_ne!(from_zero.map(|u| u.rev), Some(rev), "{} {rev:x} senza minima", String::from_utf8_lossy(name));
            }
        }
    }
}

#[test]
fn file_rovinati() {
    let t = pack();
    let good = ucode::pick(&t, INTEL, 0x406e3, 6, 0).unwrap().data.to_vec();
    assert!(ucode::intel(&good, 0x406e3, 6, 0).is_some());
    // Un bit cambiato ovunque dopo l'intestazione: la somma non torna.
    let mut bad = good.clone();
    bad[5000] ^= 1;
    assert_eq!(ucode::intel(&bad, 0x406e3, 6, 0), None);
    // Tagliato, misure assurde, vuoto: niente, e mai un panico.
    assert_eq!(ucode::intel(&good[..good.len() - 1], 0x406e3, 6, 0), None);
    for (at, v) in [(28, u32::MAX), (32, u32::MAX), (28, 0xffff_fffc), (32, 0), (0, 2), (20, 0)] {
        let mut bad = good.clone();
        bad[at..at + 4].copy_from_slice(&v.to_le_bytes());
        assert_eq!(ucode::intel(&bad, 0x406e3, 6, 0), None, "campo {at}");
    }
    let amd = ucode::files(&t).find(|f| f.0.ends_with(b"fam17h.bin")).unwrap().1;
    for cut in (0..amd.len()).step_by(37) {
        let _ = ucode::amd(&amd[..cut], 0x870f10, 0);
        let _ = ucode::files(&t[..cut * 8]).count();
    }
    for at in (0..400).step_by(4) {
        let mut bad = amd.to_vec();
        bad[at..at + 4].copy_from_slice(&u32::MAX.to_le_bytes());
        let _ = ucode::amd(&bad, 0x870f10, 0);
    }
}
