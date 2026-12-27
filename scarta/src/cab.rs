//! Gli archivi `.cab` di Microsoft ([MS-CAB]), con MSZIP e LZX.
use crate::bit::{Bit, Codici};
use crate::{ROTTO, n16, n32, testo, Esito};
use alloc::string::String;
use alloc::vec::Vec;

/// Quanto indietro può guardare chi scioglie: la finestra più larga di LZX.
const INDIETRO: usize = 2 << 20;

/// I file di `b` che piacciono a `vuole`, col nome che hanno lì.
pub fn apri(b: &[u8], max: usize, vuole: impl Fn(&str) -> bool) -> Esito<Vec<(String, Vec<u8>)>> {
    leggi(b, max, vuole).ok_or(ROTTO)?
}
fn leggi(b: &[u8], max: usize, vuole: impl Fn(&str) -> bool) -> Option<Esito<Vec<(String, Vec<u8>)>>> {
    if !b.starts_with(b"MSCF") {
        return None;
    }
    let (cartelle, file, segni) = (n16(b, 26)?, n16(b, 28)?, n16(b, 30)?);
    // Posti riservati in più in testa, in ogni cartella e in ogni blocco.
    let (mut at, per_cartella, per_blocco) = if segni & 4 != 0 { (40 + n16(b, 36)?, *b.get(38)? as usize, *b.get(39)? as usize) } else { (36, 0, 0) };
    if segni & 3 != 0 {
        return Some(Err("Il programma è diviso in più archivi: per ora non si apre."));
    }
    // Prima l'elenco: di ogni file cartella, inizio, fine e posto in `v`.
    let (mut v, mut posti, mut tot, mut qui) = (Vec::new(), Vec::new(), 0usize, n32(b, 16)?);
    for _ in 0..file {
        let (n, da, c) = (n32(b, qui)?, n32(b, qui + 4)?, n16(b, qui + 8)?);
        let nome = b.get(qui + 16..)?.split(|&c| c == 0).next()?;
        qui += 17 + nome.len();
        let nome = testo(nome);
        if !vuole(&nome) { continue; }
        tot += n;
        if tot > max || c >= cartelle {
            return Some(Err(crate::TROPPO)).filter(|_| c < cartelle);
        }
        posti.push((c, da, da.checked_add(n)?, v.len()));
        v.push((nome, Vec::new()));
    }
    posti.sort_unstable();
    let mut tot = 0;
    for c in 0..cartelle {
        let (mut p, blocchi, tipo) = (n32(b, at)?, n16(b, at + 4)?, n16(b, at + 6)?);
        at += 8 + per_cartella;
        let mut miei = &posti[posti.partition_point(|x| x.0 < c)..posti.partition_point(|x| x.0 <= c)];
        // `o`: gli ultimi byte usciti, che i prossimi possono ripetere. I file si riempiono man mano.
        let (mut o, mut fatti) = (Vec::new(), 0);
        let mut lzx = if tipo & 15 == 3 { Some(Lzx::new(tipo >> 8 & 31)?) } else { None };
        for _ in 0..blocchi {
            if miei.is_empty() { break; }
            let (n, fuori) = (n16(b, p + 4)?, n16(b, p + 6)?);
            p += 8 + per_blocco;
            let d = b.get(p..p + n)?;
            p += n;
            tot += fuori;
            if tot > max.saturating_mul(8) {
                return Some(Err(crate::TROPPO));
            }
            let prima = o.len();
            match (tipo & 15, &mut lzx) {
                (0, _) => o.extend(d),
                // Ogni blocco comincia da capo, ma si ricorda di quelli prima.
                (1, _) => _ = web::inflate::inflate_dopo(&mut o, d.strip_prefix(b"CK")?, prima + fuori).ok()?,
                (_, Some(l)) => l.blocco(d, fuori, &mut o)?,
                _ => return Some(Err("È compresso in un modo che HaikuOS non conosce.")),
            }
            if o.len() - prima != fuori {
                return None;
            }
            let dritto = lzx.as_ref().and_then(|l| l.chiamate(&o[prima..], fatti));
            let pezzo = dritto.as_deref().unwrap_or(&o[prima..]);
            for &(_, da, fine, i) in miei.iter().take_while(|x| x.1 < fatti + fuori) {
                let (a, z) = (da.max(fatti), fine.min(fatti + fuori));
                if a < z {
                    if v[i].1.is_empty() { v[i].1.try_reserve_exact(fine - da).ok()?; }
                    v[i].1.extend(&pezzo[a - fatti..z - fatti]);
                }
            }
            fatti += fuori;
            while miei.first().is_some_and(|x| x.2 <= fatti) { miei = &miei[1..]; }
            if o.len() > 2 * INDIETRO { o.drain(..o.len() - INDIETRO); }
        }
        // I file vuoti in fondo non aspettano niente; un altro non è finito.
        if miei.iter().any(|x| x.1 < x.2) { return None; }
    }
    Some(Ok(v))
}

/// Lunghezze dei codici, scritte come differenze da quelle di prima.
fn lunghezze(b: &mut Bit, l: &mut [u8]) -> Option<()> {
    let mut p = [0u8; 20];
    for x in &mut p {
        *x = b.prendi(4)? as u8;
    }
    let p = Codici::new(&p)?;
    let mut i = 0;
    while i < l.len() {
        let mut quante = 1;
        let nuova = |vecchia: u8, z: usize| ((vecchia as usize + 17 - z) % 17) as u8;
        let v = match p.leggi(b)? {
            17 => { quante = 4 + b.prendi(4)?; 0 }
            18 => { quante = 20 + b.prendi(5)?; 0 }
            19 => { quante = 4 + b.prendi(1)?; let z = p.leggi(b).filter(|&z| z < 17)?; nuova(l[i], z) }
            z => nuova(l[i], z),
        };
        l.get_mut(i..i + quante)?.fill(v);
        i += quante;
    }
    Some(())
}

