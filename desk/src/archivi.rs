//! Archivi ZIP veri, per «Comprimi» ed «Estrai» del menu del file (docs/carta-e-luce.md §4). Si scrivono
//! con DEFLATE (`prisma`) e nomi in UTF-8 e si leggono con `haiku_office::zip`: li apre qualunque sistema.
//! Le foto entrano coi loro byte (JPEG o PNG). Ciò che qui non ha byte veri (foto, musica e filmati
//! generati, gli esempi) porta anche la ricetta nel campo extra «HK»: in HaikuOS torna identico.
use alloc::borrow::Cow;
use crate::app::estensione;
use crate::fs::{date_of, mins_of, Fs, Id, Kind, Sort};
use alloc::rc::Rc;
use alloc::{format, string::String, vec, vec::Vec};
use prisma::image::zlib::{crc32, deflate};
use prisma::image::Format;

/// Oltre questa misura una voce non si estrae, e l'archivio intero non va oltre il doppio: la memoria è poca.
const MAX: usize = 32 << 20;
/// Estensioni dei testi e del codice; gli altri file restano byte, come quelli letti dal disco.
const TESTI: [&str; 11] = ["", "txt", "md", "canvas", "hbase", "diapason", "csv", "ics", "vcf", "conf", "log"];
const CODICE: [&str; 10] = ["rs", "c", "h", "py", "js", "sh", "toml", "json", "html", "css"];

/// Un nome da archivio, di quelli che l'app Archivi apre.
pub fn archivio(nome: &str) -> bool {
    matches!(estensione(nome).as_str(), "zip" | "ori" | "7z" | "rar" | "tar" | "gz" | "bz2" | "xz" | "zst" | "lzma" | "tgz" | "txz" | "tbz2")
}

/// Un archivio ZIP (a byte, letto dal disco o fatto da «Comprimi»).
pub fn zip(fs: &Fs, f: Id) -> bool {
    fs.get(f).is_some_and(|n| matches!(n.kind, Kind::Office(_)) && estensione(&n.name) == "zip")
}

/// I byte di un file, comunque il sistema lo tenga, senza copiarli quando ci sono già.
pub(crate) fn byte_cow(fs: &Fs, f: Id) -> Cow<'_, [u8]> {
    let n = fs.node(f);
    match &n.kind {
        Kind::Text(t) | Kind::Code(t) | Kind::Rich(t) => Cow::Borrowed(t.as_bytes()),
        Kind::Office(_) | Kind::Audio { .. } => crate::pacchetti::byte(fs, f).unwrap_or_default(),
        Kind::Image { .. } => {
            let fmt = match estensione(&n.name).as_str() {
                "png" => Format::Png,
                "gif" => Format::Gif,
                "bmp" => Format::Bmp,
                _ => Format::Jpeg,
            };
            Cow::Owned(crate::importa::file_of(fs, f, fmt).unwrap_or_default())
        }
        // Un file grande lasciato sul disco di casa.
        _ => fs.dal_disco(f).and_then(Result::ok).map_or(Cow::Borrowed(&[][..]), Cow::Owned),
    }
}

pub(crate) fn byte_di(fs: &Fs, f: Id) -> Vec<u8> {
    byte_cow(fs, f).into_owned()
}

/// Comprime `items` (della stessa cartella) in «Nome.zip» accanto a loro, o «Archivio.zip» se sono più d'uno.
pub fn comprimi(fs: &mut Fs, items: &[Id], now: u32) -> Option<Id> {
    let first = *items.first().filter(|&&f| fs.exists(f) && !fs.sigillata(f))?;
    let mut z = Zip::default();
    for &f in items.iter().filter(|&&f| fs.exists(f)) {
        z.metti(fs, f, "");
    }
    let n = fs.node(first);
    let base = if items.len() > 1 { "Archivio" } else if n.is_dir() { &n.name } else { stem(&n.name) };
    let (dir, b) = (n.parent, z.fine());
    let (name, size) = (fs.free_name(dir, &format!("{base}.zip")), b.len() as u64);
    Some(fs.add(dir, &name, Kind::Office(b), size, now))
}

