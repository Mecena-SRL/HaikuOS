//! 7z (documento `7zFormat.txt` dell'SDK LZMA, di pubblico dominio): cartelle di coder (copy, LZMA, LZMA2,
//! Deflate, BZip2, PPMd, Zstd, Delta, BCJ, BCJ2, AES-256), intestazione anche compressa e cifrata.
//! Si scrive LZMA2 a blocchi solidi e, con la password, AES-256 su dati e nomi.
use crate::cripto::cbc_chiudi;
use crate::flusso::{Cbc, Cosa, Cursore, Dec, Tratto, Tutto};
use crate::{crc32, codec, fetta, leggi, pezzo, pulito, u32le, u64le, Dati, Errore, Esito, File, Formato, Uscita, Voce, MAX_INDICE, MAX_VOCI};
use alloc::boxed::Box;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use compcol::limit::LimitedDecoder;
use compcol::Algorithm;
use sha2::{Digest, Sha256};

/// Lettore dei numeri e dei campi dell'intestazione.
struct R<'a>(&'a [u8]);
impl<'a> R<'a> {
    fn byte(&mut self) -> Esito<u8> {
        let (&c, r) = self.0.split_first().ok_or(Errore::Rotto)?;
        self.0 = r;
        Ok(c)
    }
    fn n(&mut self, n: usize) -> Esito<&'a [u8]> {
        if n > self.0.len() {
            return Err(Errore::Rotto);
        }
        let (a, r) = self.0.split_at(n);
        self.0 = r;
        Ok(a)
    }
    /// Numero a lunghezza variabile: i bit alti del primo byte dicono quanti ne seguono.
    fn num(&mut self) -> Esito<u64> {
        let primo = self.byte()?;
        let mut v = 0;
        for i in 0..8 {
            let m = 0x80 >> i;
            if primo & m == 0 {
                return Ok(v | ((primo & (m - 1)) as u64) << (8 * i));
            }
            v |= (self.byte()? as u64) << (8 * i);
        }
        Ok(v)
    }
    fn conta(&mut self) -> Esito<usize> {
        Ok(self.num()?.try_into().ok().filter(|&n| n <= MAX_VOCI).ok_or(Errore::Troppo)?)
    }
    fn bit(&mut self, n: usize) -> Esito<Vec<bool>> {
        let b = self.n(n.div_ceil(8))?;
        Ok((0..n).map(|i| b[i / 8] & (0x80 >> (i % 8)) != 0).collect())
    }
    /// «Tutti definiti» oppure un bit a testa.
    fn definiti(&mut self, n: usize) -> Esito<Vec<bool>> {
        if self.byte()? != 0 { Ok(vec![true; n]) } else { self.bit(n) }
    }
    fn crcs(&mut self, n: usize) -> Esito<Vec<Option<u32>>> {
        self.definiti(n)?.into_iter().map(|d| Ok(if d { Some(u32le(self.n(4)?, 0)? as u32) } else { None })).collect()
    }
    fn attesa(&mut self, id: u8) -> Esito<()> {
        if self.byte()? == id { Ok(()) } else { Err(Errore::Rotto) }
    }
}

struct Coder {
    id: u64,
    props: Vec<u8>,
    ingressi: usize,
}
#[derive(Default)]
struct Cartella {
    coder: Vec<Coder>,
    legami: Vec<(usize, usize)>,
    /// Ingressi serviti dai flussi compressi, nell'ordine dei flussi.
    flussi: Vec<usize>,
    misure: Vec<u64>,
    crc: Option<u32>,
    /// Primo flusso compresso di questa cartella.
    primo: usize,
}
impl Cartella {
    /// Il coder la cui uscita non entra altrove.
    fn finale(&self) -> usize {
        (0..self.coder.len()).find(|o| self.legami.iter().all(|l| l.1 != *o)).unwrap_or(0)
    }
}

#[derive(Default)]
struct Flussi {
    /// Flussi compressi: inizio e lunghezza nel file.
    pacchi: Vec<(u64, u64)>,
    cartelle: Vec<Cartella>,
    /// File dentro le cartelle: (cartella, da, misura, crc).
    parti: Vec<(usize, u64, u64, Option<u32>)>,
}

