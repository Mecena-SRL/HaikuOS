//! Stampa senza driver: il documento o la foto di un foglio diventa pagine A4 raster (PWG o URF, crate
//! `haiku-print`) e va alla stampante che il kernel dice di avere (`set_ganci`). Si disegna a fasce
//! di poche righe, una per giro: la scrivania non si ferma e una pagina intera non sta mai in memoria.
//! Che cosa si vede sul foglio e nella barra lo decide `desk/stampa.rs`.
use crate::app::{aspect, genera};
use crate::apps::pagine::Doc;
use crate::apps::photos::rotate;
use crate::fs::{Fs, Id, Kind};
use crate::geom::*;
use crate::paint::{Bitmap, Painter};
use crate::text::Fonts;
use crate::theme::Theme;
use alloc::boxed::Box;
use alloc::string::String;
use alloc::vec::Vec;
use haiku_print::ipp::{Caps, Format, JobOptions, Plan, RasterType, MEDIA_A4};
use haiku_print::raster::{self, Page};
use haiku_print::Out;

/// Una stampante collegata.
#[derive(Clone, Debug)]
pub struct Stampante {
    pub id: u32,
    pub nome: String,
    pub caps: Caps,
    /// Perché non si può usare, se non si può.
    pub motivo: Option<&'static str>,
}

/// Cosa chiedere alla stampante prima delle pagine.
pub struct Richiesta<'a> {
    pub nome: &'a str,
    pub formato: Format,
    pub opzioni: JobOptions<'a>,
}

/// A che punto è la stampante con ciò che le si è dato.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Punto {
    /// Prende altri dati.
    Pronta,
    /// Sta ancora prendendo quelli di prima.
    Piena,
    /// Ha accettato il lavoro intero.
    Fatto,
    /// Staccata, ferma, o ha rifiutato: il motivo.
    Guasta(&'static str),
}

/// Le stampanti del kernel.
#[derive(Clone, Copy)]
pub struct Ganci {
    pub elenco: fn() -> Vec<Stampante>,
    /// Comincia un lavoro. Falso se la stampante non c'è o è occupata.
    pub apri: fn(u32, &Richiesta) -> bool,
    pub punto: fn(u32) -> Punto,
    /// Altri byte del documento; `None` = finito.
    pub scrivi: fn(u32, Option<&[u8]>),
    /// Butta il lavoro a metà.
    pub lascia: fn(u32),
}

static mut GANCI: Option<Ganci> = None;

/// Dal kernel, prima della scrivania (un solo thread).
pub fn set_ganci(g: Ganci) {
    // SAFETY: scritto una volta all'avvio, prima che la scrivania legga.
    unsafe { GANCI = Some(g) };
}

pub fn ganci() -> Option<Ganci> {
    // SAFETY: vedi `set_ganci`.
    unsafe { *core::ptr::addr_of!(GANCI) }
}

pub fn stampanti() -> Vec<Stampante> {
    ganci().map_or(Vec::new(), |g| (g.elenco)())
}

/// Risoluzione più alta che si usa: oltre, i dati crescono e a occhio nudo cambia poco.
const DPI: u32 = 300;
/// Pagina A4 in punti e margine delle foto: quasi nessuna stampante arriva al bordo.
const A4: (i32, i32) = (595, 842);
const BORDO: i32 = 18;
/// Righe di stampa per giro.
const FASCIA: u32 = 64;

/// Righe di una fascia disegnata dall'app (PDF): le stesse di `apps/pagine`.
const BANDA: u32 = 256;

/// Quello che si stampa.
enum Cosa {
    /// Un PDF: le pagine le disegna l'app isolata che lo tiene aperto, qui non si legge niente.
    App(usize),
    Doc(Box<Doc>),
    Foto(Bitmap),
    Foglio(Box<crate::apps::griglia_carta::Carta>),
}