/// Il nome senza l'estensione.
fn stem(n: &str) -> &str {
    n.rsplit_once('.').filter(|x| !x.0.is_empty()).map_or(n, |x| x.0)
}

/// L'archivio in costruzione: le voci di seguito, l'indice a parte.
#[derive(Default)]
struct Zip {
    out: Vec<u8>,
    cd: Vec<u8>,
    n: u16,
}

impl Zip {
    /// Il file o la cartella `f` (con dentro tutto) sotto il percorso `pre`.
    fn metti(&mut self, fs: &Fs, f: Id, pre: &str) {
        let n = fs.node(f);
        let nome = format!("{pre}{}", n.name);
        let ricetta = ricetta(&n.kind, n.size).map(|r| [&b"HK"[..], &(r.len() as u16).to_le_bytes(), r.as_bytes()].concat()).unwrap_or_default();
        if n.is_dir() {
            self.voce(&format!("{nome}/"), &[], &[], n.mtime);
            for c in fs.sorted_ex(f, Sort::Name, false, true) {
                self.metti(fs, c, &format!("{nome}/"));
            }
            return;
        }
        let dati = byte_di(fs, f);
        self.voce(&nome, &dati, &ricetta, n.mtime);
    }

    fn voce(&mut self, nome: &str, dati: &[u8], extra: &[u8], mtime: u32) {
        let z = if dati.len() > 64 { deflate(dati, 6, false) } else { Vec::new() };
        let (metodo, corpo) = if !z.is_empty() && z.len() < dati.len() { (8u16, &z[..]) } else { (0, dati) };
        let (g, m, a, h, mi) = date_of(mtime);
        // Dalla versione al campo extra: uguali nell'intestazione locale e nell'indice (0x800: nomi UTF-8).
        let mut c = Vec::with_capacity(26);
        for v in [20, 0x800, metodo, (h << 11 | mi << 5) as u16, ((a - 1980) << 9 | (m + 1) << 5 | g) as u16] {
            c.extend_from_slice(&v.to_le_bytes());
        }
        for v in [crc32(0, dati), corpo.len() as u32, dati.len() as u32] {
            c.extend_from_slice(&v.to_le_bytes());
        }
        for v in [nome.len() as u16, extra.len() as u16] {
            c.extend_from_slice(&v.to_le_bytes());
        }
        let at = (self.out.len() as u32).to_le_bytes();
        for b in [&b"PK\x03\x04"[..], &c, nome.as_bytes(), extra, corpo] {
            self.out.extend_from_slice(b);
        }
        // Indice: fatto con la 2.0; commento, disco e attributi a zero tranne la cartella MS-DOS; dove sta la voce.
        let attr = (if nome.ends_with('/') { 0x10u32 } else { 0 }).to_le_bytes();
        for b in [&b"PK\x01\x02\x14\x00"[..], &c, &[0; 6], &attr, &at, nome.as_bytes(), extra] {
            self.cd.extend_from_slice(b);
        }
        self.n += 1;
    }

    fn fine(mut self) -> Vec<u8> {
        let (n, len, at) = (self.n.to_le_bytes(), (self.cd.len() as u32).to_le_bytes(), (self.out.len() as u32).to_le_bytes());
        self.out.append(&mut self.cd);
        for b in [&b"PK\x05\x06\0\0\0\0"[..], &n, &n, &len, &at, &[0, 0]] {
            self.out.extend_from_slice(b);
        }
        self.out
    }
}

/// Ricetta di ciò che non ha byte veri: la dimensione, poi tipo e numeri (la musica anche titolo, artista, album).
fn ricetta(k: &Kind, size: u64) -> Option<String> {
    let r = match k {
        Kind::Image { scene, seed, w, h, cap: 0 } => format!("I {} {seed} {w} {h}", *scene as u8),
        Kind::Video { scene, seed, secs, cap, frames } => format!("V {} {seed} {secs} {cap} {frames}", *scene as u8),
        Kind::Audio { title, artist, album, secs, seed, dati } if dati.is_empty() => format!("A {secs} {seed}\n{title}\n{artist}\n{album}"),
        Kind::Doc => "D".into(),
        Kind::Archive => "R".into(),
        Kind::App(i) => format!("P {i}"),
        _ => return None,
    };
    Some(format!("{size}\n{r}"))
}

