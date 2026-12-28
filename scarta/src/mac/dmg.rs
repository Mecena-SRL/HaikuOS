//! L'immagine disco del Mac (UDIF): in fondo al file 512 byte che dicono dov'è l'indice, un XML con le partizioni; ognuna è una
//! lista di pezzi compressi. Si scioglie un pezzo per volta, quando serve.
use super::plist::{self, Valore};
use super::*;
use web::inflate;

fn coda(b: &[u8]) -> Option<&[u8]> { b.get(b.len().checked_sub(512)?..).filter(|c| c.starts_with(b"koly")) }
pub fn riconosci(b: &[u8]) -> bool { coda(b).is_some() || b.starts_with(b"encrcdsa") || crudo(b) }
/// Un disco senza compressione: HFS+ o APFS dal primo byte.
fn crudo(b: &[u8]) -> bool { matches!(b.get(1024..1026), Some(b"H+" | b"HX")) || b.get(32..36) == Some(b"NXSB") }

pub fn apri(b: &[u8], max: usize) -> Esito<Aperto> {
    if b.starts_with(b"encrcdsa") { return Err("L'immagine disco è cifrata con una password: sul Mac si può aprire e copiare quello che c'è dentro."); }
    let Some(c) = coda(b) else { return disco(&mut Crudo(b), max)?.ok_or(ROTTO) };
    let (at, n) = (b64(c, 216).ok_or(ROTTO)?, b64(c, 224).ok_or(ROTTO)?);
    let indice = at.checked_add(n).and_then(|f| b.get(at..f)).and_then(plist::leggi).ok_or(ROTTO)?;
    let parti = indice.get("resource-fork").and_then(|r| r.get("blkx")).ok_or(ROTTO)?;
    for p in parti.lista() {
        let Some(Valore::Dati(m)) = p.get("Data") else { continue };
        let mut d = Udif::new(b, m, b64(c, 24).ok_or(ROTTO)?, max).ok_or(ROTTO)?;
        if let Some(a) = disco(&mut d, max)? { return Ok(a); }
    }
    Err("Nell'immagine disco non c'è un disco del Mac (HFS+ o APFS).")
}

/// Quello che c'è nella partizione, se è una che si legge.
fn disco(d: &mut dyn Disco, max: usize) -> Esito<Option<Aperto>> {
    let Ok(t) = d.leggi(0, 2048) else { return Ok(None) };
    if t.get(32..36) == Some(b"NXSB") { return apfs::apri(d, max).map(Some); }
    if matches!(t.get(1024..1026), Some(b"H+" | b"HX")) { return hfs::apri(d, max).map(Some); }
    if d.leggi(0x8001, 5).is_ok_and(|t| t == b"CD001") { return iso::apri(d, max).map(Some); }
    Ok(None)
}

struct Crudo<'a>(&'a [u8]);
impl Disco for Crudo<'_> {
    fn leggi(&mut self, at: u64, n: usize) -> Esito<Vec<u8>> { (at as usize).checked_add(n).and_then(|f| self.0.get(at as usize..f)).map(Into::into).ok_or(ROTTO) }
}

