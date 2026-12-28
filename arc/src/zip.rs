//! ZIP (APPNOTE di PKWARE): indice in fondo, anche ZIP64; metodi 0, 8, 9, 12, 14, 93, 95, 98; password
//! AES (AE-1/AE-2 di WinZip) e, in sola lettura, la vecchia ZipCrypto. Si scrive Deflate e AES-256.
use hmac::Mac;
use crate::cripto::{ctr_zip, pbkdf2};
use crate::{dentro, pezzo, Uscita, a_dos, codec, da_dos, leggi, pulito, u16le, u32le, u64le, Dati, Errore, Esito, File, Formato, Voce, MAX_VOCI};
use alloc::string::String;
use alloc::vec::Vec;
use compcol::Algorithm;
use hmac::Hmac;
use sha1::Sha1;

struct Pos {
    locale: u64,
    csize: u64,
    metodo: u64,
    segni: u64,
    crc: u64,
    ora: u64,
    aes: Option<(u64, u8, u64)>,
}

pub struct Zip {
    b: Dati,
    voci: Vec<Voce>,
    pos: Vec<Pos>,
    pass: Option<String>,
}

/// Il campo extra `id`.
fn extra(mut x: &[u8], id: u64) -> Option<&[u8]> {
    while x.len() >= 4 {
        let n = u16le(x, 2).ok()? as usize;
        let d = x.get(4..4 + n)?;
        if u16le(x, 0).ok()? == id {
            return Some(d);
        }
        x = &x[4 + n..];
    }
    None
}

impl Zip {
    pub fn apri(b: Dati, pass: Option<&str>) -> Esito<Zip> {
        // La coda dell'archivio: l'indice finale, col commento e il localizzatore ZIP64.
        let lunga = b.lungo().min(22 + 65535 + 20);
        let t = leggi(&b, b.lungo() - lunga, lunga)?;
        let fine = (0..=t.len().checked_sub(22).ok_or(Errore::Rotto)?).rev().find(|&i| t[i..i + 4] == *b"PK\x05\x06").ok_or(Errore::Rotto)?;
        let (mut n, mut at) = (u16le(&t, fine + 10)?, u32le(&t, fine + 16)?);
        if fine >= 20 && t[fine - 20..fine - 16] == *b"PK\x06\x07" {
            let z = leggi(&b, u64le(&t, fine - 12)?, 56)?;
            if z[..4] != *b"PK\x06\x06" {
                return Err(Errore::Rotto);
            }
            (n, at) = (u64le(&z, 32)?, u64le(&z, 48)?);
        }
        let (mut voci, mut pos) = (Vec::new(), Vec::new());
        for _ in 0..n.min(MAX_VOCI as u64) {
            let h = &leggi(&b, at, 46)?;
            if h[..4] != *b"PK\x01\x02" {
                return Err(Errore::Rotto);
            }
            let (nl, xl, cl) = (u16le(h, 28)?, u16le(h, 30)?, u16le(h, 32)?);
            let nx = leggi(&b, at + 46, nl + xl)?;
            let (nome, x) = nx.split_at(nl as usize);
            let (mut csize, mut size, mut locale) = (u32le(h, 20)?, u32le(h, 24)?, u32le(h, 42)?);
            if let Some(z) = extra(x, 1) {
                let mut k = 0;
                for v in [&mut size, &mut csize, &mut locale] {
                    if *v == 0xFFFF_FFFF {
                        *v = u64le(z, k)?;
                        k += 8;
                    }
                }
            }
            let segni = u16le(h, 8)?;
            let mut metodo = u16le(h, 10)?;
            let mut aes = None;
            if metodo == 99 {
                let a = extra(x, 0x9901).filter(|a| a.len() >= 7).ok_or(Errore::Rotto)?;
                aes = Some((u16le(a, 0)?, a[4], u16le(a, 5)?));
                metodo = u16le(a, 5)?;
            }
            // I nomi senza il segno UTF-8 sono spesso UTF-8 lo stesso; se no Latin-1.
            let testo = core::str::from_utf8(nome).map_or_else(|_| nome.iter().map(|&c| c as char).collect(), String::from);
            let ora = u32le(h, 12)?;
            if let Some(nome) = pulito(&testo).filter(|n| !n.starts_with("__MACOSX")) {
                let cartella = testo.ends_with(['/', '\\']);
                voci.push(Voce { nome, cartella, size, mtime: da_dos(ora as u32), cifrata: segni & 1 != 0 });
                pos.push(Pos { locale, csize, metodo, segni, crc: u32le(h, 16)?, ora, aes });
            }
            at += 46 + nl + xl + cl;
        }
        Ok(Zip { b, voci, pos, pass: pass.map(String::from) })
    }

