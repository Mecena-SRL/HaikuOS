//! Archivi ZIP per docx e odt. Lettura: metodo 0 (stored) e 8 (DEFLATE), tramite `inflate.rs`.
//! Scrittura: solo stored, con CRC-32. Nessuna allocazione, solo `core`.
//! Il CRC non viene verificato in lettura (**da verificare**: costo su ARM7 contro rischio di file corrotti).

use crate::inflate::inflate;
use crate::text::Error;

fn u16_at(b: &[u8], i: usize) -> Option<usize> {
    Some(u16::from_le_bytes([*b.get(i)?, *b.get(i + 1)?]) as usize)
}

fn u32_at(b: &[u8], i: usize) -> Option<usize> {
    Some(u32::from_le_bytes([*b.get(i)?, *b.get(i + 1)?, *b.get(i + 2)?, *b.get(i + 3)?]) as usize)
}

/// Cerca `name` nell'archivio e decomprime il contenuto in `out`. Ritorna i byte scritti.
/// Errore `Corrupt` se la voce manca o l'archivio è malformato; `BufferTooSmall` se il contenuto stored non entra.
pub fn extract(zip: &[u8], name: &[u8], out: &mut [u8]) -> Result<usize, Error> {
    match find_entry(zip, name).ok_or(Error::Corrupt)? {
        Entry::Stored(data) => {
            if data.len() > out.len() {
                return Err(Error::BufferTooSmall);
            }
            out[..data.len()].copy_from_slice(data);
            Ok(data.len())
        }
        Entry::Deflated(data) => inflate(data, out).ok_or(Error::Corrupt),
    }
}

enum Entry<'a> {
    Stored(&'a [u8]),
    Deflated(&'a [u8]),
}

/// Chiama `f` col nome di ogni voce, in ordine. `None` se l'archivio è malformato.
pub fn list<'a>(zip: &'a [u8], mut f: impl FnMut(&'a [u8])) -> Option<()> {
    voci(zip, |v| {
        f(v.nome);
        false
    })
}

/// Una voce dell'indice in fondo all'archivio.
pub struct Voce<'a> {
    pub nome: &'a [u8],
    /// 0 stored, 8 DEFLATE.
    pub metodo: usize,
    /// Dati come stanno nell'archivio (compressi se `metodo` è 8).
    pub dati: &'a [u8],
    /// Dimensione e CRC-32 dei dati veri.
    pub size: usize,
    pub crc: u32,
    /// Data e ora MS-DOS (data << 16 | ora).
    pub quando: u32,
    /// Campo extra della directory centrale.
    pub extra: &'a [u8],
}

/// Chiama `f` con ogni voce, in ordine, finché `f` dice sì. `None` se l'archivio è malformato.
pub fn voci<'a>(zip: &'a [u8], mut f: impl FnMut(&Voce<'a>) -> bool) -> Option<()> {
    // Fine dell'archivio: record EOCD (firma 0x06054b50), cerco dal fondo.
    let eocd = (0..=zip.len().checked_sub(22)?).rev().find(|&i| zip[i..i + 4] == [0x50, 0x4b, 0x05, 0x06])?;
    let mut p = u32_at(zip, eocd + 16)?;
    for _ in 0..u16_at(zip, eocd + 10)? {
        if zip.get(p..p + 4)? != [0x50, 0x4b, 0x01, 0x02] {
            return None;
        }
        let (nl, xl, local) = (u16_at(zip, p + 28)?, u16_at(zip, p + 30)?, u32_at(zip, p + 42)?);
        // Intestazione locale (firma 0x04034b50): i campi di lunghezza sono quelli locali.
        if zip.get(local..local + 4)? != [0x50, 0x4b, 0x03, 0x04] {
            return None;
        }
        let start = local + 30 + u16_at(zip, local + 26)? + u16_at(zip, local + 28)?;
        let v = Voce {
            nome: zip.get(p + 46..p + 46 + nl)?,
            metodo: u16_at(zip, p + 10)?,
            dati: zip.get(start..start + u32_at(zip, p + 20)?)?,
            size: u32_at(zip, p + 24)?,
            crc: u32_at(zip, p + 16)? as u32,
            quando: (u16_at(zip, p + 14)? << 16 | u16_at(zip, p + 12)?) as u32,
            extra: zip.get(p + 46 + nl..p + 46 + nl + xl)?,
        };
        if f(&v) {
            break;
        }
        p += 46 + nl + xl + u16_at(zip, p + 32)?;
    }
    Some(())
}

