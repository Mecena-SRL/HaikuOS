//! tar (ustar, GNU, pax) e i file compressi con un flusso solo (gz, bz2, xz, zst, lzma).
use crate::flusso::{Cosa, Cursore, Dec, Scorre, Tratto};
use crate::{codec, dentro, inizio, leggi, pulito, Archivio, Crea, Dati, Errore, Esito, Formato, Intero, Tipo, Uscita, Voce, MAX_VOCI};
use alloc::boxed::Box;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use compcol::limit::LimitedDecoder;
use compcol::Algorithm;

/// Che flusso è, dai primi byte; `.lzma` non ha firma e si riconosce dal nome.
pub fn flusso(b: &[u8], nome: &str) -> Option<&'static str> {
    Some(if b.starts_with(&[0x1F, 0x8B]) {
        "gz"
    } else if b.starts_with(b"BZh") {
        "bz2"
    } else if b.starts_with(b"\xFD7zXZ\0") {
        "xz"
    } else if b.starts_with(&[0x28, 0xB5, 0x2F, 0xFD]) {
        "zst"
    } else if nome.ends_with(".lzma") || nome.ends_with(".tlz") {
        "lzma"
    } else {
        return None;
    })
}

/// Il flusso `tipo` dell'archivio, decompresso un pezzo per volta (al più 64 GB: oltre è una bomba).
fn sciolto(b: Dati, tipo: &'static str) -> Cosa {
    let tratto = Tratto(b.clone(), 0, b.lungo());
    macro_rules! con {
        ($d:expr) => {
            Box::new(Dec::nuovo(tratto, LimitedDecoder::new($d, 1 << 36), Vec::new()))
        };
    }
    match tipo {
        "gz" => con!(compcol::gzip::Gzip::decoder()),
        "bz2" => con!(compcol::bzip2::Bzip2::decoder()),
        "xz" => con!(compcol::xz::Xz::decoder()),
        "zst" => con!(compcol::zstd::Zstd::decoder()),
        _ => con!(compcol::lzma::Decoder::new()),
    }
}

/// Numero ottale, o binario (GNU) se il primo byte ha il bit alto.
fn numero(b: &[u8]) -> u64 {
    if b[0] & 0x80 != 0 {
        return b[1..].iter().fold((b[0] & 0x7F) as u64, |a, &c| a.saturating_mul(256) | c as u64);
    }
    b.iter().skip_while(|&&c| c == b' ').take_while(|c| (b'0'..=b'7').contains(c)).fold(0u64, |a, &c| a.saturating_mul(8) | (c - b'0') as u64)
}
fn stringa(b: &[u8]) -> String {
    String::from_utf8_lossy(b.split(|&c| c == 0).next().unwrap_or(b)).into_owned()
}

struct Tar {
    b: Dati,
    voci: Vec<Voce>,
    da: Vec<u64>,
}

impl Formato for Tar {
    fn voci(&self) -> &[Voce] {
        &self.voci
    }
    fn estrai_su(&mut self, i: usize, out: Uscita) -> Esito<()> {
        let (mut at, size) = (0, self.voci[i].size);
        while at < size {
            let d = leggi(&self.b, self.da[i] + at, (size - at).min(1 << 20))?;
            at += d.len() as u64;
            out(&d)?;
        }
        Ok(())
    }
}

fn indice(b: Dati) -> Esito<Tar> {
    let (mut voci, mut da, mut at) = (Vec::new(), Vec::new(), 0u64);
    let (mut lungo, mut pax_size) = (None::<String>, None::<u64>);
    while dentro(&b, at, 512).is_ok() {
        let h = match leggi(&b, at, 512) {
            Ok(h) => h,
            // Di un flusso compresso non si sa la fine: ci si ferma dove finisce.
            Err(_) if b.lungo() == u64::MAX && !voci.is_empty() => break,
            Err(e) => return Err(e),
        };
        if h[0] == 0 || voci.len() >= MAX_VOCI {
            break;
        }
        let somma: u64 = h.iter().enumerate().map(|(i, &c)| if (148..156).contains(&i) { 32 } else { c as u64 }).sum();
        if somma != numero(&h[148..156]) {
            return Err(Errore::Rotto);
        }
        let n = pax_size.take().unwrap_or_else(|| numero(&h[124..136]));
        let primo = at + 512;
        dentro(&b, primo, n)?;
        at = (primo + n).next_multiple_of(512);
        // Solo i nomi lunghi si leggono; i file restano dove sono.
        let d = if matches!(h[156], b'L' | b'x') && n <= 1 << 16 { leggi(&b, primo, n)? } else { Vec::new() };
        let d = &d[..];
        match h[156] {
            b'L' => lungo = Some(stringa(d)),
            b'x' => {
                // Record «lunghezza chiave=valore\n».
                let mut r = d;
                while let Some(sp) = r.iter().position(|&c| c == b' ') {
                    let k = core::str::from_utf8(&r[..sp]).ok().and_then(|s| s.parse::<usize>().ok()).filter(|&k| k > sp + 1 && k <= r.len()).ok_or(Errore::Rotto)?;
                    let v = String::from_utf8_lossy(&r[sp + 1..k - 1]);
                    if let Some(p) = v.strip_prefix("path=") {
                        lungo = Some(p.into());
                    } else if let Some(s) = v.strip_prefix("size=") {
                        pax_size = s.parse().ok();
                    }
                    r = &r[k..];
                }
            }
            // File (anche '7', contiguo) e cartelle; collegamenti e dispositivi si saltano.
            t @ (0 | b'0' | b'5' | b'7') => {
                let nome = lungo.take().unwrap_or_else(|| {
                    let pre = if &h[257..263] == b"ustar\0" { stringa(&h[345..500]) } else { String::new() };
                    if pre.is_empty() { stringa(&h[..100]) } else { format!("{pre}/{}", stringa(&h[..100])) }
                });
                if let Some(nome) = pulito(&nome) {
                    let cartella = t == b'5';
                    voci.push(Voce { nome, cartella, size: if cartella { 0 } else { n }, mtime: numero(&h[136..148]), cifrata: false });
                    da.push(primo);
                }
            }
            b'g' => {}
            _ => lungo = None,
        }
    }
    Ok(Tar { b, voci, da })
}

