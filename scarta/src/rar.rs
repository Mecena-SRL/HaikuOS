//! Gli archivi RAR 5 (www.rarlab.com/technote.htm per il contenitore; il modo di comprimere è quello che racconta il lettore
//! di libarchive, licenza BSD), e i programmi di installazione che lo sono: un programma che apre, e l'archivio in coda.
//! Non si leggono quelli con la password, quelli in più pezzi e quelli coi dizionari enormi di RAR 7.
use crate::bit::{Bit, Codici};
use crate::{n16, n32, Esito, Voce, ROTTO, TROPPO};
use alloc::string::String;
use alloc::vec::Vec;

pub const FIRMA: &[u8] = b"Rar!\x1A\x07\x01\0";
const PASSWORD: &str = "L'archivio è protetto da una password.";
const PEZZI: &str = "L'archivio è solo un pezzo di uno più grande.";
const NUOVO: &str = "L'archivio è fatto con un RAR che non si sa ancora leggere.";

/// Dove comincia l'archivio: subito, o dove finisce il programma che lo apre.
pub fn inizio(b: &[u8]) -> Option<usize> {
    let mut da = 0;
    if b.starts_with(b"MZ") {
        let pe = n32(b, 0x3C)?;
        let sezioni = pe.checked_add(24 + n16(b, pe.checked_add(20)?)?)?;
        for i in 0..n16(b, pe + 6)?.min(96) {
            da = da.max(n32(b, sezioni + 40 * i + 16)?.checked_add(n32(b, sezioni + 40 * i + 20)?)?);
        }
    }
    b.get(da..)?.starts_with(FIRMA).then_some(da)
}

/// Numeri a sette bit per byte, i bassi per primi.
struct Numeri<'a> { b: &'a [u8], at: usize }
impl Numeri<'_> {
    fn uno(&mut self) -> Option<usize> {
        let mut v = 0u64;
        for i in 0..10 {
            let c = *self.b.get(self.at)?;
            self.at += 1;
            v |= ((c & 127) as u64).checked_shl(7 * i)?;
            if c < 128 { return usize::try_from(v).ok(); }
        }
        None
    }
    fn quattro(&mut self) -> Option<usize> {
        self.at += 4;
        n32(self.b, self.at - 4)
    }
}

pub fn apri(b: &[u8], max: usize) -> Esito<Voce> {
    let mut at = inizio(b).ok_or(ROTTO)? + FIRMA.len();
    let (mut v, mut s, mut tot) = (Voce::default(), Scioglie::default(), 0usize);
    loop {
        let mut n = Numeri { b, at: at + 4 };
        let lungo = n.uno().ok_or(ROTTO)?;
        let fine = n.at.checked_add(lungo).filter(|&f| f <= b.len()).ok_or(ROTTO)?;
        if n32(b, at) != Some(web::inflate::crc32(&b[at + 4..fine]) as usize) { return Err(ROTTO); }
        n.b = &b[..fine];
        let mut campi = || {
            let (tipo, segni) = (n.uno()?, n.uno()?);
            let di_piu = if segni & 1 != 0 { n.uno()? } else { 0 };
            Some((tipo, segni, di_piu, if segni & 2 != 0 { n.uno()? } else { 0 }))
        };
        let (tipo, segni, di_piu, dati) = campi().ok_or(ROTTO)?;
        let corpo = b.get(fine..).and_then(|c| c.get(..dati)).ok_or(ROTTO)?;
        at = fine + dati;
        match tipo {
            1 if n.uno().ok_or(ROTTO)? & 1 != 0 => return Err(PEZZI),
            4 => return Err(PASSWORD),
            5 => return Ok(v),
            2 => {}
            _ => continue,
        }
        if segni & 0x18 != 0 { return Err(PEZZI); }
        let mut campi = || {
            let (segni, lungo, _attributi) = (n.uno()?, n.uno()?, n.uno()?);
            if segni & 2 != 0 { n.quattro()?; }
            let somma = if segni & 4 != 0 { Some(n.quattro()?) } else { None };
            let (come, _sistema, k) = (n.uno()?, n.uno()?, n.uno()?);
            let nome = String::from_utf8_lossy(n.b.get(n.at..n.at.checked_add(k)?)?).replace('\\', "/");
            // In fondo le aggiunte: 1 è la password, 5 un file che è copia di un altro.
            let (mut x, mut copia, mut chiuso) = (Numeri { b: n.b, at: fine.checked_sub(di_piu)? }, None, false);
            while x.at < fine {
                let dopo = x.uno()?.checked_add(x.at)?;
                match x.uno()? {
                    1 => chiuso = true,
                    5 => {
                        (x.uno()?, x.uno()?);
                        let k = x.uno()?;
                        copia = Some(String::from_utf8_lossy(x.b.get(x.at..x.at.checked_add(k)?)?).replace('\\', "/"));
                    }
                    _ => {}
                }
                x.at = dopo;
            }
            Some((segni, lungo, somma, come, nome, copia, chiuso))
        };
        let (segni, lungo, somma, come, nome, copia, chiuso) = campi().ok_or(ROTTO)?;
        if segni & 1 != 0 { continue; }
        if chiuso { return Err(PASSWORD); }
        let nome = crate::giunta("$INSTDIR/", nome.trim_start_matches('/'));
        if let Some(c) = copia {
            let c = crate::giunta("$INSTDIR/", &c);
            let Some(f) = v.file.iter().find(|f| f.0 == c).map(|f| f.1.clone()) else { continue };
            tot = tot.checked_add(f.len()).filter(|&t| t <= max).ok_or(TROPPO)?;
            v.file.push((nome, f));
            continue;
        }
        if segni & 8 != 0 || come & 63 != 0 { return Err(NUOVO); }
        tot = tot.checked_add(lungo).filter(|&t| t <= max).ok_or(TROPPO)?;
        let f = if come >> 7 & 7 == 0 { corpo.to_vec() } else { s.file(corpo, lungo, come & 64 != 0).ok_or(ROTTO)? };
        if f.len() != lungo || somma.is_some_and(|c| c != web::inflate::crc32(&f) as usize) { return Err(ROTTO); }
        v.file.push((nome, f));
    }
}

