//! Ripiego dei caratteri, per tutta la scrivania: ciò che il carattere scelto non ha si cerca nei caratteri
//! installati, poi in quelli delle pagine web (greco, cirillico, ebraico, arabo, simboli, emoji a colori) e
//! infine in cinese, giapponese e coreano, che si scompattano solo al primo ideogramma. Stesso motore del Browser
//! (`web::font`): un file rovinato dà un carattere in meno, mai un arresto.
use crate::raster::Mask;
use alloc::{rc::Rc, sync::Arc, vec::Vec};
use haiku_browser::faces::SYSTEM;
use web::font::{Face, FontSet, Want};
use web::raster::{Raster, M};
use web::svg::path::Path;

/// Cinese, giapponese, coreano (WenQuanYi Micro Hei, Apache 2.0).
static CJK: &[u8] = include_bytes!("../../fonts/CJK/Cjk.woff2");
/// Cartella in Documenti dei caratteri installati.
pub const CARTELLA: &str = "Caratteri";
/// Un file più grande di così (anche scompattato) non si apre.
pub const MASSIMO: usize = 16 << 20;

/// Il nome è quello di un file di carattere?
pub fn e_carattere(nome: &str) -> bool {
    nome.rsplit_once('.').is_some_and(|x| ["ttf", "otf", "woff", "woff2"].iter().any(|e| x.1.eq_ignore_ascii_case(e)))
}

/// Un file TTF, OTF, WOFF o WOFF2; `None` se è rovinato o non è un carattere.
pub fn apri(b: &[u8]) -> Option<web::font::Font> {
    web::font::Font::open(web::font::sfnt(b, MASSIMO)?)
}

/// I caratteri di riserva, per mostrarli in Caratteri.
pub fn di_sistema(i: usize) -> Option<web::font::Font> {
    match i {
        0 => web::font::Font::open(SYSTEM.0.iter().find(|f| f.names.contains(&"verdana"))?.files[0].3),
        1 => web::font::Font::open(SYSTEM.0.last()?.files[0].3),
        _ => apri(CJK),
    }
}

/// Voce `id` della tabella `name` di un sfnt (1 famiglia, 2 stile, 13 licenza), la prima leggibile.
pub fn nome(d: &[u8], id: u16) -> Option<alloc::string::String> {
    let u16at = |o: usize| Some(u16::from_be_bytes(d.get(o..)?.get(..2)?.try_into().ok()?));
    let n = u16at(4)? as usize;
    let r = (0..n).map(|i| 12 + 16 * i).find(|&r| d.get(r..r + 4) == Some(b"name"))?;
    let t = u32::from_be_bytes(d.get(r + 8..r + 12)?.try_into().ok()?) as usize;
    let inizio = t.checked_add(u16at(t.checked_add(4)?)? as usize)?;
    (0..u16at(t + 2)? as usize).map(|i| t + 6 + 12 * i).find_map(|r| {
        let (chi, len, da) = (u16at(r)?, u16at(r + 8)? as usize, u16at(r + 10)? as usize);
        if u16at(r + 6)? != id || !(chi == 3 || chi == 0) {
            return None;
        }
        let b = d.get(inizio + da..)?.get(..len.min(400))?;
        let s: alloc::string::String = char::decode_utf16(b.chunks_exact(2).map(|c| u16::from_be_bytes([c[0], c[1]]))).filter_map(Result::ok).filter(|c| !c.is_control()).collect();
        (!s.is_empty()).then_some(s)
    })
}

/// Un segno disegnato: la maschera nel colore del testo, gli strati a colori (`None` = colore del testo).
#[derive(Default)]
pub struct Disegno {
    pub mask: Arc<Mask>,
    pub strati: Vec<(Arc<Mask>, Option<u32>)>,
    pub adv64: i32,
}

pub struct Riserva {
    /// Normale e grassetto.
    web: [Option<Rc<Face>>; 2],
    cjk: Option<Option<web::font::Font>>,
    /// I file da cui vengono gli installati.
    pub letti: Vec<crate::fs::Id>,
    /// L'ultima versione del file system guardata.
    pub visto: u32,
    /// Caratteri aggiunti dall'utente (Caratteri → Installa).
    pub installati: Vec<Rc<web::font::Font>>,
    /// Le famiglie fra gli installati, da scegliere in Carta e Scena.
    pub famiglie: Vec<Famiglia>,
}

pub struct Famiglia {
    pub nome: alloc::string::String,
    /// Il file normale e quello in grassetto, se c'è (posti in `installati`).
    pub normale: usize,
    pub grasso: Option<usize>,
    /// L'sfnt del normale, per i PDF.
    pub sfnt: Rc<Vec<u8>>,
}

