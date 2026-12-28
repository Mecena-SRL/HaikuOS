//! RAR 4 e 5, **solo lettura** (la licenza unrar vieta di ricreare il compressore). Contenitore dalla
//! nota tecnica di rarlab e dal lettore di libarchive (BSD); la decompressione è di `compcol`.
//! Password: AES-256 (RAR 5) e AES-128 (RAR 4), anche coi nomi cifrati. Non si leggono i multi-volume.
use crate::cripto::{cbc_apri, pbkdf2};
use crate::flusso::{Catena, Cbc, Cosa, Cursore, Dec, Fonte, Tratto};
use crate::{crc32, da_dos, dentro, fetta, inizio, leggi, pulito, u16le, u32le, Dati, Errore, Esito, Formato, Uscita, Voce, MAX_INDICE, MAX_VOCI};
use alloc::boxed::Box;
use alloc::string::String;
use alloc::vec::Vec;
use hmac::{Hmac, Mac};
use sha1::{Digest, Sha1};
use sha2::Sha256;

struct Pos {
    da: u64,
    n: u64,
    /// 0 = byte veri; se no il metodo: 5, oppure la versione di RAR 4.
    ver: u8,
    solido: bool,
    finestra: u64,
    crc: Option<u32>,
    /// RAR 5 con password: la somma è un HMAC con questa chiave.
    ritocco: Option<[u8; 32]>,
    chiave: Option<(Vec<u8>, [u8; 16])>,
}

pub struct Rar {
    b: Dati,
    voci: Vec<Voce>,
    pos: Vec<Pos>,
    cinque: bool,
    /// Il gruppo solido che si sta sciogliendo: prima voce e il punto raggiunto.
    cache: Option<(usize, Cursore)>,
}

/// Numeri a sette bit per byte, i bassi per primi.
struct Numeri<'a>(&'a [u8]);
impl<'a> Numeri<'a> {
    fn v(&mut self) -> Esito<u64> {
        let mut v = 0;
        for i in 0..10 {
            let (&c, r) = self.0.split_first().ok_or(Errore::Rotto)?;
            self.0 = r;
            v |= ((c & 127) as u64) << (7 * i);
            if c < 128 {
                return Ok(v);
            }
        }
        Err(Errore::Rotto)
    }
    fn n(&mut self, n: u64) -> Esito<&'a [u8]> {
        let n = usize::try_from(n).ok().filter(|&n| n <= self.0.len()).ok_or(Errore::Rotto)?;
        let (a, r) = self.0.split_at(n);
        self.0 = r;
        Ok(a)
    }
    fn quattro(&mut self) -> Esito<u32> {
        Ok(u32le(self.n(4)?, 0)? as u32)
    }
}

/// Chiave e controllo della password di RAR 5.
fn chiavi5(pass: &[u8], sale: &[u8], lg: u8, controllo: Option<&[u8]>) -> Esito<[u8; 32]> {
    if lg > 24 {
        return Err(Errore::NonSupportato);
    }
    let (mut k, mut c) = ([0u8; 32], [0u8; 32]);
    pbkdf2::<Hmac<Sha256>>(pass, sale, 1 << lg, &mut k);
    if let Some(atteso) = controllo {
        pbkdf2::<Hmac<Sha256>>(pass, sale, (1 << lg) + 32, &mut c);
        let mut p = [0u8; 8];
        c.iter().enumerate().for_each(|(i, &x)| p[i % 8] ^= x);
        if atteso.get(..8) != Some(&p[..]) {
            return Err(Errore::Password);
        }
    }
    Ok(k)
}

/// Chiave e vettore di RAR 3/4: SHA-1 di password e sale ripetuti 262144 volte.
fn chiavi4(pass: &str, sale: &[u8]) -> ([u8; 16], [u8; 16]) {
    let mut seme: Vec<u8> = pass.encode_utf16().flat_map(u16::to_le_bytes).collect();
    seme.extend_from_slice(sale);
    let (mut h, mut iv) = (Sha1::new(), [0u8; 16]);
    for i in 0u32..0x40000 {
        h.update(&seme);
        h.update(&i.to_le_bytes()[..3]);
        if i % 0x4000 == 0 {
            iv[(i / 0x4000) as usize] = h.clone().finalize()[19];
        }
    }
    let d = h.finalize();
    let mut k = [0u8; 16];
    k.iter_mut().enumerate().for_each(|(i, x)| *x = d[i / 4 * 4 + 3 - i % 4]);
    (k, iv)
}