impl Cosa {
    fn di(fs: &Fs, f: Id) -> Option<Cosa> {
        if let Kind::Image { cap, .. } = fs.get(f)?.kind {
            let b = match crate::foto_casa::pixel(fs, f, cap, 1280).as_deref() {
                Some(b) if cap > 0 => b.clone(),
                _ => {
                    let (w, h) = aspect(fs, f);
                    let k = w.max(h).max(1);
                    genera(fs, f, (1600 * w / k).max(1), (1600 * h / k).max(1), 0)
                }
            };
            // La foto larga si gira: riempie il foglio in piedi.
            return Some(Cosa::Foto(if b.w > b.h { rotate(&b, 1) } else { b }));
        }
        if let (Some(n), Some(crate::fs::Kind::Office(b))) = (fs.get(f), fs.get(f).map(|n| &n.kind)) {
            let low = n.name.to_ascii_lowercase();
            if [".xlsx", ".ods", ".csv"].iter().any(|e| low.ends_with(e)) {
                return crate::apps::griglia_carta::Carta::new(&n.name, b).map(|c| Cosa::Foglio(Box::new(c)));
            }
        }
        Doc::load(fs, f).map(|d| Cosa::Doc(Box::new(d)))
    }

    /// Quante pagine A4. Le righe vanno a capo come sulla carta, a ogni misura dello schermo.
    fn pagine(&mut self, fonts: &mut Fonts) -> usize {
        match self {
            Cosa::App(n) => *n,
            Cosa::Foto(_) => 1,
            Cosa::Foglio(c) => c.pagine(),
            Cosa::Doc(d) => {
                let mut px = [0u32; 1];
                d.per_la_carta(&mut Painter::new(&mut px, 1, 1, 1, 256, Some(fonts)))
            }
        }
    }
}

/// La prima pagina di un documento (Carta, Word, ODT, fogli di calcolo) a `dpi`, per l'anteprima rapida.
/// I PDF no: li legge solo l'app isolata.
pub fn prima_pagina(fs: &Fs, f: Id, dpi: u32, fonts: &mut Fonts, th: &Theme) -> Option<Bitmap> {
    let mut cosa = Cosa::di(fs, f)?;
    cosa.pagine(fonts);
    let page = Page::a4(dpi, RasterType::Srgb8);
    let mut px = alloc::vec![0u32; (page.width * page.height) as usize];
    disegna(&cosa, 0, 0, &page, &mut px, fonts, th);
    Some(Bitmap { w: page.width as i32, h: page.height as i32, px: px.into() })
}

/// Se `f` si può stampare, quante pagine sono.
pub fn pagine(fs: &Fs, f: Id, fonts: &mut Fonts) -> Option<usize> {
    Some(Cosa::di(fs, f)?.pagine(fonts))
}

/// Un lavoro di stampa in corso.
pub struct Lavoro {
    pub stampante: Stampante,
    pub nome: String,
    cosa: Cosa,
    formato: Format,
    page: Page,
    pub pagine: usize,
    pagina: usize,
    /// Prossima riga della pagina; `u32::MAX`: l'intestazione è ancora da scrivere.
    y: u32,
    /// La persona ha premuto la ×: la pagina finisce bianca e le altre non partono. Così la stampante
    /// riceve comunque un lavoro intero e non resta ad aspettare.
    pub ferma: bool,
    aperto: bool,
    chiuso: bool,
    /// Da quando la stampante non prende altro.
    piena_da: Option<u32>,
    now: u32,
    px: Vec<u32>,
    righe: Vec<u8>,
    out: Vec<u8>,
    /// Il foglio da cui arrivano le fasce, il suo file, e da quando se ne aspetta una.
    pub app: Option<(u32, Id)>,
    pub attesa: Option<u32>,
}

impl Lavoro {
    /// Prepara la stampa di `f`. `None` se il file non si stampa o la stampante non prende raster.
    /// `app`: il foglio che disegna da sé, e quante pagine ha.
    pub fn nuovo(fs: &Fs, f: Id, app: Option<(u32, usize)>, s: Stampante, colore: bool, fonts: &mut Fonts) -> Option<Lavoro> {
        let Plan::Raster { format, dpi, kind } = s.caps.plan(colore, DPI) else { return None };
        let mut cosa = match app {
            Some((_, n)) => Cosa::App(n),
            None => Cosa::di(fs, f)?,
        };
        let fascia = if app.is_some() { BANDA } else { FASCIA };
        let pagine = cosa.pagine(fonts);
        let page = Page { total_pages: pagine as u32, ..Page::a4(dpi, kind) };
        let bpl = page.bytes_per_line() as usize * fascia as usize;
        let px = alloc::vec![0u32; page.width as usize * fascia as usize];
        // Il caso peggiore della compressione cresce di un terzo, più un byte per riga.
        let out = alloc::vec![0u8; bpl * 3 / 2 + fascia as usize * 2 + raster::PWG_HEADER_LEN + 64];
        Some(Lavoro { nome: fs.get(f)?.name.clone(), stampante: s, cosa, formato: format, page, pagine, pagina: 0, y: u32::MAX, ferma: false, aperto: false, chiuso: false, piena_da: None, now: 0, px, righe: alloc::vec![0; bpl], out, app: app.map(|(w, _)| (w, f)), attesa: None })
    }