fn flussi(r: &mut R) -> Esito<Flussi> {
    let mut f = Flussi::default();
    let mut id = r.byte()?;
    if id == 6 {
        let mut at = 32u64.checked_add(r.num()?).ok_or(Errore::Rotto)?;
        let n = r.conta()?;
        r.attesa(9)?;
        for _ in 0..n {
            let l = r.num()?;
            f.pacchi.push((at, l));
            at = at.checked_add(l).ok_or(Errore::Rotto)?;
        }
        loop {
            match r.byte()? {
                0 => break,
                10 => _ = r.crcs(n)?,
                _ => return Err(Errore::Rotto),
            }
        }
        id = r.byte()?;
    }
    if id == 7 {
        r.attesa(11)?;
        let n = r.conta()?;
        r.attesa(0)?;
        let mut primo = 0;
        for _ in 0..n {
            let mut c = Cartella { primo, ..Cartella::default() };
            let (mut ing, mut usc) = (0, 0);
            let nc = r.conta()?;
            if nc == 0 || nc > 8 {
                return Err(Errore::NonSupportato);
            }
            for _ in 0..nc {
                let fl = r.byte()?;
                let id = r.n((fl & 15) as usize)?.iter().fold(0u64, |a, &b| a << 8 | b as u64);
                let (i, o) = if fl & 16 != 0 { (r.conta()?, r.conta()?) } else { (1, 1) };
                let props = if fl & 32 != 0 {
                    let l = r.conta()?;
                    r.n(l)?.to_vec()
                } else {
                    Vec::new()
                };
                if o != 1 || i > 4 {
                    return Err(Errore::NonSupportato);
                }
                ing += i;
                usc += o;
                c.coder.push(Coder { id, props, ingressi: i });
            }
            for _ in 0..usc - 1 {
                c.legami.push((r.conta()?, r.conta()?));
            }
            let np = ing.checked_sub(usc - 1).ok_or(Errore::Rotto)?;
            if np == 1 {
                c.flussi.push((0..ing).find(|i| c.legami.iter().all(|l| l.0 != *i)).ok_or(Errore::Rotto)?);
            } else {
                for _ in 0..np {
                    c.flussi.push(r.conta()?);
                }
            }
            primo += np;
            f.cartelle.push(c);
        }
        r.attesa(12)?;
        for c in &mut f.cartelle {
            for _ in 0..c.coder.len() {
                c.misure.push(r.num()?);
            }
        }
        loop {
            match r.byte()? {
                0 => break,
                10 => {
                    for (c, x) in f.cartelle.iter_mut().zip(r.crcs(n)?) {
                        c.crc = x;
                    }
                }
                _ => return Err(Errore::Rotto),
            }
        }
        id = r.byte()?;
    }
    let mut quanti = vec![1usize; f.cartelle.len()];
    let mut misure: Vec<Vec<u64>> = Vec::new();
    let mut crc: Vec<Option<u32>> = Vec::new();
    if id == 8 {
        let mut t = r.byte()?;
        if t == 13 {
            for q in &mut quanti {
                *q = r.conta()?;
            }
            t = r.byte()?;
        }
        for (i, c) in f.cartelle.iter().enumerate() {
            let tutto = c.misure[c.finale()];
            let mut m = Vec::new();
            let mut resto = tutto;
            if quanti[i] > 0 {
                for _ in 1..quanti[i] {
                    let x = if t == 9 { r.num()? } else { return Err(Errore::Rotto) };
                    resto = resto.checked_sub(x).ok_or(Errore::Rotto)?;
                    m.push(x);
                }
                m.push(resto);
            }
            misure.push(m);
        }
        if t == 9 {
            t = r.byte()?;
        }
        let ignoti: usize = f.cartelle.iter().zip(&quanti).map(|(c, &q)| if q == 1 && c.crc.is_some() { 0 } else { q }).sum();
        while t != 0 {
            if t != 10 {
                return Err(Errore::Rotto);
            }
            crc = r.crcs(ignoti)?;
            t = r.byte()?;
        }
        id = r.byte()?;
    } else {
        misure = f.cartelle.iter().map(|c| vec![c.misure[c.finale()]]).collect();
    }
    if id != 0 {
        return Err(Errore::Rotto);
    }
    let mut ignoti = crc.into_iter();
    for (i, m) in misure.iter().enumerate() {
        let mut da = 0u64;
        for &n in m {
            let c = &f.cartelle[i];
            let somma = if m.len() == 1 && c.crc.is_some() { c.crc } else { ignoti.next().flatten() };
            f.parti.push((i, da, n, somma));
            da = da.checked_add(n).ok_or(Errore::Rotto)?;
        }
    }
    Ok(f)
}

