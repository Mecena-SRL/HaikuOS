//! 7z (documento `7zFormat.txt` dell'SDK LZMA, di pubblico dominio): cartelle di coder (copy, LZMA, LZMA2,
//! Deflate, BZip2, PPMd, Zstd, Delta, BCJ, BCJ2, AES-256), intestazione anche compressa e cifrata.
//! Si scrive LZMA2 a blocchi solidi e, con la password, AES-256 su dati e nomi.
use crate::cripto::{cbc_apri, cbc_chiudi};
use crate::{crc32, codec, fetta, leggi, pulito, u32le, u64le, Dati, Errore, Esito, Intero, Formato, Voce, MAX_INDICE, MAX_VOCI};
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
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

/// L'uscita del coder `k` della cartella `c`.
fn sciogli(b: &Dati, f: &Flussi, c: &Cartella, k: usize, pass: Option<&str>, max: usize, giro: usize) -> Esito<Vec<u8>> {
    if giro > 8 {
        return Err(Errore::Rotto);
    }
    let co = c.coder.get(k).ok_or(Errore::Rotto)?;
    let primo_ingresso: usize = c.coder[..k].iter().map(|c| c.ingressi).sum();
    let mut ing = Vec::new();
    for i in primo_ingresso..primo_ingresso + co.ingressi {
        ing.push(match c.legami.iter().find(|l| l.0 == i) {
            Some(l) => sciogli(b, f, c, l.1, pass, max, giro + 1)?,
            None => {
                let p = c.flussi.iter().position(|&x| x == i).ok_or(Errore::Rotto)?;
                let &(da, n) = f.pacchi.get(c.primo + p).ok_or(Errore::Rotto)?;
                leggi(b, da, n)?
            }
        });
    }
    let size = c.misure[k];
    if size > max as u64 {
        return Err(Errore::Troppo);
    }
    let n = size as usize;
    let d = ing.first().ok_or(Errore::Rotto)?;
    use compcol::bcj::*;
    let start_offset = if co.props.len() >= 4 { u32le(&co.props, 0)? as u32 } else { 0 };
    macro_rules! filtro {
        ($t:ty) => {
            codec::apri(<$t>::decoder_with(Config { start_offset }), d, n)?
        };
    }
    let mut o = match co.id {
        0 => d.clone(),
        3 => codec::apri(compcol::delta::Delta::decoder_with(compcol::delta::DecoderConfig { dist: co.props.first().map_or(1, |&x| x as usize + 1) }), d, n)?,
        0x21 => {
            let p = *co.props.first().ok_or(Errore::Rotto)?;
            codec::apri(compcol::lzma2::Decoder::new(compcol::lzma2::DecoderConfig::with_dict_prop(p)), d, n)?
        }
        0x030101 => codec::lzma(&co.props, d, size, max)?,
        0x040108 => codec::deflate(d, n)?,
        0x040109 => codec::apri(compcol::deflate64::Deflate64::decoder(), d, n)?,
        0x040202 => codec::apri(compcol::bzip2::Bzip2::decoder(), d, n)?,
        0x04F71101 => codec::apri(compcol::zstd::Zstd::decoder(), d, n)?,
        0x030401 => codec::apri(compcol::ppmd::SevenZDecoder::new(&co.props, size).map_err(|_| Errore::NonSupportato)?, d, n)?,
        0x03030103 => filtro!(BcjX86),
        0x03030501 => filtro!(BcjArm),
        0x03030701 => filtro!(BcjArmThumb),
        0x0A => filtro!(BcjArm64),
        0x03030205 => filtro!(BcjPpc),
        0x03030805 => filtro!(BcjSparc),
        0x0303011B if ing.len() == 4 => compcol::bcj2::decode(&ing[0], &ing[1], &ing[2], &ing[3], n).map_err(|_| Errore::Rotto)?,
        0x06F10701 => {
            let x = &co.props;
            let pass = pass.ok_or(Errore::Password)?;
            let (a, b1) = (*x.first().ok_or(Errore::Rotto)?, x.get(1).copied().unwrap_or(0));
            let sale = (a >> 7 & 1) as usize + (b1 >> 4) as usize;
            let iv = (a >> 6 & 1) as usize + (b1 & 15) as usize;
            let k = chiave(pass, fetta(x, 2, sale as u64)?, a & 63)?;
            let mut o = cbc_apri(&k, fetta(x, 2 + sale as u64, iv as u64)?, d);
            o.truncate(n);
            o
        }
        _ => return Err(Errore::NonSupportato),
    };
    if o.len() < n {
        return Err(Errore::Rotto);
    }
    o.truncate(n);
    Ok(o)
}

fn cifrata(c: &Cartella) -> bool {
    c.coder.iter().any(|x| x.id == 0x06F10701)
}

