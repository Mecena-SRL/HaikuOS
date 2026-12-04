//! Fumetti e manga, con le idee di Komikku (GPL: solo le idee, nessun codice):
//!  - fonti locali: CBZ (zip, anche con `ComicInfo.xml`), cartelle di immagini, EPUB a
//!    immagini, PDF di scansioni (immagini JPEG o Flate delle pagine). CBR (RAR) no: è un
//!    formato chiuso, si spiega e si consiglia di convertirlo in CBZ; CB7 neanche;
//!  - le pagine restano codificate (JPEG, PNG, GIF, WebP lossless…): si decodificano con
//!    `prisma::image::decode` solo quelle a schermo e le prossime;
//!  - ordine di lettura (manga da destra, fumetto da sinistra, verticale, webtoon), pagine
//!    affiancate, adattamento allo schermo, rifilo automatico dei margini bianchi;
//!  - serie: la cartella che raccoglie i capitoli.
use super::epub::{self, attr, entities, tokens, Tok, Zip};
use alloc::{format, string::String, vec, vec::Vec};
use core::cmp::Ordering;
use prisma::Image;

/// Fumetti d'esempio (disegnati per HaikuOS da `tools/gen-fumetti.py`): percorso sotto
/// `Documenti/`. Le cartelle di immagini sono CBZ da spacchettare (`unpack`).
pub const DEMO: &[(&str, &[u8])] = &[
    ("Fumetti/Gatto Nebbia/Capitolo 1.cbz", include_bytes!("demo/nebbia-1.cbz")),
    ("Fumetti/Gatto Nebbia/Capitolo 2.cbz", include_bytes!("demo/nebbia-2.cbz")),
    ("Fumetti/Pixel e il faro.cbz", include_bytes!("demo/pixel.cbz")),
    ("Fumetti/Su per la torre/", include_bytes!("demo/torre.cbz")),
    ("Riviste/Haiku Magazine 1.pdf", include_bytes!("demo/magazine.pdf")),
];

/// Solo nel catalogo di prova (si scarica dalla vista Esplora).
pub const DEMO_EXTRA: &[(&str, &[u8])] = &[("Gatto Nebbia/Capitolo 3.cbz", include_bytes!("demo/nebbia-3.cbz"))];

const IMAGES: [&str; 11] = ["jpg", "jpeg", "png", "gif", "webp", "bmp", "qoi", "tga", "ppm", "pgm", "pam"];

