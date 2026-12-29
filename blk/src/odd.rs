//! Dischi e controller SATA che non mantengono ciò che dichiarano. Fatti da Linux 7.4
//! (`drivers/ata/libata-core.c` e `ahci.c`, GPL-2.0), solo quelli che toccano ciò che il nostro driver fa.

/// Cosa non fare con un disco.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Odd {
    /// Un comando alla volta: con NCQ si perde, si blocca o rovina i dati.
    pub no_ncq: bool,
    /// Settori per comando, al massimo (0 = quelli dello standard).
    pub max_sectors: u32,
    pub no_trim: bool,
    /// Settori per comando TRIM, al massimo (0 = nessun limite).
    pub trim_sectors: u64,
    /// Gli zeri promessi dopo un TRIM ci sono davvero: solo su questi dischi ci si conta.
    pub zeroes: bool,
}

const N: u8 = 1;
/// Al massimo 1024 settori.
const K: u8 = 2;
const T: u8 = 4;
/// TRIM da 128 MB al massimo.
const M: u8 = 8;
const Z: u8 = 16;
/// Niente NCQ dietro un controller ATI.
const A: u8 = 32;

/// Modello, versione del firmware (vuota: tutte), cosa. Vale la prima riga che corrisponde.
const DISKS: &[(&str, &str, u8)] = &[
    ("ST380013AS", "3.20", K),
    ("LITEON CX1-JB*-HP", "", K),
    ("LITEON EP1-*", "", K),
    ("DELLBOSS VD", "MV.R00-0", K),
    ("WDC WD740ADFD-00", "", N),
    ("WDC WD740ADFD-00NLR1", "", N),
    ("FUJITSU MHT2060BH", "", N),
    ("Maxtor *", "BANC*", N),
    ("Maxtor 7V300F0", "VA111630", N),
    ("ST380817AS", "3.42", N),
    ("ST3160023AS", "3.42", N),
    ("OCZ CORE_SSD", "02.10104", N),
    // Seagate del 2008: NCQ e svuotamento della cache insieme li bloccano.
    ("ST31500341AS", "SD1[5-9]", N),
    ("ST31000333AS", "SD1[5-9]", N),
    ("ST3640[36]23AS", "SD1[5-9]", N),
    ("ST3320[68]13AS", "SD1[5-9]", N),
    ("HTS541060G9SA00", "MB3OC60D", N),
    ("HTS541080G9SA00", "MB4OC60D", N),
    ("HTS541010G9SA00", "MBZOC60D", N),
    ("C300-CTFDDAC128MAG", "0001", N),
    ("SanDisk SD[789]*", "", M),
    ("Samsung SSD 860*", "", Z | A),
    ("Samsung SSD 870*", "", Z | A),
    ("SAMSUNG*MZ7LH*", "", Z | A),
    ("Samsung SSD 840*", "", Z),
    ("Samsung SSD 850*", "", Z),
    ("FCCT*M500*", "", Z),
    ("SuperSSpeed S238*", "", T),
    ("M88V29*", "", T),
    ("INTEL*SSDSC2MH*", "", 0),
    ("Micron*", "", Z),
    ("Crucial*", "", Z),
    ("INTEL SSDSC2K[BG]480G8", "XCV10120", Z | K),
    ("INTEL SSDSCKKB240G8", "XC311102", Z | K),
    ("INTEL*SSD*", "", Z),
    ("SSD*INTEL*", "", Z),
    ("Samsung*SSD*", "", Z),
    ("SAMSUNG*SSD*", "", Z),
    ("SAMSUNG*MZ7KM*", "", Z),
    ("ST[1248][0248]0[FH]*", "", Z),
    // Nostro, non di Linux: provato a ogni giro di scripts/test-storage.sh.
    ("QEMU HARDDISK", "", Z),
];