fn da_ricetta(fs: &Fs, r: &str) -> Option<(Kind, u64)> {
    let mut l = r.split('\n');
    let size = l.next()?.parse().ok()?;
    let mut w = l.next()?.split(' ');
    let t = w.next()?;
    let v: Vec<u32> = w.filter_map(|x| x.parse().ok()).collect();
    let scena = || crate::art::SCENES.get(*v.first()? as usize).copied();
    let k = match (t, &v[..]) {
        ("I", &[_, seed, w, h]) => Kind::Image { scene: scena()?, seed, w, h, cap: 0 },
        // Una registrazione dello schermo vale solo se i suoi fotogrammi ci sono ancora.
        ("V", &[_, seed, secs, cap, frames]) => {
            let cap = if cap > 0 && (cap - 1 + frames) as usize <= fs.captures.len() { cap } else { 0 };
            Kind::Video { scene: scena()?, seed, secs, cap, frames }
        }
        ("A", &[secs, seed]) => Kind::Audio { secs, seed, title: l.next()?.into(), artist: l.next()?.into(), album: l.next()?.into(), dati: Default::default() },
        ("D", _) => Kind::Doc,
        ("R", _) => Kind::Archive,
        ("P", &[i]) => Kind::App(i as u8),
        _ => return None,
    };
    Some((k, size))
}

/// Il campo «HK» fra i campi extra di una voce.
fn campo_hk(mut x: &[u8]) -> Option<&[u8]> {
    while x.len() >= 4 {
        let n = u16::from_le_bytes([x[2], x[3]]) as usize;
        let d = x.get(4..4 + n)?;
        if x[..2] == *b"HK" {
            return Some(d);
        }
        x = &x[4 + n..];
    }
    None
}

/// Una voce letta: percorso pulito, cartella sì o no, i byte ancora chiusi, ricetta, minuti dal 1/1/2026.
type Letta = (Vec<String>, bool, Pezzo, Option<String>, u32);

/// Un file dentro l'archivio: si apre quando serve.
pub struct Pezzo {
    z: Rc<[u8]>,
    da: usize,
    n: usize,
    metodo: usize,
    pub size: usize,
    crc: u32,
}

impl Pezzo {
    /// I byte veri; niente se la voce è rovinata (CRC sbagliato).
    fn apri(&self) -> Option<Vec<u8>> {
        sgonfia(self.z.get(self.da..self.da + self.n)?, self.metodo, self.size, self.crc)
    }
}

/// Una voce di uno ZIP.
pub(crate) fn sgonfia(dati: &[u8], metodo: usize, size: usize, crc: u32) -> Option<Vec<u8>> {
    let o = match metodo {
        0 => dati.to_vec(),
        8 => {
            let mut o = vec![0; size];
            if haiku_office::inflate::inflate(dati, &mut o) != Some(size) {
                return None;
            }
            o
        }
        _ => return None,
    };
    (crc32(0, &o) == crc).then_some(o)
}

/// Le voci di un archivio, senza «..» e senza i resti del Mac.
fn leggi(z: &Rc<[u8]>, now: u32) -> Option<Vec<Letta>> {
    let (mut v, mut tot) = (Vec::new(), 0);
    haiku_office::zip::voci(z, |e| {
        let nome = String::from_utf8_lossy(e.nome);
        let parti: Vec<String> = nome.split(['/', '\\']).filter(|p| !matches!(*p, "" | "." | "..")).map(String::from).collect();
        tot += e.size;
        if parti.is_empty() || parti[0] == "__MACOSX" || e.size > MAX {
            return tot > 2 * MAX;
        }
        // Data MS-DOS; prima del 2026 (il minuto zero del sistema) vale il 2026, senza data adesso.
        let (d, t) = (e.quando >> 16, e.quando & 0xFFFF);
        let quando = match (d >> 9) + 1980 {
            _ if d == 0 => now,
            a if a < 2026 => 0,
            a => mins_of(d & 31, ((d >> 5) & 15).clamp(1, 12) - 1, a, t >> 11, (t >> 5) & 63),
        };
        let r = campo_hk(e.extra).and_then(|r| core::str::from_utf8(r).ok()).map(String::from);
        let da = e.dati.as_ptr() as usize - z.as_ptr() as usize;
        let p = Pezzo { z: z.clone(), da, n: e.dati.len(), metodo: e.metodo, size: e.size, crc: e.crc };
        v.push((parti, nome.ends_with('/'), p, r, quando));
        tot > 2 * MAX
    })?;
    Some(v)
}

