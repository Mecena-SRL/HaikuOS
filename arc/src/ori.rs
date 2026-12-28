//! **Origami** (`.ori`), il formato compresso di HaikuOS (docs/archivi.md).
//! I file si tagliano in pezzi dove lo dice il contenuto, i pezzi uguali si tengono una volta sola, quelli
//! simili finiscono accanto in blocchi indipendenti; ogni blocco sceglie il suo metodo. In fondo l'indice:
//! per leggere un file si aprono solo i suoi blocchi. Con la password, Argon2id e poi XChaCha20 autenticato
//! da BLAKE3 (le stesse di Kintsugi), indice e nomi compresi.
use crate::{codec, fetta, inizio, leggi, pezzo, pulito, u16le, u32le, u64le, Dati, Errore, Esito, File, Formato, Uscita, Voce, MAX_INDICE, MAX_VOCI};
use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::vec::Vec;
use compcol::Algorithm;
use kintsugi::argon2::Params;
use kintsugi::crypto::{passphrase_key, Keys, Rng};
use kintsugi::blake3;

pub const FIRMA: &[u8] = b"Origami\x1A";
const FINE: &[u8] = b"ORI1";
const CODA: usize = 8 + 4 + 4 + 1 + 24 + 4;

/// Metodo di un blocco.
pub const COPIA: u8 = 0;
pub const MASSIMO: u8 = 1;
pub const SVELTO: u8 = 2;
/// LZMA2 dopo il filtro dei salti (BCJ): per i programmi x86 e ARM64.
pub const X86: u8 = 3;
pub const ARM64: u8 = 4;

#[derive(Clone, Copy)]
pub struct Opzioni {
    /// Misura dei blocchi: più grandi comprimono di più, più piccoli si leggono prima.
    pub blocco: usize,
    /// Zstd al posto di LZMA2: meno spazio guadagnato, molto più veloce.
    pub svelto: bool,
    pub argon: Params,
}

impl Default for Opzioni {
    fn default() -> Self {
        Opzioni { blocco: 4 << 20, svelto: false, argon: Params::DEFAULT }
    }
}

/// Vale la pena comprimere? Un assaggio veloce: se non scende, sono byte già compressi (foto, video).
pub fn comprimibile(d: &[u8]) -> bool {
    let n = d.len().min(1 << 16);
    let mezzo = &d[(d.len() - n) / 2..][..n];
    n < 64 || codec::chiudi(compcol::zstd::Zstd::encoder(), mezzo).is_ok_and(|z| z.len() * 32 < n * 31)
}

/// Che filtro vuole un programma: il codice macchina lo dice la sua intestazione (ELF, PE).
fn macchina(d: &[u8]) -> u8 {
    let m = if d.starts_with(b"\x7FELF") {
        u16le(d, 18)
    } else if d.starts_with(b"MZ") {
        u32le(d, 0x3C).and_then(|p| u16le(d, p as usize + 4))
    } else {
        return MASSIMO;
    };
    match m {
        Ok(3 | 62 | 0x14C | 0x8664) => X86,
        Ok(183 | 0xAA64) => ARM64,
        _ => MASSIMO,
    }
}

/// Il filtro e il suo contrario: la misura non cambia.
fn filtro(metodo: u8, d: &[u8], avanti: bool) -> Esito<Vec<u8>> {
    use compcol::bcj::{BcjArm64, BcjX86, Config};
    let c = Config { start_offset: 0 };
    Ok(match (metodo, avanti) {
        (X86, true) => codec::chiudi(BcjX86::encoder_with(c), d)?,
        (X86, false) => codec::apri(BcjX86::decoder_with(c), d, d.len())?,
        (_, true) => codec::chiudi(BcjArm64::encoder_with(c), d)?,
        (_, false) => codec::apri(BcjArm64::decoder_with(c), d, d.len())?,
    })
}

