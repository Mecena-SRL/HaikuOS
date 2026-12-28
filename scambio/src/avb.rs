//! I contenitori di Avid (.avb), in sola lettura. Un file è una fila di oggetti numerati che si richiamano per numero,
//! i figli prima dei padri; la disposizione è quella che legge pyavb (MIT). Il modello è quello dell'AAF: qui ogni
//! oggetto diventa il suo corrispondente di `aaf.rs`, che fa il montaggio.
use crate::aaf::{Lettore, Oggetto};
use crate::{Errore, Resoconto};
use alloc::{rc::Rc, string::String, vec::Vec};
use haiku_moviola::Film;

/// I caratteri dal 128 in su di Mac Roman.
const MAC: &str = "ÄÅÇÉÑÖÜáàâäãåçéèêëíìîïñóòôöõúùûü†°¢£§•¶ß®©™´¨≠ÆØ∞±≤≥¥µ∂∑∏π∫ªºΩæø¿¡¬√ƒ≈∆«»… ÀÃÕŒœ–—“”‘’÷◊ÿŸ⁄€‹›ﬁﬂ‡·‚„‰ÂÊÁËÈÍÎÏÌÓÔ\u{f8ff}ÒÚÛÙıˆ˜¯˘˙˚¸˝˛ˇ";

/// Si legge in avanti; fuori dal file tutto vale `None`.
#[derive(Clone, Copy)]
struct Fila<'a> {
    b: &'a [u8],
    grande: bool,
}

impl<'a> Fila<'a> {
    fn byte(&mut self, n: usize) -> Option<&'a [u8]> {
        let (x, resto) = self.b.split_at_checked(n)?;
        self.b = resto;
        Some(x)
    }
    fn u8(&mut self) -> Option<u8> {
        Some(self.byte(1)?[0])
    }
    fn u16(&mut self) -> Option<u16> {
        let x = self.byte(2)?.try_into().ok()?;
        Some(if self.grande { u16::from_be_bytes(x) } else { u16::from_le_bytes(x) })
    }
    fn u32(&mut self) -> Option<u32> {
        let x = self.byte(4)?.try_into().ok()?;
        Some(if self.grande { u32::from_be_bytes(x) } else { u32::from_le_bytes(x) })
    }
    fn s16(&mut self) -> Option<i64> {
        Some(self.u16()? as i16 as i64)
    }
    fn s32(&mut self) -> Option<i64> {
        Some(self.u32()? as i32 as i64)
    }
    fn sigla(&mut self) -> Option<[u8; 4]> {
        let mut x: [u8; 4] = self.byte(4)?.try_into().ok()?;
        if !self.grande {
            x.reverse();
        }
        Some(x)
    }
    fn testo(&mut self) -> Option<String> {
        let n = self.u16()?;
        if n == 0xffff {
            return Some(String::new());
        }
        Some(
            self.byte(n as usize)?
                .iter()
                .filter(|&&c| c != 0)
                .map(|&c| if c < 128 { c as char } else { MAC.chars().nth(c as usize - 128).unwrap_or('?') })
                .collect(),
        )
    }
    /// I segni di riconoscimento che precedono i campi.
    fn attesi(&mut self, x: &[u8]) -> Option<()> {
        (self.byte(x.len())? == x).then_some(())
    }
    /// L'identità di un mob, così com'è scritta.
    fn mob(&mut self) -> Option<Vec<u8>> {
        Some(self.byte(49)?.to_vec())
    }
}

/// La parte comune di ogni elemento del montaggio.
struct Comune {
    specie: u8,
    passo: (i64, i64),
    nome: String,
    effetto: String,
    attributi: u32,
}

