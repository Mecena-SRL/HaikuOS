//! Foto vere nella scrivania: `import_photo` legge un file (JPEG, PNG, WebP...), ne ricava i dati dello scatto
//! (EXIF: fotocamera, esposizione, ISO, focale, posizione) e tiene una copia ridotta per le miniature e il
//! visore. L'originale resta dov'è (il disco): qui si tiene solo quanto serve per guardarlo. La usa Foto per
//! «Importa», e lo stesso passo serve a chi consegna scatti (la Fotocamera).
use crate::fs::{Fs, Id, Kind};
use crate::paint::Bitmap;
use alloc::string::String;
use prisma::image::{self, jpeg};

/// Dati dello scatto, uno per foto vera (`Fs::meta`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PhotoMeta {
    pub make: String,
    pub model: String,
    /// Quando è stata scattata: (anno, mese 0-11, giorno, ore, minuti).
    pub shot: Option<(u32, u32, u32, u32, u32)>,
    /// Esposizione in secondi, diaframma, focale in mm: frazioni (numeratore, denominatore).
    pub exposure: Option<(u32, u32)>,
    pub fnumber: Option<(u32, u32)>,
    pub focal: Option<(u32, u32)>,
    pub iso: Option<u32>,
    /// Latitudine e longitudine in milionesimi di grado; altitudine in metri.
    pub gps: Option<(i32, i32)>,
    pub alt: Option<i32>,
    /// Volti trovati: (x, y, lato) in millesimi della larghezza; `None` finché non si è cercato.
    pub faces: Option<alloc::vec::Vec<(u16, u16, u16)>>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Refused {
    /// Non è un'immagine che sappiamo leggere.
    Format,
    /// Troppi pixel per la memoria di questo sistema (`MAX_PIXELS`).
    TooBig,
}

/// Oltre questi pixel la foto non si decodifica (la memoria è poca): 16 Mpx.
pub const MAX_PIXELS: u32 = 16_000_000;
/// Lato lungo della copia tenuta in memoria.
pub const MAX_SIDE: i32 = 1280;

/// "AAAA:MM:GG hh:mm:ss" → (anno, mese 0-11, giorno, ore, minuti).
fn shot_of(s: &str) -> Option<(u32, u32, u32, u32, u32)> {
    let n = |a: usize, b: usize| s.get(a..b)?.parse::<u32>().ok();
    let (y, m, d, h, mi) = (n(0, 4)?, n(5, 7)?, n(8, 10)?, n(11, 13)?, n(14, 16)?);
    ((1..=12).contains(&m) && (1..=31).contains(&d) && y >= 1970).then_some((y, m - 1, d, h, mi))
}

fn micro(x: f64) -> i32 {
    (x * 1_000_000.0 + if x < 0.0 { -0.5 } else { 0.5 }) as i32
}

fn code(e: &str) -> bool {
    matches!(e, "rs" | "c" | "h" | "cpp" | "py" | "js" | "ts" | "sh" | "css" | "java" | "go" | "pyw" | "pl" | "rb" | "tcl" | "lua" | "php")
}

/// Il nome dice che è un file di testo, in qualunque codifica.
pub fn di_testo(name: &str) -> bool {
    let e = name.rsplit_once('.').map_or(String::new(), |x| x.1.to_ascii_lowercase());
    code(&e) || matches!(e.as_str(), "txt" | "md" | "csv" | "ics" | "vcf" | "log" | "ini" | "conf" | "canvas" | "hbase" | "diapason" | "html" | "htm" | "xml" | "json" | "yaml" | "yml" | "toml" | "svg")
}

/// Aggiunge un file vero (byte) nella cartella `dir`, col tipo che dicono nome e contenuto: foto,
/// testo, documento Rich, o byte per le app d'ufficio e gli archivi.
pub fn add_file(fs: &mut Fs, dir: Id, name: &str, data: alloc::vec::Vec<u8>, mtime: u32) -> Id {
    if let Ok(id) = import_photo(fs, dir, name, &data, mtime) {
        return id;
    }
    let ext = name.rsplit_once('.').map_or(String::new(), |x| x.1.to_ascii_lowercase());
    let size = data.len() as u64;
    let kind = match ext.as_str() {
        e if e == "hdoc" || di_testo(name) => match String::from_utf8(data) {
            Ok(t) if e == "hdoc" => Kind::Rich(t),
            Ok(t) if code(e) => Kind::Code(t),
            Ok(t) => Kind::Text(t),
            Err(b) => Kind::Office(b.into_bytes()),
        },
        _ => Kind::Office(data),
    };
    fs.add(dir, name, kind, size, mtime)
}