fn ext(name: &str) -> &str {
    name.rsplit_once('.').map_or("", |e| e.1)
}
pub fn is_image(name: &str) -> bool {
    IMAGES.iter().any(|e| e.eq_ignore_ascii_case(ext(name)))
}
/// Archivi di fumetti per estensione.
pub fn is_comic(name: &str) -> bool {
    ["cbz", "cbr", "cb7"].iter().any(|e| e.eq_ignore_ascii_case(ext(name)))
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Comic {
    pub title: String,
    pub series: String,
    /// Numero del capitolo o volume (da ComicInfo o dal nome).
    pub number: Option<f32>,
    pub writer: String,
    pub summary: String,
    pub genres: Vec<String>,
    /// Manga da leggere da destra (`ComicInfo` `Manga=YesAndRightToLeft`), se si sa.
    pub rtl: Option<bool>,
    /// Pagine codificate, in ordine.
    pub pages: Vec<Vec<u8>>,
}

/// Apre un fumetto dai byte: CBZ, EPUB a immagini o PDF. `name` dà titolo e numero.
pub fn open(name: &str, b: &[u8]) -> Result<Comic, String> {
    let mut c = match b {
        [b'R', b'a', b'r', b'!', ..] => return Err("CBR: è un archivio RAR, formato chiuso che HaikuOS non apre. Convertilo in CBZ (zip) / RAR is proprietary".into()),
        [b'7', b'z', 0xBC, 0xAF, ..] => return Err("CB7 (7-Zip) non è supportato: convertilo in CBZ / 7z unsupported".into()),
        [b'%', b'P', b'D', b'F', ..] => Comic { pages: super::pdf::images(b), ..Default::default() },
        [b'P', b'K', ..] => {
            let z = Zip::open(b).ok_or("archivio zip rovinato / bad zip")?;
            if z.names.iter().any(|n| n.0 == "META-INF/container.xml") { epub_pages(&z)? } else { cbz(&z) }
        }
        _ => return Err("non è un fumetto / not a comic".into()),
    };
    if c.pages.is_empty() {
        return Err("nessuna immagine / no images".into());
    }
    let stem = super::stem(name);
    if c.title.is_empty() {
        c.title = stem.into();
    }
    c.number = c.number.or_else(|| number(stem));
    Ok(c)
}

/// Fumetto da una cartella di immagini (nome, byte): ordine naturale dei nomi.
pub fn from_images(title: &str, mut files: Vec<(String, Vec<u8>)>) -> Comic {
    files.retain(|f| is_image(&f.0));
    files.sort_by(|a, b| natural(&a.0, &b.0));
    Comic { title: title.into(), number: number(title), pages: files.into_iter().map(|f| f.1).collect(), ..Default::default() }
}

fn cbz(z: &Zip) -> Comic {
    let mut names: Vec<&str> = z.names.iter().map(|n| n.0.as_str()).filter(|n| is_image(n) && !n.starts_with("__MACOSX") && !n.rsplit('/').next().unwrap_or("").starts_with('.')).collect();
    names.sort_by(|a, b| natural(a, b));
    let mut c = Comic { pages: names.iter().filter_map(|n| z.get(n)).collect(), ..Default::default() };
    if let Some(x) = z.names.iter().find(|n| n.0.eq_ignore_ascii_case("ComicInfo.xml")).and_then(|n| z.text(&n.0)) {
        info(&x, &mut c);
    }
    c
}

/// `ComicInfo.xml` (lo schema di ComicRack, usato da tutti): titolo, serie, numero, autore,
/// trama, generi, verso di lettura.
pub fn info(x: &str, c: &mut Comic) {
    let mut field = "";
    for t in tokens(x) {
        match t {
            Tok::Open(n, _, false) => field = n,
            Tok::Close(_) => field = "",
            Tok::Text(v) => {
                let v = entities(v.trim());
                match field {
                    "Title" => c.title = v,
                    "Series" => c.series = v,
                    "Number" => c.number = v.replace(',', ".").parse().ok(),
                    "Writer" => c.writer = v,
                    "Summary" => c.summary = v,
                    "Genre" => c.genres = v.split(',').map(|g| g.trim().into()).filter(|g: &String| !g.is_empty()).collect(),
                    "Manga" => c.rtl = Some(v == "YesAndRightToLeft"),
                    _ => {}
                }
            }
            _ => {}
        }
    }
}

/// EPUB a immagini (fumetti a impaginazione fissa): la prima immagine di ogni pagina.
fn epub_pages(z: &Zip) -> Result<Comic, String> {
    let p = epub::package(z)?;
    let mut c = Comic { title: p.title, writer: p.author, ..Default::default() };
    let mut text = 0;
    for f in &p.spine {
        let Some(x) = z.text(f) else { continue };
        let dir = f.rsplit_once('/').map_or("", |d| d.0);
        let mut found = false;
        for t in tokens(&x) {
            match t {
                Tok::Open("img" | "image", a, _) if !found => {
                    if let Some(b) = attr(a, "src").or_else(|| attr(a, "href")).and_then(|s| z.get(&epub::join(dir, &s))) {
                        c.pages.push(b);
                        found = true;
                    }
                }
                Tok::Text(t) => text += t.trim().len(),
                _ => {}
            }
        }
    }
    // un libro con qualche illustrazione non è un fumetto
    if c.pages.len() * 400 < text {
        return Err("EPUB di testo, non a immagini / text EPUB".into());
    }
    Ok(c)
}

/// Ordine naturale: «pagina 2» prima di «pagina 10», senza maiuscole.
pub fn natural(a: &str, b: &str) -> Ordering {
    let (mut x, mut y) = (a.chars().peekable(), b.chars().peekable());
    loop {
        match (x.peek().copied(), y.peek().copied()) {
            (None, None) => return Ordering::Equal,
            (None, _) => return Ordering::Less,
            (_, None) => return Ordering::Greater,
            (Some(c), Some(d)) if c.is_ascii_digit() && d.is_ascii_digit() => {
                let num = |it: &mut core::iter::Peekable<core::str::Chars>| {
                    let mut n = 0u64;
                    while let Some(k) = it.peek().and_then(|c| c.to_digit(10)) {
                        n = n.saturating_mul(10).saturating_add(k as u64);
                        it.next();
                    }
                    n
                };
                match num(&mut x).cmp(&num(&mut y)) {
                    Ordering::Equal => {}
                    o => return o,
                }
            }
            (Some(c), Some(d)) => {
                match c.to_lowercase().cmp(d.to_lowercase()) {
                    Ordering::Equal => {}
                    o => return o,
                }
                x.next();
                y.next();
            }
        }
    }
}

/// Numero del capitolo dal nome: l'ultimo numero («Vol. 2 Cap. 12.5» → 12.5).
pub fn number(name: &str) -> Option<f32> {
    let b = name.as_bytes();
    let e = b.iter().rposition(u8::is_ascii_digit)? + 1;
    let mut s = e;
    while s > 0 && (b[s - 1].is_ascii_digit() || b[s - 1] == b'.' && s > 1 && b[s - 2].is_ascii_digit()) {
        s -= 1;
    }
    name[s..e].parse().ok()
}

/// Larghezza e altezza dall'intestazione, senza decodificare (JPEG, PNG, GIF, WebP, PNM, BMP).
pub fn dims(b: &[u8]) -> Option<(u32, u32)> {
    let be = |i: usize| Some(u16::from_be_bytes([*b.get(i)?, *b.get(i + 1)?]) as u32);
    let le = |i: usize| Some(u16::from_le_bytes([*b.get(i)?, *b.get(i + 1)?]) as u32);
    let be32 = |i: usize| Some(be(i)? << 16 | be(i + 2)?);
    match b {
        [0x89, b'P', b'N', b'G', ..] => Some((be32(16)?, be32(20)?)),
        [b'G', b'I', b'F', ..] => Some((le(6)?, le(8)?)),
        [b'B', b'M', ..] => Some((le(18)?, le(22)?)),
        [0xFF, 0xD8, ..] => {
            let mut i = 2;
            while i + 9 < b.len() {
                if b[i] != 0xFF {
                    i += 1;
                    continue;
                }
                let m = b[i + 1];
                if matches!(m, 0xC0..=0xCF) && !matches!(m, 0xC4 | 0xC8 | 0xCC) {
                    return Some((be(i + 7)?, be(i + 5)?));
                }
                i += 2 + if matches!(m, 0xD0..=0xD9 | 0x01 | 0xFF) { 0 } else { be(i + 2)? as usize };
            }
            None
        }
        [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', b'V', b'P', b'8', k, ..] => match k {
            b'L' => {
                let v = u32::from_le_bytes([*b.get(21)?, *b.get(22)?, *b.get(23)?, *b.get(24)?]);
                Some(((v & 0x3FFF) + 1, (v >> 14 & 0x3FFF) + 1))
            }
            b'X' => Some(((le(24)? | (*b.get(26)? as u32) << 16) + 1, (le(27)? | (*b.get(29)? as u32) << 16) + 1)),
            _ => Some((le(26)? & 0x3FFF, le(28)? & 0x3FFF)),
        },
        [b'P', b'4'..=b'6', ..] => {
            let mut it = b[2..b.len().min(64)].split(u8::is_ascii_whitespace).filter(|w| !w.is_empty());
            let n = |w: &[u8]| core::str::from_utf8(w).ok()?.parse().ok();
            Some((n(it.next()?)?, n(it.next()?)?))
        }
        _ => None,
    }
}

// ---------------------------------------------------------------- ordine di lettura

/// Modi di lettura (come Komikku).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum Mode {
    /// Manga: si legge da destra a sinistra.
    #[default]
    Rtl,
    Ltr,
    /// Pagine una sotto l'altra, una alla volta.
    Vertical,
    /// Striscia continua che scorre (fumetti coreani, strisce).
    Webtoon,
}
pub const MODES: [&str; 4] = ["Da destra a sinistra", "Da sinistra a destra", "Verticale", "Webtoon"];

