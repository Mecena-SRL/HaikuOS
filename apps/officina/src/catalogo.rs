//! L'elenco dei pacchetti di Ubuntu 24.04 e di chi ha bisogno di chi. Vale solo se firmato: la firma di
//! Ubuntu copre `InRelease`, che ha il SHA-256 degli elenchi, che hanno quello di ogni pacchetto.
use crate::{no, passo, rete::Rete, Res};
use sha2::{Digest, Sha256, Sha512};
use std::collections::HashMap;
use std::io::{BufRead, BufReader};

/// Prima la versione di partenza, poi gli aggiornamenti, che la sostituiscono.
const RACCOLTE: [&str; 2] = ["noble", "noble-updates"];
/// Modulo RSA della chiave con cui Ubuntu firma l'archivio dal 2018 (impronta F6ECB3762474EDA9D21B7022871920D1991BC93C).
const CHIAVE: &[u8; 512] = include_bytes!("ubuntu.key");

/// Servono a gestire un sistema Debian, non a far girare un programma: qui non fanno niente.
const SALTA: &[&str] = &[
    "adduser", "apt", "base-files", "base-passwd", "cdebconf", "debconf", "debconf-2.0", "debianutils", "dpkg", "init-system-helpers", "install-info", "libc-bin", "libpam-modules", "libpam-runtime",
    "login", "logsave", "lsb-base", "passwd", "sensible-utils", "systemd", "systemd-sysv", "sysvinit-utils", "ucf", "udev", "util-linux",
];

pub struct Pacchetto {
    pub versione: String,
    pub serve: String,
    /// I pezzi suoi che non sono obbligatori (la grafica di `openttd` sta in `openttd-opengfx`), se ci sono.
    pub suoi: Vec<String>,
    /// Suona o mostra filmati.
    pub media: bool,
    pub offre: String,
    pub file: String,
    pub byte: u64,
    pub sha: String,
    pub cosa: String,
}

#[derive(Default)]
pub struct Catalogo {
    pub rete: Rete,
    pub p: HashMap<String, Pacchetto>,
    fatti: Vec<String>,
    indici: Vec<(String, u64, String)>,
}

impl Catalogo {
    /// Legge una parte dell'archivio: `main`, poi `universe` solo se serve (è dieci volte più grande).
    pub fn leggi(&mut self, parte: &str) -> Res<()> {
        if self.fatti.iter().any(|x| x == parte) {
            return Ok(());
        }
        if self.indici.is_empty() {
            passo(1, "Leggo l'elenco dei programmi");
            for r in RACCOLTE {
                let b = self.ubuntu(&format!("dists/{r}/InRelease"), None, |_| {})?;
                let t = firmato(&b).ok_or("L'elenco dei programmi non ha la firma di Ubuntu: qualcuno lo ha cambiato per strada.")?;
                self.indici.extend(t.split_once("\nSHA256:\n").map_or("", |x| x.1).lines().take_while(|l| l.starts_with(' ')).filter_map(|l| {
                    let mut w = l.split_whitespace();
                    Some((w.next()?.into(), w.next()?.parse().ok()?, format!("{r}/{}", w.next()?)))
                }));
            }
        }
        for r in RACCOLTE {
            let nome = format!("{r}/{parte}/binary-amd64/Packages.xz");
            let (sha, len, _) = self.indici.iter().find(|i| i.2 == nome).cloned().ok_or("Manca un elenco nell'archivio di Ubuntu.")?;
            let mut n = 0;
            let b = self.ubuntu(&format!("dists/{r}/{parte}/binary-amd64/by-hash/SHA256/{sha}"), Some(len), |k| {
                n = u64::wrapping_add(n, k);
                passo(2 + n * 6 / len.max(1), "Leggo l'elenco dei programmi");
            })?;
            controlla(&b, &sha)?;
            self.elenco(BufReader::new(lzma_rust2::XzReader::new(&b[..], true)))?;
        }
        self.fatti.push(parte.into());
        Ok(())
    }

    /// Un file dell'archivio.
    pub fn ubuntu(&mut self, path: &str, len: Option<u64>, f: impl FnMut(u64)) -> Res<Vec<u8>> {
        self.rete.prendi(&format!("http://archive.ubuntu.com/ubuntu/{path}"), len, f).map_err(|e| e.map_or_else(|t| t, |n| format!("L'archivio di Ubuntu ha risposto {n}.")))
    }

    fn elenco(&mut self, r: impl BufRead) -> Res<()> {
        let mut c = Vec::new();
        for l in r.lines() {
            let l = l.map_err(no("L'elenco dei programmi è rovinato."))?;
            if !l.is_empty() {
                c.push(l);
                continue;
            }
            if let Some((n, p)) = scheda(&c) {
                self.p.insert(n, p);
            }
            c.clear();
        }
        Ok(())
    }