/// Un trattamento da fare a un pezzo di file dopo averlo sciolto: da dove, quanto, quale, su quanti canali.
struct Filtro(usize, usize, usize, usize);

/// Quello che un file eredita da quello prima, negli archivi «solidi».
#[derive(Default)]
struct Scioglie {
    /// Lettere e lunghezze, distanze, bit bassi delle distanze, lunghezze delle ripetizioni.
    codici: Option<[Codici; 4]>,
    distanze: [usize; 4],
    ultima: usize,
    /// Tutto quello che è uscito, prima dei filtri.
    o: Vec<u8>,
}
const QUANTI: [usize; 4] = [306, 64, 16, 44];

impl Scioglie {
    fn file(&mut self, b: &[u8], lungo: usize, segue: bool) -> Option<Vec<u8>> {
        if !segue { *self = Self::default(); }
        let (da, mut filtri, mut at) = (self.o.len(), Vec::new(), 0);
        let fine = da + lungo;
        self.o.try_reserve(lungo).ok()?;
        while self.o.len() < fine {
            // Un blocco: com'è fatto, la somma, quanto è lungo (da uno a tre byte).
            let (segni, k) = (*b.get(at)?, (*b.get(at)? >> 3 & 3) as usize + 1);
            let testa = b.get(at..at + 2 + k)?;
            if k > 3 || testa.iter().fold(0x5A, |s, c| s ^ c) != 0 { return None; }
            let quanto = testa[2..].iter().rev().fold(0, |v, &c| v << 8 | c as usize);
            let mut r = Bit::new(b.get(at + 2 + k..at + 2 + k + quanto)?, false);
            at += 2 + k + quanto;
            let stop = quanto.checked_sub(1)? * 8 + (segni & 7) as usize + 1;
            if segni & 0x80 != 0 { self.codici = Some(codici(&mut r)?); }
            self.blocco(&mut r, stop, fine, &mut filtri)?;
            if segni & 0x40 != 0 { break; }
        }
        let mut f = self.o.get(da..fine)?.to_vec();
        for x in filtri { filtra(&mut f, x.0 - da, x.1, x.2, x.3)?; }
        Some(f)
    }

    fn blocco(&mut self, r: &mut Bit, stop: usize, fine: usize, filtri: &mut Vec<Filtro>) -> Option<()> {
        let [lettere, lontano, bassi, ripete] = self.codici.as_ref()?;
        while r.dove() < stop && self.o.len() < fine {
            let c = lettere.leggi(r)?;
            let (d, n) = match c {
                0..=255 => { self.o.push(c as u8); continue }
                256 => {
                    let (da, quanto, tipo) = (numero(r)?, numero(r)?, r.prendi(3)?);
                    let canali = if tipo == 0 { r.prendi(5)? + 1 } else { 0 };
                    if filtri.len() > 1 << 16 { return None; }
                    filtri.push(Filtro(self.o.len().checked_add(da)?, quanto, tipo, canali));
                    continue;
                }
                257 if self.ultima == 0 => continue,
                257 => (self.distanze[0], self.ultima),
                258..=261 => {
                    self.distanze[..c - 257].rotate_right(1);
                    (self.distanze[0], lunga(ripete.leggi(r)?, r)?)
                }
                _ => {
                    let mut n = lunga(c - 262, r)?;
                    let k = lontano.leggi(r)?;
                    let mut d = k + 1;
                    if k > 3 {
                        let bit = k as u32 / 2 - 1;
                        d = 1 + ((2 | k & 1) << bit);
                        if bit > 3 {
                            // I bit alti (fino a 27), poi gli ultimi quattro con un codice loro.
                            let su = bit - 4;
                            let v = r.prendi(su.min(16))?;
                            d += ((v << su.saturating_sub(16)) | r.prendi(su.saturating_sub(16))?) << 4;
                            d += bassi.leggi(r)?;
                        } else {
                            d += r.prendi(bit)?;
                        }
                    }
                    n += (d > 0x100) as usize + (d > 0x2000) as usize + (d > 0x4_0000) as usize;
                    self.distanze.rotate_right(1);
                    self.distanze[0] = d;
                    (d, n)
                }
            };
            self.ultima = n;
            let da = self.o.len().checked_sub(d).filter(|_| d > 0)?;
            if n > fine - self.o.len() { return None; }
            for i in da..da + n { self.o.push(self.o[i]); }
        }
        Some(())
    }
}

