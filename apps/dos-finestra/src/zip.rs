//! Il minimo di ZIP che serve per un gioco: indice in fondo, voci copiate o DEFLATE, niente cartelle annidate
//! da ricreare (i nomi restano col loro percorso).
use alloc::string::String;

fn u16at(d: &[u8], a: usize) -> usize { d.get(a..a + 2).map_or(0, |b| u16::from_le_bytes([b[0], b[1]]) as usize) }
fn u32at(d: &[u8], a: usize) -> usize { u16at(d, a) | u16at(d, a + 2) << 16 }

/// Mette i file sul disco della macchina e dice quale programma lanciare.
pub fn estrai(d: &[u8], pc: &mut dos::Pc, nome: &str) -> Option<String> {
    let end = d.windows(4).rposition(|w| w == b"PK\x05\x06")?;
    let mut at = u32at(d, end + 16);
    let voglio = nome.rsplit_once('.').map_or(nome, |p| p.0);
    let mut scelto: Option<(u8, String)> = None;
    let mut totale = 0;
    for _ in 0..u16at(d, end + 10).min(500) {
        if d.get(at..at + 4) != Some(b"PK\x01\x02") { break; }
        let (metodo, csize, size, len) = (u16at(d, at + 10), u32at(d, at + 20), u32at(d, at + 24), u16at(d, at + 28));
        let locale = u32at(d, at + 42);
        let path = core::str::from_utf8(d.get(at + 46..at + 46 + len)?).ok()?;
        at += 46 + len + u16at(d, at + 30) + u16at(d, at + 32);
        totale += size;
        if path.ends_with('/') || totale > 16 << 20 { continue; }
        let da = locale + 30 + u16at(d, locale + 26) + u16at(d, locale + 28);
        let raw = d.get(da..da.checked_add(csize)?)?;
        let dati = match metodo {
            0 => raw.to_vec(),
            8 => web::inflate::inflate_raw(raw, size).ok()?.0,
            _ => continue,
        };
        pc.add(path, dati);
        // Il programma: quello col nome dello zip, poi il più vicino alla radice; mai installatori ed estensori.
        let file = path.rsplit('/').next().unwrap_or(path);
        let Some((base, ext)) = file.rsplit_once('.') else { continue };
        if !(ext.eq_ignore_ascii_case("com") || ext.eq_ignore_ascii_case("exe")) { continue; }
        if ["setup", "install", "cwsdpmi"].iter().any(|n| base.eq_ignore_ascii_case(n)) { continue; }
        // Chi vuole il DPMI (DJGPP) viene dopo ogni altro.
        let dpmi = pc.files.last().is_some_and(|f| f.data.windows(8).take(2048).any(|w| w == b"go32stub"));
        let voto = if dpmi { 255 } else if base.eq_ignore_ascii_case(voglio) { 0 } else { 1 + path.matches('/').count().min(200) as u8 };
        if scelto.as_ref().is_none_or(|s| voto < s.0) { scelto = Some((voto, path.into())); }
    }
    scelto.map(|s| s.1)
}