    /// Il pacchetto che risponde al nome `n`: lui, o uno che dice di farne le veci (meglio se già scelto).
    fn chi(&self, n: &str, scelti: &[String]) -> Option<String> {
        if self.p.contains_key(n) {
            return Some(n.into());
        }
        let offre = |k: &str| self.p[k].offre.split(',').any(|o| nome(o) == n);
        scelti.iter().filter(|k| self.p.contains_key(*k)).find(|k| offre(k)).cloned().or_else(|| self.p.keys().filter(|k| offre(k)).min().cloned())
    }

    /// `radici` e tutto quello di cui hanno bisogno, dai più vicini ai più lontani. `gia`: nomi di quello che c'è già.
    pub fn dipendenze(&mut self, radici: &[String], serve: &str, gia: &[String]) -> Res<Vec<String>> {
        let mut v: Vec<String> = radici.to_vec();
        let mut coda = vec![serve.to_string()];
        coda.extend(radici.iter().filter_map(|r| Some(self.p.get(r)?.serve.clone())));
        let mut k = 0;
        while k < coda.len() {
            for gruppo in coda[k].clone().split(',').filter(|g| !g.trim().is_empty()) {
                let nomi: Vec<&str> = gruppo.split('|').map(nome).collect();
                if nomi.iter().any(|n| SALTA.contains(n) || v.iter().chain(gia).any(|x| x == n)) {
                    continue;
                }
                let mut t = nomi.iter().find_map(|n| self.chi(n, &v));
                if t.is_none() {
                    self.leggi("universe")?;
                    t = nomi.iter().find_map(|n| self.chi(n, &v));
                }
                let t = t.ok_or_else(|| format!("Le serve «{}», che in Ubuntu 24.04 non c'è.", nomi[0]))?;
                if !v.contains(&t) && !SALTA.contains(&&t[..]) {
                    coda.push(self.p[&t].serve.clone());
                    v.push(t);
                }
            }
            k += 1;
        }
        Ok(v)
    }
}

/// Il nome di una dipendenza, senza versione né architettura: `libc6 (>= 2.38)`, `python3:any`.
pub fn nome(d: &str) -> &str {
    d.trim().split([' ', '(', ':']).next().unwrap_or("")
}

/// Una scheda `Chiave: valore` di `Packages` o di `control`.
pub fn scheda(l: &[String]) -> Option<(String, Pacchetto)> {
    let c = |k: &str| l.iter().find_map(|l| l.strip_prefix(k)?.strip_prefix(": ")).unwrap_or("").trim();
    let serve = format!("{},{}", c("Pre-Depends"), c("Depends"));
    let n = c("Package");
    let suo = |d: &&str| nome(d).strip_prefix(n).is_some_and(|r| r.starts_with('-') && !r.starts_with("-doc") && !r.starts_with("-help"));
    // I pezzi di GStreamer che il programma nomina, anche solo come consiglio: senza, un lettore non suona.
    let media = ["Depends", "Recommends", "Suggests"].iter().any(|k| ["gstreamer1.0-", "gir1.2-gst"].iter().any(|g| c(k).contains(g)));
    let suoi = c("Recommends").split(',').filter(suo).map(|d| nome(d).into()).collect();
    (!n.is_empty()).then(|| (n.into(), Pacchetto { versione: c("Version").into(), serve, suoi, media, offre: c("Provides").into(), file: c("Filename").into(), byte: c("Size").parse().unwrap_or(0), sha: c("SHA256").into(), cosa: c("Description").into() }))
}

pub fn controlla(b: &[u8], sha: &str) -> Res<()> {
    let h: String = Sha256::digest(b).iter().map(|x| format!("{x:02x}")).collect();
    if h == sha { Ok(()) } else { Err("Un file scaricato non è quello che Ubuntu ha firmato: riprova più tardi.".into()) }
}

/// Il testo di un messaggio firmato (OpenPGP, firma in chiaro, RFC 9580), se la firma è di Ubuntu.
fn firmato(b: &[u8]) -> Option<String> {
    let t = std::str::from_utf8(b).ok()?.strip_prefix("-----BEGIN PGP SIGNED MESSAGE-----\n")?;
    let (testo, firma) = t.split_once("\n\n")?.1.split_once("\n-----BEGIN PGP SIGNATURE-----\n")?;
    let righe: Vec<&str> = testo.lines().map(|l| l.strip_prefix("- ").unwrap_or(l).trim_end_matches([' ', '\t'])).collect();
    let canone = righe.join("\r\n");
    let corpo = firma.split_once("\n\n").map_or(firma, |x| x.1);
    let f = base64(corpo.lines().take_while(|l| !l.starts_with(['=', '-'])).flat_map(|l| l.bytes()));
    verifica(&f, canone.as_bytes(), CHIAVE).then(|| righe.join("\n"))
}

