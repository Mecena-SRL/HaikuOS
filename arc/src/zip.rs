//! ZIP (APPNOTE di PKWARE): indice in fondo, anche ZIP64; metodi 0, 8, 9, 12, 14, 93, 95, 98; password
//! AES (AE-1/AE-2 di WinZip) e, in sola lettura, la vecchia ZipCrypto. Si scrive Deflate e AES-256.
use crate::cripto::{ctr_zip, hmac_sha1, pbkdf2};
use crate::{crc32, a_dos, codec, da_dos, leggi, pulito, u16le, u32le, u64le, Dati, Errore, Esito, File, Formato, Voce, MAX_VOCI};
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

    fn chiaro(&self, p: &Pos) -> Esito<Vec<u8>> {
        // L'intestazione locale si legge solo ora: l'elenco non salta per tutto l'archivio.
        let l = leggi(&self.b, p.locale, 30)?;
        let d = &leggi(&self.b, p.locale + 30 + u16le(&l, 26)? + u16le(&l, 28)?, p.csize)?[..];
        if p.segni & 1 == 0 {
            return Ok(d.to_vec());
        }
        let pass = self.pass.as_deref().ok_or(Errore::Password)?.as_bytes();
        match p.aes {
            Some((_, forza @ 1..=3, _)) => {
                let k = 8 + 8 * forza as usize;
                let sale = k / 2;
                let n = d.len().checked_sub(sale + 12).ok_or(Errore::Rotto)?;
                let mut chiavi = [0u8; 66];
                pbkdf2::<Hmac<Sha1>>(pass, &d[..sale], 1000, &mut chiavi[..2 * k + 2]);
                if d[sale..sale + 2] != chiavi[2 * k..2 * k + 2] {
                    return Err(Errore::Password);
                }
                let c = &d[sale + 2..sale + 2 + n];
                if hmac_sha1(&chiavi[k..2 * k], c)[..10] != d[sale + 2 + n..] {
                    return Err(Errore::Rotto);
                }
                let mut o = c.to_vec();
                ctr_zip(&chiavi[..k], &mut o);
                Ok(o)
            }
            Some(_) => Err(Errore::NonSupportato),
            None => {
                let mut k = [0x1234_5678u32, 0x2345_6789, 0x3456_7890];
                let su = |k: &mut [u32; 3], c: u8| {
                    k[0] = !crc32_byte(!k[0], c);
                    k[1] = k[1].wrapping_add(k[0] & 255).wrapping_mul(134_775_813).wrapping_add(1);
                    k[2] = !crc32_byte(!k[2], (k[1] >> 24) as u8);
                };
                pass.iter().for_each(|&c| su(&mut k, c));
                let mut o: Vec<u8> = d
                    .iter()
                    .map(|&c| {
                        let t = (k[2] | 2) as u16;
                        let c = c ^ (t.wrapping_mul(t ^ 1) >> 8) as u8;
                        su(&mut k, c);
                        c
                    })
                    .collect();
                let prova = if p.segni & 8 != 0 { p.ora >> 8 & 255 } else { p.crc >> 24 };
                if o.len() < 12 || o[11] as u64 != prova {
                    return Err(Errore::Password);
                }
                o.drain(..12);
                Ok(o)
            }
        }
    }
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
        let (p, v) = (&self.pos[i], &self.voci[i]);
        let d = self.chiaro(p)?;
        let size = v.size as usize;
        let o = match p.metodo {
            0 => d,
            8 => codec::deflate(&d, size)?,
            9 => codec::apri(compcol::deflate64::Deflate64::decoder(), &d, size)?,
            12 => codec::apri(compcol::bzip2::Bzip2::decoder(), &d, size)?,
            14 => {
                let n = size.min(max);
                codec::apri(compcol::lzma::Decoder::zip_from_gp_flags(p.segni as u16, Some(n as u64)), &d, n)?
            }
            93 => codec::apri(compcol::zstd::Zstd::decoder(), &d, size)?,
            95 => codec::apri(compcol::xz::Xz::decoder(), &d, size)?,
            98 => codec::apri(compcol::ppmd::ZipDecoder::new(v.size), &d, size)?,
            _ => return Err(Errore::NonSupportato),
        };
        // AE-2 non scrive il CRC: ha già risposto l'HMAC.
        let ae2 = matches!(p.aes, Some((2, ..)));
        if o.len() != size || !ae2 && crc32(&o) as u64 != p.crc {
            // ZipCrypto con la password sbagliata passa il primo controllo una volta su 256.
            return Err(if p.segni & 1 != 0 && p.aes.is_none() { Errore::Password } else { Errore::Rotto });
        }
        Ok(o)
    }
}