    /// Dove stanno i byte di `p` e come si aprono: la password si prova qui.
    fn corpo(&self, p: &Pos) -> Esito<Corpo> {
        // L'intestazione locale si legge solo ora: l'elenco non salta per tutto l'archivio.
        let l = leggi(&self.b, p.locale, 30)?;
        let mut da = p.locale + 30 + u16le(&l, 26)? + u16le(&l, 28)?;
        dentro(&self.b, da, p.csize)?;
        let mut resta = p.csize;
        let chiave = if p.segni & 1 == 0 {
            Chiave::No
        } else {
            let pass = self.pass.as_deref().ok_or(Errore::Password)?.as_bytes();
            match p.aes {
                Some((_, forza @ 1..=3, _)) => {
                    let k = 8 + 8 * forza as usize;
                    let sale = k / 2;
                    resta = resta.checked_sub(sale as u64 + 12).ok_or(Errore::Rotto)?;
                    let testa = leggi(&self.b, da, sale as u64 + 2)?;
                    let mut chiavi = [0u8; 66];
                    pbkdf2::<Hmac<Sha1>>(pass, &testa[..sale], 1000, &mut chiavi[..2 * k + 2]);
                    if testa[sale..] != chiavi[2 * k..2 * k + 2] {
                        return Err(Errore::Password);
                    }
                    da += sale as u64 + 2;
                    Chiave::Aes(chiavi[..k].to_vec(), mac_nuovo(&chiavi[k..2 * k]))
                }
                Some(_) => return Err(Errore::NonSupportato),
                None => {
                    let mut k = CHIAVI_ZIP;
                    pass.iter().for_each(|&c| avanza(&mut k, c));
                    resta = resta.checked_sub(12).ok_or(Errore::Rotto)?;
                    let mut testa = leggi(&self.b, da, 12)?;
                    testa.iter_mut().for_each(|c| *c = zip_apri(&mut k, *c));
                    let prova = if p.segni & 8 != 0 { p.ora >> 8 & 255 } else { p.crc >> 24 };
                    if testa[11] as u64 != prova {
                        return Err(Errore::Password);
                    }
                    da += 12;
                    Chiave::Zip(k)
                }
            }
        };
        Ok(Corpo { b: self.b.clone(), da, resta, blocco: 0, chiave })
    }
}

enum Chiave {
    No,
    Aes(Vec<u8>, Hmac<Sha1>),
    Zip([u32; 3]),
}

/// I byte compressi di una voce, decifrati un pezzo per volta.
struct Corpo {
    b: Dati,
    da: u64,
    resta: u64,
    blocco: u64,
    chiave: Chiave,
}

impl Corpo {
    fn avanti(&mut self, o: &mut Vec<u8>) -> Esito<()> {
        // Multiplo di 16: il contatore di AES va a blocchi.
        let mut d = leggi(&self.b, self.da, self.resta.min(1 << 16))?;
        match &mut self.chiave {
            Chiave::No => {}
            Chiave::Aes(k, mac) => {
                mac.update(&d);
                ctr_zip(k, self.blocco, &mut d);
                self.blocco += d.len() as u64 / 16;
            }
            Chiave::Zip(k) => d.iter_mut().for_each(|c| *c = zip_apri(k, *c)),
        }
        self.da += d.len() as u64;
        self.resta -= d.len() as u64;
        o.extend_from_slice(&d);
        Ok(())
    }

    /// Con AES la firma sta in fondo: vale per tutto, anche per quello che il decompressore non ha letto.
    fn chiudi(mut self) -> Esito<()> {
        let mut via = Vec::new();
        while self.resta > 0 {
            via.clear();
            self.avanti(&mut via)?;
        }
        match self.chiave {
            Chiave::Aes(_, mac) if mac.clone().finalize().into_bytes()[..10] != leggi(&self.b, self.da, 10)?[..] => Err(Errore::Rotto),
            _ => Ok(()),
        }
    }
}

fn mac_nuovo(k: &[u8]) -> Hmac<Sha1> {
    <Hmac<Sha1> as Mac>::new_from_slice(k).unwrap_or_else(|_| unreachable!())
}