/// Il nome «Unicode» di RAR 4: il nome OEM, uno zero, poi le differenze compresse.
fn nome4(b: &[u8]) -> Option<String> {
    let z = b.iter().position(|&c| c == 0)?;
    let (oem, mut r) = (&b[..z], &b[z + 1..]);
    let mut uno = || {
        let (&c, x) = r.split_first()?;
        r = x;
        Some(c as u16)
    };
    let alto = uno()? << 8;
    let (mut out, mut segni, mut bit) = (Vec::<u16>::new(), 0u16, 0);
    while out.len() < 4096 {
        if bit == 0 {
            let Some(s) = uno() else { break };
            (segni, bit) = (s, 8);
        }
        bit -= 2;
        let Some(c) = uno() else { break };
        match segni >> bit & 3 {
            0 => out.push(c),
            1 => out.push(c | alto),
            2 => out.push(c | uno()? << 8),
            _ => {
                let su = if c & 0x80 != 0 { Some(uno()?) } else { None };
                for _ in 0..(c & 0x7F) + 2 {
                    let o = *oem.get(out.len())? as u16;
                    out.push(su.map_or(o, |s| (o + s) & 0xFF | alto));
                }
            }
        }
    }
    Some(String::from_utf16_lossy(&out))
}

impl Rar {
    pub fn apri(b: Dati, pass: Option<&str>) -> Esito<Rar> {
        let cinque = inizio(&b, 8)?.get(6..8) == Some(&[1, 0]);
        let mut r = Rar { b, voci: Vec::new(), pos: Vec::new(), cinque, cache: None };
        if cinque {
            r.indice5(pass)?
        } else {
            // Intestazioni cifrate e password sbagliata: rumore.
            let cifrate = inizio(&r.b, 11)?.get(10).is_some_and(|f| f & 0x80 != 0);
            r.indice4(pass).map_err(|e| if cifrate && e == Errore::Rotto { Errore::Password } else { e })?
        }
        Ok(r)
    }

    fn aggiungi(&mut self, nome: &str, v: Voce, p: Pos) -> Esito<()> {
        if let Some(nome) = pulito(nome) {
            if self.voci.len() >= MAX_VOCI {
                return Err(Errore::Troppo);
            }
            self.voci.push(Voce { nome, ..v });
            self.pos.push(p);
        }
        Ok(())
    }

