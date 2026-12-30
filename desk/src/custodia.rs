//! La casa su disco: Scrivania, Download, Filmati, il Cestino, Condivisa e ogni cartella di chi usa il computer restano dopo
//! il riavvio. All'accesso `carica` mette in casa ciò che sta sul disco; poi `custodisci` porta sul disco quello
//! che è cambiato (creato, scritto, rinominato, spostato, eliminato). Il disco vero lo dà il kernel (`Disco`).
//! Etichette, stelle, preferiti e note dei file stanno in `Library/Segni`, una riga per file.
use crate::apps::server::Cancellato;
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
    /// Tutto quello che c'è in casa, le cartelle prima del loro contenuto (senza `Library` e i file nascosti); con
    /// un percorso, quello e ciò che contiene.
    fn lista(&mut self, da: &str) -> Vec<Voce>;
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
    /// Cerca fra i file buttati via che le copie automatiche hanno ancora, con questo testo nel nome (niente:
    /// tutti). Dà il numero della ricerca; `None` se il disco non fa copie.
    fn cerca_cancellati(&mut self, _testo: &str) -> Option<u64> {
        None
    }
    /// I prossimi trovati, una copia alla volta; `None` quando sono finiti o è partita un'altra ricerca.
    fn cancellati(&mut self, _ricerca: u64) -> Option<Vec<Cancellato>> {
        None
    }
    /// Rimette sul disco quello con questo percorso, com'era in quella copia.
    fn rimetti(&mut self, _rel: &str, _copia: u64) -> Result<u32, &'static str> {
        Err("Non riuscito")
    }
    /// Byte di memoria liberi.
    fn memoria(&self) -> usize {
        usize::MAX
    }
}

/// Perché un cancellato non si rimette ([`Disco::rimetti`]).
pub const PERCHE: [&str; 5] = [
    "Non riuscito",
    "Non c'è abbastanza spazio",
    "Supera il limite di spazio",
    "Lì c'è già un file con questo nome",
    "Era in una cassaforte cancellata: non si può rimettere",
];

/// I cancellati in byte, per la scrivania che gira come processo. Mai vuoto.
pub fn in_byte(v: &[Cancellato]) -> Vec<u8> {
    let mut t = alloc::vec![1];
    for c in v {
        for n in [c.byte, c.copia, c.file.0, c.file.1, (c.quando as u64) << 32 | (c.cartella as u64) << 31 | c.nome.len() as u64] {
            t.extend_from_slice(&n.to_le_bytes());
        }
        t.extend_from_slice(c.nome.as_bytes());
    }
    t
}

pub fn da_byte(t: &[u8]) -> Vec<Cancellato> {
    let mut v = Vec::new();
    let mut t = t.get(1..).unwrap_or_default();
    while let Some((testa, resto)) = t.split_first_chunk::<40>() {
        let [byte, copia, a, b, n]: [u64; 5] = core::array::from_fn(|i| u64::from_le_bytes(core::array::from_fn(|k| testa[8 * i + k])));
        let Some((nome, resto)) = resto.split_at_checked(n as usize & 0x7FFF_FFFF) else { break };
        v.push(Cancellato { nome: String::from_utf8_lossy(nome).into_owned(), cartella: n >> 31 & 1 == 1, quando: (n >> 32) as u32, byte, copia, file: (a, b) });
        t = resto;
    }
    v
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
    /// Il testo di `SEGNI` com'è sul disco (o com'era in casa senza: gli esempi intatti non si scrivono).
    segni: String,
}

/// Fino a qui un file si legge subito all'accesso (in tutto `SUBITO_TUTTI`); gli altri quando si aprono.
const SUBITO: u64 = 4 << 20;
const SUBITO_TUTTI: u64 = 32 << 20;
/// Immagini aperte subito (per la miniatura): ognuna tiene qualche MB, le altre quando si aprono.
const IMMAGINI: usize = 8;
const TESTA: usize = 192 << 10;
const SEGNI: &str = "Library/Segni";

/// La cartella Condivisa: di tutti, fuori dalle case. Qui ha il nome `.Shared`.
fn condivisa(fs: &Fs) -> Option<Id> {
    fs.resolve(crate::fs::ROOT, "Users/Shared")
}

/// La radice di un percorso custodito e il resto.
fn base<'a>(fs: &Fs, rel: &'a str) -> (Id, &'a str) {
    let sotto = |p: &str| rel.strip_prefix(p).filter(|r| r.is_empty() || r.starts_with('/')).map(|r| r.trim_start_matches('/'));
    match (sotto(".Trash"), sotto(".Shared"), condivisa(fs)) {
        (Some(r), ..) => (fs.trash, r),
        (_, Some(r), Some(s)) => (s, r),
        _ => (fs.home, rel),
    }
}

