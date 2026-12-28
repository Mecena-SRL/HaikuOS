//! La casa su disco: Scrivania, Download, Filmati, il Cestino e ogni cartella di chi usa il computer restano dopo
//! il riavvio. All'accesso `carica` mette in casa ciò che sta sul disco; poi `custodisci` porta sul disco quello
//! che è cambiato (creato, scritto, rinominato, spostato, eliminato). Il disco vero lo dà il kernel (`Disco`).
//! Nomi, etichette e stelle no: solo cartelle e contenuti.
use crate::fs::{Fs, Id, Kind};
use alloc::borrow::Cow;
use alloc::boxed::Box;
use alloc::collections::BTreeMap;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

/// Una voce della casa sul disco, col percorso relativo (`Downloads/a.txt`).
pub struct Voce {
    pub rel: String,
    pub cartella: bool,
    pub size: u64,
    /// Minuti dal 1/1/2026.
    pub mtime: u32,
}

/// La casa di chi è entrato, sul disco.
pub trait Disco {
    /// Di chi è la casa aperta adesso: se non è più quella caricata, non si tocca niente.
    fn casa(&self) -> String;
    /// Tutto quello che c'è, le cartelle prima del loro contenuto (senza `Library` e i file nascosti).
    fn lista(&mut self) -> Vec<Voce>;
    /// I primi `n` byte.
    fn leggi(&mut self, rel: &str, n: usize) -> Option<Vec<u8>>;
    /// Scrive un file intero, creando le cartelle.
    fn scrivi(&mut self, rel: &str, dati: &[u8]) -> bool;
    fn cartella(&mut self, rel: &str) -> bool;
    fn sposta(&mut self, da: &str, a: &str) -> bool;
    /// Un file o una cartella vuota; vero anche se non c'è già più.
    fn togli(&mut self, rel: &str) -> bool;
    /// Il numero da dare a `Fs::fetch` per questo file.
    fn numero(&mut self, rel: &str) -> u64;
    /// Byte di memoria liberi.
    fn memoria(&self) -> usize {
        usize::MAX
    }
}

/// Il contenuto di un nodo, quanto basta a capire se è cambiato.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Segno {
    Cartella,
    Byte(u64, usize),
    /// Un'immagine nata qui (istantanea, scatto): `cap`.
    Scatto(u32),
    /// Niente da scrivere: sta già sul disco, o è un esempio disegnato.
    Niente,
}

struct Tenuto {
    rel: String,
    su_disco: bool,
    segno: Segno,
}

pub struct Custodia {
    disco: Box<dyn Disco>,
    casa: String,
    tenuti: BTreeMap<Id, Tenuto>,
    gen: u32,
}

/// Fino a qui un file si legge subito all'accesso (in tutto `SUBITO_TUTTI`); gli altri quando si aprono.
const SUBITO: u64 = 4 << 20;
const SUBITO_TUTTI: u64 = 32 << 20;
/// Immagini aperte subito (per la miniatura): ognuna tiene qualche MB, le altre quando si aprono.
const IMMAGINI: usize = 8;
const TESTA: usize = 192 << 10;

fn impronta(b: &[u8]) -> Segno {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    let mut p = b.chunks_exact(8);
    for c in &mut p {
        h = (h ^ u64::from_le_bytes(c.try_into().unwrap())).wrapping_mul(0x100_0000_01b3).rotate_left(23);
    }
    for &x in p.remainder() {
        h = (h ^ x as u64).wrapping_mul(0x100_0000_01b3);
    }
    Segno::Byte(h, b.len())
}

fn byte(fs: &Fs, id: Id) -> Option<&[u8]> {
    match &fs.node(id).kind {
        Kind::Text(t) | Kind::Code(t) | Kind::Rich(t) => Some(t.as_bytes()),
        Kind::Office(b) if !fs.is_remote(id) => Some(b),
        Kind::Audio { dati, .. } if !dati.is_empty() && !fs.is_remote(id) => Some(dati),
        _ => None,
    }
}

fn segno(fs: &Fs, id: Id) -> Segno {
    match fs.node(id).kind {
        Kind::Folder => Segno::Cartella,
        Kind::Image { cap, .. } if cap > 0 && !fs.is_remote(id) && cap != crate::foto_casa::IN_CASA => Segno::Scatto(cap),
        _ => byte(fs, id).map_or(Segno::Niente, impronta),
    }
}

/// Il percorso di `id` in casa; `None` se non è da custodire (fuori casa, nascosto, `Library`, ancora in viaggio).
fn rel(fs: &Fs, id: Id) -> Option<String> {
    if id == fs.home || !fs.exists(id) || !fs.is_within(id, fs.home) || fs.in_arrivo(id) {
        return None;
    }
    let r = fs.rel(fs.home, id)?;
    let nascosto = r.split('/').enumerate().any(|(i, p)| p.starts_with('.') && !(i == 0 && p == ".Trash"));
    (!nascosto && r != ".Trash" && r.split('/').next() != Some("Library")).then_some(r)
}