pub(crate) fn bitmap(img: prisma::Image) -> Bitmap {
    Bitmap { w: img.w as i32, h: img.h as i32, px: img.px.into() }
}

/// `b` rimpicciolita, se serve, perché il lato lungo stia in `lato`.
pub(crate) fn entro(b: Bitmap, lato: i32) -> Bitmap {
    let l = b.w.max(b.h);
    if l <= lato {
        return b;
    }
    b.downscale((b.w * lato / l).max(1), (b.h * lato / l).max(1))
}

/// I pixel di un file immagine, dritti secondo l'EXIF, con l'EXIF.
pub(crate) fn apri(data: &[u8]) -> Result<(Bitmap, Option<jpeg::Exif>), Refused> {
    let info = prisma::probe::probe(data).filter(|i| i.kind == prisma::probe::Kind::Image).ok_or(Refused::Format)?;
    if info.w.saturating_mul(info.h) > MAX_PIXELS {
        return Err(Refused::TooBig);
    }
    let ex = jpeg::exif(data);
    let mut b = bitmap(image::decode(data).map_err(|_| Refused::Format)?);
    let q = match ex.as_ref().map_or(1, |e| e.orientation) {
        3 => 2,
        6 => 1,
        8 => 3,
        _ => 0,
    };
    if q != 0 {
        b = crate::apps::photos::rotate(&b, q);
    }
    Ok((b, ex))
}

pub(crate) fn meta_di(e: jpeg::Exif) -> PhotoMeta {
    PhotoMeta {
        shot: shot_of(&e.date),
        make: e.make,
        model: e.model,
        exposure: e.exposure,
        fnumber: e.fnumber,
        focal: e.focal,
        iso: e.iso,
        gps: e.gps.map(|(la, lo)| (micro(la), micro(lo))),
        alt: e.altitude.map(|a| a as i32),
        faces: None,
    }
}

/// Aggiunge la foto `name` (byte del file) nella cartella `dir`. `mtime` = minuti dal 1/1/2026 del file.
pub fn import_photo(fs: &mut Fs, dir: Id, name: &str, data: &[u8], mtime: u32) -> Result<Id, Refused> {
    let (mut b, ex) = apri(data)?;
    let (w, h) = (b.w as u32, b.h as u32);
    b = entro(b, MAX_SIDE);
    fs.captures.push(b);
    let cap = fs.captures.len() as u32;
    let id = fs.add(dir, name, Kind::Image { scene: crate::art::Scene::Mountains, seed: 0, w, h, cap }, data.len() as u64, mtime);
    let m = ex.map(meta_di).unwrap_or_default();
    fs.meta.insert(id, m);
    // Il file vero va tenuto finché non è sul disco: in memoria c'è la copia ridotta.
    if fs.disco.is_some() && fs.is_within(id, fs.home) {
        fs.originali.insert(id, data.into());
    }
    Ok(id)
}

/// Dal nome è una foto che il sistema sa mostrare.
pub(crate) fn di_foto(name: &str) -> bool {
    ["jpg", "jpeg", "png", "webp", "gif", "bmp"].contains(&crate::app::estensione(name).as_str())
}

/// Il file `id` l'ha scritto un programma: se è una foto torna a vedersi come una foto, e il file resta il suo.
pub(crate) fn torna_foto(fs: &mut Fs, id: Id) {
    if !fs.exists(id) || !matches!(fs.node(id).kind, Kind::Office(_)) {
        return;
    }
    let n = fs.node_mut(id);
    let Kind::Office(b) = core::mem::replace(&mut n.kind, Kind::Doc) else { return };
    let (dir, nome, mtime) = (n.parent, n.name.clone(), n.mtime);
    match import_photo(fs, dir, &nome, &b, mtime) {
        Ok(tmp) => {
            fs.prendi(id, tmp);
            fs.originali.insert(id, b);
        }
        Err(_) => fs.node_mut(id).kind = Kind::Office(b),
    }
}