/// Scrive in `d` il file uscito: dalla ricetta, come foto, o dal nome e dai byte.
pub(crate) fn metti(fs: &mut Fs, d: Id, nome: &str, dati: Vec<u8>, r: Option<&str>, quando: u32) -> Id {
    if let Some((k, size)) = r.and_then(|r| da_ricetta(fs, r)) {
        return fs.add(d, nome, k, size, quando);
    }
    match crate::importa::import_photo(fs, d, nome, &dati, quando) {
        Ok(id) => id,
        Err(_) => {
            let size = dati.len() as u64;
            fs.add(d, nome, tipo(nome, dati), size, quando)
        }
    }
}

/// Apre un pezzo rimasto in coda (`Fs::arriva`); il file nuovo è accanto a quello che lo aspetta.
pub(crate) fn scrivi(fs: &mut Fs, d: Id, nome: &str, p: &Pezzo, r: Option<&str>, quando: u32) -> Option<Id> {
    Some(metti(fs, d, nome, p.apri()?, r, quando))
}

/// Il tipo di un file uscito da un archivio d'altri, dal nome e dai byte.
pub(crate) fn tipo(nome: &str, dati: Vec<u8>) -> Kind {
    let e = estensione(nome);
    match String::from_utf8(dati) {
        Ok(t) if e == "hdoc" => Kind::Rich(t),
        Ok(t) if CODICE.contains(&e.as_str()) => Kind::Code(t),
        Ok(t) if TESTI.contains(&e.as_str()) => Kind::Text(t),
        Ok(t) => Kind::Office(t.into_bytes()),
        Err(b) => Kind::Office(b.into_bytes()),
    }
}

/// Estrae l'archivio `z` accanto a sé: se in cima c'è una voce sola (un file o una cartella) esce così
/// com'è, se no tutto va in una cartella col nome dell'archivio. Torna quel che è uscito; `None` se
/// l'archivio non si legge.
pub fn estrai(fs: &mut Fs, z: Id, now: u32) -> Option<Id> {
    estrai_con(fs, z, now, false)
}

/// Come `estrai`, ma un archivio grosso esce un pezzo per giro (`Fs::arrivi`), con l'avanzamento.
pub fn estrai_a_pezzi(fs: &mut Fs, z: Id, now: u32) -> Option<Id> {
    estrai_con(fs, z, now, true)
}

fn estrai_con(fs: &mut Fs, z: Id, now: u32, a_pezzi: bool) -> Option<Id> {
    let Kind::Office(b) = &fs.node(z).kind else { return None };
    let voci = leggi(&Rc::from(b.as_slice()), now).filter(|v| !v.is_empty())?;
    let dir = fs.node(z).parent;
    let una = voci.iter().all(|v| v.0[0] == voci[0].0[0]);
    let cima = una.then(|| fs.free_name(dir, &voci[0].0[0]));
    let nome: String = stem(&fs.node(z).name).into();
    let base = if una { dir } else { fs.mkdir(dir, &nome, now) };
    let a_pezzi = a_pezzi && voci.iter().map(|v| v.2.size as u64).sum::<u64>() > crate::fs::SUBITO;
    for (mut parti, cartella, pezzo, r, quando) in voci {
        if let Some(c) = &cima {
            parti[0] = c.clone();
        }
        let nome = parti.pop().unwrap_or_default();
        let d = fs.mkdirs(base, &parti.join("/"), quando);
        if cartella {
            fs.mkdirs(d, &nome, quando);
            continue;
        }
        let nome = fs.free_name(d, &nome);
        if a_pezzi {
            fs.in_coda(d, &nome, pezzo, r, quando);
        } else if let Some(dati) = pezzo.apri() {
            metti(fs, d, &nome, dati, r.as_deref(), quando);
        }
    }
    match cima {
        Some(c) => fs.lookup(dir, &c),
        None => Some(base),
    }
}