/// La cartella di un percorso in casa (creata se manca) e il nome.
fn posto<'a>(fs: &mut Fs, rel: &'a str) -> (Id, &'a str) {
    let (dir, nome) = rel.rsplit_once('/').unwrap_or(("", rel));
    let (base, dir) = match dir.strip_prefix(".Trash").filter(|d| d.is_empty() || d.starts_with('/')) {
        Some(d) if rel.starts_with(".Trash/") => (fs.trash, d),
        _ => (fs.home, dir),
    };
    (fs.mkdirs(base, dir, 0), nome)
}

/// Mette in casa ciò che sta sul disco; il resto della casa (gli esempi) si scrive solo se qualcuno lo cambia.
pub fn carica(fs: &mut Fs, mut disco: Box<dyn Disco>) {
    fs.disco = None;
    fs.originali.clear();
    let mut tenuti = BTreeMap::new();
    let (mut letti, mut immagini, casa) = (0u64, 0, disco.casa());
    for v in disco.lista() {
        let (dir, nome) = posto(fs, &v.rel);
        let c_era = fs.lookup(dir, nome);
        let id = match c_era {
            _ if v.cartella => c_era.filter(|&i| fs.node(i).is_dir()).unwrap_or_else(|| fs.mkdirs(dir, nome, 0)),
            // Già in casa (foto e brani restano sul disco, i documenti sono già letti): basta saperlo.
            Some(i) if fs.is_remote(i) || byte(fs, i).is_some_and(|b| b.len() as u64 == v.size && disco.leggi(&v.rel, b.len()).as_deref() == Some(b)) => i,
            _ => {
                let h = disco.numero(&v.rel);
                let est = nome.rsplit_once('.').map_or(String::new(), |x| x.1.to_ascii_lowercase());
                let media = ["mp3", "flac", "wav", "ogg", "opus", "m4a", "aac", "mid", "mp4", "mov", "mkv", "webm", "avi"].contains(&est.as_str());
                let foto = ["jpg", "jpeg", "png", "webp", "gif", "bmp"].contains(&est.as_str());
                immagini += foto as usize;
                let subito = (!media && !(foto && immagini > IMMAGINI) && v.size <= SUBITO && letti + v.size <= SUBITO_TUTTI).then(|| disco.leggi(&v.rel, v.size as usize)).flatten();
                let nuovo = match subito {
                    Some(d) => {
                        letti += v.size;
                        let n = crate::importa::add_file(fs, dir, nome, d, v.mtime);
                        if matches!(fs.node(n).kind, Kind::Image { .. }) {
                            fs.casa(n, h);
                        }
                        n
                    }
                    None => {
                        let testa = if media { disco.leggi(&v.rel, TESTA.min(v.size as usize)).unwrap_or_default() } else { Vec::new() };
                        fs.add_casa(dir, nome, testa, h, v.size, v.mtime)
                    }
                };
                match c_era {
                    Some(i) => {
                        fs.prendi(i, nuovo);
                        i
                    }
                    None => nuovo,
                }
            }
        };
        if fs.node(id).parent == fs.trash {
            let casa = fs.home;
            fs.node_mut(id).from = Some(casa);
        }
        tenuti.insert(id, Tenuto { rel: v.rel, su_disco: true, segno: segno(fs, id) });
    }
    for id in 0..fs.len() {
        if let Some(r) = rel(fs, id).filter(|_| !tenuti.contains_key(&id)) {
            tenuti.insert(id, Tenuto { rel: r, su_disco: false, segno: segno(fs, id) });
        }
    }
    let gen = fs.gen;
    fs.disco = Some(Custodia { disco, casa, tenuti, gen });
}

/// Porta sul disco ciò che è cambiato dall'ultima volta. `Err` col nome di ciò che non si è salvato (si riprova al
/// prossimo cambiamento).
pub fn custodisci(fs: &mut Fs) -> Result<(), String> {
    let Some(mut c) = fs.disco.take() else { return Ok(()) };
    let r = if c.gen != fs.gen && c.casa == c.disco.casa() {
        let r = passo(fs, &mut c);
        c.gen = fs.gen;
        r
    } else {
        Ok(())
    };
    fs.disco = Some(c);
    r
}