    pub fn percento(&self) -> u8 {
        let y = if self.y == u32::MAX { 0 } else { self.y as usize };
        let h = self.page.height as usize;
        ((self.pagina * h + y) * 100 / (self.pagine * h).max(1)).min(100) as u8
    }

    /// La pagina in corso, da 1.
    pub fn pagina(&self) -> usize {
        (self.pagina + 1).min(self.pagine)
    }

    /// La stampante non prende altro da un po': senza carta, coperchio aperto, o sta stampando.
    pub fn aspetta(&self) -> bool {
        self.piena_da.is_some_and(|t| self.now.wrapping_sub(t) > 5000)
    }

    /// Un giro: dà alla stampante quello che prende. `Some` quando il lavoro è finito, bene o male.
    pub fn passo(&mut self, now: u32, fonts: &mut Fonts, th: &Theme, fasce: &mut dyn FnMut(usize, u32, u32, bool) -> Option<Vec<u8>>) -> Option<Result<(), &'static str>> {
        self.now = now;
        let Some(g) = ganci() else { return Some(Err("La stampante non c'è più")) };
        let id = self.stampante.id;
        if !self.aperto {
            let r = Richiesta { nome: &self.nome, formato: self.formato, opzioni: JobOptions { copies: 1, media: MEDIA_A4, color: self.page.kind == RasterType::Srgb8, duplex: false } };
            if !(g.apri)(id, &r) {
                return Some(Err("La stampante è occupata o non c'è più"));
            }
            self.aperto = true;
        }
        // Più fasce per giro finché la stampante le prende.
        for _ in 0..4 {
            match (g.punto)(id) {
                Punto::Guasta(e) => return Some(Err(e)),
                Punto::Fatto => return Some(Ok(())),
                Punto::Piena => {
                    self.piena_da.get_or_insert(now);
                    // Fermata con la stampante che non prende più niente: non si aspetta la fine della pagina.
                    if self.ferma && self.aspetta() {
                        (g.lascia)(id);
                        return Some(Ok(()));
                    }
                    return None;
                }
                Punto::Pronta if self.chiuso => return None,
                Punto::Pronta => {
                    self.piena_da = None;
                    let Some(n) = self.prossimi(fonts, th, fasce) else { return None };
                    (g.scrivi)(id, (n > 0).then_some(&self.out[..n]));
                    self.chiuso = n == 0;
                }
            }
        }
        None
    }

    /// I prossimi byte del documento in `out`; 0 = finito, `None` = la fascia dell'app non c'è ancora.
    /// `fasce(pagina, n, dpi, chiedi)` la chiede o la ritira.
    fn prossimi(&mut self, fonts: &mut Fonts, th: &Theme, fasce: &mut dyn FnMut(usize, u32, u32, bool) -> Option<Vec<u8>>) -> Option<usize> {
        if self.pagina >= self.pagine {
            return Some(0);
        }
        let mut pronta = None;
        if matches!(self.cosa, Cosa::App(_)) && self.y != u32::MAX && !self.ferma {
            let (n, dpi) = (self.y / BANDA, self.page.dpi);
            if self.attesa.is_none() {
                fasce(self.pagina, n, dpi, true);
                self.attesa = Some(self.now);
                return None;
            }
            pronta = Some(fasce(self.pagina, n, dpi, false)?);
            self.attesa = None;
        }
        let mut o = Out::new(&mut self.out);
        // `out` è misurato sul caso peggiore: gli errori di spazio non capitano.
        let ok = if self.y == u32::MAX {
            self.y = 0;
            testa(&mut o, self.formato, &self.page, self.pagina == 0)
        } else {
            let n = if matches!(self.cosa, Cosa::App(_)) { BANDA } else { FASCIA }.min(self.page.height - self.y);
            let fascia = Page { height: n, ..self.page };
            let b = &mut self.righe[..fascia.bytes_per_line() as usize * n as usize];
            if self.ferma {
                b.fill(self.page.white());
            } else {
                match pronta {
                    Some(v) => self.px.iter_mut().zip(v.chunks_exact(4)).for_each(|(p, c)| *p = u32::from_le_bytes([c[0], c[1], c[2], c[3]])),
                    None => disegna(&self.cosa, self.pagina, self.y, &fascia, &mut self.px, fonts, th),
                }
                converti(&self.px, &fascia, self.y, b);
            }
            self.y += n;
            raster::encode_page(&fascia, b, &mut o)
        };
        debug_assert!(ok.is_ok());
        let n = o.len();
        if self.y != u32::MAX && self.y >= self.page.height {
            (self.pagina, self.y) = (if self.ferma { self.pagine } else { self.pagina + 1 }, u32::MAX);
        }
        Some(n)
    }
}