/// Il motore di un blocco (lo stesso che può usare Kintsugi): metodo scelto e byte.
/// `tipo` è `MASSIMO`, o `X86`/`ARM64` se `d` è un programma.
pub fn comprimi(d: &[u8], svelto: bool, tipo: u8) -> Esito<(u8, Vec<u8>)> {
    let (m, z) = if svelto {
        (SVELTO, codec::chiudi(compcol::zstd::Zstd::encoder(), d)?)
    } else {
        let cfg = compcol::lzma2::EncoderConfig::with_level(9).with_dict_size(d.len().clamp(1 << 16, 1 << 24) as u32);
        let filtrato = if tipo == MASSIMO { None } else { Some(filtro(tipo, d, true)?) };
        (tipo, codec::chiudi(compcol::lzma2::Encoder::with_config(cfg), filtrato.as_deref().unwrap_or(d))?)
    };
    Ok(if z.len() < d.len() { (m, z) } else { (COPIA, d.to_vec()) })
}

pub fn decomprimi(metodo: u8, z: &[u8], size: usize) -> Esito<Vec<u8>> {
    let o = match metodo {
        COPIA => z.to_vec(),
        MASSIMO => codec::apri(compcol::lzma2::Decoder::new(compcol::lzma2::DecoderConfig::with_dict_size(size.clamp(1 << 16, 1 << 24))), z, size)?,
        X86 | ARM64 => filtro(metodo, &decomprimi(MASSIMO, z, size)?, false)?,
        SVELTO => codec::apri(compcol::zstd::Zstd::decoder(), z, size)?,
        _ => return Err(Errore::NonSupportato),
    };
    if o.len() == size { Ok(o) } else { Err(Errore::Rotto) }
}

/// Dove finisce il prossimo pezzo: il taglio dipende dal contenuto, così un inserimento non sposta tutto.
fn taglio(d: &[u8]) -> usize {
    const MIN: usize = 16 << 10;
    const MAX: usize = 256 << 10;
    let mut h = 0u64;
    for (i, &c) in d.iter().enumerate().take(MAX).skip(MIN) {
        // Gear: la tabella è una moltiplicazione.
        h = (h << 1).wrapping_add((c as u64 + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15));
        if h >> 48 == 0 {
            return i + 1;
        }
    }
    d.len().min(MAX)
}

fn num(o: &mut Vec<u8>, mut v: u64) {
    while v >= 128 {
        o.push(v as u8 | 128);
        v >>= 7;
    }
    o.push(v as u8);
}
struct R<'a>(&'a [u8]);
impl<'a> R<'a> {
    fn n(&mut self) -> Esito<u64> {
        let mut v = 0;
        for i in 0..10 {
            let c = self.byte()?;
            v |= ((c & 127) as u64) << (7 * i);
            if c < 128 {
                return Ok(v);
            }
        }
        Err(Errore::Rotto)
    }
    fn byte(&mut self) -> Esito<u8> {
        Ok(self.b(1)?[0])
    }
    fn b(&mut self, n: usize) -> Esito<&'a [u8]> {
        if n > self.0.len() {
            return Err(Errore::Rotto);
        }
        let (a, r) = self.0.split_at(n);
        self.0 = r;
        Ok(a)
    }
}

/// Il sigillo di un blocco: senza password la sua impronta, con la password il SIV (che lo autentica).
/// Il contesto lega il blocco al suo posto, al metodo e alla misura.
fn sigillo(k: Option<&Keys>, ctx: [u64; 3], byte: &mut [u8]) -> [u8; 24] {
    let ctx: Vec<u8> = ctx.iter().flat_map(|x| x.to_le_bytes()).collect();
    match k {
        Some(k) => {
            let s = k.siv(&ctx, byte);
            k.xor(&s, byte);
            s
        }
        None => blake3::hash(byte)[..24].try_into().unwrap_or_default(),
    }
}
fn verifica(k: Option<&Keys>, ctx: [u64; 3], s: &[u8], byte: &mut [u8]) -> Esito<()> {
    let ctx: Vec<u8> = ctx.iter().flat_map(|x| x.to_le_bytes()).collect();
    match k {
        Some(k) => {
            let s: [u8; 24] = s.try_into().map_err(|_| Errore::Rotto)?;
            k.xor(&s, byte);
            if k.siv(&ctx, byte) == s { Ok(()) } else { Err(Errore::Rotto) }
        }
        None if blake3::hash(byte)[..24] == *s => Ok(()),
        None => Err(Errore::Rotto),
    }
}

