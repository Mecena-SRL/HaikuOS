//! Il pacchetto `.pkg`: un archivio xar (indice XML compresso, poi i dati), con dentro uno o più `Payload`, che sono archivi cpio
//! compressi. Gli script non si eseguono.
use super::plist::Xml;
use super::*;
use web::inflate;

pub fn apri(b: &[u8], max: usize) -> Esito<Aperto> {
    let (testa, n, m) = (b16(b, 4).ok_or(ROTTO)?, b64(b, 8).ok_or(ROTTO)?, b64(b, 16).ok_or(ROTTO)?);
    let dati = testa.checked_add(n).filter(|&d| d <= b.len() && m < 64 << 20).ok_or(ROTTO)?;
    let indice = inflate::zlib_decompress(&b[testa..dati], m).map_err(|_| ROTTO)?;
    let voci = indice_xar(core::str::from_utf8(&indice).map_err(|_| ROTTO)?).ok_or(ROTTO)?;
    let mut a = Aperto::default();
    let mut tot = 0;
    let file = |n: &str| voci.iter().find(|v| v.nome == n).and_then(|v| v.byte(b, dati, 16 << 20));
    if let Some(d) = file("Distribution") {
        let mut x = Xml { t: core::str::from_utf8(&d).map_err(|_| ROTTO)? };
        while let Some(g) = x.segno() { if g == "title" { a.nome = x.testo().trim().into(); break; } }
    }
    for v in voci.iter().filter(|v| v.nome == "Payload" || v.nome.ends_with("/Payload")) {
        let info = file(&[v.nome.trim_end_matches("Payload"), "PackageInfo"].concat()).unwrap_or_default();
        let info = core::str::from_utf8(&info).map_err(|_| ROTTO)?;
        let casa = attributo(info, "install-location").unwrap_or_default();
        if a.versione.is_empty() { a.versione = attributo(info, "version").unwrap_or_default(); }
        // Dall'identificativo, se un titolo non c'è: `com.esempio.pkg.Nome` → `Nome`.
        if a.nome.is_empty() { a.nome = attributo(info, "identifier").and_then(|i| i.rsplit('.').find(|p| *p != "pkg").map(Into::into)).unwrap_or_default(); }
        let p = v.byte(b, dati, max).ok_or(ROTTO)?;
        let c = if p.starts_with(b"\x1F\x8B") { inflate::gzip_decompress(&p, max).map_err(|_| ROTTO)? } else if p.starts_with(b"pbzx") { pbzx(&p, max)? } else if p.starts_with(b"BZh") { crate::bz::intero(&p, max).ok_or(ROTTO)? } else { p };
        tot += c.len();
        if tot > max { return Err(crate::TROPPO); }
        cpio(&c, casa.trim_matches('/'), &mut a.roba).ok_or(ROTTO)?;
    }
    if a.roba.is_empty() { return Err("Il pacchetto non contiene file: forse li scarica da internet."); }
    Ok(a)
}

fn attributo(t: &str, k: &str) -> Option<String> {
    let mut x = Xml { t };
    let g = loop { let g = x.intero()?; if g.starts_with("pkg-info") { break g; } };
    let da = g.find(&[" ", k, "=\""].concat())? + k.len() + 3;
    Some(plist::pulito(&g[da..da + g[da..].find('"')?]))
}

struct Voce { nome: String, at: usize, n: usize, modo: String }
impl Voce {
    fn byte(&self, b: &[u8], dati: usize, max: usize) -> Option<Vec<u8>> {
        let da = dati.checked_add(self.at)?;
        let d = b.get(da..da.checked_add(self.n)?)?;
        if self.modo.contains("gzip") { inflate::zlib_decompress(d, max).ok() } else if self.modo.contains("bzip2") { crate::bz::intero(d, max) } else { Some(d.into()) }
    }
}
/// I file dell'indice, coi percorsi interi. Il nome può venire dopo i dati, anche per le cartelle: si mettono insieme alla fine.
fn indice_xar(t: &str) -> Option<Vec<Voce>> {
    let (mut x, mut v, mut su, mut dati) = (Xml { t }, Vec::<(Voce, Option<usize>)>::new(), Vec::new(), false);
    while let Some(g) = x.intero() {
        let c = g.split_whitespace().next()?;
        if c == "file" {
            if v.len() >= FILE_MAX || su.len() > 64 { return None; }
            v.push((Voce { nome: String::new(), at: 0, n: 0, modo: String::new() }, su.last().copied()));
            su.push(v.len() - 1);
            continue;
        }
        let Some(&i) = su.last() else { continue };
        let ora = &mut v[i].0;
        match c {
            "/file" => { su.pop()?; }
            "ea" => { while x.segno()? != "/ea" {} }
            "data" | "/data" => dati = c == "data",
            "name" => ora.nome = x.testo(),
            "offset" if dati => ora.at = x.testo().trim().parse().ok()?,
            "length" if dati => ora.n = x.testo().trim().parse().ok()?,
            "encoding" if dati => ora.modo = g.into(),
            _ => {}
        }
    }
    // Chi sta sopra viene sempre prima.
    for i in 0..v.len() { if let Some(p) = v[i].1 { v[i].0.nome = [&v[p].0.nome, "/", &v[i].0.nome].concat(); } }
    Some(v.into_iter().map(|v| v.0).collect())
}