fn comune(f: &mut Fila) -> Option<Comune> {
    f.attesi(&[2, 3])?;
    f.byte(8)?;
    let specie = f.s16()?.clamp(0, 255) as u8;
    let (m, e) = (f.s32()?, f.s16()?);
    let v = m as f64 * libm::pow(10.0, e.clamp(-12, 12) as f64);
    // 29,97 e simili sono frazioni su 1001.
    let passo = if (v - libm::round(v)).abs() < 1e-6 { (libm::round(v) as i64, 1) } else { (libm::round(v * 1.001) as i64 * 1000, 1001) };
    let (nome, effetto) = (f.testo()?, f.testo()?);
    let attributi = f.u32()?;
    f.byte(8)?;
    while f.b.first() == Some(&1) {
        f.attesi(&[1, 1, 72])?;
        f.byte(4)?;
    }
    Some(Comune { specie, passo, nome, effetto, attributi })
}

struct Traccia {
    numero: i64,
    contenuto: u32,
}

/// Un gruppo di tracce: la lunghezza e le tracce.
fn gruppo(f: &mut Fila) -> Option<(i64, Vec<Traccia>)> {
    f.attesi(&[2, 8])?;
    f.u8()?;
    let lungo = f.s32()?;
    f.s32()?;
    let n = f.u32()?.min(1000);
    let mut tracce = Vec::new();
    for _ in 0..n {
        let c = f.u16()?;
        if c >= 1 << 9 << 1 {
            return None;
        }
        let mut t = Traccia { numero: 0, contenuto: 0 };
        if c & 1 != 0 {
            t.numero = f.s16()?;
        }
        if c & 2 != 0 {
            f.u32()?;
        }
        if c & 1 << 9 != 0 {
            f.u32()?;
        }
        if c & 4 != 0 {
            t.contenuto = f.u32()?;
        }
        for (bit, n) in [(8, 4), (16, 4), (32, 2), (64, 2), (128, 4), (256, 1)] {
            if c & bit != 0 {
                f.byte(n)?;
            }
        }
        tracce.push(t);
    }
    while f.b.first() == Some(&1) {
        f.byte(2)?;
        f.byte(3 * n as usize)?;
    }
    Some((lungo, tracce))
}

enum Valore {
    Testo(String),
    Oggetto(u32),
}

/// Quello che di un file si è già convertito.
struct Memoria<'a> {
    pezzi: Vec<(&'a [u8], [u8; 4])>,
    grande: bool,
    oggetti: Vec<Rc<Oggetto>>,
    avanti: u32,
}