/// La chiave AES di 7z: SHA-256 di (sale, password, contatore) ripetuti.
fn chiave(pass: &str, sale: &[u8], giri: u8) -> Esito<[u8; 32]> {
    if giri > 24 {
        return Err(Errore::NonSupportato);
    }
    let pw: Vec<u8> = pass.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let mut h = Sha256::new();
    for i in 0u64..1 << giri {
        h.update(sale);
        h.update(&pw);
        h.update(i.to_le_bytes());
    }
    Ok(h.finalize().into())
}

/// L'uscita del coder `k` della cartella `c`, un pezzo per volta.
fn fonte(b: &Dati, f: &Flussi, c: &Cartella, k: usize, pass: Option<&str>, max: usize, giro: usize) -> Esito<Cosa> {
    if giro > 8 {
        return Err(Errore::Rotto);
    }
    let co = c.coder.get(k).ok_or(Errore::Rotto)?;
    let primo_ingresso: usize = c.coder[..k].iter().map(|c| c.ingressi).sum();
    let mut ing: Vec<Cosa> = Vec::new();
    for i in primo_ingresso..primo_ingresso + co.ingressi {
        ing.push(match c.legami.iter().find(|l| l.0 == i) {
            Some(l) => fonte(b, f, c, l.1, pass, max, giro + 1)?,
            None => {
                let p = c.flussi.iter().position(|&x| x == i).ok_or(Errore::Rotto)?;
                let &(da, n) = f.pacchi.get(c.primo + p).ok_or(Errore::Rotto)?;
                Box::new(Tratto(b.clone(), da, n))
            }
        });
    }
    let size = c.misure[k];
    // BCJ2 ha quattro ingressi e si scioglie solo tutto insieme.
    if co.id == 0x0303011B && ing.len() == 4 {
        if size > max as u64 {
            return Err(Errore::Troppo);
        }
        let v: Vec<Vec<u8>> = ing.into_iter().map(|x| raccogli(x, max)).collect::<Esito<_>>()?;
        return Ok(Box::new(Tutto(compcol::bcj2::decode(&v[0], &v[1], &v[2], &v[3], size as usize).map_err(|_| Errore::Rotto)?)));
    }
    let d = ing.into_iter().next().ok_or(Errore::Rotto)?;
    use compcol::bcj::*;
    let start_offset = if co.props.len() >= 4 { u32le(&co.props, 0)? as u32 } else { 0 };
    macro_rules! con {
        ($d:expr) => {
            con!($d, Vec::new())
        };
        ($d:expr, $testa:expr) => {
            Box::new(Dec::nuovo(d, LimitedDecoder::new($d, size), $testa))
        };
    }
    macro_rules! filtro {
        ($t:ty) => {
            con!(<$t>::decoder_with(Config { start_offset }))
        };
    }
    Ok(match co.id {
        0 => d,
        3 => con!(compcol::delta::Delta::decoder_with(compcol::delta::DecoderConfig { dist: co.props.first().map_or(1, |&x| x as usize + 1) })),
        0x21 => {
            let p = *co.props.first().ok_or(Errore::Rotto)?;
            con!(compcol::lzma2::Decoder::new(compcol::lzma2::DecoderConfig::with_dict_prop(p)))
        }
        // LZMA senza intestazione `.lzma`: le 5 proprietà e la misura la fanno.
        0x030101 => con!(compcol::lzma::Decoder::new(), [co.props.get(..5).ok_or(Errore::Rotto)?, &size.to_le_bytes()].concat()),
        0x040108 => con!(compcol::deflate::Deflate::decoder()),
        0x040109 => con!(compcol::deflate64::Deflate64::decoder()),
        0x040202 => con!(compcol::bzip2::Bzip2::decoder()),
        0x04F71101 => con!(compcol::zstd::Zstd::decoder()),
        0x030401 => con!(compcol::ppmd::SevenZDecoder::new(&co.props, size).map_err(|_| Errore::NonSupportato)?),
        0x03030103 => filtro!(BcjX86),
        0x03030501 => filtro!(BcjArm),
        0x03030701 => filtro!(BcjArmThumb),
        0x0A => filtro!(BcjArm64),
        0x03030205 => filtro!(BcjPpc),
        0x03030805 => filtro!(BcjSparc),
        0x06F10701 => {
            let x = &co.props;
            let pass = pass.ok_or(Errore::Password)?;
            let (a, b1) = (*x.first().ok_or(Errore::Rotto)?, x.get(1).copied().unwrap_or(0));
            let sale = (a >> 7 & 1) as usize + (b1 >> 4) as usize;
            let iv = (a >> 6 & 1) as usize + (b1 & 15) as usize;
            let chiave = chiave(pass, fetta(x, 2, sale as u64)?, a & 63)?.to_vec();
            let v = fetta(x, 2 + sale as u64, iv as u64)?;
            let mut iv = [0u8; 16];
            iv[..v.len().min(16)].copy_from_slice(&v[..v.len().min(16)]);
            Box::new(Cbc { da: d, chiave, iv, resto: Vec::new() })
        }
        _ => return Err(Errore::NonSupportato),
    })
}