/// Una lunghezza: il codice, e i bit che lo seguono.
fn lunga(c: usize, r: &mut Bit) -> Option<usize> {
    if c < 8 { return Some(c + 2); }
    let bit = c as u32 / 4 - 1;
    Some(2 + ((4 | c & 3) << bit) + r.prendi(bit)?)
}
/// Un numero da uno a quattro byte.
fn numero(r: &mut Bit) -> Option<usize> {
    let k = r.prendi(2)?;
    (0..=k).try_fold(0, |v, i| Some(v | r.prendi(8)? << (8 * i)))
}

/// I quattro codici di un blocco: quanto è lungo ogni segno, scritto a sua volta con un codice.
fn codici(r: &mut Bit) -> Option<[Codici; 4]> {
    let (mut primi, mut i) = ([0u8; 20], 0);
    while i < 20 {
        let v = r.prendi(4)?;
        let zeri = if v == 15 { r.prendi(4)? } else { 0 };
        if zeri > 0 { i += zeri + 2; } else { primi[i] = v as u8; i += 1; }
    }
    let primo = Codici::new(&primi)?;
    let (mut l, mut i) = ([0u8; 430], 0);
    while i < l.len() {
        let c = primo.leggi(r)?;
        if c < 16 { l[i] = c as u8; i += 1; continue; }
        let n = (if c & 1 == 0 { r.prendi(3)? + 3 } else { r.prendi(7)? + 11 }).min(l.len() - i);
        let v = if c < 18 { l[i.checked_sub(1)?] } else { 0 };
        l[i..i + n].fill(v);
        i += n;
    }
    let mut da = 0;
    let mut uno = |n: usize| { da += n; Codici::new(&l[da - n..da]) };
    Some([uno(QUANTI[0])?, uno(QUANTI[1])?, uno(QUANTI[2])?, uno(QUANTI[3])?])
}

/// I filtri rendono più facile da comprimere: qui si torna indietro.
fn filtra(f: &mut [u8], da: usize, quanto: usize, tipo: usize, canali: usize) -> Option<()> {
    let p = f.get_mut(da..da.checked_add(quanto)?)?;
    let qui = |i: usize| (da + i) as u32;
    let letto = |p: &[u8], i: usize| u32::from_le_bytes([p[i], p[i + 1], p[i + 2], p[i + 3]]);
    match tipo {
        // Differenze fra un campione e l'altro, un canale dopo l'altro.
        0 => {
            let mut v = p.to_vec().into_iter();
            for c in 0..canali {
                let mut x = 0u8;
                for q in p.iter_mut().skip(c).step_by(canali) { x = x.wrapping_sub(v.next()?); *q = x; }
            }
        }
        // Salti di un programma x86, da assoluti a relativi: `call`, e con 2 anche `jmp`.
        1 | 2 => {
            const GIRO: u32 = 1 << 24;
            let mut i = 0;
            while i + 4 < quanto {
                i += 1;
                if p[i - 1] != 0xE8 && !(tipo == 2 && p[i - 1] == 0xE9) { continue; }
                let (a, q) = (letto(p, i), qui(i) % GIRO);
                let n = if a >> 31 == 1 { (a.wrapping_add(q) >> 31 == 0).then(|| a.wrapping_add(GIRO)) } else { (a < GIRO).then(|| a.wrapping_sub(q)) };
                if let Some(n) = n { p[i..i + 4].copy_from_slice(&n.to_le_bytes()); }
                i += 4;
            }
        }
        // Lo stesso per ARM.
        3 => for i in (0..quanto.saturating_sub(3)).step_by(4).filter(|&i| i + 4 <= quanto) {
            if p[i + 3] == 0xEB {
                let n = letto(p, i).wrapping_sub(qui(i) / 4) & 0xFF_FFFF;
                p[i..i + 3].copy_from_slice(&n.to_le_bytes()[..3]);
            }
        },
        _ => return None,
    }
    Some(())
}