impl Memoria<'_> {
    fn nuovo(&mut self, o: Oggetto) -> u32 {
        self.oggetti.push(Rc::new(o));
        self.oggetti.len() as u32 - 1
    }
    fn di(&self, i: u32, sigla: &[u8; 4]) -> Option<Fila<'_>> {
        let (b, s) = self.pezzi.get(i as usize)?;
        (s == sigla).then_some(Fila { b, grande: self.grande })
    }
    /// Le voci di un insieme di attributi.
    fn attributi(&self, i: u32) -> Vec<(String, Valore)> {
        let leggi = |mut f: Fila| {
            let mut v = Vec::new();
            f.attesi(&[2, 1])?;
            for _ in 0..f.u32()?.min(1000) {
                let (tipo, nome) = (f.u32()?, f.testo()?);
                match tipo {
                    1 => drop(f.u32()?),
                    2 => v.push((nome, Valore::Testo(f.testo()?))),
                    3 => v.push((nome, Valore::Oggetto(f.u32()?))),
                    4 => {
                        let n = f.u32()? as usize;
                        f.byte(n)?;
                    }
                    _ => return Some(v),
                }
            }
            Some(v)
        };
        self.di(i, b"ATTR").and_then(leggi).unwrap_or_default()
    }
    /// I segni di un elemento e di quello che ha dentro.
    fn segni_sotto(&mut self, i: u32, da: i64, v: &mut Vec<u32>, fondo: u8) {
        let o = self.oggetti[i as usize].clone();
        self.segni(o.attributi, da, v);
        if fondo < 16 {
            for &f in [0x1001, 0xb02, 0xc01, 0xf01, 0x501].iter().filter_map(|p| o.figli.get(p)).flatten().take(1000) {
                if v.len() < 10_000 {
                    self.segni_sotto(f, da, v, fondo + 1);
                }
            }
        }
    }
    /// I segni appesi a un elemento che comincia in `da`.
    fn segni(&mut self, attributi: u32, da: i64, v: &mut Vec<u32>) {
        for (nome, x) in self.attributi(attributi) {
            let ("_TMP_CRM", Valore::Oggetto(elenco)) = (nome.as_str(), x) else { continue };
            let leggi = |mut f: Fila| {
                f.attesi(&[2, 1])?;
                (0..f.u16()?.min(10_000)).map(|_| f.u32()).collect::<Option<Vec<_>>>()
            };
            for s in self.di(elenco, b"TMCS").and_then(leggi).unwrap_or_default() {
                let segno = |mut f: Fila| {
                    f.attesi(&[2, 1])?;
                    f.byte(12)?;
                    while f.b.first() == Some(&1) {
                        f.byte(2)?;
                        f.mob()?;
                    }
                    f.attesi(&[2, 3])?;
                    Some((f.s32()?, f.u32()?))
                };
                let Some((dove, altri)) = self.di(s, b"TMBC").and_then(segno) else { continue };
                if v.len() >= 10_000 {
                    return;
                }
                let mut o = Oggetto::nuovo(0);
                o.numero(0x601, da.saturating_add(dove));
                for (nome, x) in self.attributi(altri) {
                    match (nome.as_str(), x) {
                        ("_ATN_CRM_COM", Valore::Testo(t)) => o.testo(0x602, &t),
                        ("_ATN_CRM_COLOR", Valore::Testo(t)) => {
                            let mut a = Oggetto::nuovo(0);
                            a.testo(0x5001, "_ATN_CRM_COLOR");
                            let mut valore = alloc::vec![0; 17];
                            valore.extend(t.encode_utf16().flat_map(u16::to_le_bytes));
                            a.proprieta.insert(0x5003, valore);
                            let a = self.nuovo(a);
                            o.figli.insert(0x205, alloc::vec![a]);
                        }
                        _ => {}
                    }
                }
                v.push(self.nuovo(o));
            }
        }
    }
}

/// Classe, lunghezza e specie di ciò che si è convertito, per contare le posizioni.
fn lunghezza(m: &Memoria, i: u32) -> i64 {
    let o = &m.oggetti[i as usize];
    o.proprieta.get(&0x202).and_then(|b| b.as_slice().try_into().ok()).map_or(0, i64::from_le_bytes)
}