    fn indice5(&mut self, pass: Option<&str>) -> Esito<()> {
        let b = self.b.clone();
        let mut at = 8u64;
        let mut chiave_indice: Option<[u8; 32]> = None;
        while at + 7 < b.lungo() {
            // Con le intestazioni cifrate: 16 byte di vettore, poi l'intestazione a blocchi.
            let chiaro;
            let (testa, dopo): (Vec<u8>, u64) = match chiave_indice {
                None => {
                    let primi = leggi(&b, at + 4, (b.lungo() - at - 4).min(10))?;
                    let mut n = Numeri(&primi);
                    let prima = n.0.len();
                    let lungo = n.v()?;
                    let tutto = 4 + (prima - n.0.len()) as u64 + lungo.min(MAX_INDICE as u64);
                    (leggi(&b, at, tutto)?, at + tutto)
                }
                Some(k) => {
                    let iv = &leggi(&b, at, 16)?[..];
                    let uno = cbc_apri(&k, iv, &leggi(&b, at + 16, 16)?);
                    let mut n = Numeri(&uno[4..]);
                    let lungo = n.v()?.min(MAX_INDICE as u64);
                    let tutto = (16 - n.0.len()) as u64 + lungo;
                    let cifrato = tutto.next_multiple_of(16);
                    chiaro = cbc_apri(&k, iv, &leggi(&b, at + 16, cifrato)?);
                    (fetta(&chiaro, 0, tutto)?.to_vec(), at + 16 + cifrato)
                }
            };
            if crc32(&testa[4..]) as u64 != u32le(&testa, 0)? {
                return Err(if chiave_indice.is_some() { Errore::Password } else { Errore::Rotto });
            }
            let mut n = Numeri(&testa[4..]);
            n.v()?;
            let (tipo, segni) = (n.v()?, n.v()?);
            let extra = if segni & 1 != 0 { n.v()? } else { 0 };
            let dati = if segni & 2 != 0 { n.v()? } else { 0 };
            dentro(&b, dopo, dati)?;
            at = dopo + dati;
            match tipo {
                1 => {
                    if n.v()? & 1 != 0 {
                        return Err(Errore::NonSupportato);
                    }
                }
                4 => {
                    let (_, f, lg) = (n.v()?, n.v()?, n.n(1)?[0]);
                    let sale = n.n(16)?;
                    let controllo = if f & 1 != 0 { Some(n.n(8)?) } else { None };
                    chiave_indice = Some(chiavi5(pass.ok_or(Errore::Password)?.as_bytes(), sale, lg, controllo)?);
                }
                5 => return Ok(()),
                2 => {
                    if segni & 0x18 != 0 {
                        return Err(Errore::NonSupportato);
                    }
                    let campi = n.0.len().checked_sub(extra as usize).ok_or(Errore::Rotto)?;
                    let mut x = Numeri(&n.0[campi..]);
                    let (ff, size, _attr) = (n.v()?, n.v()?, n.v()?);
                    let mut mtime = if ff & 2 != 0 { n.quattro()? as u64 } else { 0 };
                    let mut crc = if ff & 4 != 0 { Some(n.quattro()?) } else { None };
                    let (come, _so, ln) = (n.v()?, n.v()?, n.v()?);
                    let nome = String::from_utf8_lossy(n.n(ln)?);
                    let (mut chiave, mut link, mut ritocco) = (None, false, None);
                    while !x.0.is_empty() {
                        let lungo = x.v()?;
                        let mut e = Numeri(x.n(lungo)?);
                        match e.v()? {
                            1 => {
                                let (_, f, lg) = (e.v()?, e.v()?, e.n(1)?[0]);
                                let sale = e.n(16)?;
                                let iv: [u8; 16] = e.n(16)?.try_into().map_err(|_| Errore::Rotto)?;
                                let controllo = if f & 1 != 0 { Some(e.n(8)?) } else { None };
                                let k = match pass {
                                    Some(p) => chiavi5(p.as_bytes(), sale, lg, controllo)?.to_vec(),
                                    None => Vec::new(),
                                };
                                chiave = Some((k, iv));
                                // La somma è «ritoccata»: serve la chiave per confrontarla.
                                if f & 2 != 0 {
                                    match pass {
                                        Some(p) if lg <= 24 => {
                                            let mut h = [0u8; 32];
                                            pbkdf2::<Hmac<Sha256>>(p.as_bytes(), sale, (1 << lg) + 16, &mut h);
                                            ritocco = Some(h);
                                        }
                                        _ => crc = None,
                                    }
                                }
                            }
                            3 => {
                                let f = e.v()?;
                                if f & 2 != 0 {
                                    let q = e.n(if f & 1 != 0 { 4 } else { 8 })?;
                                    mtime = if f & 1 != 0 { u32le(q, 0)? } else { (crate::u64le(q, 0)? / 10_000_000).saturating_sub(11_644_473_600) };
                                }
                            }
                            5 => link = true,
                            _ => {}
                        }
                    }
                    if link {
                        continue;
                    }
                    let v = Voce { nome: String::new(), cartella: ff & 1 != 0, size: if ff & 8 != 0 { 0 } else { size }, mtime, cifrata: chiave.is_some() };
                    let ver = if come >> 7 & 7 == 0 { 0 } else { 5 };
                    let p = Pos { da: dopo, n: dati, ver, solido: come & 0x40 != 0, finestra: 0x20000 << (come >> 10 & 15), crc, ritocco, chiave };
                    if come & 63 != 0 {
                        return Err(Errore::NonSupportato);
                    }
                    self.aggiungi(&nome, v, p)?;
                }
                _ => {}
            }
        }
        Ok(())
    }