fn passo(fs: &mut Fs, c: &mut Custodia) -> Result<(), String> {
    let mut male = Ok(());
    let fondo = |r: &str| r.matches('/').count();
    // Eliminati: prima il contenuto, poi la cartella. Chi esce di casa (chiavetta, Condivisa) sul disco resta.
    let mut via: Vec<(Id, usize)> = c.tenuti.iter().filter(|(&i, _)| !fs.exists(i)).map(|(&i, t)| (i, fondo(&t.rel))).collect();
    via.sort_by_key(|v| core::cmp::Reverse(v.1));
    for (id, _) in via {
        let t = &c.tenuti[&id];
        if !t.su_disco || c.disco.togli(&t.rel) {
            c.tenuti.remove(&id);
        } else {
            male = Err(t.rel.clone());
        }
    }
    let mut ora: Vec<(Id, String)> = (0..fs.len()).filter_map(|i| rel(fs, i).map(|r| (i, r))).collect();
    ora.sort_by_key(|x| fondo(&x.1));
    // Rinominati e spostati: le cartelle prima, e con loro si sposta quello che contengono.
    for (id, r) in &ora {
        let Some(t) = c.tenuti.get(id).filter(|t| t.su_disco && t.rel != *r) else { continue };
        let da = t.rel.clone();
        if !c.disco.sposta(&da, r) {
            male = Err(r.clone());
            continue;
        }
        let sotto = format!("{da}/");
        for (&i, t) in c.tenuti.iter_mut() {
            let nuovo = match t.rel.strip_prefix(&sotto) {
                Some(resto) if t.su_disco => format!("{r}/{resto}"),
                _ if i == *id => r.to_string(),
                _ => continue,
            };
            t.rel = nuovo;
            // Chi si legge dal disco (foto, brani, file grandi) ha un posto nuovo.
            if fs.exists(i) && fs.is_remote(i) && !fs.node(i).is_dir() {
                let h = c.disco.numero(&t.rel);
                fs.casa(i, h);
            }
        }
    }
    // Nuovi e cambiati.
    for (id, r) in ora {
        let s = segno(fs, id);
        let prima = c.tenuti.get(&id);
        if prima.is_some_and(|t| t.rel == r && (t.segno == s || s == Segno::Niente)) {
            continue;
        }
        // Un esempio spostato senza contenuto vero (un'immagine disegnata) non si scrive.
        let su_disco = prima.is_some_and(|t| t.su_disco && t.rel == r);
        let dati: Option<Cow<[u8]>> = match s {
            Segno::Scatto(cap) => match fs.originali.get(&id) {
                Some(o) => Some(Cow::Borrowed(&o[..])),
                // La Fotocamera scrive da sé: ciò che c'è già non si ricomprime.
                None if c.disco.leggi(&r, 1).is_some() => None,
                // Le istantanee: PNG. Senza memoria per comprimerle si riprova più tardi.
                None => match fs.captures.get((cap as usize).wrapping_sub(1)).filter(|_| r.ends_with(".png")) {
                    Some(b) if c.disco.memoria() < 6 * b.px.len() => {
                        male = Err(r);
                        continue;
                    }
                    b => b.map(|b| Cow::Owned(prisma::image::png::encode_schermo(b.w as u32, b.h as u32, &b.px))),
                },
            },
            _ => byte(fs, id).map(Cow::Borrowed),
        };
        let fatto = match (s, &dati) {
            (Segno::Cartella, _) => c.disco.cartella(&r),
            (_, Some(d)) => c.disco.leggi(&r, d.len() + 1).is_some_and(|x| x == d[..]) || c.disco.scrivi(&r, d),
            _ => true,
        };
        if !fatto {
            male = Err(r);
            continue;
        }
        let scritto = s == Segno::Cartella || dati.is_some();
        drop(dati);
        if fs.originali.remove(&id).is_some() {
            let h = c.disco.numero(&r);
            fs.casa(id, h);
        }
        // Dopo `casa` il segno è quello di un file sul disco.
        let s = segno(fs, id);
        c.tenuti.insert(id, Tenuto { rel: r, su_disco: su_disco || scritto, segno: s });
    }
    male
}

/// Prima di aprire un file lasciato sul disco, lo legge.
pub fn porta(fs: &mut Fs, id: Id) -> Result<(), &'static str> {
    if fs.disco.is_none() || fs.read_only(id) || !matches!(fs.get(id).map(|n| &n.kind), Some(Kind::Doc)) {
        return Ok(());
    }
    let Some(dati) = fs.dal_disco(id).transpose()? else { return Ok(()) };
    let n = fs.node(id);
    let (dir, nome, mtime) = (n.parent, n.name.clone(), n.mtime);
    let tmp = crate::importa::add_file(fs, dir, &nome, dati, mtime);
    fs.originali.remove(&tmp);
    let h = fs.numero(id);
    fs.prendi(id, tmp);
    // Di un'immagine qui c'è la copia ridotta: l'originale resta sul disco.
    if let (Kind::Image { .. }, Some(h)) = (&fs.node(id).kind, h) {
        fs.casa(id, h);
    }
    let s = segno(fs, id);
    if let Some(t) = fs.disco.as_mut().and_then(|c| c.tenuti.get_mut(&id)) {
        t.segno = s;
    }
    Ok(())
}

