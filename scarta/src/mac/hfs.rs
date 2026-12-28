//! Il disco HFS+ (nota tecnica TN1150 di Apple): un albero col catalogo di cartelle e file, blocchi a gruppi. Solo lettura.
use super::*;
use alloc::collections::BTreeMap;

/// Le date di HFS+ partono dal 1904.
const DAL_1904: u64 = 2_082_844_800;

/// Dove sta un file: lunghezza e gruppi di blocchi (inizio, quanti).
#[derive(Clone, Default)]
struct Fork { n: u64, blocchi: Vec<[u64; 2]> }
fn gruppi(b: &[u8], at: usize) -> Option<Vec<[u64; 2]>> {
    let mut v = Vec::new();
    for i in 0..8 { let e = [b32(b, at + 8 * i)? as u64, b32(b, at + 8 * i + 4)? as u64]; if e[1] > 0 { v.push(e); } }
    Some(v)
}
fn fork(b: &[u8], at: usize) -> Option<Fork> { Some(Fork { n: b64(b, at)? as u64, blocchi: gruppi(b, at + 16)? }) }

struct Hfs<'a> { d: &'a mut dyn Disco, blocco: u64, max: usize, /** File → pezzi oltre i primi otto: (primo blocco, gruppi). */ oltre: BTreeMap<(usize, usize), Vec<(usize, Vec<[u64; 2]>)>> }
impl Hfs<'_> {
    fn leggi(&mut self, id: usize, tipo: usize, f: &Fork) -> Esito<Vec<u8>> {
        if f.n > self.max as u64 { return Err(crate::TROPPO); }
        let mut o = Vec::with_capacity(f.n as usize);
        let altri = self.oltre.get(&(id, tipo)).cloned().unwrap_or_default();
        for [da, n] in f.blocchi.iter().copied().chain(altri.into_iter().flat_map(|a| a.1)) {
            let k = (n * self.blocco).min(f.n - o.len() as u64);
            if k > 0 { o.extend(self.d.leggi(da * self.blocco, k as usize)?); }
        }
        if (o.len() as u64) < f.n { return Err(ROTTO); }
        Ok(o)
    }
}

/// Le foglie di un albero, in ordine: chiave e dato di ognuna.
fn foglie<'a>(t: &'a [u8], mut f: impl FnMut(&'a [u8], &'a [u8]) -> Option<()>) -> Option<()> {
    let (mut n, nodo) = (b32(t, 24)?, b16(t, 32)?);
    let mut giri = 0;
    while n != 0 {
        giri += 1;
        let b = t.get(n.checked_mul(nodo)?..(n + 1).checked_mul(nodo)?)?;
        if giri > t.len() / nodo.max(512) + 1 { return None; }
        for i in 0..b16(b, 10)? {
            let posto = |i: usize| b16(b, nodo.checked_sub(2 * (i + 1))?);
            let r = b.get(posto(i)?..posto(i + 1)?)?;
            let k = b16(r, 0)?;
            f(r.get(2..2 + k)?, r.get((2 + k + 1) & !1..)?)?;
        }
        n = b32(b, 0)?;
    }
    Some(())
}

struct Voce { padre: usize, nome: String }