pub fn crea(file: &[File], pass: Option<&str>, seme: &[u8; 32]) -> Esito<Vec<u8>> {
    let (mut out, mut cd) = (Vec::new(), Vec::new());
    let mut rng = kintsugi::crypto::Rng::new(seme);
    for f in file {
        let mut nome = String::from(f.nome);
        if f.cartella {
            nome.push('/');
        }
        let z = if f.dati.len() > 64 { codec::chiudi(compcol::deflate::Deflate::encoder(), f.dati)? } else { Vec::new() };
        let (mut metodo, mut corpo) = if !z.is_empty() && z.len() < f.dati.len() { (8u16, z) } else { (0, f.dati.to_vec()) };
        let (mut segni, mut crc, mut x) = (0x800u16, crc32(f.dati), Vec::new());
        if let Some(pass) = pass.filter(|_| !f.cartella) {
            let sale: [u8; 16] = rng.bytes();
            let mut chiavi = [0u8; 66];
            pbkdf2::<Hmac<Sha1>>(pass.as_bytes(), &sale, 1000, &mut chiavi);
            ctr_zip(&chiavi[..32], &mut corpo);
            let mac = hmac_sha1(&chiavi[32..64], &corpo);
            corpo = [&sale[..], &chiavi[64..], &corpo, &mac[..10]].concat();
            // Campo 0x9901: versione AE-2, «AE», forza 3 (256 bit), metodo vero.
            x = [&[0x01, 0x99, 7, 0, 2, 0, b'A', b'E', 3][..], &metodo.to_le_bytes()].concat();
            (metodo, segni, crc) = (99, segni | 1, 0);
        }
        let grande = f.dati.len().max(corpo.len()).max(out.len()) >= u32::MAX as usize;
        if grande || out.len() > u32::MAX as usize || nome.len() > u16::MAX as usize {
            return Err(Errore::Troppo);
        }
        let mut c = Vec::with_capacity(26);
        let ora = a_dos(f.mtime);
        for v in [if metodo == 99 { 51 } else { 20 }, segni, metodo, ora as u16, (ora >> 16) as u16] {
            c.extend_from_slice(&v.to_le_bytes());
        }
        for v in [crc, corpo.len() as u32, f.dati.len() as u32] {
            c.extend_from_slice(&v.to_le_bytes());
        }
        for v in [nome.len() as u16, x.len() as u16] {
            c.extend_from_slice(&v.to_le_bytes());
        }
        let at = (out.len() as u32).to_le_bytes();
        for b in [&b"PK\x03\x04"[..], &c, nome.as_bytes(), &x, &corpo] {
            out.extend_from_slice(b);
        }
        let attr = (if f.cartella { 0x10u32 } else { 0 }).to_le_bytes();
        for b in [&b"PK\x01\x02\x33\x00"[..], &c, &[0; 6], &attr, &at, nome.as_bytes(), &x] {
            cd.extend_from_slice(b);
        }
    }
    let n = u16::try_from(file.len()).map_err(|_| Errore::Troppo)?.to_le_bytes();
    let (len, at) = ((cd.len() as u32).to_le_bytes(), u32::try_from(out.len()).map_err(|_| Errore::Troppo)?.to_le_bytes());
    out.append(&mut cd);
    for b in [&b"PK\x05\x06\0\0\0\0"[..], &n, &n, &len, &at, &[0, 0]] {
        out.extend_from_slice(b);
    }
    Ok(out)
}