struct Blocco {
    da: u64,
    csize: usize,
    usize: usize,
    metodo: u8,
    sigillo: [u8; 24],
}

pub fn crea(file: &[File], pass: Option<&str>, seme: &[u8; 32], o: Opzioni) -> Esito<Vec<u8>> {
    let mut a = Vec::new();
    crea_su(file, pass, seme, o, &mut |d| {
        a.extend_from_slice(d);
        Ok(())
    })?;
    Ok(a)
}

/// Scrive in coda, leggendo i file a pezzi: in memoria stanno solo i blocchi in costruzione.
pub fn crea_su(file: &[File], pass: Option<&str>, seme: &[u8; 32], o: Opzioni, su: Uscita) -> Esito<()> {
    let mut out = Vec::from(FIRMA);
    let keys = pass.map(|p| {
        let sale: [u8; 16] = Rng::new(seme).bytes();
        out.push(1);
        out.extend_from_slice(&sale);
        out.extend_from_slice(&o.argon.m.to_le_bytes());
        out.extend_from_slice(&o.argon.t.to_le_bytes());
        Keys::from_master(&passphrase_key(p.as_bytes(), &sale, o.argon))
    });
    if keys.is_none() {
        out.push(0);
    }
    // Simili accanto a simili (i «dizionari»): per estensione, poi per nome.
    let mut ordine: Vec<usize> = (0..file.len()).collect();
    ordine.sort_by_key(|&i| (file[i].nome.rsplit_once('.').map_or("", |x| x.1), file[i].nome));
    let mut visti: BTreeMap<[u8; 32], usize> = BTreeMap::new();
    let (mut pezzi, mut blocchi) = (Vec::<(usize, usize, usize)>::new(), Vec::<Blocco>::new());
    let mut liste: Vec<Vec<usize>> = file.iter().map(|_| Vec::new()).collect();
    // Blocchi in costruzione: dati, byte già compressi, programmi x86, programmi ARM64.
    const CLASSI: [u8; 4] = [MASSIMO, COPIA, X86, ARM64];
    let mut buf: [Vec<u8>; 4] = Default::default();
    let mut in_buf: [Vec<usize>; 4] = Default::default();
    su(&out)?;
    let mut scritti = out.len() as u64;
    let chiudi = |buf: &mut Vec<u8>, dentro: &mut Vec<usize>, tipo: u8, pezzi: &mut Vec<(usize, usize, usize)>, blocchi: &mut Vec<Blocco>, scritti: &mut u64, su: &mut dyn FnMut(&[u8]) -> Esito<()>| -> Esito<()> {
        if buf.is_empty() {
            return Ok(());
        }
        let usize = buf.len();
        let (metodo, mut z) = if tipo == COPIA { (COPIA, core::mem::take(buf)) } else { comprimi(buf, o.svelto, tipo)? };
        let s = sigillo(keys.as_ref(), [blocchi.len() as u64, metodo as u64, usize as u64], &mut z);
        blocchi.push(Blocco { da: *scritti, csize: z.len(), usize, metodo, sigillo: s });
        su(&z)?;
        *scritti += z.len() as u64;
        dentro.drain(..).for_each(|p| pezzi[p].0 = blocchi.len() - 1);
        buf.clear();
        Ok(())
    };
    for &i in &ordine {
        let f = file[i].dati;
        let size = f.lungo();
        let n = size.min(1 << 16);
        let c = match macchina(&pezzo(f, 0, n as usize)?) {
            _ if !comprimibile(&pezzo(f, (size - n) / 2, n as usize)?) => 1,
            X86 => 2,
            ARM64 => 3,
            _ => 0,
        };
        // Il taglio guarda al più 256 KB: davanti se ne tengono sempre tanti.
        let (mut d, mut at) = (Vec::new(), 0u64);
        loop {
            if d.len() < 256 << 10 && at < size {
                let p = pezzo(f, at, (size - at).min(1 << 20) as usize)?;
                at += p.len() as u64;
                d.extend_from_slice(&p);
            }
            if d.is_empty() {
                break;
            }
            let lungo = taglio(&d);
            let p = &d[..lungo];
            let h = blake3::hash(p);
            let id = match visti.get(&h) {
                Some(&id) => id,
                None => {
                    if buf[c].len() + p.len() > o.blocco {
                        chiudi(&mut buf[c], &mut in_buf[c], CLASSI[c], &mut pezzi, &mut blocchi, &mut scritti, su)?;
                    }
                    let id = pezzi.len();
                    pezzi.push((0, buf[c].len(), p.len()));
                    in_buf[c].push(id);
                    buf[c].extend_from_slice(p);
                    visti.insert(h, id);
                    id
                }
            };
            liste[i].push(id);
            d.drain(..lungo);
        }
    }
    for c in 0..4 {
        chiudi(&mut buf[c], &mut in_buf[c], CLASSI[c], &mut pezzi, &mut blocchi, &mut scritti, su)?;
    }
    let mut ix = Vec::new();
    num(&mut ix, blocchi.len() as u64);
    for b in &blocchi {
        [b.da, b.csize as u64, b.usize as u64].iter().for_each(|&v| num(&mut ix, v));
        ix.push(b.metodo);
        ix.extend_from_slice(&b.sigillo);
    }
    num(&mut ix, pezzi.len() as u64);
    pezzi.iter().for_each(|p| [p.0, p.1, p.2].iter().for_each(|&v| num(&mut ix, v as u64)));
    num(&mut ix, file.len() as u64);
    for (f, l) in file.iter().zip(&liste) {
        num(&mut ix, f.nome.len() as u64);
        ix.extend_from_slice(f.nome.as_bytes());
        ix.push(f.cartella as u8);
        num(&mut ix, f.mtime);
        num(&mut ix, l.len() as u64);
        l.iter().for_each(|&p| num(&mut ix, p as u64));
    }
    let lungo = ix.len();
    if lungo > MAX_INDICE || file.len() > MAX_VOCI {
        return Err(Errore::Troppo);
    }
    let (metodo, mut z) = comprimi(&ix, false, MASSIMO)?;
    let s = sigillo(keys.as_ref(), [u64::MAX, metodo as u64, lungo as u64], &mut z);
    su(&z)?;
    let mut out = scritti.to_le_bytes().to_vec();
    out.extend_from_slice(&(z.len() as u32).to_le_bytes());
    out.extend_from_slice(&(lungo as u32).to_le_bytes());
    out.push(metodo);
    out.extend_from_slice(&s);
    out.extend_from_slice(FINE);
    su(&out)
}