/// Tutto quello che esce da una fonte, fino a `max`.
fn raccogli(mut f: Cosa, max: usize) -> Esito<Vec<u8>> {
    let mut o = Vec::new();
    while f.leggi(&mut o)? {
        if o.len() > max {
            return Err(Errore::Troppo);
        }
    }
    Ok(o)
}

fn cifrata(c: &Cartella) -> bool {
    c.coder.iter().any(|x| x.id == 0x06F10701)
}

/// Una cartella intera in memoria: serve solo per l'elenco compresso.
fn cartella(b: &Dati, f: &Flussi, i: usize, pass: Option<&str>, max: usize) -> Esito<Vec<u8>> {
    let c = f.cartelle.get(i).ok_or(Errore::Rotto)?;
    let chiusa = cifrata(c);
    let size = c.misure[c.finale()];
    if size > max as u64 {
        return Err(Errore::Troppo);
    }
    // Con la password sbagliata il decompressore vede rumore: si dice «password».
    let sbagliata = |e| if chiusa && e == Errore::Rotto { Errore::Password } else { e };
    let mut o = Vec::new();
    Cursore::nuovo(fonte(b, f, c, c.finale(), pass, max, 0)?)
        .dai(0, size, &mut |d| {
            o.extend_from_slice(d);
            Ok(())
        })
        .map_err(sbagliata)?;
    match c.crc {
        Some(x) if x != crc32(&o) => Err(if chiusa { Errore::Password } else { Errore::Rotto }),
        _ => Ok(o),
    }
}

pub struct SetteZ {
    b: Dati,
    f: Flussi,
    voci: Vec<Voce>,
    /// La parte di ogni voce (nessuna: vuota).
    parte: Vec<Option<usize>>,
    pass: Option<String>,
    /// La cartella che si sta sciogliendo e il punto raggiunto: i file in fila costano un passaggio solo.
    cache: Option<(usize, Cursore)>,
}