/// LZX, un blocco di 32 KB alla volta.
struct Lzx {
    r: [usize; 3],
    princ: Vec<u8>,
    lung: [u8; 249],
    /// Le chiamate del codice x86 sono state cambiate per comprimerle meglio: fin dove. `None` prima del primo blocco.
    chiamate: Option<usize>,
    tipo: usize,
    resta: usize,
    /// Il pezzo non compresso che si legge ha un byte in più in fondo.
    dispari: bool,
    codici: [Option<Codici>; 3],
}

impl Lzx {
    /// Con una finestra di 2^`f` byte.
    fn new(f: usize) -> Option<Self> {
        let posti = *[30, 32, 34, 36, 38, 42, 50].get(f.checked_sub(15)?)?;
        Some(Lzx { r: [1; 3], princ: alloc::vec![0; 256 + 8 * posti], lung: [0; 249], chiamate: None, tipo: 0, resta: 0, dispari: false, codici: [None, None, None] })
    }
    /// Altri `n` byte in fondo a `o`.
    fn blocco(&mut self, d: &[u8], n: usize, o: &mut Vec<u8>) -> Option<()> {
        let mut b = Bit::new(d, true);
        if self.chiamate.is_none() {
            self.chiamate = Some(if b.prendi(1)? == 1 { b.prendi(16)? << 16 | b.prendi(16)? } else { 0 });
        }
        let fine = o.len() + n;
        self.dispari &= self.resta > 0;
        while o.len() < fine {
            if self.resta == 0 {
                if self.dispari {
                    b.at += 1;
                    self.dispari = false;
                }
                self.tipo = b.prendi(3)?;
                self.resta = b.prendi(16)? << 8 | b.prendi(8)?;
                if self.tipo == 3 {
                    if b.prendi(1).is_some() { b.allinea(); }
                    b.byte();
                    for r in &mut self.r {
                        *r = n32(d, b.at)?;
                        b.at += 4;
                    }
                    self.dispari = self.resta % 2 == 1;
                } else {
                    if self.tipo == 2 {
                        let mut a = [0u8; 8];
                        for x in &mut a {
                            *x = b.prendi(3)? as u8;
                        }
                        self.codici[2] = Some(Codici::new(&a)?);
                    }
                    lunghezze(&mut b, &mut self.princ[..256])?;
                    lunghezze(&mut b, &mut self.princ[256..])?;
                    lunghezze(&mut b, &mut self.lung)?;
                    (self.codici[0], self.codici[1]) = (Some(Codici::new(&self.princ)?), Some(Codici::new(&self.lung)?));
                }
                if self.resta == 0 { return None; }
            }
            if self.tipo == 3 {
                let k = self.resta.min(fine - o.len());
                o.extend(d.get(b.at..b.at + k)?);
                b.at += k;
                self.resta -= k;
                continue;
            }
            let [cp, cl, ca] = &self.codici;
            let s = cp.as_ref()?.leggi(&mut b)?;
            let Some(s) = s.checked_sub(256) else {
                o.push(s as u8);
                self.resta -= 1;
                continue;
            };
            let k = 2 + if s % 8 == 7 { 7 + cl.as_ref()?.leggi(&mut b)? } else { s % 8 };
            let r = &mut self.r;
            let lontano = match s / 8 {
                p @ 0..3 => { r.swap(0, p); r[0] }
                p => {
                    let e = if p < 4 { 0 } else { (p as u32 / 2 - 1).min(17) };
                    let base = if p < 4 { p } else if p < 36 { (2 + p % 2) << e } else { (p - 34) << 17 };
                    let extra = match ca {
                        Some(ca) if self.tipo == 2 && e >= 3 => (b.prendi(e - 3)? << 3) + ca.leggi(&mut b)?,
                        _ => b.prendi(e)?,
                    };
                    *r = [base + extra - 2, r[0], r[1]];
                    r[0]
                }
            };
            let da = o.len().checked_sub(lontano).filter(|_| lontano > 0)?;
            for i in da..da + k {
                o.push(o[i]);
            }
            self.resta = self.resta.checked_sub(k)?;
        }
        Some(())
    }
    /// Il blocco `f`, che comincia al byte `da`, con le chiamate di nuovo a posto; `None` se va già bene.
    fn chiamate(&self, f: &[u8], da: usize) -> Option<Vec<u8>> {
        let lim = self.chiamate.filter(|&c| c > 0 && da < 1 << 30)? as i32;
        let (mut f, mut j) = (f.to_vec(), 0);
        while j + 10 < f.len() {
            if f[j] != 0xE8 {
                j += 1;
                continue;
            }
            let (qui, a) = ((da + j) as i32, i32::from_le_bytes([f[j + 1], f[j + 2], f[j + 3], f[j + 4]]));
            if a >= -qui && a < lim {
                f[j + 1..j + 5].copy_from_slice(&(if a >= 0 { a - qui } else { a + lim }).to_le_bytes());
            }
            j += 5;
        }
        Some(f)
    }
}