    fn indice4(&mut self, pass: Option<&str>) -> Esito<()> {
        let b = self.b.clone();
        let mut at = 7u64;
        let mut cifrate = false;
        while at + 7 <= b.lungo() {
            let chiaro;
            let (h, dopo): (Vec<u8>, u64) = if cifrate {
                let (k, iv) = chiavi4(pass.ok_or(Errore::Password)?, &leggi(&b, at, 8)?);
                let uno = cbc_apri(&k, &iv, &leggi(&b, at + 8, 16)?);
                let lungo = u16le(&uno, 5)?;
                let cifrato = lungo.next_multiple_of(16);
                chiaro = cbc_apri(&k, &iv, &leggi(&b, at + 8, cifrato)?);
                (fetta(&chiaro, 0, lungo)?.to_vec(), at + 8 + cifrato)
            } else {
                let lungo = u16le(&leggi(&b, at, 7)?, 5)?;
                (leggi(&b, at, lungo)?, at + lungo)
            };
            if h.len() < 7 || crc32(&h[2..]) as u64 & 0xFFFF != u16le(&h, 0)? {
                return Err(if cifrate { Errore::Password } else { Errore::Rotto });
            }
            let h = &h[..];
            let (tipo, segni) = (h[2], u16le(h, 3)?);
            let mut dati = if segni & 0x8000 != 0 || tipo == 0x74 { u32le(h, 7)? } else { 0 };
            if tipo == 0x74 && segni & 0x100 != 0 {
                dati |= u32le(h, 32)? << 32;
            }
            dentro(&b, dopo, dati)?;
            at = dopo + dati;
            match tipo {
                0x73 => {
                    if segni & 1 != 0 {
                        return Err(Errore::NonSupportato);
                    }
                    cifrate = segni & 0x80 != 0;
                }
                0x74 => {
                    if segni & 3 != 0 {
                        return Err(Errore::NonSupportato);
                    }
                    let grande = segni & 0x100 != 0;
                    let size = u32le(h, 11)? | if grande { u32le(h, 36)? << 32 } else { 0 };
                    let (ver, metodo) = (fetta(h, 24, 1)?[0], fetta(h, 25, 1)?[0]);
                    let ln = u16le(h, 26)?;
                    let inizio = if grande { 40 } else { 32 };
                    let grezzo = fetta(h, inizio, ln)?;
                    let nome = (segni & 0x200 != 0).then(|| nome4(grezzo)).flatten().unwrap_or_else(|| {
                        let z = grezzo.split(|&c| c == 0).next().unwrap_or(grezzo);
                        core::str::from_utf8(z).map_or_else(|_| z.iter().map(|&c| c as char).collect(), String::from)
                    });
                    let chiave = match (segni & 4 != 0, segni & 0x400 != 0) {
                        (true, true) => {
                            let (k, iv) = pass.map(|p| chiavi4(p, fetta(h, inizio + ln, 8).unwrap_or(&[0; 8]))).unwrap_or_default();
                            Some((if pass.is_some() { k.to_vec() } else { Vec::new() }, iv))
                        }
                        // Le cifrature più vecchie di RAR 3 non si leggono.
                        (true, false) => return Err(Errore::NonSupportato),
                        _ => None,
                    };
                    let v = Voce { nome: String::new(), cartella: segni & 0xE0 == 0xE0, size, mtime: da_dos(u32le(h, 20)? as u32), cifrata: chiave.is_some() };
                    let ver = if metodo == 0x30 { 0 } else { ver };
                    // Il «solido» di RAR 2 e 1 sta nell'archivio: non si legge.
                    let p = Pos { da: dopo, n: dati, ver, solido: segni & 0x10 != 0, finestra: 0, crc: Some(u32le(h, 16)? as u32), ritocco: None, chiave };
                    self.aggiungi(&nome, v, p)?;
                }
                0x7B => return Ok(()),
                _ => {}
            }
        }
        Ok(())
    }

    /// I byte compressi della voce, decifrati.
    fn compressi(&self, p: &Pos) -> Esito<Cosa> {
        let d: Cosa = Box::new(Tratto(self.b.clone(), p.da, p.n));
        Ok(match &p.chiave {
            None => d,
            Some((k, _)) if k.is_empty() => return Err(Errore::Password),
            Some((k, iv)) => Box::new(Cbc { da: d, chiave: k.clone(), iv: *iv, resto: Vec::new() }),
        })
    }

    /// Il dizionario da tenere per un'uscita di `size` byte: oltre 32 MB non sta in memoria.
    fn finestra(&self, i: usize, size: u64) -> Esito<usize> {
        let f = self.pos[i].finestra.min(size.next_power_of_two().max(0x20000));
        if f > 32 << 20 {
            return Err(Errore::Troppo);
        }
        Ok(f as usize)
    }

    /// Un membro di un gruppo solido: si scioglie dall'inizio del gruppo, andando avanti finché si può.
    fn solido(&mut self, i: usize, out: Uscita) -> Esito<()> {
        let comp = |p: &Pos| p.ver != 0;
        let mut a = i;
        while a > 0 && self.pos[a].solido {
            a -= 1;
        }
        let da: u64 = (a..i).filter(|&k| comp(&self.pos[k])).map(|k| self.voci[k].size).sum();
        if !matches!(&self.cache, Some((x, c)) if *x == a && c.pos <= da) {
            let mut y = a;
            while y + 1 < self.pos.len() && self.pos[y + 1].solido {
                y += 1;
            }
            let membri: Vec<usize> = (a..=y).filter(|&k| comp(&self.pos[k]) && self.voci[k].size > 0).collect();
            let tot: u64 = membri.iter().map(|&k| self.voci[k].size).sum();
            let primo = *membri.first().ok_or(Errore::Rotto)?;
            let f: Cosa = if self.cinque {
                let mut d = compcol::rar5::Decoder::with_unpack_size_and_window(tot, self.finestra(a, tot)?);
                let (mut tutti, mut da) = (alloc::collections::VecDeque::new(), 0);
                for &k in &membri {
                    d.add_file_boundary(da);
                    da += self.voci[k].size;
                    tutti.push_back(self.compressi(&self.pos[k])?);
                }
                Box::new(Dec::nuovo(Catena(tutti), d, Vec::new()))
            } else {
                if membri.iter().any(|&k| self.pos[k].ver < 29) {
                    return Err(Errore::NonSupportato);
                }
                let mut resto = alloc::collections::VecDeque::new();
                for &k in &membri[1..] {
                    resto.push_back((self.compressi(&self.pos[k])?, self.voci[k].size));
                }
                let d = compcol::rar3::Decoder::with_unpack_size(self.voci[primo].size).with_solid();
                Box::new(Solido3 { d: Dec::nuovo(self.compressi(&self.pos[primo])?, d, Vec::new()), mancano: self.voci[primo].size, resto })
            };
            self.cache = Some((a, Cursore::nuovo(f)));
        }
        let size = self.voci[i].size;
        self.cache.as_mut().ok_or(Errore::Rotto)?.1.dai(da, size, out)
    }