impl SetteZ {
    pub fn apri(b: Dati, pass: Option<&str>) -> Esito<SetteZ> {
        let h = leggi(&b, 0, 32)?;
        let da = 32u64.checked_add(u64le(&h, 12)?).ok_or(Errore::Rotto)?;
        let n = u64le(&h, 20)?;
        if n > MAX_INDICE as u64 {
            return Err(Errore::Troppo);
        }
        let mut testa = leggi(&b, da, n)?;
        if crc32(&testa) as u64 != u32le(&h, 28)? {
            return Err(Errore::Rotto);
        }
        if testa.first() == Some(&0x17) {
            let f = flussi(&mut R(&testa[1..]))?;
            testa = cartella(&b, &f, 0, pass, MAX_INDICE)?;
        }
        let mut s = SetteZ { b, f: Flussi::default(), voci: Vec::new(), parte: Vec::new(), pass: pass.map(String::from), cache: None };
        if testa.is_empty() {
            return Ok(s);
        }
        let mut r = R(&testa);
        r.attesa(1)?;
        let mut id = r.byte()?;
        if id == 2 {
            while r.byte()? != 0 {
                let l = r.conta()?;
                r.n(l)?;
            }
            id = r.byte()?;
        }
        if id == 4 {
            s.f = flussi(&mut r)?;
            id = r.byte()?;
        }
        if id != 5 {
            return Ok(s);
        }
        let n = r.conta()?;
        let (mut vuoti, mut veri_vuoti) = (vec![false; n], Vec::new());
        let mut nomi = vec![String::new(); n];
        let mut ore = vec![0u64; n];
        loop {
            let t = r.byte()?;
            if t == 0 {
                break;
            }
            let l = r.num()?.try_into().map_err(|_| Errore::Rotto)?;
            let mut p = R(r.n(l)?);
            match t {
                14 => vuoti = p.bit(n)?,
                15 => veri_vuoti = p.bit(vuoti.iter().filter(|&&v| v).count())?,
                17 => {
                    p.attesa(0)?;
                    let mut u = p.0.chunks_exact(2).map(|x| u16::from_le_bytes([x[0], x[1]]));
                    for nome in &mut nomi {
                        *nome = char::decode_utf16(u.by_ref().take_while(|&c| c != 0)).map(|c| c.unwrap_or('_')).collect();
                    }
                }
                20 => {
                    let d = p.definiti(n)?;
                    p.attesa(0)?;
                    for (o, d) in ore.iter_mut().zip(d) {
                        if d {
                            *o = (u64le(p.n(8)?, 0)? / 10_000_000).saturating_sub(11_644_473_600);
                        }
                    }
                }
                _ => {}
            }
        }
        let (mut parte, mut vuoto) = (0, 0);
        for i in 0..n {
            let (mut cart, mut p, mut size) = (false, None, 0);
            if vuoti[i] {
                // Vuoto che non è un «file vuoto» = cartella.
                cart = !veri_vuoti.get(vuoto).copied().unwrap_or(false);
                vuoto += 1;
            } else {
                size = s.f.parti.get(parte).ok_or(Errore::Rotto)?.2;
                p = Some(parte);
                parte += 1;
            }
            if let Some(nome) = pulito(&nomi[i]) {
                let chiusa = p.is_some_and(|p| cifrata(&s.f.cartelle[s.f.parti[p].0]));
                s.voci.push(Voce { nome, cartella: cart, size, mtime: ore[i], cifrata: chiusa });
                s.parte.push(p);
            }
        }
        Ok(s)
    }
}

impl Formato for SetteZ {
    fn voci(&self) -> &[Voce] {
        &self.voci
    }
    fn estrai_su(&mut self, i: usize, out: Uscita) -> Esito<()> {
        let Some(p) = self.parte[i] else { return Ok(()) };
        let (c, da, n, somma) = self.f.parti[p];
        let chiusa = self.voci[i].cifrata;
        let sbagliata = |e| if chiusa && e == Errore::Rotto { Errore::Password } else { e };
        let mut cur = match self.cache.take() {
            Some((x, cur)) if x == c && cur.pos <= da => cur,
            _ => {
                let k = self.f.cartelle.get(c).ok_or(Errore::Rotto)?;
                // Solo BCJ2 tiene tutto in memoria: al massimo 24 MB.
                Cursore::nuovo(fonte(&self.b, &self.f, k, k.finale(), self.pass.as_deref(), 24 << 20, 0).map_err(sbagliata)?)
            }
        };
        let mut crc = compcol::checksum::Crc32::new();
        cur.dai(da, n, &mut |d| {
            crc.update(d);
            out(d)
        })
        .map_err(sbagliata)?;
        match somma {
            Some(x) if x != crc.finalize() => Err(if chiusa { Errore::Password } else { Errore::Rotto }),
            _ => {
                self.cache = Some((c, cur));
                Ok(())
            }
        }
    }
}

fn num(o: &mut Vec<u8>, v: u64) {
    // La forma lunga: un byte 0xFF e otto byte; quella corta per i piccoli.
    if v < 0x80 {
        o.push(v as u8);
    } else {
        o.push(0xFF);
        o.extend_from_slice(&v.to_le_bytes());
    }
}
fn bit(o: &mut Vec<u8>, b: &[bool]) {
    for c in b.chunks(8) {
        o.push(c.iter().enumerate().fold(0, |a, (i, &v)| a | (v as u8) << (7 - i)));
    }
}

/// Una cartella scritta: quanto misurano i suoi passaggi.
struct Blocco {
    pacco: u64,
    size: u64,
    lzma: u64,
    aes: Option<Vec<u8>>,
}

const GIRI: u8 = 19;
/// Si comprime un tratto da 1 MB per volta: ognuno è un flusso LZMA2 a sé (riparte il dizionario), e in fila
/// fanno un flusso solo. La memoria non cresce col file.
const PASSO: usize = 1 << 20;