/// Etichette, stelle, preferiti e note di ciò che si custodisce.
fn segni(fs: &Fs) -> String {
    let mut out = String::new();
    for id in 0..fs.len() {
        if !fs.exists(id) {
            continue;
        }
        let n = fs.node(id);
        if n.tags == 0 && n.rating == 0 && !n.fav && n.note.is_empty() {
            continue;
        }
        let Some(r) = rel(fs, id) else { continue };
        let nota = n.note.replace('\\', "\\\\").replace('\n', "\\n").replace('\t', "\\t");
        out += &format!("{r}\t{}\t{}\t{}\t{nota}\n", n.tags, n.rating, n.fav as u8);
    }
    out
}

/// Rimette in casa i segni scritti: valgono loro, anche al posto di quelli degli esempi.
fn rimetti_segni(fs: &mut Fs, testo: &str) {
    for id in 0..fs.len() {
        if fs.exists(id) && rel(fs, id).is_some() {
            let n = fs.node_mut(id);
            (n.tags, n.rating, n.fav, n.note) = (0, 0, false, String::new());
        }
    }
    for riga in testo.lines() {
        let mut c = riga.split('\t');
        let (Some(r), Some(tags), Some(rating), Some(fav), Some(nota)) = (c.next(), c.next(), c.next(), c.next(), c.next()) else { continue };
        let (dir, r) = base(fs, r);
        let Some(id) = fs.resolve(dir, r) else { continue };
        let mut note = String::new();
        let mut lettere = nota.chars();
        while let Some(x) = lettere.next() {
            note.push(match x {
                '\\' => match lettere.next() {
                    Some('n') => '\n',
                    Some('t') => '\t',
                    y => y.unwrap_or('\\'),
                },
                x => x,
            });
        }
        let n = fs.node_mut(id);
        (n.tags, n.rating, n.fav, n.note) = (tags.parse().unwrap_or(0), rating.parse().unwrap_or(0), fav == "1", note);
    }
}

/// La registrazione dello schermo come filmato AVI (Motion JPEG, 5 fotogrammi al secondo).
fn filmato(fotogrammi: &[crate::paint::Bitmap]) -> Option<Vec<u8>> {
    use prisma::container::{avi, Codec, Meta, Packet, Track};
    let primo = fotogrammi.first()?;
    let pacchetti: Vec<Packet> = fotogrammi
        .iter()
        .enumerate()
        .map(|(i, b)| {
            let data = prisma::image::jpeg::encode(&prisma::Image { w: b.w as u32, h: b.h as u32, px: b.px.to_vec() }, 80).ok()?;
            Some(Packet { track: 0, pts: i as i64, dts: i as i64, key: true, data })
        })
        .collect::<Option<_>>()?;
    let t = Track { codec: Codec::Mjpeg, video: true, w: primo.w as u32, h: primo.h as u32, timescale: 5, duration_ms: fotogrammi.len() as u64 * 200, ..Default::default() };
    avi::mux(&[t], &pacchetti, &Meta::default()).ok()
}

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
        Kind::Video { cap, .. } if cap > 0 => Segno::Scatto(cap),
        _ => byte(fs, id).map_or(Segno::Niente, impronta),
    }
}

/// Il percorso di `id` in casa; `None` se non è da custodire (fuori casa, nascosto, `Library`, ancora in viaggio).
fn rel(fs: &Fs, id: Id) -> Option<String> {
    if id == fs.home || !fs.exists(id) || fs.in_arrivo(id) {
        return None;
    }
    let r = match condivisa(fs) {
        _ if fs.is_within(id, fs.home) => fs.rel(fs.home, id)?,
        Some(s) if s != id && fs.is_within(id, s) => format!(".Shared/{}", fs.rel(s, id)?),
        _ => return None,
    };
    // `.obsidian` è la cartella delle scelte di Obsidian: senza, la raccolta non torna com'era.
    let nascosto = r.split('/').enumerate().any(|(i, p)| p.starts_with('.') && p != ".obsidian" && !(i == 0 && (p == ".Trash" || p == ".Shared")));
    (!nascosto && r != ".Trash" && r.split('/').next() != Some("Library")).then_some(r)
}

/// La cartella di un percorso in casa (creata se manca) e il nome.
fn posto<'a>(fs: &mut Fs, rel: &'a str) -> (Id, &'a str) {
    let (dir, nome) = rel.rsplit_once('/').unwrap_or(("", rel));
    let (base, dir) = base(fs, dir);
    (fs.mkdirs(base, dir, 0), nome)
}