impl Mode {
    pub fn from(i: u8) -> Mode {
        [Mode::Rtl, Mode::Ltr, Mode::Vertical, Mode::Webtoon][i as usize % 4]
    }
    pub fn paged(self) -> bool {
        matches!(self, Mode::Rtl | Mode::Ltr)
    }
}

/// Adattamento della pagina alla finestra.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum Fit {
    /// Tutta la pagina visibile.
    #[default]
    Screen,
    Width,
    Height,
    /// Un pixel dell'immagine per punto.
    Original,
}
pub const FITS: [&str; 4] = ["Schermo", "Larghezza", "Altezza", "Originale"];

impl Fit {
    pub fn from(i: u8) -> Fit {
        [Fit::Screen, Fit::Width, Fit::Height, Fit::Original][i as usize % 4]
    }
}

/// Dimensioni a schermo di un'immagine `iw`×`ih` in una vista `vw`×`vh`.
pub fn fit(iw: u32, ih: u32, vw: u32, vh: u32, f: Fit) -> (u32, u32) {
    let (iw, ih) = (iw.max(1) as u64, ih.max(1) as u64);
    let (vw, vh) = (vw as u64, vh as u64);
    let by_w = (vw, ih * vw / iw);
    let by_h = (iw * vh / ih, vh);
    let (w, h) = match f {
        Fit::Screen if iw * vh > ih * vw => by_w,
        Fit::Screen | Fit::Height => by_h,
        Fit::Width => by_w,
        Fit::Original => (iw, ih),
    };
    (w.max(1) as u32, h.max(1) as u32)
}