fn cartella(b: &Dati, f: &Flussi, i: usize, pass: Option<&str>, max: usize) -> Esito<Vec<u8>> {
    let c = f.cartelle.get(i).ok_or(Errore::Rotto)?;
    let chiusa = cifrata(c);
    // Con la password sbagliata il decompressore vede rumore: si dice «password».
    let o = sciogli(b, f, c, c.finale(), pass, max, 0).map_err(|e| if chiusa && e == Errore::Rotto { Errore::Password } else { e })?;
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
    cache: Option<(usize, Vec<u8>)>,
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
    fn estrai(&mut self, i: usize, max: usize) -> Esito<Vec<u8>> {
        let Some(p) = self.parte[i] else { return Ok(Vec::new()) };
        let (c, da, n, somma) = self.f.parti[p];
        if self.cache.as_ref().is_none_or(|x| x.0 != c) {
            self.cache = None;
            // Un blocco solido può essere ben più grande del file chiesto.
            let o = cartella(&self.b, &self.f, c, self.pass.as_deref(), max.saturating_mul(4))?;
            self.cache = Some((c, o));
        }
        let o = fetta(&self.cache.as_ref().ok_or(Errore::Rotto)?.1, da, n)?.to_vec();
        match somma {
            Some(x) if x != crc32(&o) => Err(if self.voci[i].cifrata { Errore::Password } else { Errore::Rotto }),
            _ => Ok(o),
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

/// Un blocco solido: i byte compressi e quanto misurano i passaggi.
struct Blocco {
    pacco: Vec<u8>,
    size: u64,
    lzma: u64,
    prop: u8,
    aes: Option<Vec<u8>>,
}

const GIRI: u8 = 19;

fn blocco(dati: &[u8], pass: Option<&str>, rng: &mut kintsugi::crypto::Rng) -> Esito<Blocco> {
    let dict = (dati.len() as u32).clamp(1 << 16, 1 << 24);
    let cfg = compcol::lzma2::EncoderConfig::with_level(9).with_dict_size(dict);
    let mut pacco = codec::chiudi(compcol::lzma2::Encoder::with_config(cfg), dati)?;
    let (lzma, mut aes) = (pacco.len() as u64, None);
    if let Some(p) = pass {
        let (sale, iv): ([u8; 16], [u8; 16]) = (rng.bytes(), rng.bytes());
        pacco = cbc_chiudi(&chiave(p, &sale, GIRI)?, &iv, &pacco);
        aes = Some([&[0xC0 | GIRI, 0xFF][..], &sale, &iv].concat());
    }
    Ok(Blocco { pacco, size: dati.len() as u64, lzma, prop: cfg.dict_prop_byte(), aes })
}

/// PackInfo e UnpackInfo dei blocchi, a partire da `da` (dopo i 32 byte di testa).
fn scrivi_flussi(h: &mut Vec<u8>, da: u64, b: &[Blocco]) {
    h.push(6);
    num(h, da);
    num(h, b.len() as u64);
    h.push(9);
    b.iter().for_each(|b| num(h, b.pacco.len() as u64));
    h.extend_from_slice(&[0, 7, 11]);
    num(h, b.len() as u64);
    h.push(0);
    for b in b {
        h.push(1 + b.aes.is_some() as u8);
        if let Some(a) = &b.aes {
            h.extend_from_slice(&[0x24, 0x06, 0xF1, 0x07, 0x01, a.len() as u8]);
            h.extend_from_slice(a);
        }
        h.extend_from_slice(&[0x21, 0x21, 1, b.prop]);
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

pub fn crea(file: &[Intero], pass: Option<&str>, seme: &[u8; 32]) -> Esito<Vec<u8>> {
    let mut rng = kintsugi::crypto::Rng::new(seme);
    // Simili accanto a simili: per estensione, poi per nome. I vuoti in fondo.
    let mut ordine: Vec<usize> = (0..file.len()).collect();
    ordine.sort_by_key(|&i| {
        let f = &file[i];
        (f.cartella || f.dati.is_empty(), f.nome.rsplit_once('.').map_or("", |x| x.1), f.nome)
    });
    let pieni: Vec<&Intero> = ordine.iter().map(|&i| &file[i]).filter(|f| !f.cartella && !f.dati.is_empty()).collect();
    let mut blocchi = Vec::new();
    let mut quanti = Vec::new();
    let (mut buf, mut n) = (Vec::new(), 0u64);
    for (i, f) in pieni.iter().enumerate() {
        buf.extend_from_slice(&f.dati);
        n += 1;
        // Blocchi da 1 MB: il compressore ne vuole circa venti volte tanto di memoria (docs/archivi.md).
        if buf.len() >= 1 << 20 || i + 1 == pieni.len() {
            blocchi.push(blocco(&buf, pass, &mut rng)?);
            quanti.push(n);
            buf.clear();
            n = 0;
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
            pieni[k..k + q as usize - 1].iter().for_each(|f| num(&mut h, f.dati.len() as u64));
            k += q as usize;
        }
        h.extend_from_slice(&[10, 1]);
        pieni.iter().for_each(|f| h.extend_from_slice(&crc32(&f.dati).to_le_bytes()));
        h.extend_from_slice(&[0, 0]);
    }
    h.push(5);
    num(&mut h, file.len() as u64);
    let vuoti: Vec<bool> = ordine.iter().map(|&i| file[i].cartella || file[i].dati.is_empty()).collect();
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

    let mut out = vec![0u8; 32];
    for b in &blocchi {
        out.extend_from_slice(&b.pacco);
    }
    // Con la password anche l'elenco dei nomi si comprime e si cifra.
    if pass.is_some() {
        let b = blocco(&h, pass, &mut rng)?;
        let da = out.len() as u64 - 32;
        out.extend_from_slice(&b.pacco);
        h = vec![0x17];
        scrivi_flussi(&mut h, da, &[b]);
        h.push(0);
    }
    let da = out.len() as u64 - 32;
    let lungo = h.len() as u64;
    let crc = crc32(&h);
    out.append(&mut h);
    let inizio: Vec<u8> = [&da.to_le_bytes()[..], &lungo.to_le_bytes(), &crc.to_le_bytes()].concat();
    out[..8].copy_from_slice(b"7z\xBC\xAF\x27\x1C\x00\x04");
    out[8..12].copy_from_slice(&crc32(&inizio).to_le_bytes());
    out[12..32].copy_from_slice(&inizio);
    Ok(out)
}