const CHIAVI_ZIP: [u32; 3] = [0x1234_5678, 0x2345_6789, 0x3456_7890];
fn avanza(k: &mut [u32; 3], c: u8) {
    k[0] = !crc32_byte(!k[0], c);
    k[1] = k[1].wrapping_add(k[0] & 255).wrapping_mul(134_775_813).wrapping_add(1);
    k[2] = !crc32_byte(!k[2], (k[1] >> 24) as u8);
}
fn zip_apri(k: &mut [u32; 3], c: u8) -> u8 {
    let t = (k[2] | 2) as u16;
    let c = c ^ (t.wrapping_mul(t ^ 1) >> 8) as u8;
    avanza(k, c);
    c
}
/// Un passo di CRC-32 (serve a ZipCrypto).
fn crc32_byte(crc: u32, c: u8) -> u32 {
    let mut x = !crc ^ c as u32;
    for _ in 0..8 {
        x = x >> 1 ^ (0xEDB8_8320 & (x & 1).wrapping_neg());
    }
    !x
}

impl Formato for Zip {
    fn voci(&self) -> &[Voce] {
        &self.voci
    }
    fn estrai(&mut self, i: usize, max: usize) -> Esito<Vec<u8>> {
        let mut o = Vec::new();
        o.try_reserve_exact((self.voci[i].size as usize).min(max)).map_err(|_| Errore::Troppo)?;
        self.estrai_su(i, max, &mut |d| {
            o.extend_from_slice(d);
            Ok(())
        })?;
        Ok(o)
    }
    fn estrai_su(&mut self, i: usize, _: usize, out: Uscita) -> Esito<()> {
        let (p, size) = (&self.pos[i], self.voci[i].size);
        let mut c = self.corpo(p)?;
        let (mut crc, mut n) = (compcol::checksum::Crc32::new(), 0u64);
        let mut fuori = |d: &[u8]| {
            crc.update(d);
            n += d.len() as u64;
            if n > size {
                return Err(Errore::Rotto);
            }
            out(d)
        };
        let dentro = &mut |o: &mut Vec<u8>| c.avanti(o);
        match p.metodo {
            0 => {
                let mut d = Vec::new();
                loop {
                    d.clear();
                    dentro(&mut d)?;
                    if d.is_empty() {
                        break;
                    }
                    fuori(&d)?;
                }
            }
            8 => codec::apri_su(compcol::deflate::Deflate::decoder(), size, dentro, &mut fuori)?,
            9 => codec::apri_su(compcol::deflate64::Deflate64::decoder(), size, dentro, &mut fuori)?,
            12 => codec::apri_su(compcol::bzip2::Bzip2::decoder(), size, dentro, &mut fuori)?,
            14 => codec::apri_su(compcol::lzma::Decoder::zip_from_gp_flags(p.segni as u16, Some(size)), size, dentro, &mut fuori)?,
            93 => codec::apri_su(compcol::zstd::Zstd::decoder(), size, dentro, &mut fuori)?,
            95 => codec::apri_su(compcol::xz::Xz::decoder(), size, dentro, &mut fuori)?,
            98 => codec::apri_su(compcol::ppmd::ZipDecoder::new(size), size, dentro, &mut fuori)?,
            _ => return Err(Errore::NonSupportato),
        }
        c.chiudi()?;
        // AE-2 non scrive il CRC: ha già risposto l'HMAC.
        let ae2 = matches!(p.aes, Some((2, ..)));
        if n != size || !ae2 && crc.finalize() as u64 != p.crc {
            // ZipCrypto con la password sbagliata passa il primo controllo una volta su 256.
            return Err(if p.segni & 1 != 0 && p.aes.is_none() { Errore::Password } else { Errore::Rotto });
        }
        Ok(())
    }
}

