//! Il disco APFS («Apple File System Reference»): alberi di nodi da 4 KB; gli indirizzi dei nodi si traducono con una mappa. Solo lettura,
//! il volume com'è adesso, senza istantanee.
use super::*;
use alloc::collections::BTreeMap;

struct Apfs<'a> { d: &'a mut dyn Disco, blocco: u64, letti: usize }
type Mappa = BTreeMap<u64, (u64, u64)>;

impl Apfs<'_> {
    fn nodo(&mut self, at: u64) -> Esito<Vec<u8>> { self.d.leggi(at.checked_mul(self.blocco).ok_or(ROTTO)?, self.blocco as usize) }
    /// Le foglie dell'albero con la cima in `at`: chiave e dato. `m`: come si trovano i nodi sotto.
    fn foglie(&mut self, at: u64, m: Option<&Mappa>, giu: u32, f: &mut dyn FnMut(&[u8], &[u8]) -> Option<()>) -> Esito<()> {
        self.letti += 1;
        if giu > 12 || self.letti > 1 << 20 { return Err(ROTTO); }
        let n = self.nodo(at)?;
        let modo = l16(&n, 32).ok_or(ROTTO)?;
        let (tab, chiavi) = (56 + l16(&n, 40).ok_or(ROTTO)?, 56 + l16(&n, 40).ok_or(ROTTO)? + l16(&n, 42).ok_or(ROTTO)?);
        let fine = n.len() - if modo & 1 != 0 { 40 } else { 0 };
        for i in 0..l32(&n, 36).ok_or(ROTTO)? {
            let di = |i: usize| -> Option<(&[u8], &[u8])> {
                // Tutte della stessa misura (4): solo dove; se no dove e quanto.
                if modo & 4 != 0 { let t = tab + 4 * i; Some((n.get(chiavi + l16(&n, t)?..)?, n.get(fine.checked_sub(l16(&n, t + 2)?)?..fine)?)) } else {
                    let t = tab + 8 * i;
                    let (k, v) = (chiavi + l16(&n, t)?, fine.checked_sub(l16(&n, t + 4)?)?);
                    Some((n.get(k..k + l16(&n, t + 2)?)?, n.get(v..v + l16(&n, t + 6)?)?))
                }
            };
            let (k, v) = di(i).ok_or(ROTTO)?;
            if modo & 2 != 0 { f(k, v).ok_or(ROTTO)?; continue; }
            let id = l64(v, 0).ok_or(ROTTO)?;
            let at = match m { Some(m) => m.get(&id).ok_or(ROTTO)?.1, None => id };
            self.foglie(at, m, giu + 1, f)?;
        }
        Ok(())
    }
    /// Una mappa: di ogni oggetto, dov'è l'ultima versione.
    fn mappa(&mut self, at: u64) -> Esito<Mappa> {
        let cima = l64(&self.nodo(at)?, 48).ok_or(ROTTO)?;
        let mut m = Mappa::new();
        self.foglie(cima, None, 0, &mut |k, v| {
            let (id, x) = (l64(k, 0)?, l64(k, 8)?);
            if m.get(&id).is_none_or(|p| p.0 <= x) { m.insert(id, (x, l64(v, 8)?)); }
            Some(())
        })?;
        Ok(m)
    }
}

#[derive(Default)]
struct Nodo { modo: usize, data: u64, dati: u64, n: u64, stretto: bool }