fn converti(m: &mut Memoria, l: &mut Lettore, i: u32, mobs: &mut Vec<Rc<Oggetto>>) -> Option<Oggetto> {
    let (b, sigla) = m.pezzi[i as usize];
    let mut f = Fila { b, grande: m.grande };
    // Un rimando vale solo verso chi viene prima: niente giri.
    let prima = |m: &mut Memoria, r: u32| {
        m.avanti += (r >= i) as u32;
        (r > 0 && r < i).then_some(r)
    };
    match &sigla {
        b"SEQU" | b"SCLP" | b"FILL" | b"TCCP" | b"TRKR" | b"ECCP" | b"CTRL" | b"PRCL" => {
            let c = comune(&mut f)?;
            let mut o = Oggetto::del(&c);
            if &sigla == b"SEQU" {
                f.attesi(&[2, 3])?;
                let n = f.u32()?.min(100_000);
                let (mut parti, mut lungo) = (Vec::new(), 0i64);
                for _ in 0..n {
                    let r = f.u32()?;
                    if let Some(r) = prima(m, r) {
                        let q = lunghezza(m, r);
                        lungo = lungo.saturating_add(if m.oggetti[r as usize].classe == 0x17 { -q } else { q });
                        // Avid apre e chiude le sequenze con un vuoto lungo zero.
                        if q != 0 || m.oggetti[r as usize].classe != 0x09 {
                            parti.push(r);
                        }
                    }
                }
                o.classe = 0x0f;
                o.numero(0x202, lungo);
                o.figli.insert(0x1001, parti);
                return Some(o);
            }
            f.attesi(&[2, 1])?;
            o.numero(0x202, f.u32()? as i64);
            o.classe = match &sigla {
                b"SCLP" => {
                    f.attesi(&[2, 3])?;
                    f.byte(8)?;
                    let traccia = f.s16()?;
                    o.numero(0x1102, c.specie as i64 * 1000 + traccia);
                    o.numero(0x1201, f.s32()?);
                    if f.b.first() == Some(&1) {
                        f.byte(2)?;
                        o.proprieta.insert(0x1101, f.mob()?);
                    }
                    0x11
                }
                b"TCCP" => {
                    f.attesi(&[2, 1])?;
                    let salta = f.u32()?;
                    o.numero(0x1502, f.u16()? as i64);
                    f.byte(6)?;
                    o.numero(0x1501, f.u32()? as i64);
                    o.numero(0x1503, (salta & 1) as i64);
                    0x14
                }
                b"TRKR" => 0x0d,
                _ => 0x09,
            };
            Some(o)
        }
        b"CMPO" => {
            let c = comune(&mut f)?;
            let (_, tracce) = gruppo(&mut f)?;
            f.attesi(&[2, 2])?;
            f.byte(12)?;
            let (tipo, uso) = (f.u8()?, f.s32()?);
            let descrittore = f.u32()?;
            let mut o = Oggetto::nuovo(match tipo {
                1 => 0x35,
                2 => 0x36,
                _ => 0x37,
            });
            while f.b.first() == Some(&1) {
                f.u8()?;
                match f.u8()? {
                    1 => drop(f.byte(5)?),
                    2 => drop(o.proprieta.insert(0x4401, f.mob()?)),
                    _ => return None,
                }
            }
            o.testo(0x4402, &c.nome);
            o.proprieta.insert(0x4408, alloc::vec![0, 0, 0, 0, 0, 0, 0, if uso == 0 { 7 } else { 8 }]);
            if let Some(d) = prima(m, descrittore) {
                o.figli.insert(0x4701, alloc::vec![d]);
            }
            let mut slot = Vec::new();
            let mut segni = Vec::new();
            let mut passo_segni = c.passo;
            for t in tracce {
                let Some(r) = prima(m, t.contenuto) else { continue };
                let (specie, passo) = m.pezzi_di(r)?;
                let mut s = Oggetto::nuovo(0);
                s.numero(0x4801, specie as i64 * 1000 + t.numero);
                s.numero(0x4804, t.numero);
                s.razionale(0x4b01, passo);
                s.figli.insert(0x4803, alloc::vec![r]);
                slot.push(m.nuovo(s));
                if tipo == 1 && specie < 3 {
                    passo_segni = passo;
                    let parti = m.oggetti[r as usize].figli.get(&0x1001).cloned().unwrap_or_else(|| alloc::vec![r]);
                    let mut da = 0i64;
                    for p in parti {
                        let q = lunghezza(m, p);
                        if m.oggetti[p as usize].classe == 0x17 {
                            da = da.saturating_sub(q);
                        }
                        m.segni_sotto(p, da, &mut segni, 0);
                        if m.oggetti[p as usize].classe != 0x17 {
                            da = da.saturating_add(q);
                        }
                    }
                }
            }
            // I segni sulle clip del contenitore non hanno un posto nel montaggio: si dice.
            if tipo != 1 {
                let mut persi = Vec::new();
                for &s in &slot {
                    if let Some(&[r]) = m.oggetti[s as usize].figli.get(&0x4803).map(Vec::as_slice) {
                        m.segni_sotto(r, 0, &mut persi, 0);
                    }
                }
                if !persi.is_empty() {
                    l.r.perso("segni scritti su una clip del contenitore", &c.nome);
                }
                segni.clear();
            } else {
                m.segni(c.attributi, 0, &mut segni);
            }
            if !segni.is_empty() {
                let mut fila = Oggetto::nuovo(0x0f);
                fila.figli.insert(0x1001, segni);
                let fila = m.nuovo(fila);
                let mut s = Oggetto::nuovo(0x39);
                s.razionale(0x4b01, passo_segni);
                s.figli.insert(0x4803, alloc::vec![fila]);
                slot.push(m.nuovo(s));
            }
            o.figli.insert(0x4403, slot);
            mobs.push(Rc::new(o.clone()));
            Some(o)
        }
        // Gruppi di tracce: passaggi, scelte, effetti.
        b"TRKG" | b"TKFX" | b"PVOL" | b"ASPI" | b"EQMB" | b"WARP" | b"MASK" | b"STRB" | b"SPED" | b"REPT" | b"RSET" | b"TNFX" | b"SLCT" => {
            let c = comune(&mut f)?;
            let (lungo, tracce) = gruppo(&mut f)?;
            let mut o = Oggetto::del(&c);
            o.numero(0x202, lungo);
            let mut dentro: Vec<u32> = tracce.iter().filter_map(|t| prima(m, t.contenuto)).collect();
            let nome = if c.effetto.is_empty() { String::from_utf8_lossy(&sigla).into_owned() } else { c.effetto };
            match &sigla {
                b"TNFX" => {
                    f.attesi(&[2, 1])?;
                    o.classe = 0x17;
                    o.numero(0x1802, f.s32()?);
                    let mut op = Oggetto::nuovo(0);
                    l.operazione(&mut op, &nome);
                    let op = m.nuovo(op);
                    o.figli.insert(0x1801, alloc::vec![op]);
                }
                b"SLCT" => {
                    f.attesi(&[2, 1])?;
                    f.u8()?;
                    let scelta = f.u16()? as usize;
                    o.classe = 0x0e;
                    if scelta < dentro.len() {
                        let s = dentro.remove(scelta);
                        o.figli.insert(0xf01, alloc::vec![s]);
                    }
                    o.figli.insert(0xf02, dentro);
                }
                b"TRKG" => {
                    o.classe = 0x0b;
                    o.figli.insert(0xc01, dentro);
                }
                // La maschera di cattura (pulldown) non cambia il montaggio.
                b"RSET" | b"MASK" => {
                    o.classe = 0x05;
                    o.figli.insert(0x501, dentro);
                }
                _ => {
                    o.classe = 0x0a;
                    let mut nome = nome;
                    if &sigla == b"SPED" {
                        f.attesi(&[2, 2])?;
                        f.byte(4)?;
                        f.attesi(&[2, 3])?;
                        let (num, den) = (f.s32()?, f.s32()?);
                        let mut valore = alloc::vec![0; 17];
                        // Nel contenitore è uscita su ingresso: si percorre l'inverso.
                        valore.extend((den as i32).to_le_bytes());
                        valore.extend((num as i32).to_le_bytes());
                        let mut p = Oggetto::nuovo(0);
                        p.proprieta.insert(0x4d01, valore);
                        let p = m.nuovo(p);
                        o.figli.insert(0xb03, alloc::vec![p]);
                        // Con una lista di parametri la velocità può cambiare nel tempo: si legge solo quella di base.
                        while f.b.first() == Some(&1) {
                            f.u8()?;
                            match f.u8()? {
                                1 => drop(f.byte(9)?),
                                2 => {
                                    l.r.vicino("velocità che può cambiare nel tempo: passa quella di base", &nome);
                                    f.byte(5)?;
                                }
                                _ => break,
                            }
                        }
                        nome = alloc::format!("Motion {nome}");
                    }
                    l.operazione(&mut o, &nome);
                    o.figli.insert(0xb02, dentro);
                }
            }
            Some(o)
        }
        // Il descrittore: dice dove sta il file.
        [b'M', b'D', ..] | b"PCMA" | b"WAVE" | b"AIFC" | b"CDCI" | b"RGBA" | b"MPGI" | b"JPED" | b"MPGA" | b"DIDD" | b"MULD" => {
            f.attesi(&[2, 3])?;
            f.u8()?;
            let dove = f.u32()?;
            let mut o = Oggetto::nuovo(if &sigla == b"MDTP" { 0x2e } else { 0x27 });
            let percorso = |mut f: Fila| {
                f.attesi(&[2, 2])?;
                let mut p = f.testo()?;
                while f.b.first() == Some(&1) {
                    f.u8()?;
                    let tag = f.u8()?;
                    f.attesi(&[76])?;
                    let n = f.u16()?;
                    let x = f.byte(if n == 0xffff { 0 } else { n as usize })?;
                    // Il percorso in UTF-8 vince su quello vecchio.
                    if tag == 2 && !x.is_empty() {
                        p = String::from_utf8_lossy(x).trim_matches('\0').into();
                    }
                }
                Some(p)
            };
            if let Some(p) = m.di(dove, b"FILE").or_else(|| m.di(dove, b"WINF")).and_then(percorso) {
                let mut lo = Oggetto::nuovo(0);
                lo.testo(0x4001, &p);
                let lo = m.nuovo(lo);
                o.figli.insert(0x2f01, alloc::vec![lo]);
            }
            Some(o)
        }
        _ => None,
    }
}