struct Pezzo { tipo: usize, da: u64, lungo: u64, at: usize, n: usize }
struct Udif<'a> {
    b: &'a [u8],
    pezzi: Vec<Pezzo>,
    max: usize,
    /// Gli ultimi pezzi sciolti: i file si leggono quasi sempre in fila, con l'indice da un'altra parte.
    caldi: Vec<(usize, Vec<u8>)>,
}
impl<'a> Udif<'a> {
    fn new(b: &'a [u8], m: &[u8], base: usize, max: usize) -> Option<Self> {
        if !m.starts_with(b"mish") { return None; }
        let base = base.checked_add(b64(m, 24)?)?;
        let mut pezzi = Vec::new();
        for i in 0..b32(m, 200)? {
            let q = 204 + 40 * i;
            let tipo = b32(m, q)?;
            if tipo == 0xFFFF_FFFF { break; }
            let u = |k| b64(m, q + k);
            if tipo != 0x7FFF_FFFE { pezzi.push(Pezzo { tipo, da: (u(8)? as u64).checked_mul(512)?, lungo: (u(16)? as u64).checked_mul(512)?, at: base.checked_add(u(24)?)?, n: u(32)? }); }
        }
        pezzi.sort_by_key(|p| p.da);
        Some(Udif { b, pezzi, max, caldi: Vec::new() })
    }
    fn sciolto(&mut self, i: usize) -> Esito<&[u8]> {
        if let Some(k) = self.caldi.iter().position(|c| c.0 == i) {
            let c = self.caldi.remove(k);
            self.caldi.push(c);
        } else {
            let p = &self.pezzi[i];
            let lungo = p.lungo as usize;
            // Un pezzo vero è di un megabyte o poco più.
            if p.lungo > self.max.min(64 << 20) as u64 { return Err(crate::TROPPO); }
            let d = p.at.checked_add(p.n).and_then(|f| self.b.get(p.at..f)).ok_or(ROTTO)?;
            let mut o = match p.tipo {
                1 => d.to_vec(),
                0x8000_0004 => adc(d, lungo).ok_or(ROTTO)?,
                0x8000_0005 => inflate::zlib_decompress(d, lungo).map_err(|_| ROTTO)?,
                0x8000_0006 => crate::bz::intero(d, lungo).ok_or(ROTTO)?,
                0x8000_0007 => lzfse::lzfse(d, lungo).ok_or(ROTTO)?,
                0x8000_0008 => pkg::xz(d, lungo).ok_or(ROTTO)?,
                _ => return Err("L'immagine disco è compressa in un modo che non si conosce."),
            };
            o.resize(lungo, 0);
            // Sedici, ma mai più di metà di quanto si può tenere.
            while self.caldi.len() >= 16 || self.caldi.len() > 1 && self.caldi.len() * lungo > self.max / 2 { self.caldi.remove(0); }
            self.caldi.push((i, o));
        }
        Ok(&self.caldi.last().ok_or(ROTTO)?.1)
    }
}
impl Disco for Udif<'_> {
    fn leggi(&mut self, mut at: u64, n: usize) -> Esito<Vec<u8>> {
        if n > self.max { return Err(crate::TROPPO); }
        let mut o = Vec::with_capacity(n);
        while o.len() < n {
            let i = self.pezzi.partition_point(|p| p.da <= at).checked_sub(1).ok_or(ROTTO)?;
            let p = &self.pezzi[i];
            let (qui, tipo) = (at - p.da, p.tipo);
            let k = p.lungo.saturating_sub(qui).min((n - o.len()) as u64) as usize;
            if k == 0 { return Err(ROTTO); }
            // 0 e 2: zeri, non scritti.
            if matches!(tipo, 0 | 2) { o.resize(o.len() + k, 0); } else { o.extend(&self.sciolto(i)?[qui as usize..qui as usize + k]); }
            at += k as u64;
        }
        Ok(o)
    }
}

/// «Apple Data Compression»: byte così come sono, o copie di quelli già usciti.
fn adc(b: &[u8], max: usize) -> Option<Vec<u8>> {
    let (mut o, mut i) = (Vec::with_capacity(max), 0);
    while i < b.len() && o.len() < max {
        let c = b[i] as usize;
        if c & 0x80 != 0 { let n = (c & 0x7F) + 1; o.extend(b.get(i + 1..i + 1 + n)?); i += 1 + n; continue; }
        let (n, d, k) = if c & 0x40 != 0 { ((c & 0x3F) + 4, b16(b, i + 1)?, 3) } else { ((c >> 2 & 15) + 3, (c & 3) << 8 | *b.get(i + 1)? as usize, 2) };
        let da = o.len().checked_sub(d + 1)?;
        for j in da..da + n { o.push(o[j]); }
        i += k;
    }
    Some(o)
}

/// L'immagine sciolta tutta, controllata col CRC-32 che porta scritto.
#[cfg(test)]
pub fn sciogli(b: &[u8]) -> Vec<u8> {
    let c = coda(b).unwrap();
    let i = plist::leggi(&b[b64(c, 216).unwrap()..][..b64(c, 224).unwrap()]).unwrap();
    let mut tutto = Vec::new();
    for p in i.get("resource-fork").unwrap().get("blkx").unwrap().lista() {
        let Some(Valore::Dati(m)) = p.get("Data") else { panic!() };
        let mut d = Udif::new(b, m, b64(c, 24).unwrap(), usize::MAX).unwrap();
        let mut t = Vec::new();
        for i in 0..d.pezzi.len() { match d.pezzi[i].tipo { 2 => {} 0 => t.resize(t.len() + d.pezzi[i].lungo as usize, 0), _ => t.extend(d.sciolto(i).unwrap()) } }
        assert!(b32(m, 64) != Some(2) || b32(m, 72) == Some(inflate::crc32(&t) as usize), "{:?}", p.testo("Name"));
        tutto.append(&mut t);
    }
    tutto
}