/// Emoji che di norma si vedono a colori, anche se il carattere scelto ne ha un disegno.
pub fn emoji(c: char) -> bool {
    matches!(c as u32, 0x1f000..=0x1faff | 0x2600..=0x26ff if c as u32 >= 0x1f000 || "☀☔☕♨⚡⚽⚾⛄⛅⛔⛪⛲⛳⛵⛺⛽".contains(c))
}

/// Segni che si attaccano a quello prima senza occupare posto.
fn attaccato(c: char) -> bool {
    web::font::joiner(c) || matches!(c, '\u{1f3fb}'..='\u{1f3ff}' | '\u{20e3}')
}

/// Quante lettere di `s` (che comincia da `primo`) formano un segno solo: emoji con tono, famiglie unite, bandiere.
pub fn grappolo(primo: char, resto: &str) -> usize {
    let (mut n, mut v) = (1, resto.chars().peekable());
    let bandiera = |c: char| matches!(c, '\u{1f1e6}'..='\u{1f1ff}');
    if bandiera(primo) && v.peek().is_some_and(|&c| bandiera(c)) {
        return 2;
    }
    while let Some(&c) = v.peek() {
        if !attaccato(c) {
            break;
        }
        v.next();
        n += 1;
        if c == '\u{200d}' && v.next().is_some() {
            n += 1;
        }
    }
    n
}

fn ideogramma(c: char) -> bool {
    matches!(c as u32, 0x2e80..=0x9fff | 0xac00..=0xd7a3 | 0xf900..=0xfaff | 0xfe30..=0xfe4f | 0xff00..=0xffef)
}

/// Il contorno (in em, penna nell'origine) a `px` pixel, con la linea di base a `base` e la penna a `x`.
pub fn maschera(path: &Path, px: f32, x: f32, base: i32) -> Arc<Mask> {
    let m: M = [px, 0.0, 0.0, px, x, base as f32];
    let Some(b) = path.bounds(&m) else { return Arc::default() };
    let (ox, oy) = (b[0] as i32 - 2, b[1] as i32 - 2);
    let (w, h) = (b[2] as i32 - ox + 3, b[3] as i32 - oy + 3);
    if w <= 0 || h <= 0 || w > 2048 || h > 2048 {
        return Arc::default();
    }
    let mut r = Raster::new(w as usize, h as usize);
    path.pour(&mut r, &[px, 0.0, 0.0, px, x - ox as f32, (base - oy) as f32]);
    let v = r.mask(ox, oy);
    Arc::new(Mask::new(v.ox, v.oy, v.w, v.h, v.a))
}

impl Riserva {
    pub const fn nuova() -> Riserva {
        Riserva { web: [None, None], cjk: None, letti: Vec::new(), visto: u32::MAX, installati: Vec::new(), famiglie: Vec::new() }
    }

    fn web(&mut self, grasso: bool) -> Rc<Face> {
        self.web[grasso as usize]
            .get_or_insert_with(|| {
                let w = Want { families: Rc::new(alloc::vec!["sans-serif".into()]), weight: if grasso { 700 } else { 400 }, italic: false, stretch: 100.0, size: 0.0, axes: Default::default(), features: Default::default() };
                FontSet::default().face(&SYSTEM, w)
            })
            .clone()
    }

    /// `s` (un grappolo) a `px` pixel, con la linea di base a `base`. `None` se nessuno lo ha.
    pub fn disegna(&mut self, s: &str, px: i32, base: i32, grasso: bool) -> Option<Disegno> {
        let c = s.chars().next()?;
        let pf = px as f32;
        for f in &self.installati {
            let g = f.gid(c);
            if g != 0 {
                return Some(uno(f, g, px, base, grasso));
            }
        }
        if ideogramma(c) {
            let f = self.cjk.get_or_insert_with(|| apri(CJK)).as_ref()?;
            let g = f.gid(c);
            return (g != 0).then(|| uno(f, g, px, base, grasso));
        }
        let face = self.web(grasso);
        let mut segni = Vec::new();
        face.shape(s, false, &mut segni);
        if segni.first().map_or(true, |g| g.gid == 0) {
            return None;
        }
        let mut d = Disegno::default();
        let (mut pen, mut piatto) = (0i64, Path::default());
        for g in &segni {
            let x = (pen + g.dx as i64) as f32 * pf / 65536.0;
            let alt = base - (g.dy as i64 * px as i64 / 65536) as i32;
            match face.layers(g) {
                Some(l) => d.strati.extend(l.iter().map(|(g, c)| {
                    let ink = c.map(|c| u32::from_be_bytes([c.a, c.r, c.g, c.b]));
                    (maschera(&face.outline(g), pf, x, alt), ink)
                })),
                None => piatto.0.extend(face.outline(g).0.into_iter().map(|seg| sposta(seg, x / pf, (alt - base) as f32 / pf))),
            }
            pen += g.adv as i64;
        }
        d.mask = maschera(&piatto, pf, 0.0, base);
        d.adv64 = (pen * px as i64 / 1024) as i32;
        Some(d)
    }
}