pub fn apri(d: &mut dyn Disco, max: usize) -> Esito<Aperto> {
    let v = d.leggi(1024, 512)?;
    let mut h = Hfs { d, blocco: b32(&v, 40).filter(|b| b.is_power_of_two()).ok_or(ROTTO)? as u64, max, oltre: BTreeMap::new() };
    let di = |at| fork(&v, at).ok_or(ROTTO);
    // Prima dove continuano i file molto spezzettati, poi il catalogo.
    let t = h.leggi(3, 0, &di(192)?)?;
    if !t.is_empty() {
        let mut m: BTreeMap<_, Vec<_>> = BTreeMap::new();
        foglie(&t, |k, v| { m.entry((b32(k, 2)?, *k.first()? as usize)).or_default().push((b32(k, 6)?, gruppi(v, 0)?)); Some(()) }).ok_or(ROTTO)?;
        h.oltre = m;
    }
    let t = h.leggi(4, 0, &di(272)?)?;
    let attributi = h.leggi(8, 0, &di(352)?)?;
    let mut dir: BTreeMap<usize, Voce> = BTreeMap::new();
    let mut file: Vec<(Voce, &[u8])> = Vec::new();
    foglie(&t, |k, v| {
        let n = b16(k, 4)?;
        let nome: Vec<u16> = (0..n).map(|i| b16(k, 6 + 2 * i).map(|c| c as u16)).collect::<Option<_>>()?;
        // Sul disco un `/` nel nome è scritto `:`, e viceversa.
        let voce = Voce { padre: b32(k, 0)?, nome: unisci(&String::from_utf16_lossy(&nome).replace('/', ":")) };
        match b16(v, 0)? {
            1 => { dir.insert(b32(v, 8)?, voce); }
            2 if file.len() < FILE_MAX => file.push((voce, v)),
            2 => return None,
            _ => {}
        }
        Some(())
    }).ok_or(ROTTO)?;
    // File compressi dal file system: il modo e i dati piccoli stanno fra gli attributi.
    let mut stretti: BTreeMap<usize, &[u8]> = BTreeMap::new();
    if !attributi.is_empty() {
        foglie(&attributi, |k, v| {
            let n = b16(k, 10)?;
            let nome: Vec<u8> = (0..n).map(|i| b16(k, 12 + 2 * i).map(|c| c as u8)).collect::<Option<_>>()?;
            if nome == b"com.apple.decmpfs" && b32(v, 0)? == 0x10 { stretti.insert(b32(k, 2)?, v.get(16..16 + b32(v, 12)?)?); }
            Some(())
        }).ok_or(ROTTO)?;
    }
    let percorso = |v: &Voce| {
        let (mut p, mut su, mut giri) = (v.nome.clone(), v.padre, 0);
        while su > 2 { let d = dir.get(&su)?; p = [&d.nome, "/", &p].concat(); su = d.padre; giri += 1; if giri > 100 { return None; } }
        Some(p)
    };
    let nome = dir.get(&2).map_or(String::new(), |d| d.nome.clone());
    let privata = |p: &str| p.starts_with("\0\0\0\0HFS+ Private Data/");
    // I file con più nomi stanno una volta sola in una cartella nascosta.
    let nodi: BTreeMap<usize, usize> = file.iter().enumerate().filter_map(|(i, (v, _))| Some((v.nome.strip_prefix("iNode")?.parse().ok()?, i)).filter(|_| percorso(v).is_some_and(|p| privata(&p)))).collect();
    let (mut a, mut tot) = (Aperto { nome, ..Aperto::default() }, 0);
    for (v, mut r) in file.iter().map(|f| (&f.0, f.1)) {
        let p = percorso(v).ok_or(ROTTO)?;
        if privata(&p) || p.starts_with('.') { continue; }
        if r.get(48..56) == Some(b"hlnkhfs+") { r = nodi.get(&b32(r, 44).ok_or(ROTTO)?).map(|&i| file[i].1).ok_or(ROTTO)?; }
        let (id, modo) = (b32(r, 8).ok_or(ROTTO)?, b16(r, 42).ok_or(ROTTO)?);
        let mut b = h.leggi(id, 0, &fork(r, 88).ok_or(ROTTO)?)?;
        if b.is_empty() { if let Some(c) = stretti.get(&id) { let s = h.leggi(id, 0xFF, &fork(r, 168).ok_or(ROTTO)?)?; b = zfs::apri(c, &s, max)?; } }
        tot += b.len();
        if tot > max { return Err(crate::TROPPO); }
        a.roba.push((p, if modo & 0xF000 == 0xA000 { Cosa::Link(String::from_utf8_lossy(&b).into_owned()) } else { Cosa::file(b, modo, (b32(r, 16).ok_or(ROTTO)? as u64).saturating_sub(DAL_1904)) }));
    }
    Ok(a)
}

/// HFS+ scrive «ì» in due pezzi, la «i» e l'accento, e trova il file comunque lo si chieda. Qui il nome si tiene intero, come lo scrivono i programmi.
fn unisci(t: &str) -> String {
    const ACCENTI: [(char, &str, &str); 8] = [
        ('\u{300}', "aeiouAEIOU", "àèìòùÀÈÌÒÙ"), ('\u{301}', "aeiouycnszAEIOUYCNSZ", "áéíóúýćńśźÁÉÍÓÚÝĆŃŚŹ"), ('\u{302}', "aeiouAEIOU", "âêîôûÂÊÎÔÛ"),
        ('\u{303}', "anoANO", "ãñõÃÑÕ"), ('\u{308}', "aeiouyAEIOU", "äëïöüÿÄËÏÖÜ"), ('\u{30A}', "aA", "åÅ"),
        ('\u{30C}', "cszerCSZER", "čšžěřČŠŽĚŘ"), ('\u{327}', "cC", "çÇ"),
    ];
    let mut o = String::with_capacity(t.len());
    for c in t.chars() {
        let intera = ACCENTI.iter().find(|a| a.0 == c).and_then(|a| { let u = o.chars().last()?; a.2.chars().nth(a.1.find(u)?) });
        if intera.is_some() { o.pop(); }
        o.push(intera.unwrap_or(c));
    }
    o
}