/// Gruppi di pagine mostrati insieme, in ordine di lettura. A due pagine la copertina (se
/// `cover`), le pagine già larghe (doppie) e l'ultima rimasta sola stanno da sole.
pub fn spreads(wide: &[bool], double: bool, cover: bool) -> Vec<Vec<usize>> {
    let (n, mut i, mut out) = (wide.len(), 0, Vec::new());
    while i < n {
        if !double || wide[i] || (cover && i == 0) || i + 1 >= n || wide[i + 1] {
            out.push(vec![i]);
            i += 1;
        } else {
            out.push(vec![i, i + 1]);
            i += 2;
        }
    }
    out
}

/// Il gruppo che contiene la pagina `page`.
pub fn spread_of(s: &[Vec<usize>], page: usize) -> usize {
    s.iter().position(|g| g.contains(&page)).unwrap_or(s.len().saturating_sub(1))
}

/// Le pagine di un gruppo da sinistra a destra sullo schermo: nei manga la prima sta a destra.
pub fn on_screen(group: &[usize], m: Mode) -> Vec<usize> {
    let mut v = group.to_vec();
    if m == Mode::Rtl {
        v.reverse();
    }
    v
}

/// Dove porta un clic o una freccia sul lato sinistro (`left`) o destro: nei manga il lato
/// sinistro va avanti. Nei modi verticali sinistra/destra valgono come su/giù.
pub fn step(m: Mode, left: bool) -> i32 {
    if (m == Mode::Rtl) == left { 1 } else { -1 }
}