pub fn apri(d: &mut dyn Disco, max: usize) -> Esito<Aperto> {
    let s = d.leggi(0, 4096)?;
    let mut h = Apfs { d, blocco: l32(&s, 36).filter(|b| b.is_power_of_two() && (4096..=65536).contains(b)).ok_or(ROTTO)? as u64, letti: 0 };
    // La copia più nuova del capo sta fra gli ultimi salvataggi.
    let mut capo = s;
    for i in 0..(l32(&capo, 104).ok_or(ROTTO)? & 0x7FFF_FFFF).min(4096) as u64 {
        let b = h.nodo(l64(&capo, 112).ok_or(ROTTO)? + i)?;
        if b.get(32..36) == Some(b"NXSB") && l64(&b, 16) > l64(&capo, 16) { capo = b; }
    }
    let m = h.mappa(l64(&capo, 160).ok_or(ROTTO)?)?;
    let volume = (0..100).filter_map(|i| l64(&capo, 184 + 8 * i).filter(|&i| i != 0)).next().ok_or(ROTTO)?;
    let v = h.nodo(m.get(&volume).ok_or(ROTTO)?.1)?;
    if v.get(32..36) != Some(b"APSB") { return Err(ROTTO); }
    if l64(&v, 264).ok_or(ROTTO)? & 1 == 0 { return Err("Il disco è cifrato."); }
    // Nomi con l'impronta davanti, se maiuscole o accenti non contano.
    let impronta = l64(&v, 56).ok_or(ROTTO)? & 9 != 0;
    let m = h.mappa(l64(&v, 128).ok_or(ROTTO)?)?;
    let cima = m.get(&l64(&v, 136).ok_or(ROTTO)?).ok_or(ROTTO)?.1;

    let testo = |b: &[u8]| String::from_utf8_lossy(b.split(|&c| c == 0).next().unwrap_or(b"")).into_owned();
    let mut nodi: BTreeMap<u64, Nodo> = BTreeMap::new();
    let mut figli: BTreeMap<u64, Vec<(String, u64)>> = BTreeMap::new();
    let mut pezzi: BTreeMap<u64, Vec<[u64; 3]>> = BTreeMap::new();
    // Attributi che servono: il dato, o l'oggetto dove sta e quanto è lungo.
    let mut extra: BTreeMap<(u64, String), (Vec<u8>, u64, u64)> = BTreeMap::new();
    let mut quanti = 0;
    h.foglie(cima, Some(&m), 0, &mut |k, v| {
        let id = l64(k, 0)?;
        let (id, tipo) = (id & (1 << 60) - 1, id >> 60);
        match tipo {
            3 => {
                quanti += 1;
                if quanti > FILE_MAX { return None; }
                let mut n = Nodo { modo: l16(v, 80)?, data: l64(v, 24)? / 1_000_000_000, dati: l64(v, 8)?, n: 0, stretto: l32(v, 68)? & 0x20 != 0 };
                // In fondo, campi in più: l'8 dice quanto è lungo il file.
                let c = l16(v, 92).unwrap_or(0);
                let mut at = 96 + 4 * c;
                for i in 0..c { let t = 96 + 4 * i; if v.get(t) == Some(&8) { n.n = l64(v, at)?; } at += l16(v, t + 2)?.next_multiple_of(8); }
                nodi.insert(id, n);
            }
            4 => {
                let nome = testo(k.get(10..)?);
                if ["com.apple.fs.symlink", "com.apple.decmpfs", "com.apple.ResourceFork"].contains(&&*nome) {
                    let d = v.get(4..)?;
                    extra.insert((id, nome), if l16(v, 0)? & 2 != 0 { (d.get(..l16(v, 2)?)?.into(), 0, 0) } else { (Vec::new(), l64(d, 0)?, l64(d, 8)?) });
                }
            }
            8 => pezzi.entry(id).or_default().push([l64(k, 8)?, l64(v, 0)? & (1 << 56) - 1, l64(v, 8)?]),
            9 => figli.entry(id).or_default().push((testo(k.get(if impronta { 12 } else { 10 }..)?), l64(v, 0)?)),
            _ => {}
        }
        Some(())
    })?;

    let mut leggi = |id: u64, n: u64| -> Esito<Vec<u8>> {
        if n > max as u64 { return Err(crate::TROPPO); }
        let mut o = Vec::with_capacity(n as usize);
        for &[da, k, at] in pezzi.get(&id).map_or(&[][..], |p| p) {
            if da > n { break; }
            // Un buco nel file: zeri.
            if (o.len() as u64) < da || at == 0 { o.resize((if at == 0 { da.saturating_add(k) } else { da }).min(n) as usize, 0); }
            if at != 0 { o.extend(h.d.leggi(at.checked_mul(h.blocco).ok_or(ROTTO)?, k.min(n - da) as usize)?); }
        }
        o.resize(n as usize, 0);
        Ok(o)
    };
    let (mut a, mut tot, mut giri) = (Aperto { nome: testo(v.get(704..960).ok_or(ROTTO)?), ..Aperto::default() }, 0, 0);
    let mut da = Vec::from([(2u64, String::new())]);
    while let Some((dir, su)) = da.pop() {
        for (nome, id) in figli.get(&dir).into_iter().flatten() {
            giri += 1;
            if giri > FILE_MAX { return Err(ROTTO); }
            if su.is_empty() && nome.starts_with('.') { continue; }
            let p = [&su, nome.as_str()].concat();
            let n = nodi.get(id).ok_or(ROTTO)?;
            let mut attr = |k: &str| -> Esito<Vec<u8>> { extra.get(&(*id, k.into())).map_or(Ok(Vec::new()), |e| if e.1 == 0 { Ok(e.0.clone()) } else { leggi(e.1, e.2) }) };
            let cosa = match n.modo & 0xF000 {
                0x4000 => { da.push((*id, p + "/")); continue; }
                0xA000 => Cosa::Link(testo(&attr("com.apple.fs.symlink")?)),
                0x8000 => {
                    let b = if n.stretto { zfs::apri(&attr("com.apple.decmpfs")?, &attr("com.apple.ResourceFork")?, max)? } else { leggi(n.dati, n.n)? };
                    tot += b.len();
                    if tot > max { return Err(crate::TROPPO); }
                    Cosa::file(b, n.modo, n.data)
                }
                _ => continue,
            };
            a.roba.push((p, cosa));
        }
    }
    Ok(a)
}