pub struct Origami {
    b: Dati,
    keys: Option<Keys>,
    blocchi: Vec<Blocco>,
    pezzi: Vec<(usize, usize, usize)>,
    voci: Vec<Voce>,
    liste: Vec<Vec<usize>>,
    cache: Option<(usize, Vec<u8>)>,
}

impl Origami {
    pub fn apri(b: Dati, pass: Option<&str>) -> Esito<Origami> {
        let coda = b.lungo().checked_sub(CODA as u64).filter(|&c| c > FIRMA.len() as u64).ok_or(Errore::Rotto)?;
        let t = leggi(&b, coda, CODA as u64)?;
        if t[CODA - 4..] != *FINE {
            return Err(Errore::Rotto);
        }
        let h = inizio(&b, 64)?;
        let keys = match *h.get(FIRMA.len()).ok_or(Errore::Rotto)? {
            0 => None,
            1 => {
                let at = FIRMA.len() + 1;
                let sale: [u8; 16] = fetta(&h, at as u64, 16)?.try_into().map_err(|_| Errore::Rotto)?;
                let (m, t) = (u32le(&h, at + 16)? as u32, u32le(&h, at + 20)? as u32);
                // Un archivio ostile non sceglie quanta memoria e quanto tempo prendersi.
                if m > 256 * 1024 || t == 0 || t > 16 {
                    return Err(Errore::Troppo);
                }
                let pass = pass.ok_or(Errore::Password)?;
                Some(Keys::from_master(&passphrase_key(pass.as_bytes(), &sale, Params { m, t, p: 1 })))
            }
            _ => return Err(Errore::NonSupportato),
        };
        let lungo = u32le(&t, 12)? as usize;
        if lungo > MAX_INDICE {
            return Err(Errore::Troppo);
        }
        let metodo = t[16];
        let zn = u32le(&t, 8)?;
        if zn > MAX_INDICE as u64 {
            return Err(Errore::Troppo);
        }
        let mut z = leggi(&b, u64le(&t, 0)?, zn)?;
        verifica(keys.as_ref(), [u64::MAX, metodo as u64, lungo as u64], &t[17..41], &mut z)
            .map_err(|e| if keys.is_some() { Errore::Password } else { e })?;
        let ix = decomprimi(metodo, &z, lungo)?;
        let mut r = R(&ix);
        let conta = |r: &mut R| -> Esito<usize> { Ok(r.n()?.try_into().ok().filter(|&n| n <= r.0.len()).ok_or(Errore::Rotto)?) };
        let mut blocchi = Vec::new();
        for _ in 0..conta(&mut r)? {
            let (da, csize, usize) = (r.n()?, r.n()? as usize, r.n()? as usize);
            let metodo = r.byte()?;
            let sigillo = r.b(24)?.try_into().map_err(|_| Errore::Rotto)?;
            blocchi.push(Blocco { da, csize, usize, metodo, sigillo });
        }
        let mut pezzi = Vec::new();
        for _ in 0..conta(&mut r)? {
            let p = (r.n()? as usize, r.n()? as usize, r.n()? as usize);
            if blocchi.get(p.0).is_none_or(|b| p.1.checked_add(p.2).is_none_or(|f| f > b.usize)) {
                return Err(Errore::Rotto);
            }
            pezzi.push(p);
        }
        let (mut voci, mut liste) = (Vec::new(), Vec::new());
        for _ in 0..conta(&mut r)?.min(MAX_VOCI) {
            let n = conta(&mut r)?;
            let nome = String::from_utf8_lossy(r.b(n)?).into_owned();
            let cartella = r.byte()? != 0;
            let mtime = r.n()?;
            let mut l = Vec::new();
            let mut size = 0u64;
            for _ in 0..conta(&mut r)? {
                let p = r.n()? as usize;
                size += pezzi.get(p).ok_or(Errore::Rotto)?.2 as u64;
                l.push(p);
            }
            if let Some(nome) = pulito(&nome) {
                voci.push(Voce { nome, cartella, size, mtime, cifrata: keys.is_some() });
                liste.push(l);
            }
        }
        Ok(Origami { b, keys, blocchi, pezzi, voci, liste, cache: None })
    }
}