fn testa(o: &mut Out, f: Format, p: &Page, prima: bool) -> Result<(), haiku_print::Error> {
    if f == Format::Urf {
        if prima {
            raster::urf_file_header(o, p.total_pages)?;
        }
        return o.bytes(&raster::urf_page_header(p)?);
    }
    if prima {
        o.bytes(raster::PWG_SYNC)?;
    }
    o.bytes(&raster::pwg_header(p))
}

/// Disegna in `px` le righe da `y0` della pagina `k`, alla risoluzione della stampante.
fn disegna(cosa: &Cosa, k: usize, y0: u32, f: &Page, px: &mut [u32], fonts: &mut Fonts, th: &Theme) {
    let (w, h) = (f.width as i32, f.height as i32);
    let s = f.dpi as i32 * 256 / 72;
    px.fill(0xFFFF_FFFF);
    let mut p = Painter::new(px, w, h, w as usize, s, Some(fonts));
    p.oy = -(y0 as i32);
    let foglio = Rect::new(0, 0, A4.0, A4.1);
    match cosa {
        Cosa::App(_) => {}
        Cosa::Doc(d) => {
            // Una riga in più sopra e sotto: le lettere sporgono.
            let vista = Rect::new(0, y0 as i32 * 256 / s - 1, A4.0, h * 256 / s + 3);
            d.stampa(&mut p, th, vista, k);
        }
        Cosa::Foglio(c) => c.stampa(&mut p, th, k),
        Cosa::Foto(b) => {
            let r = foglio.inset(BORDO);
            let z = (r.w * 1024 / b.w.max(1)).min(r.h * 1024 / b.h.max(1));
            let (fw, fh) = (b.w * z / 1024, b.h * z / 1024);
            p.image(b, Rect::new(r.x + (r.w - fw) / 2, r.y + (r.h - fh) / 2, fw, fh), 0);
        }
    }
}

/// Pixel → byte della stampante. In bianco e nero puro i grigi diventano una trama di punti.
fn converti(px: &[u32], f: &Page, y0: u32, out: &mut [u8]) {
    const TRAMA: [[u8; 4]; 4] = [[0, 8, 2, 10], [12, 4, 14, 6], [3, 11, 1, 9], [15, 7, 13, 5]];
    let grigio = |c: u32| ((c >> 16 & 255) * 77 + (c >> 8 & 255) * 150 + (c & 255) * 29) >> 8;
    let (w, bpl) = (f.width as usize, f.bytes_per_line() as usize);
    for (y, (r, o)) in px.chunks_exact(w).zip(out.chunks_exact_mut(bpl)).enumerate() {
        match f.kind {
            RasterType::Srgb8 => {
                for (c, o) in r.iter().zip(o.chunks_exact_mut(3)) {
                    o.copy_from_slice(&[(c >> 16) as u8, (c >> 8) as u8, *c as u8]);
                }
            }
            RasterType::Sgray8 => r.iter().zip(o).for_each(|(&c, o)| *o = grigio(c) as u8),
            RasterType::Black1 => {
                o.fill(0);
                for (x, &c) in r.iter().enumerate() {
                    let soglia = TRAMA[(y0 as usize + y) % 4][x % 4] as u32 * 16 + 8;
                    if grigio(c) < soglia {
                        o[x / 8] |= 0x80 >> (x % 8);
                    }
                }
            }
        }
    }
}