/// Una foto di cui restano solo i pixel (un'istantanea appena fatta, un esempio, un sistema senza disco) torna un file: ai
/// programmi installati serve quello.
pub(crate) fn rifai(fs: &mut Fs, id: Id) {
    if fs.get(id).is_some_and(|n| matches!(n.kind, Kind::Image { .. })) && !fs.is_remote(id) && !fs.originali.contains_key(&id) {
        let f = match crate::app::estensione(&fs.node(id).name).as_str() {
            "png" => image::Format::Png,
            "gif" => image::Format::Gif,
            "bmp" => image::Format::Bmp,
            _ => image::Format::Jpeg,
        };
        if let Some(b) = file_a(fs, id, f, 4096, 92) {
            fs.originali.insert(id, b);
        }
    }
}

/// La foto `id` come file JPEG da mandare (lato lungo al più 1024 px): nome e byte. Anche le foto generate
/// di esempio si possono mandare (si disegnano a quella misura).
pub fn jpeg_of(fs: &Fs, id: Id) -> Option<(String, alloc::vec::Vec<u8>)> {
    let bytes = file_of(fs, id, image::Format::Jpeg)?;
    let mut name = fs.node(id).name.clone();
    if !(name.ends_with(".jpg") || name.ends_with(".jpeg")) {
        name = name.rsplit_once('.').map_or(name.clone(), |(a, _)| a.into()) + ".jpg";
    }
    Some((name, bytes))
}

/// La foto `id` come file nel formato `f` (lato lungo al più 1024 px): per mandarla e per gli archivi.
pub fn file_of(fs: &Fs, id: Id, f: image::Format) -> Option<alloc::vec::Vec<u8>> {
    file_a(fs, id, f, 1024, 75)
}

/// Come `file_of`, col lato lungo al più `lato` e la qualità `q`.
fn file_a(fs: &Fs, id: Id, f: image::Format, lato: i32, q: u8) -> Option<alloc::vec::Vec<u8>> {
    let Kind::Image { scene, seed, w, h, cap } = fs.node(id).kind else { return None };
    let mut b = if cap > 0 {
        crate::foto_casa::pixel(fs, id, cap, lato)?.into_owned()
    } else {
        let k = lato.min(w.max(h) as i32).max(16);
        let (bw, bh) = if w >= h { (k, (k * h as i32 / w.max(1) as i32).max(1)) } else { ((k * w as i32 / h.max(1) as i32).max(1), k) };
        crate::art::photo(scene, seed, bw, bh, 0)
    };
    if b.w.max(b.h) > lato {
        let k = lato * 1000 / b.w.max(b.h);
        b = b.downscale((b.w * k / 1000).max(1), (b.h * k / 1000).max(1));
    }
    image::encode(&prisma::Image { w: b.w as u32, h: b.h as u32, px: b.px.into_vec() }, f, q).ok()
}

/// Cerca i volti nelle foto vere non ancora esaminate (sul dispositivo, `prisma::face`). Torna quante foto ha
/// esaminato. L'immagine si riduce a 480 px di lato lungo: basta al rilevatore e costa poco.
pub fn find_faces(fs: &mut Fs) -> usize {
    let todo: alloc::vec::Vec<Id> = fs.meta.iter().filter(|(_, m)| m.faces.is_none()).map(|(&i, _)| i).collect();
    for &id in &todo {
        let Kind::Image { cap, .. } = fs.node(id).kind else { continue };
        let mut found = alloc::vec::Vec::new();
        // Fino a 400 basta la miniatura: non si rileggono migliaia di foto.
        if let Some(b) = crate::foto_casa::pixel(fs, id, cap, 400).map(|b| b.into_owned()) {
            let b = entro(b, 480);
            let img = prisma::Image { w: b.w as u32, h: b.h as u32, px: b.px.to_vec() };
            for f in prisma::face::detect(&img, 3) {
                found.push((f.x as u64 * 1000 / b.w as u64, f.y as u64 * 1000 / b.w as u64, f.size as u64 * 1000 / b.w as u64));
            }
        }
        let found = found.into_iter().map(|(x, y, s)| (x as u16, y as u16, s as u16)).collect();
        if let Some(m) = fs.meta.get_mut(&id) {
            m.faces = Some(found);
        }
    }
    todo.len()
}