/// Riquadro del contenuto (x, y, w, h) senza i margini bianchi o neri della scansione.
/// Il colore del margine è quello dell'angolo, se è quasi bianco o quasi nero; una riga o
/// colonna è margine se meno dell'1% dei pixel se ne scosta più di `tol` (la polvere non
/// conta). Non si toglie più di un quarto per lato: le tavole chiare restano intere.
pub fn trim(img: &Image, tol: u8) -> (u32, u32, u32, u32) {
    let (w, h) = (img.w as usize, img.h as usize);
    if w < 8 || h < 8 {
        return (0, 0, img.w, img.h);
    }
    let lum = |p: u32| ((p >> 16 & 255) * 3 + (p >> 8 & 255) * 6 + (p & 255)) / 10;
    let bg = lum(img.px[0]);
    if (40..=215).contains(&bg) {
        return (0, 0, img.w, img.h);
    }
    let off = |x: usize, y: usize| lum(img.px[y * w + x]).abs_diff(bg) > tol as u32;
    let row = |y: usize| (0..w).filter(|&x| off(x, y)).count() > w / 100;
    let col = |x: usize| (0..h).filter(|&y| off(x, y)).count() > h / 100;
    let top = (0..h / 4).find(|&y| row(y)).unwrap_or(h / 4);
    let bot = (h - h / 4..h).rev().find(|&y| row(y)).map_or(h - h / 4, |y| y + 1);
    let left = (0..w / 4).find(|&x| col(x)).unwrap_or(w / 4);
    let right = (w - w / 4..w).rev().find(|&x| col(x)).map_or(w - w / 4, |x| x + 1);
    (left as u32, top as u32, (right - left) as u32, (bot - top) as u32)
}

// ---------------------------------------------------------------- serie

/// Cartelle che raccolgono fumetti: le serie sono le loro sottocartelle.
pub const ROOTS: [&str; 4] = ["Fumetti", "Manga", "Comics", "Webtoon"];

/// Serie di un capitolo (percorso del file o della cartella di immagini): la cartella che lo
/// contiene, se non è una radice dei fumetti; altrimenti il capitolo fa serie da solo.
pub fn series_key(path: &str) -> String {
    let p = path.trim_end_matches('/');
    match p.rsplit_once('/') {
        Some((dir, _)) if !ROOTS.iter().any(|r| dir.rsplit('/').next() == Some(*r)) && ROOTS.iter().any(|r| dir.split('/').any(|d| d == *r)) => dir.into(),
        _ => p.into(),
    }
}

// ---------------------------------------------------------------- CBZ

/// Zip «stored» (senza compressione: le immagini sono già compresse), con CRC veri.
pub fn write_cbz(files: &[(&str, &[u8])]) -> Vec<u8> {
    let (mut out, mut dir) = (Vec::new(), Vec::new());
    for (name, data) in files {
        let crc = prisma::image::zlib::crc32(0, data);
        let off = out.len() as u32;
        let head = |sig: &[u8], central: bool| {
            let mut h = sig.to_vec();
            if central {
                h.extend([20, 0]);
            }
            h.extend([20, 0, 0, 0, 0, 0, 0, 0, 0x21, 0]);
            h.extend(crc.to_le_bytes());
            h.extend((data.len() as u32).to_le_bytes());
            h.extend((data.len() as u32).to_le_bytes());
            h.extend((name.len() as u16).to_le_bytes());
            h.extend([0, 0]);
            if central {
                h.extend([0; 10]);
                h.extend(off.to_le_bytes());
            }
            h.extend(name.as_bytes());
            h
        };
        out.extend(head(b"PK\x03\x04", false));
        out.extend_from_slice(data);
        dir.extend(head(b"PK\x01\x02", true));
    }
    let (at, n) = (out.len() as u32, files.len() as u16);
    out.extend(&dir);
    out.extend(b"PK\x05\x06\0\0\0\0");
    out.extend(n.to_le_bytes());
    out.extend(n.to_le_bytes());
    out.extend((dir.len() as u32).to_le_bytes());
    out.extend(at.to_le_bytes());
    out.extend([0, 0]);
    out
}

/// Spacchetta un CBZ: (nome, byte) delle immagini, in ordine naturale.
pub fn unpack(b: &[u8]) -> Vec<(String, Vec<u8>)> {
    let Some(z) = Zip::open(b) else { return Vec::new() };
    let mut v: Vec<(String, Vec<u8>)> = z.names.iter().filter(|n| is_image(&n.0)).filter_map(|n| Some((n.0.rsplit('/').next()?.into(), z.get(&n.0)?))).collect();
    v.sort_by(|a, b| natural(&a.0, &b.0));
    v
}