/// `firme` (OpenPGP, una dopo l'altra: ne basta una buona) copre `dati`, fatta con la chiave RSA di modulo `chiave`?
pub fn verifica(firme: &[u8], dati: &[u8], chiave: &[u8]) -> bool {
    una_buona(firme, dati, chiave).is_some()
}

fn una_buona(mut r: &[u8], dati: &[u8], chiave: &[u8]) -> Option<()> {
    let lunga = chiave.len();
    let chiave = rsa::RsaPublicKey::new_with_max_size(rsa::BigUint::from_bytes_be(chiave), rsa::BigUint::from(65537u32), 4096).ok()?;
    while let Some((&tag, resto)) = r.split_first() {
        let u16_ = |b: &[u8], o: usize| Some((*b.get(o)? as usize) << 8 | *b.get(o + 1)? as usize);
        let (n, h) = match (tag & 0x40 != 0, tag & 3) {
            (true, _) => match *resto.first()? as usize {
                a if a < 192 => (a, 1),
                a if a < 224 => (((a - 192) << 8) + *resto.get(1)? as usize + 192, 2),
                _ => return None,
            },
            (_, 0) => (*resto.first()? as usize, 1),
            (_, 1) => (u16_(resto, 0)?, 2),
            _ => return None,
        };
        let p = resto.get(h..h + n)?;
        r = &resto[h + n..];
        let tipo = if tag & 0x40 != 0 { tag & 0x3f } else { tag >> 2 & 0xf };
        // Firma versione 4, RSA con SHA-256 o SHA-512.
        if tipo != 2 || p.len() < 6 || p[0] != 4 || p[1] > 1 || p[2] != 1 || !matches!(p[3], 8 | 10) {
            continue;
        }
        let capo = 6 + u16_(p, 4)?;
        let dopo = capo + 2 + u16_(p, capo)? + 2;
        let coda = [p.get(..capo)?, &[4, 0xff], &(capo as u32).to_be_bytes()].concat();
        // Il numero della firma perde gli zeri davanti.
        let s = p.get(dopo + 2..)?;
        let s = [&vec![0; lunga.checked_sub(s.len())?][..], s].concat();
        let ok = if p[3] == 8 {
            chiave.verify(rsa::Pkcs1v15Sign::new::<Sha256>(), &Sha256::new().chain_update(dati).chain_update(&coda).finalize(), &s)
        } else {
            chiave.verify(rsa::Pkcs1v15Sign::new::<Sha512>(), &Sha512::new().chain_update(dati).chain_update(&coda).finalize(), &s)
        };
        if ok.is_ok() {
            return Some(());
        }
    }
    None
}

pub fn base64(b: impl Iterator<Item = u8>) -> Vec<u8> {
    let (mut v, mut a, mut n) = (Vec::new(), 0u32, 0);
    for c in b {
        let d = match c { b'A'..=b'Z' => c - b'A', b'a'..=b'z' => c - b'a' + 26, b'0'..=b'9' => c - b'0' + 52, b'+' => 62, b'/' => 63, _ => continue };
        (a, n) = (a << 6 | d as u32, n + 6);
        if n >= 8 {
            n -= 8;
            v.push((a >> n) as u8);
        }
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cat(t: &str) -> Catalogo {
        let mut c = Catalogo { fatti: vec!["main".into(), "universe".into()], ..Default::default() };
        c.elenco(t.as_bytes()).unwrap();
        c
    }

    #[test]
    fn dipendenze() {
        let mut c = cat("Package: a\nVersion: 1\nPre-Depends: libc6 (>= 2.3)\nDepends: manca | b (>= 1), posta, dpkg, python3:any\n\nPackage: b\nDepends: a, libc6\n\nPackage: libc6\nDepends: libc-bin\n\nPackage: exim\nProvides: posta (= 2), altro\n\nPackage: python3\n\nPackage: solo\nDepends: nonce\n\n");
        assert_eq!(c.dipendenze(&["a".into()], "", &[]).unwrap(), ["a", "libc6", "b", "exim", "python3"]);
        assert_eq!(c.dipendenze(&["a".into()], "", &["posta".into(), "b".into()]).unwrap(), ["a", "libc6", "python3"]);
        assert!(c.dipendenze(&["solo".into()], "", &[]).unwrap_err().contains("«nonce»"));
    }

    /// Un `InRelease` vero (accorciato non si può: la firma copre tutto), se c'è: `INRELEASE=file cargo test`.
    #[test]
    fn firma_di_ubuntu() {
        let Ok(f) = std::env::var("INRELEASE") else { return };
        let mut b = std::fs::read(f).unwrap();
        assert!(firmato(&b).unwrap().contains("\nSHA256:\n"));
        let k = b.len() / 2;
        b[k] ^= 1;
        assert!(firmato(&b).is_none());
    }
}