impl Formato for Origami {
    fn voci(&self) -> &[Voce] {
        &self.voci
    }
    fn estrai(&mut self, i: usize, max: usize) -> Esito<Vec<u8>> {
        let mut o = Vec::new();
        o.try_reserve_exact((self.voci[i].size as usize).min(max)).map_err(|_| Errore::Troppo)?;
        self.estrai_su(i, max, &mut |d| {
            o.extend_from_slice(d);
            Ok(())
        })?;
        Ok(o)
    }
    fn estrai_su(&mut self, i: usize, _: usize, out: Uscita) -> Esito<()> {
        for &p in &self.liste[i] {
            let (n, da, len) = self.pezzi[p];
            if self.cache.as_ref().is_none_or(|c| c.0 != n) {
                let b = &self.blocchi[n];
                if b.usize > 1 << 25 {
                    return Err(Errore::Troppo);
                }
                self.cache = None;
                let mut z = leggi(&self.b, b.da, b.csize as u64)?;
                verifica(self.keys.as_ref(), [n as u64, b.metodo as u64, b.usize as u64], &b.sigillo, &mut z)?;
                self.cache = Some((n, decomprimi(b.metodo, &z, b.usize)?));
            }
            out(fetta(&self.cache.as_ref().ok_or(Errore::Rotto)?.1, da as u64, len as u64)?)?;
        }
        Ok(())
    }
}