fn lzma2() -> compcol::lzma2::EncoderConfig {
    compcol::lzma2::EncoderConfig::with_level(9).with_dict_size(PASSO as u32)
}

/// La cartella che si sta scrivendo.
struct Scrivo {
    b: Blocco,
    /// Chiave e ultimo blocco cifrato.
    cifra: Option<([u8; 32], [u8; 16])>,
    /// Byte compressi che non fanno ancora un blocco AES.
    resto: Vec<u8>,
}

impl Scrivo {
    fn nuovo(pass: Option<&str>, rng: &mut kintsugi::crypto::Rng) -> Esito<Scrivo> {
        let mut s = Scrivo { b: Blocco { pacco: 0, size: 0, lzma: 0, aes: None }, cifra: None, resto: Vec::new() };
        if let Some(p) = pass {
            let (sale, iv): ([u8; 16], [u8; 16]) = (rng.bytes(), rng.bytes());
            s.cifra = Some((chiave(p, &sale, GIRI)?, iv));
            s.b.aes = Some([&[0xC0 | GIRI, 0xFF][..], &sale, &iv].concat());
        }
        Ok(s)
    }

    fn manda(&mut self, mut d: Vec<u8>, fine: bool, out: Uscita) -> Esito<()> {
        self.b.lzma += d.len() as u64;
        if let Some((k, iv)) = &mut self.cifra {
            self.resto.append(&mut d);
            let n = if fine { self.resto.len() } else { self.resto.len() & !15 };
            d = cbc_chiudi(k, iv, &self.resto[..n]);
            self.resto.drain(..n);
            if let Some(u) = d.rchunks(16).next() {
                iv.copy_from_slice(u);
            }
        }
        self.b.pacco += d.len() as u64;
        out(&d)
    }

    /// Al più `PASSO` byte.
    fn dati(&mut self, d: &[u8], out: Uscita) -> Esito<()> {
        let mut p = codec::chiudi(compcol::lzma2::Encoder::with_config(lzma2()), d)?;
        // Senza il byte di fine: il flusso continua col tratto dopo.
        p.pop();
        self.b.size += d.len() as u64;
        self.manda(p, false, out)
    }

    fn chiudi(mut self, out: Uscita) -> Esito<Blocco> {
        self.manda(vec![0], true, out)?;
        Ok(self.b)
    }
}

/// PackInfo e UnpackInfo dei blocchi, a partire da `da` (dopo i 32 byte di testa).
fn scrivi_flussi(h: &mut Vec<u8>, da: u64, b: &[Blocco]) {
    h.push(6);
    num(h, da);
    num(h, b.len() as u64);
    h.push(9);
    b.iter().for_each(|b| num(h, b.pacco));
    h.extend_from_slice(&[0, 7, 11]);
    num(h, b.len() as u64);
    h.push(0);
    for b in b {
        h.push(1 + b.aes.is_some() as u8);
        if let Some(a) = &b.aes {
            h.extend_from_slice(&[0x24, 0x06, 0xF1, 0x07, 0x01, a.len() as u8]);
            h.extend_from_slice(a);
        }
        h.extend_from_slice(&[0x21, 0x21, 1, lzma2().dict_prop_byte()]);
        if b.aes.is_some() {
            // L'ingresso di LZMA2 (1) viene dall'uscita di AES (0).
            h.extend_from_slice(&[1, 0]);
        }
    }
    h.push(12);
    for b in b {
        if b.aes.is_some() {
            num(h, b.lzma);
        }
        num(h, b.size);
    }
    h.push(0);
}