pub fn apri(b: Dati, nome: &str) -> Esito<Archivio> {
    let h = inizio(&b, 512)?;
    // Un flusso compresso si scorre: non si può saltarci dentro, si legge in avanti.
    let tipo = flusso(&h, nome).filter(|_| h.get(257..262) != Some(b"ustar"));
    let Some(tipo) = tipo else {
        if h.get(257..262) == Some(b"ustar") {
            return Ok(Archivio { f: Box::new(indice(b)?), tipo: Tipo::Tar });
        }
        return Err(Errore::NonSupportato);
    };
    let apri = move || sciolto(b.clone(), tipo);
    let mut testa = Vec::new();
    let mut c = Cursore::nuovo(apri());
    let tar = c.dai(257, 5, &mut |d| {
        testa.extend_from_slice(d);
        Ok(())
    });
    let tar = tar.is_ok() && testa == b"ustar";
    let lungo = if tar { u64::MAX } else { Cursore::nuovo(apri()).conta()? };
    let flusso = Scorre { cursore: core::cell::RefCell::new(Cursore::nuovo(apri())), apri: Box::new(apri), lungo };
    let flusso: Dati = alloc::rc::Rc::new(flusso);
    if tar {
        return Ok(Archivio { f: Box::new(indice(flusso)?), tipo: Tipo::Tar });
    }
    // Un file solo: il nome è quello dell'archivio senza l'ultima estensione.
    let base = nome.rsplit('/').next().unwrap_or(nome);
    let base = base.rsplit_once('.').filter(|x| !x.0.is_empty()).map_or("file", |x| x.0);
    let voce = Voce { nome: pulito(base).unwrap_or_else(|| "file".into()), size: lungo, ..Voce::default() };
    let t = Tar { voci: alloc::vec![voce], da: alloc::vec![0], b: flusso };
    Ok(Archivio { f: Box::new(t), tipo: Tipo::Uno })
}

fn ottale(h: &mut [u8], v: u64) {
    let s = format!("{v:0w$o}", w = h.len() - 1);
    let s = s.as_bytes();
    let n = s.len().min(h.len());
    h[..n].copy_from_slice(&s[..n]);
}

fn voce(out: &mut Vec<u8>, nome: &[u8], tipo: u8, dati: &[u8], mtime: u64) {
    let mut h = [0u8; 512];
    h[..nome.len().min(100)].copy_from_slice(&nome[..nome.len().min(100)]);
    ottale(&mut h[100..108], if tipo == b'5' { 0o755 } else { 0o644 });
    ottale(&mut h[108..116], 0);
    ottale(&mut h[116..124], 0);
    ottale(&mut h[124..136], dati.len() as u64);
    ottale(&mut h[136..148], mtime);
    h[148..156].fill(b' ');
    h[156] = tipo;
    h[257..265].copy_from_slice(b"ustar\x0000");
    let somma: u64 = h.iter().map(|&c| c as u64).sum();
    ottale(&mut h[148..155], somma);
    out.extend_from_slice(&h);
    out.extend_from_slice(dati);
    out.resize(out.len().next_multiple_of(512), 0);
}

pub fn crea(come: Crea, file: &[Intero]) -> Esito<Vec<u8>> {
    let mut out = Vec::new();
    for f in file {
        if f.dati.len() as u64 >= 1 << 33 {
            return Err(Errore::Troppo);
        }
        let nome = if f.cartella { format!("{}/", f.nome) } else { f.nome.into() };
        if nome.len() > 100 {
            voce(&mut out, b"././@LongLink", b'L', nome.as_bytes(), 0);
        }
        voce(&mut out, nome.as_bytes(), if f.cartella { b'5' } else { b'0' }, &f.dati, f.mtime);
    }
    out.resize(out.len() + 1024, 0);
    Ok(match come {
        Crea::TarGz => codec::chiudi(compcol::gzip::Gzip::encoder(), &out)?,
        Crea::TarXz => codec::chiudi(compcol::xz::Xz::encoder(), &out)?,
        Crea::TarZst => codec::chiudi(compcol::zstd::Zstd::encoder(), &out)?,
        _ => out,
    })
}