impl Memoria<'_> {
    /// Specie e passo di un elemento già visto.
    fn pezzi_di(&self, i: u32) -> Option<(u8, (i64, i64))> {
        let (b, _) = self.pezzi.get(i as usize)?;
        comune(&mut Fila { b, grande: self.grande }).map(|c| (c.specie, c.passo))
    }
}

impl Oggetto {
    /// Quello che ogni elemento ha.
    fn del(c: &Comune) -> Oggetto {
        let mut o = Oggetto::nuovo(0);
        o.attributi = c.attributi;
        if matches!(c.specie, 1 | 2) {
            o.debole(0x201, &[2, 2, 3, 1, 0, c.specie]);
        }
        o
    }
}

pub fn leggi(nome: &str, byte: &[u8]) -> Result<(Film, Resoconto), Errore> {
    let rotto = || Errore::Rotto("non è un contenitore di Avid leggibile".into());
    let mut f = Fila { b: byte, grande: byte.starts_with(&[0, 6]) };
    let testa = |f: &mut Fila| {
        f.byte(2)?;
        f.attesi(b"Domain")?;
        (f.sigla()? == *b"OBJD").then_some(())?;
        f.testo()?;
        f.u8()?;
        f.testo()?;
        let n = f.u32()?;
        f.byte(16)?;
        f.byte(8)?;
        f.testo()?;
        f.byte(16)?;
        Some(n)
    };
    let n = testa(&mut f).ok_or_else(rotto)?.min(2_000_000);
    let mut pezzi: Vec<(&[u8], [u8; 4])> = alloc::vec![(&[], [0; 4])];
    for _ in 0..n {
        let Some((sigla, b)) = f.sigla().zip(f.u32()).and_then(|(s, n)| Some((s, f.byte(n as usize)?))) else { break };
        pezzi.push((b, sigla));
    }
    let n = pezzi.len() as u32;
    let mut m = Memoria { pezzi, grande: f.grande, oggetti: alloc::vec![Rc::new(Oggetto::nuovo(0))], avanti: 0 };
    // Gli oggetti aggiunti stanno dopo quelli del file, che tengono il loro numero.
    m.oggetti.resize(n as usize, m.oggetti[0].clone());
    let mut l = Lettore::nuovo(nome, None);
    let mut mobs = Vec::new();
    for i in 1..n {
        if let Some(o) = converti(&mut m, &mut l, i, &mut mobs) {
            m.oggetti[i as usize] = Rc::new(o);
        }
    }
    if m.avanti > 0 {
        l.r.perso("rimandi che non si seguono", "");
    }
    l.memoria = m.oggetti;
    l.finisci(nome, mobs)
}