/// Quanto si è già letto mettendo in casa ciò che sta sul disco.
#[derive(Default)]
struct Letti {
    byte: u64,
    immagini: usize,
}

/// Mette in casa una voce del disco.
fn entra(fs: &mut Fs, disco: &mut dyn Disco, v: &Voce, letti: &mut Letti) -> Id {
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
            let foto = crate::importa::di_foto(nome);
            letti.immagini += foto as usize;
            let subito = (!media && !(foto && letti.immagini > IMMAGINI) && v.size <= SUBITO && letti.byte + v.size <= SUBITO_TUTTI).then(|| disco.leggi(&v.rel, v.size as usize)).flatten();
            let nuovo = match subito {
                Some(d) => {
                    letti.byte += v.size;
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
    // I documenti letti prima di qui non hanno la data: la dà il disco.
    if !v.cartella {
        fs.node_mut(id).mtime = v.mtime;
    }
    if fs.node(id).parent == fs.trash {
        let casa = fs.home;
        fs.node_mut(id).from = Some(casa);
    }
    id
}

/// Mette in casa ciò che sta sul disco; il resto della casa (gli esempi) si scrive solo se qualcuno lo cambia.
pub fn carica(fs: &mut Fs, mut disco: Box<dyn Disco>) {
    fs.disco = None;
    fs.originali.clear();
    let mut tenuti = BTreeMap::new();
    let (mut letti, casa) = (Letti::default(), disco.casa());
    for v in disco.lista("") {
        let id = entra(fs, &mut *disco, &v, &mut letti);
        tenuti.insert(id, Tenuto { rel: v.rel, su_disco: true, segno: segno(fs, id) });
    }
    for id in 0..fs.len() {
        if let Some(r) = rel(fs, id).filter(|_| !tenuti.contains_key(&id)) {
            tenuti.insert(id, Tenuto { rel: r, su_disco: false, segno: segno(fs, id) });
        }
    }
    match disco.leggi(SEGNI, 1 << 20) {
        Some(b) => rimetti_segni(fs, &String::from_utf8_lossy(&b)),
        None => {}
    }
    let (gen, segni) = (fs.gen, segni(fs));
    fs.disco = Some(Custodia { disco, casa, tenuti, gen, segni });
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
    // Eliminati: prima il contenuto, poi la cartella. Chi esce di casa (su una chiavetta) sul disco resta.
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
                // Le registrazioni: un filmato AVI.
                None if matches!(fs.node(id).kind, Kind::Video { .. }) => {
                    let fotogrammi = match fs.node(id).kind {
                        Kind::Video { frames, .. } => fs.captures.get((cap as usize).wrapping_sub(1)..(cap as usize - 1 + frames as usize)),
                        _ => None,
                    };
                    let peso: usize = fotogrammi.map_or(0, |f| f.iter().map(|b| b.px.len()).sum());
                    if c.disco.memoria() / 2 < peso {
                        male = Err(r);
                        continue;
                    }
                    fotogrammi.and_then(filmato).map(Cow::Owned)
                }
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
    let s = segni(fs);
    if s != c.segni {
        if c.disco.scrivi(SEGNI, s.as_bytes()) {
            c.segni = s;
        } else {
            male = Err(SEGNI.into());
        }
    }
    male
}

impl Fs {
    /// Comincia a cercare fra i file buttati via che le copie automatiche hanno ancora ([`Disco::cerca_cancellati`]).
    pub fn cerca_cancellati(&mut self, testo: &str) -> Option<u64> {
        // Ciò che si è appena buttato via non è ancora sparito dal disco.
        let _ = custodisci(self);
        let c = self.disco.as_mut()?;
        if c.casa == c.disco.casa() { c.disco.cerca_cancellati(testo) } else { None }
    }

    /// Un passo della ricerca ([`Disco::cancellati`]).
    pub fn cancellati(&mut self, ricerca: u64) -> Option<Vec<Cancellato>> {
        let c = self.disco.as_mut()?;
        if c.casa == c.disco.casa() { c.disco.cancellati(ricerca) } else { None }
    }

    /// Rimette in casa un file o una cartella buttati via, com'erano nella copia. Dà dove sono adesso.
    pub fn rimetti_cancellato(&mut self, da: &Cancellato) -> Result<Id, &'static str> {
        let (dir, resto) = base(self, &da.nome);
        if self.resolve(dir, resto).is_some() {
            return Err(PERCHE[3]);
        }
        let _ = custodisci(self);
        let mut c = self.disco.take().ok_or("Non riuscito")?;
        let r = if c.casa == c.disco.casa() { c.disco.rimetti(&da.nome, da.copia) } else { Err("Non riuscito") };
        let mut primo = Err("Non riuscito");
        if r.is_ok() {
            let mut letti = Letti::default();
            for v in c.disco.lista(&da.nome) {
                let id = entra(self, &mut *c.disco, &v, &mut letti);
                c.tenuti.insert(id, Tenuto { rel: v.rel, su_disco: true, segno: segno(self, id) });
                primo = primo.or(Ok(id));
            }
        }
        self.disco = Some(c);
        r.and(primo)
    }
}

/// Il file `id`, in arrivo, adesso sta nella casa in `rel`.
pub(crate) fn arrivato(fs: &mut Fs, id: Id, rel: &str) {
    let Some(mut c) = fs.disco.take() else { return };
    let n = fs.node(id);
    let (dir, nome, size, mtime) = (n.parent, n.name.clone(), n.size, n.mtime);
    let (testa, h) = (c.disco.leggi(rel, TESTA.min(size as usize)).unwrap_or_default(), c.disco.numero(rel));
    let tmp = fs.add_casa(dir, &nome, testa, h, size, mtime);
    fs.prendi(id, tmp);
    c.tenuti.insert(id, Tenuto { rel: rel.into(), su_disco: true, segno: segno(fs, id) });
    fs.disco = Some(c);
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
pub(crate) mod prove {
    use super::*;
    use alloc::rc::Rc;
    use core::cell::RefCell;

    /// Percorso → contenuto (`None`: cartella).
    pub(crate) type Dati = Rc<RefCell<BTreeMap<String, Option<Vec<u8>>>>>;
    /// Dove il disco finto tiene la sua copia automatica.
    const COPIA: &str = "@copia/";
    pub(crate) struct Finto(pub Dati, pub Vec<String>);

    std::thread_local!(static CASA: Dati = Dati::default());
    /// La casa di chi prova, e il servizio che ci scrive: il file in corso è `+`, compare quando è finito.
    pub(crate) fn casa_finta(liberi: bool) -> (Dati, crate::servizio::Servizio) {
        fn via(p: &str) -> String {
            p.strip_prefix("casa:/").unwrap().into()
        }
        let s = crate::servizio::Servizio {
            apri: |p, _| {
                CASA.with(|c| c.borrow_mut().insert(format!("+{}", via(p)), Some(Vec::new())));
                Some(7)
            },
            leggi: |_, _, _| None,
            scrivi: |_, da, b| {
                CASA.with(|c| {
                    let mut c = c.borrow_mut();
                    let d = c.iter_mut().find(|x| x.0.starts_with('+')).unwrap().1.as_mut().unwrap();
                    assert_eq!(d.len() as u64, da);
                    d.extend_from_slice(b);
                });
                true
            },
            misura: |_| None,
            chiudi: |_, tieni| {
                CASA.with(|c| {
                    let k = c.borrow().keys().find(|k| k.starts_with('+')).unwrap().clone();
                    let d = c.borrow_mut().remove(&k).unwrap();
                    tieni.then(|| c.borrow_mut().insert(k[1..].into(), d));
                });
                true
            },
            spazio: if liberi { |_| Some((u64::MAX, u64::MAX)) } else { |_| Some((9, 9)) },
            cartella: |_| Ok(()),
            rinomina: |_, _| Ok(()),
            togli: |_| Ok(()),
            voce: |_| None,
            espelli: |_| true,
            errore: || "no",
        };
        (CASA.with(|c| c.clone()), s)
    }

    impl Disco for Finto {
        fn casa(&self) -> String {
            "/Users/prova".into()
        }
        fn lista(&mut self, da: &str) -> Vec<Voce> {
            let qui = |r: &str| da.is_empty() || r == da || r.strip_prefix(da).is_some_and(|x| x.starts_with('/'));
            self.0.borrow().iter().filter(|x| qui(x.0) && !x.0.starts_with(COPIA)).map(|(r, d)| Voce { rel: r.clone(), cartella: d.is_none(), size: d.as_ref().map_or(0, |d| d.len() as u64), mtime: 7 }).collect()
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
        /// La copia è ciò che sta sotto `COPIA`.
        fn cerca_cancellati(&mut self, testo: &str) -> Option<u64> {
            self.1.push(testo.into());
            Some(self.1.len() as u64)
        }
        fn cancellati(&mut self, ricerca: u64) -> Option<Vec<Cancellato>> {
            let testo = self.1.get(ricerca as usize - 1).filter(|_| ricerca == self.1.len() as u64)?.clone();
            self.1.push(String::new());
            let m = self.0.borrow();
            Some(m.iter().filter_map(|(r, d)| {
                let nome = r.strip_prefix(COPIA).filter(|n| n.contains(&testo) && !m.contains_key(*n))?;
                Some(Cancellato { nome: nome.into(), cartella: d.is_none(), quando: 7, byte: d.as_ref().map_or(0, |d| d.len() as u64), copia: 1, file: (nome.len() as u64, 0) })
            }).collect())
        }
        fn rimetti(&mut self, rel: &str, _copia: u64) -> Result<u32, &'static str> {
            let v: Vec<_> = self.0.borrow().iter().filter_map(|(r, d)| r.strip_prefix(COPIA).filter(|n| *n == rel || n.starts_with(&format!("{rel}/"))).map(|n| (n.to_string(), d.clone()))).collect();
            for (n, d) in &v {
                match d {
                    Some(d) => self.scrivi(n, d),
                    None => self.cartella(n),
                };
            }
            if v.is_empty() { Err("Non riuscito") } else { Ok(v.len() as u32) }
        }
    }

    fn avvia(d: &Dati) -> Fs {
        let mut fs = Fs::new();
        carica(&mut fs, Box::new(Finto(d.clone(), Vec::new())));
        fs
    }

    /// Un file buttato via e una cartella tornano dalla copia, subito in casa e senza riscriverli; al riavvio ci
    /// sono ancora.
    #[test]
    fn un_cancellato_torna_dalla_copia() {
        let d = Dati::default();
        for (n, c) in [("Lavoro", None), ("Lavoro/conti.txt", Some(b"uno".to_vec())), ("Downloads/a.txt", Some(b"due".to_vec()))] {
            d.borrow_mut().insert(format!("{COPIA}{n}"), c);
        }
        let mut fs = avvia(&d);
        assert!(fs.resolve(fs.home, "Lavoro").is_none());
        let k = fs.cerca_cancellati("").unwrap();
        let v = fs.cancellati(k).unwrap();
        assert!(fs.cancellati(k).is_none());
        let v = da_byte(&in_byte(&v));
        assert_eq!((v[1].cartella, v[0].quando, v[0].byte, v[0].copia, v[0].file), (true, 7, 3, 1, (15, 0)));
        assert_eq!(v.iter().map(|c| c.nome.as_str()).collect::<Vec<_>>(), ["Downloads/a.txt", "Lavoro", "Lavoro/conti.txt"]);
        let id = fs.rimetti_cancellato(&v[1]).unwrap();
        assert!(fs.node(id).is_dir() && fs.path(id).ends_with("/Lavoro"));
        let a = fs.rimetti_cancellato(&v[0]).unwrap();
        assert!(matches!(&fs.node(a).kind, Kind::Text(t) if t == "due") && fs.node(a).parent == fs.downloads);
        assert_eq!(fs.rimetti_cancellato(&v[0]), Err("Lì c'è già un file con questo nome"));
        // Cambiato e buttato di nuovo, segue la strada di sempre.
        fs.node_mut(a).kind = Kind::Text("tre".into());
        custodisci(&mut fs).unwrap();
        assert_eq!(d.borrow()["Downloads/a.txt"], Some(b"tre".to_vec()));
        let fs = avvia(&d);
        let f = fs.resolve(fs.home, "Lavoro/conti.txt").unwrap();
        assert!(matches!(&fs.node(f).kind, Kind::Text(t) if t == "uno"));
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
        let a = fs.resolve(giu, "a.zip").unwrap();
        let n = fs.node_mut(a);
        (n.tags, n.rating, n.fav, n.note) = (5, 4, true, "due\nrighe \\ e\ttab".into());
        let insieme = condivisa(&fs).unwrap();
        fs.add(insieme, "c.txt", Kind::Text("tutti".into()), 5, 0);
        fs.captures.push(crate::paint::Bitmap::new(64, 48, 0xFF20_4060));
        let cap = fs.captures.len() as u32;
        fs.add(desk, "r.avi", Kind::Video { scene: crate::art::Scene::City, seed: 0, secs: 1, cap, frames: 1 }, 1, 0);
        custodisci(&mut fs).unwrap();

        let mut fs = avvia(&d);
        let n = fs.node(fs.resolve(fs.home, "Downloads/a.zip").unwrap());
        assert_eq!((n.tags, n.rating, n.fav, n.note.as_str()), (5, 4, true, "due\nrighe \\ e\ttab"));
        assert_eq!(fs.testo(fs.resolve(condivisa(&fs).unwrap(), "c.txt").unwrap()), b"tutti");
        assert!(d.borrow()["Desktop/r.avi"].as_ref().unwrap().starts_with(b"RIFF"));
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