/// `controller`: vendor e device PCI.
pub fn disk(model: &str, firmware: &str, controller: (u16, u16)) -> Odd {
    let f = DISKS.iter().find(|d| glob(d.0.as_bytes(), model.as_bytes()) && (d.1.is_empty() || glob(d.1.as_bytes(), firmware.as_bytes()))).map_or(0, |d| d.2);
    let mut odd = Odd {
        no_ncq: f & N != 0 || f & A != 0 && controller.0 == 0x1002,
        max_sectors: if f & K != 0 { 1024 } else { 0 },
        no_trim: f & T != 0,
        trim_sectors: if f & M != 0 { 128 << 11 } else { 0 },
        zeroes: f & Z != 0,
    };
    match controller {
        // VIA VT8251, Marvell 88SE6121 e 6145.
        (0x1106, 0x3349 | 0x6287) | (0x11ab, 0x6121 | 0x6145) => odd.no_ncq = true,
        // ATI SB600.
        (0x1002, 0x4380) => odd.max_sectors = 255,
        _ => {}
    }
    odd
}

/// `*`: qualsiasi cosa; `[ab]` e `[a-c]`: un carattere fra quelli.
fn glob(p: &[u8], s: &[u8]) -> bool {
    match (p.first(), s.first()) {
        (None, None) => true,
        (Some(b'*'), _) => (0..=s.len()).any(|i| glob(&p[1..], &s[i..])),
        (Some(b'['), Some(c)) => {
            let Some(end) = p.iter().position(|x| *x == b']') else { return false };
            let set = &p[1..end];
            let hit = match set {
                [a, b'-', b] => (a..=b).contains(&c),
                _ => set.contains(c),
            };
            hit && glob(&p[end + 1..], &s[1..])
        }
        (Some(a), Some(b)) if a == b => glob(&p[1..], &s[1..]),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const INTEL: (u16, u16) = (0x8086, 0x2922);

    #[test]
    fn dischi() {
        let d = |m, f| disk(m, f, INTEL);
        assert_eq!(d("WDC WD10EZEX-08WN4A0", "01.01A01"), Odd::default());
        assert!(d("ST31500341AS", "SD17").no_ncq && !d("ST31500341AS", "CC1H").no_ncq);
        assert!(d("ST3640323AS", "SD15").no_ncq && !d("ST3640423AS", "SD15").no_ncq);
        assert_eq!(d("SanDisk SD8SBAT128G1122", "Z2333000").trim_sectors, 262_144);
        assert!(d("M88V29", "").no_trim);
        assert!(d("Samsung SSD 850 EVO 500GB", "EMT02B6Q").zeroes && !d("INTEL SSDSC2MH120A2", "PPG4").zeroes);
        assert_eq!(d("INTEL SSDSC2KB480G8", "XCV10120").max_sectors, 1024);
        assert_eq!(d("INTEL SSDSC2KB480G8", "XCV10132").max_sectors, 0);
    }

    #[test]
    fn controller() {
        assert!(!disk("Samsung SSD 860 EVO 1TB", "RVT04B6Q", INTEL).no_ncq);
        assert!(disk("Samsung SSD 860 EVO 1TB", "RVT04B6Q", (0x1002, 0x4391)).no_ncq);
        assert_eq!(disk("x", "", (0x1002, 0x4380)).max_sectors, 255);
        assert!(disk("x", "", (0x1106, 0x3349)).no_ncq && disk("x", "", (0x11ab, 0x6145)).no_ncq);
    }

    #[test]
    fn righe() {
        // Ogni riga trova sé stessa, e i modelli dal disco possono essere qualunque cosa.
        for (m, f, _) in DISKS {
            let plain = |s: &str| s.replace('*', "x").replace("[BG]", "B").replace("[5-9]", "7").replace("[36]", "3").replace("[68]", "6").replace("[789]", "7").replace("[1248][0248]0[FH]", "240F");
            assert!(glob(m.as_bytes(), plain(m).as_bytes()) && glob(f.as_bytes(), plain(f).as_bytes()), "{m}");
        }
        assert!(!glob(b"a[b", b"ab") && glob(b"*", b"") && !glob(b"", b"a"));
    }
}