/// Scrive in coda: di ogni file si sanno CRC e misure solo dopo, e stanno dietro ai dati (segno 8).
pub fn crea_su(file: &[File], pass: Option<&str>, seme: &[u8; 32], out: Uscita) -> Esito<()> {
    let (mut scritti, mut cd) = (0u64, Vec::new());
    let mut rng = kintsugi::crypto::Rng::new(seme);
    let mut su = |d: &[u8], scritti: &mut u64| {
        *scritti += d.len() as u64;
        out(d)
    };
    for f in file {
        let mut nome = String::from(f.nome);
        if f.cartella {
            nome.push('/');
        }
        let size = f.dati.lungo();
        if size >= u32::MAX as u64 || nome.len() > u16::MAX as usize {
            return Err(Errore::Troppo);
        }
        // Un assaggio dal mezzo: ciò che è già compresso si copia.
        let n = size.min(1 << 16);
        let mut metodo = if n > 64 && crate::ori::comprimibile(&pezzo(f.dati, (size - n) / 2, n as usize)?) { 8u16 } else { 0 };
        let (mut segni, mut x, mut cifra) = (0x808u16, Vec::new(), None);
        let mut testa = Vec::new();
        if let Some(pass) = pass.filter(|_| !f.cartella) {
            let sale: [u8; 16] = rng.bytes();
            let mut chiavi = [0u8; 66];
            pbkdf2::<Hmac<Sha1>>(pass.as_bytes(), &sale, 1000, &mut chiavi);
            testa = [&sale[..], &chiavi[64..]].concat();
            cifra = Some((chiavi, mac_nuovo(&chiavi[32..64]), 0u64, Vec::new()));
            // Campo 0x9901: versione AE-2, «AE», forza 3 (256 bit), metodo vero.
            x = [&[0x01, 0x99, 7, 0, 2, 0, b'A', b'E', 3][..], &metodo.to_le_bytes()].concat();
            (metodo, segni) = (99, segni | 1);
        }
        let comprime = metodo == 8 || metodo == 99 && x[9] == 8;
        let inizio = scritti;
        let ora = a_dos(f.mtime);
        let mut c = Vec::with_capacity(26);
        for v in [if metodo == 99 { 51u16 } else { 20 }, segni, metodo, ora as u16, (ora >> 16) as u16] {
            c.extend_from_slice(&v.to_le_bytes());
        }
        let campi = c.len();
        c.extend_from_slice(&[0; 12]);
        for v in [nome.len() as u16, x.len() as u16] {
            c.extend_from_slice(&v.to_le_bytes());
        }
        for b in [&b"PK\x03\x04"[..], &c, nome.as_bytes(), &x, &testa] {
            su(b, &mut scritti)?;
        }
        let mut corpo = testa.len() as u64;
        let mut enc = comprime.then(|| compcol::deflate::Deflate::encoder());
        let (mut crc, mut at) = (compcol::checksum::Crc32::new(), 0u64);
        // Il cifrario va a blocchi di 16: la coda aspetta il pezzo dopo.
        let mut scrivi = |d: &[u8], fine: bool| -> Esito<()> {
            let Some((chiavi, mac, blocco, coda)) = &mut cifra else {
                corpo += d.len() as u64;
                return su(d, &mut scritti);
            };
            coda.extend_from_slice(d);
            let n = if fine { coda.len() } else { coda.len() & !15 };
            ctr_zip(&chiavi[..32], *blocco, &mut coda[..n]);
            mac.update(&coda[..n]);
            *blocco += n as u64 / 16;
            corpo += n as u64;
            su(&coda[..n], &mut scritti)?;
            coda.drain(..n);
            Ok(())
        };
        loop {
            let d = pezzo(f.dati, at, (size - at).min(1 << 18) as usize)?;
            at += d.len() as u64;
            crc.update(&d);
            match &mut enc {
                Some(e) => codec::avanti(e, &d, at == size, &mut |z| scrivi(z, false))?,
                None => scrivi(&d, false)?,
            }
            if at == size {
                break;
            }
        }
        scrivi(&[], true)?;
        if let Some((_, mac, ..)) = cifra {
            su(&mac.finalize().into_bytes()[..10], &mut scritti)?;
            corpo += 10;
        }
        if corpo >= u32::MAX as u64 || scritti >= u32::MAX as u64 {
            return Err(Errore::Troppo);
        }
        let crc = if metodo == 99 { 0 } else { crc.finalize() };
        for (k, v) in [crc, corpo as u32, size as u32].into_iter().enumerate() {
            c[campi + 4 * k..][..4].copy_from_slice(&v.to_le_bytes());
        }
        for b in [&b"PK\x07\x08"[..], &c[campi..campi + 12]] {
            su(b, &mut scritti)?;
        }
        let attr = (if f.cartella { 0x10u32 } else { 0 }).to_le_bytes();
        let at = (inizio as u32).to_le_bytes();
        for b in [&b"PK\x01\x02\x33\x00"[..], &c, &[0; 6], &attr, &at, nome.as_bytes(), &x] {
            cd.extend_from_slice(b);
        }
    }
    let n = u16::try_from(file.len()).map_err(|_| Errore::Troppo)?.to_le_bytes();
    let (len, at) = ((cd.len() as u32).to_le_bytes(), u32::try_from(scritti).map_err(|_| Errore::Troppo)?.to_le_bytes());
    out(&cd)?;
    for b in [&b"PK\x05\x06\0\0\0\0"[..], &n, &n, &len, &at, &[0, 0]] {
        out(b)?;
    }
    Ok(())
}