/// Cerca la voce `name`. `None` se la voce manca o l'archivio è malformato.
fn find_entry<'a>(zip: &'a [u8], name: &[u8]) -> Option<Entry<'a>> {
    let mut e = None;
    voci(zip, |v| {
        if v.nome == name {
            e = Some((v.metodo, v.dati));
        }
        e.is_some()
    })?;
    match e? {
        (0, d) => Some(Entry::Stored(d)),
        (8, d) => Some(Entry::Deflated(d)),
        _ => None,
    }
}

/// CRC-32 (IEEE), usato nelle intestazioni dello ZIP scritto.
pub fn crc32(data: &[u8]) -> u32 {
    let mut c: u32 = 0xFFFF_FFFF;
    for &b in data {
        c ^= b as u32;
        for _ in 0..8 {
            c = if c & 1 != 0 { (c >> 1) ^ 0xEDB8_8320 } else { c >> 1 };
        }
    }
    !c
}

fn put(out: &mut [u8], o: &mut usize, bytes: &[u8]) -> Option<()> {
    out.get_mut(*o..*o + bytes.len())?.copy_from_slice(bytes);
    *o += bytes.len();
    Some(())
}

/// Scrive un archivio ZIP con voci stored. Ritorna i byte scritti in `out`.
pub fn write(entries: &[(&[u8], &[u8])], out: &mut [u8]) -> Result<usize, Error> {
    write_opt(entries, out).ok_or(Error::BufferTooSmall)
}

fn write_opt(entries: &[(&[u8], &[u8])], out: &mut [u8]) -> Option<usize> {
    let mut o = 0;
    let mut central = [0u8; 8192];
    let mut cn = 0;
    for &(name, data) in entries {
        let local = o;
        let crc = crc32(data).to_le_bytes();
        let size = (data.len() as u32).to_le_bytes();
        let nlen = (name.len() as u16).to_le_bytes();
        put(out, &mut o, &[0x50, 0x4b, 0x03, 0x04, 20, 0, 0, 0, 0, 0, 0, 0, 0x21, 0])?;
        put(out, &mut o, &crc)?;
        put(out, &mut o, &size)?;
        put(out, &mut o, &size)?;
        put(out, &mut o, &nlen)?;
        put(out, &mut o, &[0, 0])?;
        put(out, &mut o, name)?;
        put(out, &mut o, data)?;
        // Voce della directory centrale: 46 byte fissi + nome.
        let mut c = [0u8; 46];
        c[..4].copy_from_slice(&[0x50, 0x4b, 0x01, 0x02]);
        c[4..6].copy_from_slice(&[20, 0]);
        c[6..8].copy_from_slice(&[20, 0]);
        c[16..20].copy_from_slice(&crc);
        c[20..24].copy_from_slice(&size);
        c[24..28].copy_from_slice(&size);
        c[28..30].copy_from_slice(&nlen);
        c[42..46].copy_from_slice(&(local as u32).to_le_bytes());
        central.get_mut(cn..cn + 46)?.copy_from_slice(&c);
        central.get_mut(cn + 46..cn + 46 + name.len())?.copy_from_slice(name);
        cn += 46 + name.len();
    }
    let cd_start = o;
    put(out, &mut o, &central[..cn])?;
    let count = (entries.len() as u16).to_le_bytes();
    let mut e = [0u8; 22];
    e[..4].copy_from_slice(&[0x50, 0x4b, 0x05, 0x06]);
    e[8..10].copy_from_slice(&count);
    e[10..12].copy_from_slice(&count);
    e[12..16].copy_from_slice(&(cn as u32).to_le_bytes());
    e[16..20].copy_from_slice(&(cd_start as u32).to_le_bytes());
    put(out, &mut o, &e)?;
    Some(o)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scrivi_e_rileggi() {
        let mut buf = [0u8; 1024];
        let n = write(&[(b"mimetype", b"application/test"), (b"a/b.xml", b"<x>ciao</x>")], &mut buf).unwrap();
        let mut out = [0u8; 64];
        let k = extract(&buf[..n], b"a/b.xml", &mut out).unwrap();
        assert_eq!(&out[..k], b"<x>ciao</x>");
        assert_eq!(extract(&buf[..n], b"manca", &mut out), Err(Error::Corrupt));
        assert_eq!(extract(&buf[..n], b"a/b.xml", &mut [0u8; 3]), Err(Error::BufferTooSmall));
    }

    #[test]
    fn crc_noto() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
    }

    #[test]
    fn archivio_di_libreoffice() {
        let mut out = [0u8; 8192];
        let n = extract(include_bytes!("../tests/fixtures/sample.odt"), b"content.xml", &mut out).unwrap();
        assert!(out[..n].starts_with(b"<?xml"));
    }
}