    fn voce(&mut self, i: usize, out: Uscita) -> Esito<()> {
        let p = &self.pos[i];
        let size = self.voci[i].size;
        let nel_gruppo = p.solido || self.pos.get(i + 1).is_some_and(|q| q.solido);
        let (crc, ritocco, chiusa, ver) = (p.crc, p.ritocco, p.chiave.is_some(), p.ver);
        let mut somma = compcol::checksum::Crc32::new();
        let mut conta = |d: &[u8]| {
            somma.update(d);
            out(d)
        };
        if ver != 0 && nel_gruppo {
            self.solido(i, &mut conta)?;
        } else {
            let inp = self.compressi(p)?;
            let f: Cosa = match ver {
                0 => inp,
                5 => Box::new(Dec::nuovo(inp, compcol::rar5::Decoder::with_unpack_size_and_window(size, self.finestra(i, size)?), Vec::new())),
                15 => Box::new(Dec::nuovo(inp, compcol::rar1::Decoder::with_unpack_size(size), Vec::new())),
                20 | 26 => Box::new(Dec::nuovo(inp, compcol::rar2::Decoder::with_unpack_size(size), Vec::new())),
                29 | 36 => Box::new(Dec::nuovo(inp, compcol::rar3::Decoder::with_unpack_size(size), Vec::new())),
                _ => return Err(Errore::NonSupportato),
            };
            Cursore::nuovo(f).dai(0, size, &mut conta)?;
        }
        let mut somma = somma.finalize();
        if let Some(k) = ritocco {
            let mut m = <Hmac<Sha256> as Mac>::new_from_slice(&k).map_err(|_| Errore::Rotto)?;
            m.update(&somma.to_le_bytes());
            somma = m.finalize().into_bytes().chunks_exact(4).fold(0, |a, x| a ^ u32::from_le_bytes([x[0], x[1], x[2], x[3]]));
        }
        match crc {
            Some(c) if c != somma => Err(if chiusa { Errore::Password } else { Errore::Rotto }),
            _ => Ok(()),
        }
    }
}

/// Il gruppo solido di RAR 3/4: un decompressore solo, a cui si danno i membri uno dopo l'altro.
struct Solido3 {
    d: Dec<Cosa, compcol::rar3::Decoder>,
    mancano: u64,
    resto: alloc::collections::VecDeque<(Cosa, u64)>,
}

impl Fonte for Solido3 {
    fn leggi(&mut self, o: &mut Vec<u8>) -> Esito<bool> {
        if self.mancano == 0 {
            let Some((da, size)) = self.resto.pop_front() else { return Ok(false) };
            self.d.riparti(da);
            self.d.d.begin_solid_member(size).map_err(|_| Errore::Rotto)?;
            self.mancano = size;
        }
        let prima = o.len();
        if !self.d.leggi(o)? {
            return Err(Errore::Rotto);
        }
        self.mancano = self.mancano.checked_sub((o.len() - prima) as u64).ok_or(Errore::Rotto)?;
        Ok(true)
    }
}

impl Formato for Rar {
    fn voci(&self) -> &[Voce] {
        &self.voci
    }
    fn estrai_su(&mut self, i: usize, out: Uscita) -> Esito<()> {
        if self.voci[i].size == 0 {
            return Ok(());
        }
        let chiusa = self.pos[i].chiave.is_some();
        // Con la password sbagliata il decompressore vede rumore.
        self.voce(i, out).map_err(|e| {
            self.cache = None;
            if chiusa && e == Errore::Rotto { Errore::Password } else { e }
        })
    }
}