#[cfg(test)]
mod prove {
    use super::*;
    use alloc::rc::Rc;
    use core::cell::RefCell;

    /// Percorso → contenuto (`None`: cartella).
    type Dati = Rc<RefCell<BTreeMap<String, Option<Vec<u8>>>>>;
    struct Finto(Dati, Vec<String>);

    impl Disco for Finto {
        fn casa(&self) -> String {
            "/Users/prova".into()
        }
        fn lista(&mut self) -> Vec<Voce> {
            self.0.borrow().iter().map(|(r, d)| Voce { rel: r.clone(), cartella: d.is_none(), size: d.as_ref().map_or(0, |d| d.len() as u64), mtime: 7 }).collect()
        }
        fn leggi(&mut self, rel: &str, n: usize) -> Option<Vec<u8>> {
            self.0.borrow().get(rel)?.as_ref().map(|d| d[..n.min(d.len())].to_vec())
        }
        fn scrivi(&mut self, rel: &str, dati: &[u8]) -> bool {
            for (i, _) in rel.match_indices('/') {
                self.cartella(&rel[..i]);
            }
            self.0.borrow_mut().insert(rel.into(), Some(dati.into()));
            true
        }
        fn cartella(&mut self, rel: &str) -> bool {
            self.0.borrow_mut().entry(rel.into()).or_insert(None);
            true
        }
        fn sposta(&mut self, da: &str, a: &str) -> bool {
            let mut m = self.0.borrow_mut();
            let sotto = format!("{da}/");
            let v: Vec<String> = m.keys().filter(|k| *k == da || k.starts_with(&sotto)).cloned().collect();
            for k in &v {
                let d = m.remove(k).unwrap();
                m.insert(format!("{a}{}", &k[da.len()..]), d);
            }
            !v.is_empty()
        }
        fn togli(&mut self, rel: &str) -> bool {
            self.0.borrow_mut().remove(rel);
            true
        }
        fn numero(&mut self, rel: &str) -> u64 {
            self.1.push(rel.into());
            self.1.len() as u64 - 1
        }
    }

    fn avvia(d: &Dati) -> Fs {
        let mut fs = Fs::new();
        carica(&mut fs, Box::new(Finto(d.clone(), Vec::new())));
        fs
    }

    #[test]
    fn resta_dopo_il_riavvio() {
        let d = Dati::default();
        let mut fs = avvia(&d);
        custodisci(&mut fs).unwrap();
        assert!(d.borrow().is_empty(), "gli esempi intatti non si scrivono");
        let (desk, giu) = (fs.desktop, fs.downloads);
        fs.add(giu, "a.zip", Kind::Office(b"PK1".to_vec()), 3, 0);
        let mia = fs.mkdir(fs.home, "Lavoro", 0);
        fs.add(mia, "b.txt", Kind::Text("uno".into()), 3, 0);
        fs.mkdir(mia, "Vuota", 0);
        let esempio = fs.lookup(desk, "Benvenuto.txt").unwrap();
        fs.node_mut(esempio).kind = Kind::Text("mio".into());
        custodisci(&mut fs).unwrap();

        let mut fs = avvia(&d);
        let leggi = |fs: &Fs, p: &str| fs.resolve(fs.home, p).map(|i| fs.testo(i).to_vec());
        assert_eq!(leggi(&fs, "Downloads/a.zip").unwrap(), b"PK1");
        assert_eq!(leggi(&fs, "Lavoro/b.txt").unwrap(), b"uno");
        assert_eq!(leggi(&fs, "Desktop/Benvenuto.txt").unwrap(), b"mio");
        assert!(leggi(&fs, "Lavoro/Vuota").is_some());

        // Rinominare la cartella, buttare nel Cestino, eliminare.
        let mia = fs.resolve(fs.home, "Lavoro").unwrap();
        fs.rename(mia, "Studio").unwrap();
        let a = fs.resolve(fs.home, "Downloads/a.zip").unwrap();
        fs.trash_it(a).unwrap();
        custodisci(&mut fs).unwrap();
        assert!(d.borrow().contains_key("Studio/b.txt") && d.borrow().contains_key(".Trash/a.zip") && !d.borrow().contains_key("Downloads/a.zip"));
        let mut fs = avvia(&d);
        let b2 = fs.resolve(fs.home, "Studio/b.txt").unwrap();
        fs.remove(b2);
        fs.empty_trash();
        custodisci(&mut fs).unwrap();
        assert!(!d.borrow().contains_key("Studio/b.txt") && !d.borrow().contains_key(".Trash/a.zip"));
    }
}