/// Scrive il 7z in coda e rende i 32 byte di testa, da mettere all'inizio.
pub fn crea_su(file: &[File], pass: Option<&str>, seme: &[u8; 32], out: Uscita) -> Esito<[u8; 32]> {
    let mut rng = kintsugi::crypto::Rng::new(seme);
    let vuoto = |i: usize| file[i].cartella || file[i].dati.lungo() == 0;
    // Simili accanto a simili: per estensione, poi per nome. I vuoti in fondo.
    let mut ordine: Vec<usize> = (0..file.len()).collect();
    ordine.sort_by_key(|&i| (vuoto(i), file[i].nome.rsplit_once('.').map_or("", |x| x.1), file[i].nome));
    let pieni: Vec<usize> = ordine.iter().copied().filter(|&i| !vuoto(i)).collect();
    // Dove comincia la coda, contato da dopo i 32 byte di testa.
    let mut lungo = 0u64;
    out(&[0; 32])?;
    let (mut blocchi, mut quanti, mut somme) = (Vec::new(), Vec::new(), Vec::new());
    let mut aperta: Option<(Scrivo, u64)> = None;
    let mut buf = Vec::new();
    for (k, &i) in pieni.iter().enumerate() {
        let (s, n) = match &mut aperta {
            Some(a) => a,
            None => aperta.insert((Scrivo::nuovo(pass, &mut rng)?, 0)),
        };
        let (mut at, size) = (0, file[i].dati.lungo());
        let mut crc = compcol::checksum::Crc32::new();
        while at < size {
            let d = pezzo(file[i].dati, at, (size - at).min((PASSO - buf.len()) as u64) as usize)?;
            at += d.len() as u64;
            crc.update(&d);
            buf.extend(d);
            if buf.len() == PASSO {
                s.dati(&buf, out)?;
                buf.clear();
            }
        }
        somme.push((size, crc.finalize()));
        *n += 1;
        // Una cartella si chiude a fine file, passato il megabyte.
        if s.b.size + buf.len() as u64 >= PASSO as u64 || k + 1 == pieni.len() {
            let (mut s, n) = aperta.take().ok_or(Errore::Rotto)?;
            if !buf.is_empty() {
                s.dati(&buf, out)?;
                buf.clear();
            }
            let b = s.chiudi(out)?;
            lungo += b.pacco;
            blocchi.push(b);
            quanti.push(n);
        }
    }
    let mut h = vec![1];
    if !blocchi.is_empty() {
        h.push(4);
        scrivi_flussi(&mut h, 0, &blocchi);
        h.extend_from_slice(&[8, 13]);
        quanti.iter().for_each(|&q| num(&mut h, q));
        h.push(9);
        let mut k = 0;
        for &q in &quanti {
            somme[k..k + q as usize - 1].iter().for_each(|f| num(&mut h, f.0));
            k += q as usize;
        }
        h.extend_from_slice(&[10, 1]);
        somme.iter().for_each(|f| h.extend_from_slice(&f.1.to_le_bytes()));
        h.extend_from_slice(&[0, 0]);
    }
    h.push(5);
    num(&mut h, file.len() as u64);
    let vuoti: Vec<bool> = ordine.iter().map(|&i| vuoto(i)).collect();
    let campo = |h: &mut Vec<u8>, id: u8, d: Vec<u8>| {
        h.push(id);
        num(h, d.len() as u64);
        h.extend(d);
    };
    if vuoti.contains(&true) {
        let mut d = Vec::new();
        bit(&mut d, &vuoti);
        campo(&mut h, 14, d);
        let veri: Vec<bool> = ordine.iter().zip(&vuoti).filter(|x| *x.1).map(|x| !file[*x.0].cartella).collect();
        let mut d = Vec::new();
        bit(&mut d, &veri);
        campo(&mut h, 15, d);
    }
    let mut d = vec![0];
    for &i in &ordine {
        file[i].nome.encode_utf16().chain([0]).for_each(|c| d.extend_from_slice(&c.to_le_bytes()));
    }
    campo(&mut h, 17, d);
    let mut d = vec![1, 0];
    for &i in &ordine {
        d.extend_from_slice(&((file[i].mtime + 11_644_473_600) * 10_000_000).to_le_bytes());
    }
    campo(&mut h, 20, d);
    h.extend_from_slice(&[0, 0]);

    // Con la password anche l'elenco dei nomi si comprime e si cifra.
    if pass.is_some() {
        let mut s = Scrivo::nuovo(pass, &mut rng)?;
        for d in h.chunks(PASSO) {
            s.dati(d, out)?;
        }
        let b = s.chiudi(out)?;
        let da = lungo;
        lungo += b.pacco;
        h = vec![0x17];
        scrivi_flussi(&mut h, da, &[b]);
        h.push(0);
    }
    let inizio: Vec<u8> = [&lungo.to_le_bytes()[..], &(h.len() as u64).to_le_bytes(), &crc32(&h).to_le_bytes()].concat();
    out(&h)?;
    let mut testa = [0u8; 32];
    testa[..8].copy_from_slice(b"7z\xBC\xAF\x27\x1C\x00\x04");
    testa[8..12].copy_from_slice(&crc32(&inizio).to_le_bytes());
    testa[12..32].copy_from_slice(&inizio);
    Ok(testa)
}