fn sposta(s: web::svg::path::Seg, x: f32, y: f32) -> web::svg::path::Seg {
    use web::svg::path::Seg::*;
    let m = |p: (f32, f32)| (p.0 + x, p.1 + y);
    match s {
        Move(p) => Move(m(p)),
        Line(p) => Line(m(p)),
        Quad(a, p) => Quad(m(a), m(p)),
        Cubic(a, b, p) => Cubic(m(a), m(b), m(p)),
        Close => Close,
    }
}

/// Un glifo di un file aperto a mano (installato o cinese); `grasso` finto, battendolo due volte.
pub fn uno(f: &web::font::Font, g: u16, px: i32, base: i32, grasso: bool) -> Disegno {
    let mut adv64 = (f.advance(g, &[]) as i64 * px as i64 * 64 / f.upem.max(1) as i64) as i32;
    let mut p = f.outline(g, &[]);
    if grasso {
        let su: Vec<_> = p.0.iter().map(|&s| sposta(s, 1.0 / 22.0, 0.0)).collect();
        p.0.extend(su);
        adv64 += px * 64 / 22;
    }
    Disegno { mask: maschera(&p, px as f32, 0.0, base), strati: Vec::new(), adv64 }
}

#[cfg(test)]
mod prove {
    use super::grappolo;
    use crate::text::{Face, Fonts, Weight};

    #[test]
    fn nessun_punto_di_domanda() {
        let mut f = Fonts::new();
        for s in ["😀", "❤\u{fe0f}", "👨\u{200d}👩\u{200d}👧", "🇮🇹", "👍🏽", "中", "の", "한", "α", "ж", "ש", "\u{fe91}", "★", "♥"] {
            let mut segni = 0;
            f.fila(Face::Ui, s, 32, Weight::Regular, |g| {
                if let Some(g) = g {
                    assert!(!g.mask.a.is_empty() || !g.strati.is_empty(), "{s}: vuoto");
                    assert!(g.adv64 > 8 * 64 && g.adv64 < 48 * 64, "{s}: avanzo {}", g.adv64);
                    segni += 1;
                }
            });
            assert_eq!(segni, 1, "{s}: {segni} segni");
        }
        assert_eq!(grappolo('a', "bc"), 1);
        let colori = f.glyph(Face::Ui, '😀', 32, Weight::Regular).unwrap().strati.len();
        assert!(colori > 1, "emoji senza colori: {colori}");
    }

    /// I file dei caratteri sono dati non fidati: rovinati a caso non devono mai fermare il sistema.
    /// `GIRI=200000 cargo test --release rovinati` per una prova lunga.
    #[test]
    fn file_rovinati() {
        let buoni: [&[u8]; 4] = [
            include_bytes!("../../fonts/Gelasio/Gelasio-Roman.ttf"),
            include_bytes!("../../fonts/Twemoji/Twemoji.ttf"),
            include_bytes!("../../web/testdata/font/mini.woff"),
            include_bytes!("../../web/testdata/font/mini.woff2"),
        ];
        let giri: u64 = std::env::var("GIRI").ok().and_then(|g| g.parse().ok()).unwrap_or(1500);
        let mut r = 0x2545_F491_4F6C_DD1Du64;
        let mut caso = move |n: usize| {
            r ^= r << 13;
            r ^= r >> 7;
            r ^= r << 17;
            (r % n.max(1) as u64) as usize
        };
        let mut aperti = 0u64;
        for giro in 0..giri {
            let mut b = buoni[giro as usize % buoni.len()].to_vec();
            // Byte a caso, soprattutto nell'indice delle tabelle; a volte il file è troncato.
            for _ in 0..1 + caso(24) {
                let n = if caso(2) == 0 { 400.min(b.len()) } else { b.len() };
                let i = caso(n);
                b[i] = if caso(3) == 0 { 0xff } else { caso(256) as u8 };
            }
            if caso(8) == 0 {
                b.truncate(caso(b.len()));
            }
            let _ = super::nome(&b, 1);
            let Some(f) = super::apri(&b) else { continue };
            aperti += 1;
            for c in ['A', 'è', '&', '😀', '中', 'ш'] {
                let g = f.gid(c);
                let _ = super::uno(&f, g, 40, 30, true);
                let _ = f.layers(g);
            }
            let _ = super::uno(&f, caso(70_000) as u16, 24, 20, false);
        }
        std::println!("aperti {aperti} su {giri}");
        assert!(aperti > giri / 10);
    }
}