/// Pezzi con la loro misura, compressi in xz se conviene.
fn pbzx(b: &[u8], max: usize) -> Esito<Vec<u8>> {
    let (mut o, mut i) = (Vec::new(), 12);
    while i + 16 <= b.len() {
        let (n, k) = (b64(b, i).ok_or(ROTTO)?, b64(b, i + 8).ok_or(ROTTO)?);
        let d = (i + 16).checked_add(k).and_then(|f| b.get(i + 16..f)).ok_or(ROTTO)?;
        if n > max - o.len() { return Err(crate::TROPPO); }
        if d.starts_with(b"\xFD7zXZ") { o.extend(xz(d, n).ok_or(ROTTO)?) } else { o.extend(d) }
        i += 16 + k;
    }
    Ok(o)
}

/// Un file `.xz`: blocchi LZMA2 con intestazione e controllo.
pub fn xz(b: &[u8], max: usize) -> Option<Vec<u8>> {
    let controllo = match b.strip_prefix(b"\xFD7zXZ\0")?.get(1)? & 15 { 0 => 0, 1..=3 => 4, 4..=6 => 8, 7..=9 => 16, 10..=12 => 32, _ => 64 };
    let (mut o, mut i) = (Vec::new(), 12);
    loop {
        let h = *b.get(i)? as usize;
        if h == 0 { return Some(o); }
        let f = *b.get(i + 1)?;
        let mut p = i + 2;
        let mut num = || { let (mut v, mut k) = (0u64, 0); loop { let c = *b.get(p)?; p += 1; v |= ((c & 127) as u64).checked_shl(k)?; k += 7; if c < 128 { return Some(v); } } };
        for _ in 0..(f >> 6 & 1) + (f >> 7) { num()?; }
        // Un filtro solo, LZMA2.
        if f & 3 != 0 || num()? != 0x21 { return None; }
        let da = i + (h + 1) * 4;
        o.extend(crate::lzma::apri2(b.get(da - 1..)?, max - o.len())?);
        let mut e = da;
        loop {
            let c = *b.get(e)? as usize;
            let k = |at| b16(b, at);
            e += match c { 0 => { e += 1; break; } 1..=0x7F => k(e + 1)? + 4, _ => k(e + 3)? + 6 + (c >= 0xC0) as usize };
        }
        i = e.next_multiple_of(4) + controllo;
    }
}

/// L'archivio cpio «odc»: numeri in ottale scritti a lettere.
fn cpio(b: &[u8], casa: &str, o: &mut Roba) -> Option<()> {
    let mut i = 0;
    while b.get(i..i + 6)? == b"070707" {
        let num = |at: usize, k: usize| b.get(i + at..i + at + k)?.iter().try_fold(0usize, |a, c| (b'0'..=b'7').contains(c).then(|| a << 3 | (c - b'0') as usize));
        let (modo, data, nn, n) = (num(18, 6)?, num(48, 11)?, num(59, 6)?, num(65, 11)?);
        let nome = String::from_utf8_lossy(b.get(i + 76..i + 76 + nn.checked_sub(1)?)?).into_owned();
        if nome == "TRAILER!!!" { return Some(()); }
        let da = i + 76 + nn;
        let d = b.get(da..da.checked_add(n)?)?;
        i = da + n;
        let nome = nome.trim_start_matches("./").trim_matches('/');
        if nome.is_empty() || nome == "." { continue; }
        if o.len() >= FILE_MAX { return None; }
        let nome = if casa.is_empty() { nome.into() } else { [casa, "/", nome].concat() };
        match modo & 0xF000 {
            0x8000 => o.push((nome, Cosa::file(d.into(), modo, data as u64))),
            0xA000 => o.push((nome, Cosa::Link(String::from_utf8_lossy(d).into_owned()))),
            _ => {}
        }
    }
    None
}