/// Riassunto per gli agenti.
pub fn describe(c: &Comic) -> String {
    let n = c.number.map_or(String::new(), |n| format!(" n. {n}"));
    let dir = match c.rtl {
        Some(true) => " · manga (da destra)",
        Some(false) => " · da sinistra",
        None => "",
    };
    format!("{}{n}{}{} · {} pagine{dir}", c.title, if c.series.is_empty() { String::new() } else { format!(" ({})", c.series) }, if c.writer.is_empty() { String::new() } else { format!(" — {}", c.writer) }, c.pages.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png(w: u32, h: u32, f: impl Fn(u32, u32) -> u32) -> Vec<u8> {
        let mut im = Image::new(w, h);
        for y in 0..h {
            for x in 0..w {
                im.px[(y * w + x) as usize] = f(x, y);
            }
        }
        prisma::image::encode(&im, prisma::image::Format::Png, 0).unwrap()
    }

    #[test]
    fn cbz_roundtrip() {
        let (a, b) = (png(4, 6, |_, _| 0xFFFF0000), png(12, 6, |_, _| 0xFF00FF00));
        let info = b"<?xml version='1.0'?><ComicInfo><Title>Il faro</Title><Series>Pixel</Series><Number>3</Number><Writer>Ivan &amp; Marta</Writer><Genre>Avventura, Mare</Genre><Manga>YesAndRightToLeft</Manga></ComicInfo>";
        let z = write_cbz(&[("p10.png", &b), ("p2.png", &a), ("ComicInfo.xml", info), ("__MACOSX/p1.png", &a), ("note.txt", b"x")]);
        let c = open("Capitolo 7.cbz", &z).unwrap();
        assert_eq!(c.pages, [a.clone(), b.clone()], "ordine naturale, niente file estranei");
        assert_eq!((c.title.as_str(), c.series.as_str(), c.number, c.writer.as_str(), c.rtl), ("Il faro", "Pixel", Some(3.0), "Ivan & Marta", Some(true)));
        assert_eq!(c.genres, ["Avventura", "Mare"]);
        assert_eq!(dims(&c.pages[1]), Some((12, 6)));
        assert_eq!(prisma::image::decode(&c.pages[0]).unwrap().w, 4);
        // senza ComicInfo: titolo e numero dal nome
        let plain = open("x.cbz", &write_cbz(&[("1.png", &a)])).unwrap();
        assert_eq!((plain.title.as_str(), plain.number), ("x", None));
        assert_eq!(unpack(&z).len(), 3);
        // RAR e 7z: rifiutati con una spiegazione
        assert!(open("a.cbr", b"Rar!\x1a\x07\x00").unwrap_err().contains("RAR"));
        assert!(open("a.cb7", b"7z\xBC\xAF\x27\x1C").unwrap_err().contains("CB7"));
        assert!(open("a.cbz", &write_cbz(&[("a.txt", b"x")])).is_err());
        for bad in [&b"PK"[..], b"", b"PK\x05\x06"] {
            assert!(open("x.cbz", bad).is_err());
        }
    }

    #[test]
    fn demo_comics() {
        for (p, b) in DEMO.iter().chain(DEMO_EXTRA) {
            let c = if p.ends_with('/') { from_images(p, unpack(b)) } else { open(p, b).unwrap() };
            assert!(c.pages.len() >= 3, "{p}");
            for pg in &c.pages {
                let (w, h) = dims(pg).unwrap_or_else(|| panic!("{p}"));
                assert!(w >= 200 && h >= 200, "{p}");
                let im = prisma::image::decode(pg).unwrap_or_else(|e| panic!("{p}: {e:?}"));
                assert_eq!((im.w, im.h), (w, h), "{p}");
            }
        }
        let c = open("Capitolo 1.cbz", DEMO[0].1).unwrap();
        assert_eq!((c.series.as_str(), c.rtl, c.number), ("Gatto Nebbia", Some(true), Some(1.0)));
    }

    #[test]
    fn natural_order_and_numbers() {
        let mut v = ["p10", "P2", "p1", "a", "p2b"];
        v.sort_by(|a, b| natural(a, b));
        assert_eq!(v, ["a", "p1", "P2", "p2b", "p10"]);
        assert_eq!(number("Vol. 2 Cap. 12.5"), Some(12.5));
        assert_eq!(number("Capitolo 3"), Some(3.0));
        assert_eq!(number("Prologo"), None);
        assert_eq!(number("1."), Some(1.0));
    }

    #[test]
    fn reading_order() {
        // copertina sola, coppie, pagina larga sola, l'ultima sola
        let wide = [false, false, false, true, false, false, false];
        let s = spreads(&wide, true, true);
        assert_eq!(s, [vec![0], vec![1, 2], vec![3], vec![4, 5], vec![6]]);
        assert_eq!(spreads(&wide, true, false)[0], [0, 1]);
        assert_eq!(spreads(&wide, false, true).len(), 7);
        assert_eq!(spread_of(&s, 5), 3);
        // manga: la prima pagina del gruppo a destra, il lato sinistro va avanti
        assert_eq!(on_screen(&s[1], Mode::Rtl), [2, 1]);
        assert_eq!(on_screen(&s[1], Mode::Ltr), [1, 2]);
        assert_eq!((step(Mode::Rtl, true), step(Mode::Rtl, false)), (1, -1));
        assert_eq!((step(Mode::Ltr, true), step(Mode::Ltr, false)), (-1, 1));
        assert_eq!(step(Mode::Webtoon, false), 1);
        // adattamento
        assert_eq!(fit(1000, 1500, 800, 600, Fit::Screen), (400, 600));
        assert_eq!(fit(2000, 1000, 800, 600, Fit::Screen), (800, 400));
        assert_eq!(fit(1000, 1500, 800, 600, Fit::Width), (800, 1200));
        assert_eq!(fit(1000, 1500, 800, 600, Fit::Height), (400, 600));
        assert_eq!(fit(10, 15, 800, 600, Fit::Original), (10, 15));
    }

    #[test]
    fn margins_crop() {
        // tavola nera 60×80 su foglio bianco 100×120, con un granello di polvere nel margine
        let mut im = Image::new(100, 120);
        for (i, p) in im.px.iter_mut().enumerate() {
            let (x, y) = (i as u32 % 100, i as u32 / 100);
            *p = if (20..80).contains(&x) && (25..105).contains(&y) { 0xFF202020 } else { 0xFFFDFDFD };
        }
        im.px[5 * 100 + 5] = 0xFF000000;
        assert_eq!(trim(&im, 40), (20, 25, 60, 80));
        // margini neri
        let mut dark = Image::new(50, 50);
        for (i, p) in dark.px.iter_mut().enumerate() {
            *p = if (10..40).contains(&(i % 50)) && (5..45).contains(&(i / 50)) { 0xFFF0E0D0 } else { 0xFF050505 };
        }
        assert_eq!(trim(&dark, 40), (10, 5, 30, 40));
        // fondo a metà (foto): intatto; tutto bianco: al più un quarto per lato
        let mut mid = Image::new(40, 40);
        mid.px.fill(0xFF808080);
        assert_eq!(trim(&mid, 40), (0, 0, 40, 40));
        let mut white = Image::new(40, 40);
        white.px.fill(0xFFFFFFFF);
        assert_eq!(trim(&white, 40), (10, 10, 20, 20));
    }

    #[test]
    fn series_grouping() {
        assert_eq!(series_key("/Inizio/Documenti/Fumetti/Gatto Nebbia/Capitolo 1.cbz"), "/Inizio/Documenti/Fumetti/Gatto Nebbia");
        assert_eq!(series_key("/Inizio/Documenti/Fumetti/Pixel.cbz"), "/Inizio/Documenti/Fumetti/Pixel.cbz");
        assert_eq!(series_key("/Inizio/Documenti/Fumetti/Torre/"), "/Inizio/Documenti/Fumetti/Torre");
        assert_eq!(series_key("/Inizio/Scaricati/x.cbz"), "/Inizio/Scaricati/x.cbz");
        assert!(is_comic("a.CBZ") && !is_comic("a.zip") && is_image("p.JPG"));
    }
}
