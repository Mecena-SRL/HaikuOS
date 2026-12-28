//! Scena come LibreOffice Impress: a sinistra le diapositive in miniatura, al centro la diapositiva
//! che si scrive sul posto (la prima è la copertina col titolo al centro, le altre titolo e punti),
//! con sopra immagini, forme, linee e caselle di testo (`oggetti.rs`),
//! Ordine diapositive, presentazione a tutto schermo (F5, Maiusc+F5), Annulla e salvataggio
//! continuo in `.pptx` nei Documenti; Esporta come PDF. Sotto la diapositiva le note di chi presenta, che vede lui
//! solo: con un altro schermo, o provando (Alt+F5), davanti ha adesso, la prossima, le note e il tempo. Sulle parole
//! si lasciano commenti a margine (`commenti.rs`), che chi guarda la presentazione non vede.
use crate::app::{App, AppKind, Chiede, Colore, Ctx, Cursor, Menu, MenuItem, Req, Stato};
use crate::apps::files::{Filo, Files, Scelto};
use crate::apps::commenti::{self, Mossa as Detto, Nota};
use crate::apps::note_office::{da_pptx, in_pptx, Tratto};
use crate::apps::office_files;
use crate::fs::{Fs, Id, Kind};
use crate::geom::{mix, Rect};
use crate::icons::Sym;
use crate::input::{Key, Mods};
use crate::lang::say;
use crate::grafico::NOMI;
use crate::oggetti::{self, in_pagina, Foto, Oggetto, CORPO, ELLISSE, FRECCIA, GRAFICO, IMMAGINE, LINEA, RETT, Stile, TABELLA, TESTO, TONDO};
use crate::paint::Painter;
use crate::text::{Face, Weight};
use crate::ui;
use alloc::{boxed::Box, format, rc::Rc, string::String, vec, vec::Vec};
use core::cell::RefCell;
use haiku_cushion::screen::Pick;
use haiku_office::odp::{read_odp, Pezzo};
use haiku_office::pdf::Foglio;
use haiku_office::rich::{RUN_B, RUN_I, RUN_U};
use haiku_office::slides::{pptx_color, read_pptx_notes, read_pptx_objects, read_pptx_slides, read_pptx_stili, read_pptx_transitions, write_pptx_objects, MAX_IMAGES, MAX_SLIDES, SIGILLO};

/// Testo di una diapositiva, titolo, oggetti e note compresi.
const SLIDE_BYTES: usize = 4096;
const OBJECTS: usize = 16;
/// Il `.pptx` al massimo (è quanto il disco tiene per un documento).
const FILE_BYTES: usize = 4 << 20;
/// Colori della diapositiva, fissi come la carta stampata e uguali nel `.pptx` (Carta e luce).
const PAPER: u32 = 0xFFF7EFE7;
const INK: u32 = 0xFF102139;
const SAND: u32 = 0xFFF0DDB4;
const MUTED: u32 = 0xFF8F9299;
// Voci dei menu: fuori dai numeri del sistema (1-52, 900-999).
const NEW: u16 = 1300;
const DUP: u16 = 1301;
const DEL: u16 = 1302;
const UP: u16 = 1303;
const DOWN: u16 = 1304;
const FIRST: u16 = 1305;
const LAST: u16 = 1306;
const PLAY: u16 = 1307;
const HERE: u16 = 1308;
const NORMAL: u16 = 1309;
const SORTER: u16 = 1310;
const UNDO: u16 = 1311;
const REDO: u16 = 1312;
const CUT: u16 = 1313;
const COPY: u16 = 1314;
const PASTE: u16 = 1315;
const ALL: u16 = 1316;
const PDF: u16 = 1317;
const PDF_NOTE: u16 = 1346;
const SHEET: u16 = 1318;
const COLORE: u16 = 1319;
const NOTE: u16 = 1320;
const PROVA: u16 = 1321;
const COMMENTA: u16 = 1322;
const PROSSIMO: u16 = 1323;
const RISOLVI: u16 = 1324;
const INSERT: u16 = 1325;
const FRONT: u16 = 1326;
const BACK: u16 = 1327;
const PICTURE: u16 = 1328;
const DUPO: u16 = 1329;
/// Il passaggio della diapositiva: `PASSA + quale` (`PASSAGGI`), e lo stesso per tutte.
const PASSA: u16 = 1340;
const PASSA_TUTTE: u16 = 1344;
/// Quanto dura un passaggio.
const PASSA_MS: u32 = 400;
/// Un grafico nuovo, o il tipo di quello scelto: `GRAFICI + tipo`.
const GRAFICI: u16 = 1347;
/// Lo stile del testo: grassetto, corsivo, sottolineato, più grande, più piccolo, a sinistra, al centro, a destra.
const STILE: u16 = 1351;
const CARATTERE: u16 = 1380;
/// Una tabella nuova; poi aggiungi riga e colonna, togli riga e colonna.
const TABELLA_NUOVA: u16 = 1359;
const RIGHE: u16 = 1360;
/// Le forme da inserire: `SHAPE + forma`.
const SHAPE: u16 = 1330;

/// I modelli, nell'ordine di `App::modelli`: il colore e le diapositive, una per riga, coi punti dopo «|».
fn modelli() -> [(u32, &'static str); 3] {
    [
        (0x2B6FD8, say(
            "Nome del progetto|In una riga, che cosa è\nIl problema|Chi ce l'ha|Quanto gli costa oggi|Perché adesso\nLa nostra idea|Che cosa facciamo|Che cosa cambia per chi la usa\nCome funziona|Primo passo|Secondo passo|Terzo passo\nTempi e costi|Quando si comincia|Quando è pronto|Quanto serve\nChe cosa vi chiediamo|Una cosa sola, chiara",
            "Project name|What it is, in one line\nThe problem|Who has it|What it costs them today|Why now\nOur idea|What we do|What changes for the people who use it\nHow it works|First step|Second step|Third step\nTime and cost|When it starts|When it is ready|What it takes\nWhat we are asking|One thing only, clear",
        )),
        (0x208F5A, say(
            "L'argomento della lezione|Materia, classe\nChe cosa impariamo oggi|La prima cosa|La seconda cosa\nLe parole da sapere|Parola: che cosa vuol dire|Parola: che cosa vuol dire\nUn esempio|Da dove si parte|Che cosa si fa|Che cosa ne esce\nProviamo insieme|La domanda|Cinque minuti, a coppie\nPer casa|Pagine da leggere|Esercizi da fare",
            "The topic of the lesson|Subject, class\nWhat we learn today|The first thing|The second thing\nWords to know|Word: what it means|Word: what it means\nAn example|Where it starts|What we do|What comes out\nLet's try together|The question|Five minutes, in pairs\nHomework|Pages to read|Exercises to do",
        )),
        (0x7653D6, say(
            "Il titolo del racconto|Un luogo, un anno\nDove siamo|Il posto|Chi c'è\nChe cosa succede|Quel che rompe la quiete\nChe cosa si rischia|Se va bene|Se va male\nCome finisce|L'ultima immagine\nGrazie|Nome Cognome",
            "The title of the story|A place, a year\nWhere we are|The place|Who is there\nWhat happens|What breaks the quiet\nWhat is at stake|If it goes well|If it goes badly\nHow it ends|The last image\nThank you|Full Name",
        )),
    ]
}

fn import_error() -> &'static str {
    say(
        "PPTX illeggibile, non supportato o oltre i limiti (40 diapositive, 4 KB di testo ciascuna, 4 MB).",
        "PPTX unreadable, unsupported or over the limits (40 slides, 4 KB of text each, 4 MB).",
    )
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Field {
    Title,
    Body,
    /// Quello che dice chi presenta: non sta sulla diapositiva.
    Note,
    /// Le parole di un oggetto.
    Obj(u8),
}
const CAMPI: [Field; 3] = [Field::Title, Field::Body, Field::Note];

impl Field {
    /// Il numero del campo, per i commenti (che stanno su titolo e testo).
    fn n(self) -> u8 {
        match self {
            Field::Title => 0,
            Field::Body => 1,
            Field::Note => 2,
            Field::Obj(i) => 3 + i,
        }
    }
}

#[derive(Clone, Default, PartialEq)]
struct Slide {
    title: String,
    body: String,
    note: String,
    obj: Vec<Oggetto>,
    commenti: Vec<Tratto>,
    /// Come ci si arriva in presentazione.
    passa: u8,
    /// Lo stile di titolo e testo (gli oggetti hanno il loro).
    stile: [Stile; 2],
}

impl Slide {
    fn text(&self, f: Field) -> &str {
        match f {
            Field::Title => &self.title,
            Field::Body => &self.body,
            Field::Note => &self.note,
            Field::Obj(i) => self.obj.get(i as usize).map_or("", |o| &o.testo),
        }
    }
    fn stile(&self, f: Field) -> Option<&Stile> {
        match f {
            Field::Title => Some(&self.stile[0]),
            Field::Body => Some(&self.stile[1]),
            Field::Obj(i) => self.obj.get(i as usize).map(|o| &o.stile),
            Field::Note => None,
        }
    }
    fn stile_mut(&mut self, f: Field) -> Option<&mut Stile> {
        match f {
            Field::Title => Some(&mut self.stile[0]),
            Field::Body => Some(&mut self.stile[1]),
            Field::Obj(i) => self.obj.get_mut(i as usize).map(|o| &mut o.stile),
            Field::Note => None,
        }
    }
    fn bytes(&self) -> usize {
        self.title.len() + self.body.len() + self.note.len() + self.obj.iter().map(|o| o.testo.len()).sum::<usize>()
    }
    /// Come va negli appunti e nel `.pptx`: il titolo, poi i punti.
    fn joined(&self) -> String {
        if self.body.is_empty() { self.title.clone() } else { format!("{}\n{}", self.title, self.body) }
    }
    fn from(t: &str) -> Slide {
        let (a, b) = t.split_once('\n').unwrap_or((t, ""));
        Slide { title: a.into(), body: b.into(), ..Slide::default() }
    }
    /// Il testo di `f` fra `a` e `b` è diventato lungo `n`: i commenti restano sulle loro parole, e se ne vanno con
    /// loro. Quel che si scrive ai capi è fuori.
    fn segui(&mut self, f: Field, a: usize, b: usize, n: usize) {
        for t in self.commenti.iter_mut().filter(|t| t.campo == f.n()) {
            t.a = if t.a < a { t.a } else if t.a >= b { t.a - (b - a) + n } else { a + n };
            t.b = if t.b <= a { t.b } else if t.b > b { t.b - (b - a) + n } else { a };
        }
        self.commenti.retain(|t| t.a < t.b);
        if let Some(st) = self.stile_mut(f) {
            st.segui(a, b, n);
        }
    }
}

/// Le diapositive e il colore della presentazione.
/// Un oggetto letto da un file, se ci sta; il testo che non ci sta resta fuori.
fn metti(s: &mut Slide, images: &mut usize, o: haiku_office::slides::Oggetto) {
    if s.obj.len() >= OBJECTS || o.forma == IMMAGINE && *images >= MAX_IMAGES {
        return;
    }
    let foto = if o.forma == IMMAGINE { Foto::new(o.media.to_vec()) } else { None };
    if o.forma == IMMAGINE && foto.is_none() {
        return;
    }
    *images += usize::from(foto.is_some());
    let testo = core::str::from_utf8(o.testo).unwrap_or("");
    let testo: String = if s.bytes() + testo.len() < SLIDE_BYTES { testo.into() } else { String::new() };
    // L'allineamento che avrebbe comunque è «il suo».
    let suo = match o.forma { RETT | TONDO | ELLISSE => 2, _ => 1 };
    let segni = if testo.is_empty() { Vec::new() } else { o.stile.segni.to_vec() };
    let stile = Stile { segni, carattere: famiglia(o.stile.carattere), grande: o.stile.grande, allinea: if o.stile.allinea == suo { 0 } else { o.stile.allinea } };
    s.obj.push(Oggetto { forma: o.forma, r: Rect::new(o.x, o.y, o.w, o.h), colore: o.colore, testo, foto, stile });
}

/// Una presentazione di LibreOffice.
fn unpack_odp(odp: &[u8]) -> Option<(Vec<Slide>, u32)> {
    let mut scratch = vec![0; (odp.len() * 8).clamp(1 << 20, 2 * FILE_BYTES)];
    let (mut v, mut images) = (vec![Slide::default(); MAX_SLIDES], 0);
    let n = read_odp(odp, &mut scratch, &mut vec![0; SLIDE_BYTES], |k, pezzo| {
        let s = &mut v[k];
        // Quel che non sta nella diapositiva resta fuori: l'originale non si tocca.
        let aggiungi = |a: &mut String, t: &[u8], resta: usize| {
            let t = core::str::from_utf8(t).unwrap_or("");
            if !t.is_empty() && t.len() < resta {
                if !a.is_empty() {
                    a.push('\n');
                }
                a.push_str(t);
            }
        };
        let resta = SLIDE_BYTES.saturating_sub(s.bytes() + 1);
        match pezzo {
            Pezzo::Titolo(t, c) => {
                aggiungi(&mut s.title, t, resta);
                s.stile[0].carattere = famiglia(c);
            }
            Pezzo::Testo(t, c) => {
                aggiungi(&mut s.body, t, resta);
                s.stile[1].carattere = famiglia(c);
            }
            Pezzo::Nota(t) => aggiungi(&mut s.note, t, resta),
            Pezzo::Oggetto(o) => metti(s, &mut images, o),
        }
    })
    .ok()?;
    v.truncate(n.max(1));
    // Il titolo è una riga sola.
    v.iter_mut().for_each(|s| s.title = s.title.replace('\n', " "));
    Some((v, SIGILLO))
}

fn unpack(pptx: &[u8]) -> Option<(Vec<Slide>, u32)> {
    if pptx.len() > FILE_BYTES {
        return None;
    }
    if pptx.get(30..).is_some_and(|p| p.starts_with(b"mimetypeapplication/vnd.oasis.opendocument.presentation")) {
        return unpack_odp(pptx);
    }
    // L'XML di una diapositiva e, dietro, l'immagine che si sta leggendo.
    let mut scratch = vec![0; (pptx.len() * 2).clamp(256 * 1024, FILE_BYTES)];
    let mut text = vec![0; SLIDE_BYTES * MAX_SLIDES];
    let mut ends = [0; MAX_SLIDES];
    let n = read_pptx_slides(pptx, &mut scratch, &mut text, &mut ends).ok()?;
    let mut start = 0;
    let mut v = Vec::with_capacity(n);
    for &end in &ends[..n] {
        let s = core::str::from_utf8(text.get(start..end)?).ok()?;
        if s.len() > SLIDE_BYTES {
            return None;
        }
        v.push(Slide::from(s));
        start = end;
    }
    if read_pptx_notes(pptx, &mut scratch, &mut text, &mut ends).is_ok() {
        let mut start = 0;
        for (s, &end) in v.iter_mut().zip(&ends) {
            // Una nota più lunga di quel che la diapositiva regge resta fuori: il testo viene prima.
            let t = core::str::from_utf8(text.get(start..end)?).unwrap_or("");
            s.note = if s.title.len() + s.body.len() + t.len() < SLIDE_BYTES { t.into() } else { String::new() };
            start = end;
        }
    }
    for (s, note) in v.iter_mut().zip(da_pptx(pptx)) {
        for mut t in note {
            // Un campo vuoto non si commenta: vale l'altro.
            let f = [t.campo, 1 - t.campo].into_iter().find(|&f| !s.text(CAMPI[f as usize]).trim().is_empty());
            let Some(f) = f else { continue };
            let testo = s.text(CAMPI[f as usize]);
            (t.a, t.b) = if f == t.campo && testo.is_char_boundary(t.a) && testo.is_char_boundary(t.b) && t.a < t.b { (t.a, t.b) } else { (0, testo.len()) };
            t.campo = f;
            s.commenti.push(t);
        }
    }
    let mut passa = [0; MAX_SLIDES];
    if read_pptx_transitions(pptx, &mut scratch, &mut passa).is_ok() {
        v.iter_mut().zip(passa).for_each(|(s, t)| s.passa = t);
    }
    let mut segni = vec![0; SLIDE_BYTES];
    for (i, s) in v.iter_mut().enumerate() {
        let mut nomi = [String::new(), String::new()];
        let Ok(stili) = read_pptx_stili(pptx, i, &mut scratch, &mut segni, &mut |k, c| nomi[k] = nome(c)) else { continue };
        let mut da = 0;
        for (k, (grande, allinea)) in stili.into_iter().enumerate() {
            let n = [s.title.len(), s.body.len()][k];
            let m = segni.get(da..da + n).unwrap_or(&[]);
            da += n + 1;
            let suo = if i == 0 { 2 } else { 1 };
            let segni = if m.iter().all(|&m| m == 0) { Vec::new() } else { m.to_vec() };
            s.stile[k] = Stile { segni, grande, carattere: core::mem::take(&mut nomi[k]), allinea: if allinea == suo { 0 } else { allinea } };
        }
    }
    let mut images = 0;
    for (i, s) in v.iter_mut().enumerate() {
        // Un oggetto che non si legge resta fuori, il testo c'è comunque.
        let _ = read_pptx_objects(pptx, i, &mut scratch, &mut text[..SLIDE_BYTES], |o| metti(s, &mut images, o));
    }
    Some((v, pptx_color(pptx, &mut scratch).unwrap_or(SIGILLO)))
}

/// Le diapositive a parole, una riga per punto, per il confronto fra versioni.
pub fn testo(pptx: &[u8]) -> Option<String> {
    let una = |s: &Slide| if s.note.is_empty() { s.joined() } else { format!("{}\n{} {}", s.joined(), say("Note:", "Notes:"), s.note) };
    Some(unpack(pptx)?.0.iter().map(una).collect::<Vec<_>>().join("\n\n"))
}

fn in_file(s: &Stile) -> haiku_office::slides::Stile<'_> {
    haiku_office::slides::Stile { segni: &s.segni, grande: s.grande, allinea: s.allinea, carattere: &s.carattere }
}

fn package(slides: &[Slide], tinta: u32) -> Option<Vec<u8>> {
    let texts: Vec<String> = slides.iter().map(Slide::joined).collect();
    if texts.iter().any(|t| t.len() > SLIDE_BYTES) {
        return None;
    }
    let refs: Vec<&[u8]> = texts.iter().map(|s| s.as_bytes()).collect();
    let note: Vec<&[u8]> = slides.iter().map(|s| s.note.as_bytes()).collect();
    let objs: Vec<Vec<haiku_office::slides::Oggetto>> = slides
        .iter()
        .map(|s| {
            s.obj.iter().map(|o| haiku_office::slides::Oggetto { forma: o.forma, x: o.r.x, y: o.r.y, w: o.r.w, h: o.r.h, colore: o.colore, testo: o.testo.as_bytes(), media: o.foto.as_ref().map_or(&[], |f| &f.file), stile: in_file(&o.stile) }).collect()
        })
        .collect();
    let media: usize = objs.iter().flatten().map(|o| o.media.len()).sum();
    let objs: Vec<&[haiku_office::slides::Oggetto]> = objs.iter().map(Vec::as_slice).collect();
    let (mut xml, mut out) = (vec![0; 256 * 1024], vec![0; (media + 256 * 1024).min(FILE_BYTES)]);
    let passa: Vec<u8> = slides.iter().map(|s| s.passa).collect();
    let stili: Vec<_> = slides.iter().map(|s| [in_file(&s.stile[0]), in_file(&s.stile[1])]).collect();
    let n = write_pptx_objects(&refs, &note, &objs, &stili, &passa, tinta, &mut xml, &mut out).ok()?;
    out.truncate(n);
    in_pptx(out, slides.iter().map(|s| &s.commenti[..]))
}

/// Una riga della diapositiva disegnata: pezzo `a..b` del campo, dove sta e i bordi delle lettere
/// (cursore, selezione, clic e frecce).
struct Line {
    f: Field,
    a: usize,
    b: usize,
    x: i32,
    y: i32,
    size: i32,
    bullet: bool,
    ink: u32,
    stops: Vec<i32>,
}

/// Presentazione in corso: schermo nero o bianco (B, W), numero da raggiungere con Invio, fine.
#[derive(Default)]
struct Show {
    screen: u8,
    jump: usize,
    end: bool,
    /// Da quando si conta il tempo, e i secondi già scritti.
    da: u32,
    sec: u32,
    /// Si prova con uno schermo solo: la vista di chi presenta sta su questo.
    prova: bool,
    /// Il passaggio in corso: la diapositiva di prima, quando è cominciato, a che punto è (su 256).
    da_dove: Option<(usize, u32, i32)>,
}

/// Quello che si tocca nella vista di chi presenta.
#[derive(Clone, Copy, PartialEq)]
enum Mossa {
    Avanti,
    Indietro,
    /// Il tempo riparte da zero.
    Tempo,
    Fine,
    Note,
}

/// Diapositiva 16:9 più grande che entra in `r` con il margine `m`.
fn fit(r: Rect, m: i32) -> Rect {
    let (aw, ah) = ((r.w - 2 * m).max(16), (r.h - 2 * m).max(9));
    let (w, h) = if aw * 9 <= ah * 16 { (aw, aw * 9 / 16) } else { (ah * 16 / 9, ah) };
    Rect::new(r.x + (r.w - w) / 2, r.y + (r.h - h) / 2, w, h)
}

/// Riquadri del titolo e del testo nella diapositiva `r`, come nel `.pptx`.
fn boxes(r: Rect, cover: bool) -> [Rect; 2] {
    let pc = |a: i32, b: i32| Rect::new(r.x + r.w / 20, r.y + r.h * a / 100, r.w - r.w / 10, r.h * (b - a) / 100);
    if cover { [pc(27, 54), pc(58, 88)] } else { [pc(6, 24), pc(29, 94)] }
}

/// Grandezze di titolo e testo: i punti del `.pptx` (40 e 24, copertina 48 e 26) su 960.
fn sizes(w: i32, cover: bool) -> (i32, i32) {
    if cover { (w / 20, w * 26 / 960) } else { (w / 24, w / 40) }
}

/// Filo color sigillo: sotto il titolo, sulla copertina tra titolo e sottotitolo.
fn rule(r: Rect, cover: bool) -> Rect {
    let (w, t) = (r.w / 10, (r.h / 180).max(1));
    if cover { Rect::new(r.x + r.w * 45 / 100, r.y + r.h * 55 / 100, w, t) } else { Rect::new(r.x + r.w / 20, r.y + r.h * 26 / 100, w, t) }
}

/// Le parole chiare sul fondo scuro.
fn ink(o: &Oggetto) -> u32 {
    let c = o.colore;
    if !matches!(o.forma, TESTO | GRAFICO) && (c >> 16 & 255) * 3 + (c >> 8 & 255) * 6 + (c & 255) < 1400 { PAPER } else { INK }
}

/// Il nome di una famiglia di un `.odp`, senza apici.
fn famiglia(x: &str) -> String {
    nome(x).trim_matches('\'').into()
}

/// Un nome di famiglia com'è nell'XML.
fn nome(x: &str) -> String {
    x.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&amp;", "&")
}

/// Il carattere di un campo: la famiglia scelta, se è installata, o quella del tema.
fn face(p: &Painter, f: Field, st: Option<&Stile>) -> Face {
    let scelto = st.filter(|s| !s.carattere.is_empty()).and_then(|s| p.fonts.as_ref()?.famiglie().iter().position(|x| x.nome == s.carattere));
    scelto.map_or(if f == Field::Title { Face::Title } else { Face::Ui }, |i| Face::File(i as u8))
}

/// Va a capo per parole nel riquadro `bx`: una `Line` per riga; ritorna dove finisce il testo.
#[allow(clippy::too_many_arguments)]
/// Manda a capo `t`, che comincia al byte `base` del campo `f`, dentro `bx` col suo stile; `center`: dove sta se
/// lo stile non dice altro.
#[allow(clippy::too_many_arguments)]
fn wrap(p: &mut Painter, t: &str, (f, base, st): (Field, usize, &Stile), bx: Rect, size: i32, center: bool, bullets: bool, out: &mut Vec<Line>) -> i32 {
    let ind = if bullets { size * 6 / 5 } else { 0 };
    let maxw = (bx.w - ind).max(size);
    let allinea = if st.allinea == 0 { 1 + u8::from(center) } else { st.allinea };
    let (mut y, mut pa) = (bx.y, 0);
    for para in t.split('\n') {
        let mut largo = p.stops(size, para, face(p, f, Some(st)), Weight::Regular);
        let idx: Vec<usize> = para.char_indices().map(|(i, _)| i).chain(Some(para.len())).collect();
        let (n, bytes) = (idx.len() - 1, para.as_bytes());
        // Le lettere in grassetto sono più larghe.
        let grasso = |i: usize| st.segno(base + pa + idx[i]) & RUN_B != 0;
        if (0..n).any(grasso) {
            let nero = p.stops(size, para, face(p, f, Some(st)), Weight::Bold);
            let magro = largo.clone();
            for i in 0..n {
                let s = if grasso(i) { &nero } else { &magro };
                largo[i + 1] = largo[i] + s[i + 1] - s[i];
            }
        }
        let largo = &largo;
        let mut i = 0;
        loop {
            // Fino all'ultima parola che entra; una parola troppo lunga si spezza.
            let (mut j, mut brk) = (i, None);
            while j < n && largo[j + 1] - largo[i] <= maxw {
                if bytes[idx[j]] == b' ' {
                    brk = Some(j);
                }
                j += 1;
            }
            if j < n && bytes[idx[j]] == b' ' {
                brk = Some(j);
            }
            let (end, next) = match brk.filter(|&k| k > i) {
                _ if j >= n => (n, n),
                Some(k) => (k, k + 1),
                None => (j.max(i + 1), j.max(i + 1)),
            };
            let x = match allinea { 2 => bx.x + (bx.w - largo[end] + largo[i]) / 2, 3 => bx.r() - largo[end] + largo[i], _ => bx.x + ind };
            let stops = largo[i..=end].iter().map(|s| s - largo[i]).collect();
            out.push(Line { f, a: base + pa + idx[i], b: base + pa + idx[end], x, y, size, bullet: bullets && i == 0 && n > 0, ink: INK, stops });
            y += size * 5 / 4;
            if next >= n {
                break;
            }
            i = next;
        }
        y += size / 4;
        pa += para.len() + 1;
    }
    y
}

/// Le righe di una tabella `q`: ogni cella manda a capo le sue parole.
fn lay_tabella(p: &mut Painter, o: &Oggetto, i: u8, q: Rect, size: i32, out: &mut Vec<Line>) {
    let n = oggetti::griglia(&o.testo);
    for (r, c, a, b) in oggetti::celle(&o.testo) {
        let k = out.len();
        let cella = oggetti::cella(q, (r, c), n).inset((size / 3).max(1));
        wrap(p, &o.testo[a..b], (Field::Obj(i), a, &o.stile), cella, size, false, false, out);
        out[k..].iter_mut().for_each(|l| l.ink = if r == 0 { ink(o) } else { INK });
    }
}

fn lay(p: &mut Painter, s: &Slide, r: Rect, cover: bool) -> Vec<Line> {
    let [tb, bb] = boxes(r, cover);
    let (ts, bs) = sizes(r.w, cover);
    let [st, sb] = &s.stile;
    let (ts, mut bs) = (st.scala(ts), sb.scala(bs));
    let mut out = Vec::new();
    // Il titolo poggia sul fondo del suo riquadro, sopra il filo (anchor="b" nel `.pptx`).
    let dy = (tb.b() + ts / 4 - ts / 5 - wrap(p, &s.title, (Field::Title, 0, st), tb, ts, cover, false, &mut out)).max(0);
    out.iter_mut().for_each(|l| l.y += dy);
    let n = out.len();
    while wrap(p, &s.body, (Field::Body, 0, sb), bb, bs, cover, !cover, &mut out) > bb.b() && bs > r.w / 90 {
        out.truncate(n);
        bs = bs * 9 / 10;
    }
    let size = (r.w * 24 / 960).max(1);
    for (i, o) in s.obj.iter().enumerate().filter(|(_, o)| o.parlante() && o.forma != GRAFICO) {
        if o.forma == TABELLA {
            lay_tabella(p, o, i as u8, o.su(r), o.stile.scala(size * 5 / 6), &mut out);
            continue;
        }
        let size = o.stile.scala(size);
        let n = out.len();
        let q = o.su(r).inset((size / 3).max(1));
        let end = wrap(p, &o.testo, (Field::Obj(i as u8), 0, &o.stile), q, size, o.forma != TESTO, false, &mut out);
        // Nelle forme le parole stanno in mezzo.
        let dy = if o.forma == TESTO { 0 } else { ((q.b() - end + size / 4) / 2).max(0) };
        out[n..].iter_mut().for_each(|l| (l.y, l.ink) = (l.y + dy, ink(o)));
    }
    out
}

/// x del posto `c` sulla riga `l` del testo `t`.
fn x_at(l: &Line, t: &str, c: usize) -> i32 {
    let k = t.get(l.a..c.clamp(l.a, l.b)).map_or(0, |s| s.chars().count());
    l.x + l.stops.get(k).or(l.stops.last()).copied().unwrap_or(0)
}

/// Le parole di una riga, un pezzo per ogni segno diverso.
fn scrivi(p: &mut Painter, l: &Line, t: &str, st: Option<&Stile>) {
    let riga = t.get(l.a..l.b).unwrap_or("");
    let segno = |i: usize| st.map_or(0, |s| s.segno(l.a + i));
    let (mut da, mut k) = (0, 0);
    while da < riga.len() {
        let m = segno(da);
        let fino = riga[da..].char_indices().find(|&(i, _)| segno(da + i) != m).map_or(riga.len(), |(i, _)| da + i);
        let lettere = riga[da..fino].chars().count();
        let (x, x1) = (l.x + l.stops.get(k).copied().unwrap_or(0), l.x + l.stops.get(k + lettere).or(l.stops.last()).copied().unwrap_or(0));
        let dritto = core::mem::replace(&mut p.slant, if m & RUN_I != 0 { 200 } else { 0 });
        p.text_raw(x, l.y, l.size, &riga[da..fino], l.ink, face(p, l.f, st), if m & RUN_B != 0 { Weight::Bold } else { Weight::Regular });
        p.slant = dritto;
        if m & RUN_U != 0 {
            p.fill(Rect::new(x, l.y + l.size * 11 / 10, x1 - x, (l.size / 16).max(1)), l.ink);
        }
        (da, k) = (fino, k + lettere);
    }
}

/// La diapositiva come in presentazione, col colore `c`; `sel`: pezzo scelto del campo in modifica, sotto il testo.
fn paint_slide(p: &mut Painter, s: &Slide, r: Rect, cover: bool, c: u32, lines: &[Line], sel: Option<(Field, usize, usize)>, evidenze: &[(Rect, usize)], giallo: u32) {
    let old = p.clip_to(r);
    p.fill(r, PAPER);
    p.fill(rule(r, cover), 0xFF << 24 | c);
    evidenze.iter().for_each(|e| p.rrect(e.0, 3, giallo));
    // Il testo della diapositiva, poi ogni oggetto con le sue parole, uno sopra l'altro.
    for k in 0..=s.obj.len() {
        if let Some(o) = k.checked_sub(1).map(|k| &s.obj[k]) {
            // Un grafico di cui si stanno scrivendo i dati mostra quelli.
            if o.forma == GRAFICO && lines.iter().any(|l| l.f == Field::Obj(k as u8 - 1)) {
                p.fill(o.su(r), PAPER);
                p.stroke(o.su(r), 0, 1, MUTED);
            } else {
                o.disegna(p, r);
            }
        }
        for l in lines.iter().filter(|l| k == match l.f { Field::Obj(i) => i as usize + 1, _ => 0 }) {
            let t = s.text(l.f);
            if let Some((_, a, b)) = sel.filter(|q| q.0 == l.f && q.1 <= l.b && q.2 > l.a) {
                let x0 = x_at(l, t, a.max(l.a));
                let x1 = if b > l.b { x_at(l, t, l.b) + l.size / 3 } else { x_at(l, t, b) };
                // Sul riempimento scuro le parole chiare restano leggibili su una mano di colore.
                p.fill(Rect::new(x0, l.y, x1 - x0, l.size * 5 / 4), if l.ink == PAPER { 0xFF << 24 | c } else { SAND });
            }
            if l.bullet {
                p.text_raw(l.x - l.size, l.y, l.size, "•", 0xFF << 24 | c, Face::Ui, Weight::Regular);
            }
            scrivi(p, l, t, s.stile(l.f));
        }
    }
    p.restore(old);
}

/// Miniatura: il titolo se si legge, i punti in righe grigie.
fn paint_thumb(p: &mut Painter, s: &Slide, r: Rect, cover: bool, c: u32) {
    let old = p.clip_to(r);
    p.fill(r, PAPER);
    p.fill(rule(r, cover), 0xFF << 24 | c);
    let [tb, bb] = boxes(r, cover);
    let (ts, bs) = sizes(r.w, cover);
    let titolo = face(p, Field::Title, Some(&s.stile[0]));
    let w = if ts >= 7 { p.width_raw(ts, &s.title, titolo, Weight::Regular) } else { s.title.chars().count() as i32 * ts / 2 }.min(tb.w);
    let x = if cover { tb.cx() - w / 2 } else { tb.x };
    if ts >= 7 {
        p.fit_raw(x, tb.b() - ts * 29 / 20, ts, &s.title, INK, tb.w, titolo, Weight::Regular);
    } else {
        p.fill(Rect::new(x, tb.b() - ts * 6 / 5, w, (ts / 2).max(1)), INK);
    }
    let (lh, d) = ((bs * 3 / 2).max(3), (bs * 2 / 3).max(1));
    for (i, l) in s.body.split('\n').enumerate().filter(|(_, l)| !l.is_empty()) {
        let y = bb.y + i as i32 * lh;
        if y + lh > r.b() {
            break;
        }
        let w = (l.chars().count() as i32 * bs / 2).clamp(2, bb.w - bs * 2);
        p.fill(Rect::new(if cover { bb.cx() - w / 2 } else { bb.x + bs * 2 }, y, w, d), MUTED);
        if !cover {
            p.fill(Rect::new(bb.x + bs / 2, y, d, d), 0xFF << 24 | c);
        }
    }
    for o in &s.obj {
        o.disegna(p, r);
        if !o.testo.is_empty() && !matches!(o.forma, GRAFICO | TABELLA) {
            let (q, h) = (o.su(r), (r.h / 40).max(1));
            let w = (o.testo.len() as i32 * r.w / 90).clamp(2, q.w.max(2) * 3 / 4);
            p.fill(Rect::new(q.cx() - w / 2, q.cy() - h / 2, w, h), ink(o));
        }
    }
    p.restore(old);
}

pub struct Scena {
    /// Le famiglie installate, per il menu Formato.
    famiglie: Vec<String>,
    /// Documento della finestra (aperto o salvato).
    file: Option<Id>,
    /// Il `.pptx` è come lo scrive Scena: si salva al suo posto; gli altri restano com'erano.
    own: bool,
    slides: Vec<Slide>,
    /// Il colore di fili e pallini, uno per tutta la presentazione.
    pub tinta: u32,
    /// Come si chiama finché non ha un file.
    nome: &'static str,
    /// Il foglietto del colore è chiesto.
    colora: bool,
    cur: usize,
    /// Campo in modifica; `None`: il fuoco è sulle diapositive (pannello o Ordine).
    edit: Option<Field>,
    caret: usize,
    anchor: Option<usize>,
    selecting: bool,
    /// Miniatura trascinata: da, verso.
    moving: Option<(usize, usize)>,
    /// L'oggetto scelto sulla diapositiva.
    scelto: Option<usize>,
    /// L'oggetto che si trascina: la maniglia, com'era, dove si è premuto, se si è già mosso.
    presa: Option<(usize, Rect, i32, i32, bool)>,
    /// Il centro agganciato a quello della pagina, in verticale e in orizzontale.
    guide: (bool, bool),
    /// L'oggetto copiato, e il testo che ha lasciato negli appunti.
    obj_copiato: Option<(Oggetto, String)>,
    /// PDF chiesto (con le note?): si fa al prossimo disegno.
    pdf: Option<bool>,
    /// La finestra per scegliere un'immagine, e il suo filo.
    apri: Option<Box<Files>>,
    filo: Option<Rc<RefCell<Filo>>>,
    /// Il menu «Inserisci» è chiesto.
    inserisci: bool,
    sorter: bool,
    show: Option<Show>,
    pub dirty: bool,
    read_failed: bool,
    notified: bool,
    note: String,
    stat: String,
    undo: Vec<(Vec<Slide>, usize, u32)>,
    redo: Vec<(Vec<Slide>, usize, u32)>,
    /// Le battute di fila sono un passo solo di Annulla.
    typing: bool,
    copied: Option<Slide>,
    toast: Option<(String, u32)>,
    toast_r: Rect,
    /// Il commento aperto, o che si sta scrivendo, e le sue parole.
    nota: Option<((Field, usize, usize), Nota)>,
    /// Dove sono le parole commentate, una zona per riga, e di quale commento.
    evidenze: Vec<(Rect, usize)>,
    // Geometria dell'ultimo disegno.
    thumbs: Vec<(Rect, usize)>,
    top: usize,
    cols: usize,
    slide_r: Rect,
    /// Titolo, testo e note.
    boxes: [Rect; 3],
    lines: Vec<Line>,
    /// Le note sotto la diapositiva: come vuole la persona, se no quando c'è posto. Quanto sono scese, e fin dove possono.
    note_su: Option<bool>,
    note_giu: i32,
    note_max: i32,
    /// C'è la vista di chi presenta, e quel che si tocca.
    regia: bool,
    mosse: Vec<(Rect, Mossa)>,
}

impl Scena {
    pub fn new(fs: &Fs, file: Option<Id>) -> Self {
        let data = file.and_then(|f| fs.get(f)).and_then(|n| match &n.kind {
            Kind::Office(d) if [".pptx", ".odp"].iter().any(|e| n.name.to_ascii_lowercase().ends_with(e)) => Some(d.as_slice()),
            _ => None,
        });
        let read = data.and_then(unpack);
        let own = matches!((data, &read), (Some(d), Some((s, c))) if package(s, *c).as_deref() == Some(d));
        let read_failed = file.is_some() && read.is_none();
        let note = if file.is_some() && !read_failed && !own {
            say("Aperti testo, immagini e forme semplici; l'originale resta com'era.", "Opened text, images and simple shapes; the original stays as it was.").into()
        } else {
            String::new()
        };
        let (slides, tinta) = read.unwrap_or_else(|| (vec![Slide::default()], SIGILLO));
        Self { famiglie: Vec::new(),
            file,
            own,
            slides,
            tinta,
            nome: "Senza titolo",
            colora: false,
            cur: 0,
            edit: file.is_none().then_some(Field::Title),
            caret: 0,
            anchor: None,
            selecting: false,
            moving: None,
            scelto: None,
            presa: None,
            guide: (false, false),
            obj_copiato: None,
            apri: None,
            pdf: None,
            filo: None,
            inserisci: false,
            sorter: false,
            show: None,
            dirty: false,
            read_failed,
            notified: false,
            note,
            stat: String::new(),
            undo: Vec::new(),
            redo: Vec::new(),
            typing: false,
            copied: None,
            toast: None,
            toast_r: Rect::default(),
            nota: None,
            evidenze: Vec::new(),
            thumbs: Vec::new(),
            top: 0,
            cols: 1,
            slide_r: Rect::default(),
            boxes: [Rect::default(); 3],
            lines: Vec::new(),
            note_su: None,
            note_giu: 0,
            note_max: 0,
            regia: false,
            mosse: Vec::new(),
        }
    }

    fn text(&self, f: Field) -> &str {
        self.slides[self.cur].text(f)
    }

    fn text_mut(&mut self, f: Field) -> &mut String {
        let s = &mut self.slides[self.cur];
        match f {
            Field::Title => &mut s.title,
            Field::Body => &mut s.body,
            Field::Note => &mut s.note,
            Field::Obj(i) => &mut s.obj[i as usize].testo,
        }
    }

    /// Selezione nel campo in modifica (inizio, fine).
    fn sel(&self) -> Option<(usize, usize)> {
        let a = self.anchor.filter(|&a| a != self.caret)?;
        Some((a.min(self.caret), a.max(self.caret)))
    }

    /// Cursore e selezione dentro il testo (le righe disegnate possono essere di un tasto prima).
    fn fix(&mut self) {
        let n = self.slides[self.cur].obj.len();
        self.scelto = self.scelto.filter(|&i| i < n);
        if matches!(self.edit, Some(Field::Obj(i)) if i as usize >= n) {
            self.edit = None;
        }
        let Some(f) = self.edit else { return };
        let t = self.text(f);
        let ok = |c: usize| (0..=c.min(t.len())).rev().find(|&c| t.is_char_boundary(c)).unwrap_or(0);
        let (c, a) = (ok(self.caret), self.anchor.map(ok));
        (self.caret, self.anchor) = (c, a);
    }

    /// Fotografia per Annulla prima di cambiare le diapositive (le battute di fila fanno un passo).
    fn snap(&mut self, typing: bool) {
        if !(typing && self.typing) {
            self.undo.push((self.slides.clone(), self.cur, self.tinta));
            if self.undo.len() > 50 {
                self.undo.remove(0);
            }
            self.redo.clear();
        }
        self.typing = typing;
        self.dirty = true;
    }

    fn undo_redo(&mut self, back: bool) {
        let (from, to) = if back { (&mut self.undo, &mut self.redo) } else { (&mut self.redo, &mut self.undo) };
        let Some((s, c, t)) = from.pop() else { return };
        to.push((core::mem::replace(&mut self.slides, s), self.cur, core::mem::replace(&mut self.tinta, t)));
        self.nota = None;
        self.go(c);
        self.dirty = true;
        self.toast = None;
    }

    /// Va alla diapositiva `n`, col fuoco sulle diapositive.
    fn go(&mut self, n: usize) {
        self.lascia_nota();
        self.cur = n.min(self.slides.len() - 1);
        self.note_giu = 0;
        self.edit = None;
        self.scelto = None;
        self.anchor = None;
        self.typing = false;
    }

    /// Le parole `a..b` del campo `f`, una zona per riga.
    fn zone(&self, (f, a, b): (Field, usize, usize)) -> Vec<Rect> {
        let t = self.text(f);
        self.lines.iter().filter(|l| l.f == f && a < l.b && b > l.a).map(|l| {
            let x = x_at(l, t, a);
            Rect::new(x - 2, l.y, x_at(l, t, b) - x + 4, l.size * 5 / 4)
        }).collect()
    }

    /// Il commento della nota aperta.
    fn aperto(&self) -> Option<usize> {
        let (f, a, b) = self.nota.as_ref()?.0;
        self.slides[self.cur].commenti.iter().position(|t| (t.campo, t.a, t.b) == (f.n(), a, b))
    }

    /// Chiude la nota; quel che si stava scrivendo resta.
    fn lascia_nota(&mut self) {
        if let Some(v) = self.nota.as_mut().and_then(|n| n.1.lascia()) {
            self.nota_fa(Detto::Frase(v));
        }
    }

    fn nota_fa(&mut self, m: Detto) {
        let (k, Some((f, a, b))) = (self.aperto(), self.nota.as_ref().map(|n| n.0)) else { return };
        if matches!(m, Detto::Niente) {
            return;
        }
        self.snap(false);
        let v = &mut self.slides[self.cur].commenti;
        match (m, k) {
            (Detto::Frase(voce), Some(k)) => v[k].voci.push(voce),
            (Detto::Frase(voce), None) => v.push(Tratto { campo: f.n(), a, b, voci: vec![voce] }),
            (Detto::Risolvi, Some(k)) => _ = v.remove(k),
            _ => {}
        }
    }

    /// Commenta le parole scelte, la parola sotto il cursore o il campo intero; se lì un commento c'è già gli risponde.
    fn commenta(&mut self, cx: &Ctx) {
        self.lascia_nota();
        let f = self.edit.filter(|&f| matches!(f, Field::Title | Field::Body)).or_else(|| CAMPI[..2].iter().copied().find(|&f| !self.text(f).trim().is_empty()));
        let Some(f) = f else { return };
        if self.edit == Some(f) && self.sel().is_none() {
            self.word();
        }
        let (a, b) = self.sel().filter(|_| self.edit == Some(f)).unwrap_or((0, self.text(f).len()));
        self.anchor = None;
        if self.text(f)[a..b].trim().is_empty() {
            return;
        }
        let gia = self.slides[self.cur].commenti.iter().find(|t| t.campo == f.n() && t.a < b && a < t.b).map(|t| (f, t.a, t.b));
        self.sorter = false;
        self.nota = Some((gia.unwrap_or((f, a, b)), Nota::apri(cx, gia.is_none(), true)));
    }

    /// Va al commento dopo quello aperto, anche in un'altra diapositiva; dopo l'ultimo torna al primo.
    fn prossimo(&mut self, cx: &Ctx) {
        let tutti = || self.slides.iter().enumerate().flat_map(|(i, s)| s.commenti.iter().enumerate().map(move |(k, _)| (i, k)));
        let qui = (self.cur, self.aperto().map_or(0, |k| k + 1));
        let Some((i, k)) = tutti().find(|&x| x >= qui).or_else(|| tutti().next()) else { return };
        let t = &self.slides[i].commenti[k];
        let d = (CAMPI[t.campo as usize], t.a, t.b);
        self.go(i);
        self.sorter = false;
        self.nota = Some((d, Nota::apri(cx, false, false)));
    }

    fn begin(&mut self, f: Field, c: Option<usize>) {
        self.scelto = match f {
            Field::Obj(i) => Some(i as usize),
            _ => None,
        };
        self.edit = Some(f);
        self.caret = c.unwrap_or(self.text(f).len());
        self.anchor = None;
        self.typing = false;
    }

    /// Sposta il cursore; con Maiusc allarga la selezione.
    fn to(&mut self, c: usize, extend: bool) {
        if extend {
            self.anchor.get_or_insert(self.caret);
        } else {
            self.anchor = None;
        }
        self.caret = c;
        self.typing = false;
    }

    /// Scrive nel campo in modifica al posto della selezione; il titolo resta di una riga.
    fn put(&mut self, s: &str, typing: bool) {
        let Some(f) = self.edit else { return };
        let s = if f == Field::Title { s.split('\n').next().unwrap_or("") } else { s };
        let (mut a, mut b) = self.sel().unwrap_or((self.caret, self.caret));
        // In una tabella quel che si scrive resta nella sua cella.
        let pulito;
        let s = if self.tabella(f) {
            if self.text(f)[a..b].contains(['\n', '\t']) {
                (a, b) = (self.caret, self.caret);
            }
            pulito = s.replace(['\n', '\t'], " ");
            &pulito
        } else {
            s
        };
        let sl = &self.slides[self.cur];
        if sl.bytes() + s.len() + 1 > SLIDE_BYTES + (b - a) {
            self.note = say("La diapositiva è piena: al massimo 4 KB di testo.", "The slide is full: 4 KB of text at most.").into();
            return;
        }
        // Cambiano le parole: la nota si chiude, i commenti le seguono.
        self.lascia_nota();
        self.snap(typing);
        self.text_mut(f).replace_range(a..b, s);
        self.slides[self.cur].segui(f, a, b, s.len());
        self.caret = a + s.len();
        self.anchor = None;
    }

    fn erase(&mut self, back: bool) {
        let Some(f) = self.edit else { return };
        if self.sel().is_none() {
            let (t, c) = (self.text(f), self.caret);
            let o = if back { t[..c].chars().next_back().map_or(c, |ch| c - ch.len_utf8()) } else { t[c..].chars().next().map_or(c, |ch| c + ch.len_utf8()) };
            // Il filo fra due celle non si cancella.
            if o == c || self.tabella(f) && t[o.min(c)..o.max(c)].contains(['\n', '\t']) {
                return;
            }
            self.anchor = Some(o);
        }
        self.put("", true);
    }

    fn tabella(&self, f: Field) -> bool {
        matches!(f, Field::Obj(i) if self.slides[self.cur].obj.get(i as usize).is_some_and(|o| o.forma == TABELLA))
    }

    /// Cambia il testo di `f` fra `a` e `b`: segni e commenti seguono.
    fn cambia(&mut self, f: Field, a: usize, b: usize, s: &str) {
        self.text_mut(f).replace_range(a..b, s);
        self.slides[self.cur].segui(f, a, b, s.len());
    }

    /// Nella cella accanto (`sotto`: in quella sotto), aggiungendo una riga se si è in fondo.
    fn cella(&mut self, f: Field, sotto: bool, indietro: bool) {
        let v = oggetti::celle(self.text(f));
        let Some(k) = v.iter().position(|c| self.caret <= c.3) else { return };
        let (r, c) = (v[k].0, v[k].1);
        let a = if indietro {
            v[k.saturating_sub(1)]
        } else if let Some(&n) = v.iter().find(|x| if sotto { x.0 == r + 1 && x.1 <= c } else { (x.0, x.1) > (r, c) }) {
            v.iter().rfind(|x| sotto && x.0 == n.0 && x.1 <= c).copied().unwrap_or(n)
        } else {
            // La riga nuova porta già il cursore nella sua prima cella.
            return self.righe(0);
        };
        self.begin(f, Some(a.3));
    }

    /// Alla tabella scelta: aggiunge una riga (0) o una colonna (1), toglie la riga (2) o la colonna (3) del cursore.
    fn righe(&mut self, che: u16) {
        let Some(i) = self.scelto.filter(|&i| self.tabella(Field::Obj(i as u8))) else { return };
        let f = Field::Obj(i as u8);
        let v = oggetti::celle(self.text(f));
        let n = oggetti::griglia(self.text(f));
        let at = if self.edit == Some(f) { v.iter().find(|c| self.caret <= c.3).map_or((n.0 - 1, n.1 - 1), |c| (c.0, c.1)) } else { (n.0 - 1, n.1 - 1) };
        let riga = |r: usize| (v.iter().find(|c| c.0 == r).map_or(0, |c| c.2), v.iter().rfind(|c| c.0 == r).map_or(0, |c| c.3));
        if che == 0 && n.0 >= 20 || che == 1 && n.1 >= 8 || che == 2 && n.0 < 2 || che == 3 && n.1 < 2 {
            return;
        }
        self.lascia_nota();
        self.snap(false);
        match che {
            0 => {
                let fine = riga(at.0).1;
                self.cambia(f, fine, fine, &format!("\n{}", "\t".repeat(n.1 - 1)));
            }
            2 => {
                let (a, b) = riga(at.0);
                let (a, b) = if at.0 + 1 < n.0 { (a, b + 1) } else { (a - 1, b) };
                self.cambia(f, a, b, "");
            }
            // Le colonne si cambiano dal fondo, così i posti prima restano buoni.
            _ => {
                for r in (0..n.0).rev() {
                    let celle: Vec<_> = v.iter().filter(|c| c.0 == r).collect();
                    if che == 1 {
                        let dopo = celle.get(at.1).or(celle.last()).map_or(0, |c| c.3);
                        self.cambia(f, dopo, dopo, "\t");
                    } else if let Some(c) = celle.get(at.1) {
                        let (a, b) = if at.1 + 1 < celle.len() { (c.2, c.3 + 1) } else { (c.2.saturating_sub(1), c.3) };
                        self.cambia(f, a, b, "");
                    }
                }
            }
        }
        let o = &mut self.slides[self.cur].obj[i];
        let alta = o.r.h / n.0 as i32;
        match che {
            0 => o.r.h = (o.r.h + alta).min(oggetti::PH - o.r.y),
            2 => o.r.h -= alta,
            _ => {}
        }
        // Il cursore va nella cella nuova, o resta dov'era per quel che si può.
        if self.edit == Some(f) {
            let (r, c) = match che {
                0 => (at.0 + 1, 0),
                1 => (at.0, at.1 + 1),
                _ => at,
            };
            let v = oggetti::celle(self.text(f));
            let fine = v.iter().filter(|x| x.0 <= r && (x.0 < r || x.1 <= c)).next_back().map_or(0, |x| x.3);
            self.begin(f, Some(fine));
        }
    }

    /// Il campo che i comandi di stile toccano.
    fn campo(&self) -> Option<Field> {
        self.edit.or_else(|| self.scelto.map(|i| Field::Obj(i as u8)))
    }

    fn di_stile(&self) -> Vec<MenuItem> {
        di_stile(&self.famiglie, self.campo().and_then(|f| self.slides[self.cur].stile(f)))
    }

    /// La famiglia del campo: 0 quella del tema, poi le installate.
    fn carattere(&mut self, i: u16) {
        let Some(f) = self.campo().filter(|&f| f != Field::Note) else { return };
        let nome = (i as usize).checked_sub(1).and_then(|i| self.famiglie.get(i).cloned()).unwrap_or_default();
        self.snap(false);
        if let Some(st) = self.slides[self.cur].stile_mut(f) {
            st.carattere = nome;
        }
    }

    /// Grassetto, corsivo, sottolineato (0-2) sulle parole scelte o su tutto il campo; grandezza (3, 4) e
    /// allineamento (5-7) del campo.
    fn stile(&mut self, che: u16) {
        let Some(f) = self.campo() else { return };
        let (a, b) = self.sel().filter(|_| self.edit == Some(f)).unwrap_or((0, self.slides[self.cur].text(f).len()));
        if f == Field::Note || che < 3 && a == b {
            return;
        }
        self.snap(false);
        // Gli a capo e i fili fra le celle non hanno un aspetto.
        let vuoti: Vec<usize> = self.slides[self.cur].text(f).match_indices(['\n', '\t']).map(|m| m.0).collect();
        let Some(st) = self.slides[self.cur].stile_mut(f) else { return };
        match che {
            0..=2 => {
                st.alterna([RUN_B, RUN_I, RUN_U][che as usize], a, b);
                for i in vuoti {
                    if let Some(m) = st.segni.get_mut(i) {
                        *m = 0;
                    }
                }
            }
            3 => st.grande = (st.grande + 1).min(5),
            4 => st.grande = (st.grande - 1).max(-3),
            _ => st.allinea = (che - 4).min(3) as u8,
        }
    }

    /// Doppio clic: la parola sotto il cursore.
    fn word(&mut self) {
        let Some(f) = self.edit else { return };
        let (t, c) = (self.text(f), self.caret);
        let is = |ch: char| ch.is_alphanumeric() || ch == '\'' || ch == '’';
        let a = t[..c].char_indices().rev().take_while(|&(_, ch)| is(ch)).last().map_or(c, |(i, _)| i);
        let b = t[c..].char_indices().find(|&(_, ch)| !is(ch)).map_or(t.len(), |(i, _)| c + i);
        (self.anchor, self.caret) = (Some(a), b);
    }

    /// Riga disegnata del posto `c` del campo: l'ultima che comincia prima.
    fn line_of(&self, f: Field, c: usize) -> Option<usize> {
        self.lines.iter().enumerate().filter(|(_, l)| l.f == f && l.a <= c).map(|(i, _)| i).next_back()
    }

    /// Riga del campo `f` più vicina a `y`.
    /// La riga di `f` più vicina a (x, y): prima l'altezza, poi (nelle tabelle) la colonna.
    fn near(&self, f: Field, x: i32, y: i32) -> Option<&Line> {
        let dx = |l: &Line| (l.x - x).max(x - l.x - l.stops.last().copied().unwrap_or(0)).max(0);
        self.lines.iter().filter(|l| l.f == f).min_by_key(|l| (if y < l.y { l.y - y } else { (y - l.y - l.size * 5 / 4).max(0) }, dx(l)))
    }

    /// Posto nel testo più vicino a `x` sulla riga `l`.
    fn pos(&self, l: &Line, x: i32) -> usize {
        let t = self.text(l.f).get(l.a..l.b).unwrap_or("");
        let k = (0..l.stops.len()).min_by_key(|&k| (l.x + l.stops[k] - x).abs()).unwrap_or(0);
        l.a + t.char_indices().nth(k).map_or(t.len(), |(i, _)| i)
    }

    /// Campo e posto sotto (x, y) nella diapositiva grande.
    fn hit(&self, x: i32, y: i32) -> Option<(Field, usize)> {
        if !self.slide_r.contains(x, y) && !self.boxes[2].contains(x, y) {
            return None;
        }
        let f = CAMPI.into_iter().zip(self.boxes).find(|(_, b)| b.inset(-8).contains(x, y)).map(|(f, _)| f);
        let f = f.or_else(|| self.lines.iter().find(|l| matches!(l.f, Field::Title | Field::Body) && y >= l.y && y < l.y + l.size * 5 / 4).map(|l| l.f))?;
        Some((f, self.pos(self.near(f, x, y)?, x)))
    }

    fn vertical(&mut self, down: bool, extend: bool) {
        let Some(f) = self.edit else { return };
        let Some(i) = self.line_of(f, self.caret) else { return };
        let x = x_at(&self.lines[i], self.text(f), self.caret);
        let y = self.lines[i].y;
        // La riga sotto (o sopra) dello stesso campo, nella stessa colonna.
        let stesso = self.lines.iter().filter(|l| l.f == f && if down { l.y > y } else { l.y < y }).min_by_key(|l| ((l.y - y).abs(), (l.x - x).abs()));
        if let Some(c) = stesso.map(|l| self.pos(l, x)) {
            return self.to(c, extend);
        }
        let j = if down { i + 1 } else { i.wrapping_sub(1) };
        match self.lines.get(j) {
            // Dal titolo in giù si entra nel testo, dal testo in su nel titolo.
            Some(l) if !extend && l.f != f => {
                let (g, c) = (l.f, self.pos(l, x));
                self.begin(g, Some(c));
            }
            _ => {
                let c = if down { self.text(f).len() } else { 0 };
                self.to(c, extend);
            }
        }
    }

    fn line_end(&mut self, end: bool, extend: bool) {
        let Some(f) = self.edit else { return };
        if let Some(i) = self.line_of(f, self.caret) {
            let c = if end { self.lines[i].b } else { self.lines[i].a };
            self.to(c, extend);
        }
    }

    fn insert(&mut self, s: Slide) -> bool {
        if self.slides.len() >= MAX_SLIDES {
            self.note = say("Al massimo 40 diapositive.", "40 slides at most.").into();
            return false;
        }
        self.snap(false);
        self.slides.insert(self.cur + 1, s);
        self.go(self.cur + 1);
        true
    }

    fn remove(&mut self, now: u32) {
        if self.slides.len() == 1 {
            self.note = say("Resta almeno una diapositiva.", "At least one slide stays.").into();
            return;
        }
        self.snap(false);
        self.slides.remove(self.cur);
        self.go(self.cur);
        self.toast = Some((say("Diapositiva eliminata", "Slide deleted").into(), now));
    }

    /// Sposta la diapositiva al posto `to`.
    fn shift(&mut self, to: usize) {
        let to = to.min(self.slides.len() - 1);
        if to != self.cur {
            self.snap(false);
            let s = self.slides.remove(self.cur);
            self.slides.insert(to, s);
        }
        self.go(to);
    }

    /// Copia il testo scelto o, col fuoco sulle diapositive, la diapositiva.
    fn copy(&mut self, cx: &mut Ctx) -> bool {
        match self.edit {
            Some(f) => {
                let Some((a, b)) = self.sel() else { return false };
                *cx.clip = self.text(f)[a..b].into();
            }
            None if self.scelto.is_some() => {
                let o = self.slides[self.cur].obj[self.scelto.unwrap_or(0)].clone();
                *cx.clip = if o.testo.is_empty() { say("Oggetto", "Object").into() } else { o.testo.clone() };
                self.obj_copiato = Some((o, cx.clip.clone()));
            }
            None => {
                let s = self.slides[self.cur].clone();
                *cx.clip = s.joined();
                self.copied = Some(s);
            }
        }
        true
    }

    fn cut(&mut self, cx: &mut Ctx) {
        if self.copy(cx) {
            match self.edit {
                Some(_) => self.put("", false),
                None if self.scelto.is_some() => self.togli(),
                None => self.remove(cx.now_ms),
            }
        }
    }

    /// Incolla il testo; col fuoco sulle diapositive una diapositiva dopo questa (dagli appunti di
    /// un'altra app: la prima riga è il titolo).
    fn paste(&mut self, cx: &mut Ctx) {
        let t = cx.clip.clone();
        if self.edit.is_some() {
            self.put(&t, false);
        } else if let Some((o, _)) = self.obj_copiato.clone().filter(|o| o.1 == t) {
            self.aggiungi(o);
        } else if !t.is_empty() {
            let s = self.copied.clone().filter(|s| s.joined() == t).unwrap_or_else(|| Slide::from(&t));
            self.insert(s);
        }
    }

    /// Mette l'oggetto sopra agli altri e lo sceglie.
    fn aggiungi(&mut self, o: Oggetto) -> bool {
        let sl = &self.slides[self.cur];
        let images = self.slides.iter().flat_map(|s| &s.obj).filter(|o| o.foto.is_some()).count();
        let bytes: usize = self.slides.iter().flat_map(|s| &s.obj).chain(Some(&o)).filter_map(|o| Some(o.foto.as_ref()?.file.len())).sum();
        if sl.obj.len() >= OBJECTS || o.foto.is_some() && (images >= MAX_IMAGES || bytes > FILE_BYTES - 256 * 1024) || sl.bytes() + o.testo.len() >= SLIDE_BYTES {
            self.note = say("Qui non ci sta altro.", "Nothing else fits here.").into();
            return false;
        }
        self.snap(false);
        let sl = &mut self.slides[self.cur];
        sl.obj.push(o);
        (self.scelto, self.edit, self.anchor, self.sorter) = (Some(sl.obj.len() - 1), None, None, false);
        true
    }

    fn inserisci_forma(&mut self, forma: u8) {
        let n = self.slides[self.cur].obj.len();
        if self.aggiungi(Oggetto::nuovo(forma, self.tinta, n)) && forma == TESTO {
            self.begin(Field::Obj(n as u8), None);
        }
    }

    /// Il grafico scelto prende il tipo `tipo`; senza, ne entra uno nuovo con numeri di prova da riscrivere.
    fn grafico(&mut self, tipo: u32) {
        if let Some(i) = self.scelto.filter(|&i| self.slides[self.cur].obj.get(i).is_some_and(|o| o.forma == GRAFICO)) {
            self.snap(false);
            self.slides[self.cur].obj[i].colore = tipo;
            return;
        }
        let mut o = Oggetto::nuovo(GRAFICO, 0, self.slides[self.cur].obj.len());
        o.colore = tipo;
        o.testo = say("Titolo del grafico\nPrima 4\nSeconda 7\nTerza 5", "Chart title\nFirst 4\nSecond 7\nThird 5").into();
        self.aggiungi(o);
    }

    fn togli(&mut self) {
        if let Some(i) = self.scelto.filter(|&i| i < self.slides[self.cur].obj.len()) {
            self.snap(false);
            self.slides[self.cur].obj.remove(i);
            (self.scelto, self.edit, self.anchor) = (None, None, None);
        }
    }

    /// Porta l'oggetto scelto davanti a tutti, o dietro.
    fn ordina(&mut self, davanti: bool) {
        let Some(i) = self.scelto else { return };
        self.snap(false);
        let obj = &mut self.slides[self.cur].obj;
        let o = obj.remove(i);
        let j = if davanti { obj.len() } else { 0 };
        obj.insert(j, o);
        (self.scelto, self.edit) = (Some(j), None);
    }

    /// Tasti con un oggetto scelto: le frecce lo muovono (Maiusc di più), Invio ci scrive, Tab passa al prossimo.
    fn obj_key(&mut self, cx: &mut Ctx, i: usize, k: Key, m: Mods) -> bool {
        let n = self.slides[self.cur].obj.len();
        let d = if m.shift { 24 } else { 4 };
        match k {
            Key::Left | Key::Right | Key::Up | Key::Down => {
                let (x, y) = match k { Key::Left => (-d, 0), Key::Right => (d, 0), Key::Up => (0, -d), _ => (0, d) };
                self.snap(true);
                self.slides[self.cur].obj[i].sposta(x, y);
            }
            Key::Delete | Key::Backspace => self.togli(),
            Key::Esc => self.scelto = None,
            Key::Tab => self.scelto = Some((i + if m.shift { n - 1 } else { 1 }) % n),
            Key::Enter | Key::F(2) if self.slides[self.cur].obj[i].parlante() => self.begin(Field::Obj(i as u8), None),
            Key::Char(c) if m.ctrl && matches!(c, 'd' | 'D') => self.menu(cx, DUPO),
            Key::Char(c) if !c.is_control() && !m.ctrl && !m.alt && self.slides[self.cur].obj[i].parlante() => {
                self.begin(Field::Obj(i as u8), None);
                self.put(c.encode_utf8(&mut [0; 4]), true);
            }
            _ => return false,
        }
        true
    }

    fn play(&mut self, cx: &mut Ctx, from: usize, prova: bool) {
        self.go(from);
        self.nota = None;
        self.show = Some(Show { da: cx.now_ms, prova, ..Show::default() });
        self.regia = prova || cx.altro;
        cx.reqs.push(Req::Full(true));
    }

    fn stop(&mut self, cx: &mut Ctx) {
        (self.show, self.regia) = (None, false);
        cx.reqs.push(Req::Full(false));
    }

    /// Avanti o indietro in presentazione; dopo l'ultima lo schermo nero della fine.
    fn step(&mut self, cx: &mut Ctx, fwd: bool) {
        let n = self.slides.len();
        self.note_giu = 0;
        let Some(sh) = self.show.as_mut() else { return };
        (sh.screen, sh.da_dove) = (0, None);
        match (fwd, sh.end) {
            (true, true) => self.stop(cx),
            (true, false) if self.cur + 1 < n => {
                // Si passa solo andando avanti: indietro è un salto, come in Impress.
                sh.da_dove = (self.slides[self.cur + 1].passa != 0).then_some((self.cur, cx.now_ms, 0));
                self.cur += 1;
            }
            (true, false) => sh.end = true,
            (false, true) => sh.end = false,
            (false, false) => self.cur = self.cur.saturating_sub(1),
        }
    }

    /// Tasti della presentazione, come in Impress.
    fn show_key(&mut self, cx: &mut Ctx, k: Key) -> bool {
        let last = self.slides.len() - 1;
        let Some(sh) = self.show.as_mut() else { return false };
        let jump = core::mem::take(&mut sh.jump);
        match k {
            Key::Char(c @ '0'..='9') => sh.jump = (jump * 10 + (c as usize - '0' as usize)).min(999),
            Key::Enter if jump > 0 => (self.cur, sh.end, sh.screen) = ((jump - 1).min(last), false, 0),
            Key::Home => (self.cur, sh.end, sh.screen) = (0, false, 0),
            Key::End => (self.cur, sh.end, sh.screen) = (last, false, 0),
            Key::Char('b' | 'B' | '.') => sh.screen = if sh.screen == 1 { 0 } else { 1 },
            Key::Char('w' | 'W' | ',') => sh.screen = if sh.screen == 2 { 0 } else { 2 },
            Key::Esc | Key::Char('-') => self.stop(cx),
            // Le note lunghe scendono con le frecce, poi si va avanti.
            Key::Down if self.regia && self.note_giu < self.note_max => self.note_giu += self.boxes[2].h / 2,
            Key::Up if self.regia && self.note_giu > 0 => self.note_giu -= self.boxes[2].h / 2,
            Key::Right | Key::Down | Key::PgDn | Key::Enter | Key::Char(' ' | 'n' | 'N') => self.step(cx, true),
            Key::Left | Key::Up | Key::PgUp | Key::Backspace | Key::Char('p' | 'P') => self.step(cx, false),
            _ => return false,
        }
        true
    }

    /// Tasti in Ordine diapositive: frecce nella griglia, Invio apre, Canc elimina.
    fn sorter_key(&mut self, cx: &mut Ctx, k: Key) -> bool {
        let (c, cols, n) = (self.cur, self.cols.max(1), self.slides.len());
        let to = match k {
            Key::Left => c.saturating_sub(1),
            Key::Right => c + 1,
            Key::Up | Key::PgUp => c.saturating_sub(cols),
            Key::Down | Key::PgDn if c + cols < n => c + cols,
            Key::Down | Key::PgDn => c,
            Key::Home => 0,
            Key::End => n - 1,
            Key::Enter => {
                self.sorter = false;
                return true;
            }
            Key::Delete | Key::Backspace => {
                self.remove(cx.now_ms);
                return true;
            }
            _ => return false,
        };
        self.go(to);
        true
    }

    /// Col fuoco sulle diapositive: frecce, Invio ne aggiunge una (Impress), F2 o Tab scrive.
    fn pane_key(&mut self, cx: &mut Ctx, k: Key, m: Mods) -> bool {
        if let Some(i) = self.scelto {
            return self.obj_key(cx, i, k, m);
        }
        match k {
            Key::Up | Key::Left | Key::PgUp => self.go(self.cur.saturating_sub(1)),
            Key::Down | Key::Right | Key::PgDn => self.go(self.cur + 1),
            Key::Home => self.go(0),
            Key::End => self.go(usize::MAX),
            Key::Enter => self.menu(cx, NEW),
            Key::F(2) | Key::Tab => self.begin(Field::Title, None),
            Key::Delete | Key::Backspace => self.remove(cx.now_ms),
            Key::Char(c) if !c.is_control() && !m.ctrl && !m.alt => {
                self.begin(Field::Title, None);
                self.put(c.encode_utf8(&mut [0; 4]), true);
            }
            _ => return false,
        }
        true
    }

    fn edit_key(&mut self, f: Field, k: Key, m: Mods) -> bool {
        let sh = m.shift;
        match k {
            // Da un oggetto si esce tenendolo scelto.
            Key::Esc => (self.edit, self.anchor, self.typing) = (None, None, false),
            Key::Tab if self.tabella(f) => self.cella(f, false, sh),
            Key::Enter if self.tabella(f) => self.cella(f, true, false),
            Key::Tab if matches!(f, Field::Obj(_)) => (self.edit, self.anchor) = (None, None),
            Key::Tab => self.begin(if f == Field::Title { Field::Body } else if f == Field::Body && self.boxes[2].h > 0 { Field::Note } else { Field::Title }, None),
            Key::Enter if f == Field::Title => self.begin(Field::Body, None),
            Key::Enter => self.put("\n", true),
            Key::Backspace => self.erase(true),
            Key::Delete => self.erase(false),
            Key::Left | Key::Right => {
                let (t, c) = (self.text(f), self.caret);
                let to = match self.sel() {
                    Some((a, b)) if !sh => if k == Key::Left { a } else { b },
                    _ if k == Key::Left => t[..c].chars().next_back().map_or(c, |ch| c - ch.len_utf8()),
                    _ => t[c..].chars().next().map_or(c, |ch| c + ch.len_utf8()),
                };
                self.to(to, sh);
            }
            Key::Up | Key::Down => self.vertical(k == Key::Down, sh),
            Key::Home | Key::End if m.ctrl => {
                let c = if k == Key::End { self.text(f).len() } else { 0 };
                self.to(c, sh);
            }
            Key::Home | Key::End => self.line_end(k == Key::End, sh),
            Key::PgUp => self.go(self.cur.saturating_sub(1)),
            Key::PgDn => self.go(self.cur + 1),
            Key::Char(c) if !c.is_control() && !m.ctrl && !m.alt => self.put(c.encode_utf8(&mut [0; 4]), true),
            _ => return false,
        }
        true
    }

    fn save(&mut self, cx: &mut Ctx) {
        let Some(data) = package(&self.slides, self.tinta) else {
            self.note = say("Salvataggio non riuscito: troppo testo.", "Save failed: too much text.").into();
            return;
        };
        let docs = cx.fs.docs;
        let own = self.file.filter(|&f| self.own && cx.fs.exists(f) && cx.fs.node(f).parent == docs);
        let name = match own {
            Some(f) => cx.fs.node(f).name.clone(),
            None => {
                let n = self.file.filter(|&f| cx.fs.exists(f)).map_or(crate::lang::tr(self.nome), |f| cx.fs.node(f).name.as_str());
                cx.fs.free_name(docs, &format!("{}.pptx", n.rsplit_once('.').map_or(n, |(s, _)| s)))
            }
        };
        if cx.office_store.is_some_and(|w| !w(&name, &data, own.is_some())) {
            office_files::notify(cx, AppKind::Scena, "Salvataggio su disco non riuscito. Le modifiche restano nella finestra.");
            return;
        }
        let f = own.unwrap_or_else(|| {
            if self.file.is_some() {
                self.note = format!("{} {name}: {}", say("Salvata nei Documenti come", "Saved in Documents as"), say("l'originale resta com'era.", "the original stays as it was."));
            }
            cx.fs.add(docs, &name, Kind::Office(Vec::new()), 0, cx.now_min)
        });
        let n = cx.fs.node_mut(f);
        (n.size, n.mtime, n.kind) = (data.len() as u64, cx.now_min, Kind::Office(data));
        (self.file, self.own, self.dirty) = (Some(f), true, false);
    }

    /// PDF di quel che si vede: ogni diapositiva disegnata com'è, una per pagina; con `note`, su un A4 con
    /// le parole di chi presenta sotto.
    fn export(&mut self, cx: &mut Ctx, p: &mut Painter, note: bool) {
        const W: i32 = 1280;
        const H: i32 = 720;
        let mut buf = vec![0u32; (W * H) as usize];
        let mut disegni = Vec::with_capacity(self.slides.len());
        for (i, s) in self.slides.iter().enumerate() {
            let mut q = Painter::new(&mut buf, W, H, W as usize, 256, p.fonts.as_deref_mut());
            let r = Rect::new(0, 0, W, H);
            let lines = lay(&mut q, s, r, i == 0);
            paint_slide(&mut q, s, r, i == 0, self.tinta, &lines, None, &[], 0);
            drop(q);
            let img = prisma::Image { w: W as u32, h: H as u32, px: core::mem::take(&mut buf) };
            let jpeg = prisma::image::jpeg::encode(&img, 88);
            buf = img.px;
            let testo = s.obj.iter().fold(s.joined(), |t, o| t + "\n" + &o.testo);
            disegni.push((jpeg.unwrap_or_default(), testo));
        }
        let fogli: Vec<Foglio> = disegni.iter().zip(&self.slides).map(|((jpeg, testo), s)| Foglio { jpeg, w: W as usize, h: H as usize, testo, note: note.then_some(s.note.as_str()) }).collect();
        let mut out = vec![0; disegni.iter().map(|d| d.0.len() + d.1.len() * 2 + 8192).sum::<usize>() + 4096];
        let Some(n) = haiku_office::pdf::write_fogli(&fogli, &mut out) else {
            self.note = say("Esportazione non riuscita.", "Export failed.").into();
            return;
        };
        out.truncate(n);
        if let Some(id) = office_files::save_copy(cx, AppKind::Scena, self.file, out, "pdf") {
            self.note = format!("{} {}", say("Esportata nei Documenti:", "Exported to Documents:"), cx.fs.node(id).name);
        }
    }

    fn draw_normal(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, focus: bool) {
        let th = cx.th;
        let n = self.slides.len();
        // Pannello delle diapositive; sullo schermo stretto un foglio alla volta: solo la diapositiva.
        let pw = if r.w < 600 { 0 } else { (r.w / 6).clamp(150, 230) };
        if pw > 0 {
            p.fill(Rect::new(r.x, r.y, pw, r.h), th.sidebar);
            p.fill(Rect::new(r.x + pw - 1, r.y, 1, r.h), th.sep);
            let tw = pw - 44;
            let step = tw * 9 / 16 + 14;
            let vis = ((r.h - 12) / step).max(1) as usize;
            self.top = self.top.min(self.cur).max((self.cur + 1).saturating_sub(vis)).min(n.saturating_sub(vis));
            for i in self.top..(self.top + vis).min(n) {
                let tr = Rect::new(r.x + 30, r.y + 12 + (i - self.top) as i32 * step, tw, tw * 9 / 16);
                self.thumb(cx, p, tr, i);
                p.text_raw(r.x + 8, tr.y, th.fs_small, &format!("{}", i + 1), if i == self.cur { th.text } else { th.text2 }, Face::Ui, Weight::Regular);
            }
            if let Some((from, to)) = self.moving.filter(|m| m.0 != m.1) {
                if let Some(&(tr, _)) = self.thumbs.iter().find(|t| t.1 == to) {
                    p.fill(Rect::new(tr.x, if to < from { tr.y - 8 } else { tr.b() + 5 }, tr.w, 3), th.accent);
                }
            }
        }
        let area = Rect::new(r.x + pw, r.y, r.w - pw, r.h);
        p.fill(area, th.toolbar);
        let mg = if pw > 0 { 28 } else { 10 };
        let nh = if self.note_su.unwrap_or(area.h >= 380) { (area.h / 5).clamp(56, 150) } else { 0 };
        let s = fit(Rect::new(area.x, area.y, area.w, area.h - nh), mg);
        let cover = self.cur == 0;
        self.lines = lay(p, &self.slides[self.cur], s, cover);
        if let Some(Field::Obj(i)) = self.edit {
            if let Some(o) = self.slides[self.cur].obj.get(i as usize).filter(|o| o.forma == GRAFICO) {
                let size = (s.w * 22 / 960).max(1);
                wrap(p, &o.testo, (Field::Obj(i), 0, &Stile::default()), o.su(s).inset(size / 2), size, false, false, &mut self.lines);
            }
        }
        let [tb, bb] = boxes(s, cover);
        // Le note larghe come la diapositiva, coi margini suoi.
        let nr = if nh > 0 { Rect::new(s.x, area.b() - nh, s.w, nh - mg.min(16)) } else { Rect::default() };
        (self.slide_r, self.boxes) = (s, [tb, bb, nr]);
        let edit = self.edit.filter(|_| focus);
        let sel = edit.zip(self.sel()).map(|(f, (a, b))| (f, a, b));
        self.evidenze.clear();
        for (k, t) in self.slides[self.cur].commenti.iter().enumerate() {
            self.evidenze.extend(self.zone((CAMPI[t.campo as usize], t.a, t.b)).into_iter().map(|r| (r, k)));
        }
        // Le parole che si stanno commentando sono già evidenziate.
        let aperte = self.nota.as_ref().map_or(Vec::new(), |n| self.zone(n.0));
        if self.nota.as_ref().is_some_and(|n| n.1.nuova) {
            self.evidenze.extend(aperte.iter().map(|&r| (r, usize::MAX)));
        }
        paint_slide(p, &self.slides[self.cur], s, cover, self.tinta, &self.lines, sel, &self.evidenze, commenti::evidenza(PAPER, th));
        p.stroke(s, 0, 1, th.sep);
        if nh > 0 {
            let on = self.edit == Some(Field::Note);
            p.rrect(nr, 10, ui::incavo(th));
            if on && focus {
                p.stroke(nr, 10, 2, th.accent);
            }
            let dove = nr.inset(10);
            if self.text(Field::Note).is_empty() && !on {
                p.text_fit(dove.x, dove.y, th.fs, "Note per chi presenta", th.text2, dove.w, Weight::Regular);
            }
            self.paint_note(p, dove, th.fs, th, sel, edit == Some(Field::Note));
        }
        // Segnaposto come in Impress; il campo in modifica ha il suo riquadro.
        let (ts, bs) = sizes(s.w, cover);
        for (k, f) in CAMPI.into_iter().take(2).enumerate() {
            let b = self.boxes[k];
            // Dove c'è un oggetto il segnaposto si toglie di mezzo.
            let coperto = self.slides[self.cur].obj.iter().any(|o| o.su(s).intersect(&b).w > 0 && o.su(s).intersect(&b).h > 0);
            if self.edit == Some(f) {
                p.stroke(b.inset(-4), 0, 1, if focus { th.accent } else { th.sep });
            } else if self.text(f).is_empty() && !coperto {
                p.stroke(b, 0, 1, MUTED);
                let (t, size) = if f == Field::Title { (say("Fai clic per aggiungere un titolo", "Click to add Title"), ts) } else { (say("Fai clic per aggiungere il testo", "Click to add Text"), bs) };
                let w = p.width_raw(size, t, Face::Ui, Weight::Regular).min(b.w);
                let y = if f == Field::Title { b.b() - size * 29 / 20 } else { b.cy() - size * 5 / 8 };
                p.fit_raw(b.cx() - w / 2, y, size, t, MUTED, b.w, Face::Ui, Weight::Regular);
            }
        }
        if let Some(o) = self.scelto.and_then(|i| self.slides[self.cur].obj.get(i)) {
            o.scelto(p, s, th.accent, th.window);
        }
        if let Some(i) = edit.filter(|&f| f != Field::Note).and_then(|f| self.line_of(f, self.caret)) {
            let l = &self.lines[i];
            let x = x_at(l, self.text(l.f), self.caret);
            p.fill(Rect::new(x, l.y, (l.size / 16).max(1), l.size * 5 / 4), l.ink);
        }
        if self.presa.is_some_and(|g| g.4) {
            let (vx, hy) = oggetti::punto(s, oggetti::PW / 2, oggetti::PH / 2);
            if self.guide.0 {
                p.fill(Rect::new(vx, s.y, 1, s.h), th.accent);
            }
            if self.guide.1 {
                p.fill(Rect::new(s.x, hy, s.w, 1), th.accent);
            }
        }
        let aperto = self.aperto();
        if let Some((d, mut n)) = self.nota.take().filter(|n| n.1.nuova || aperto.is_some() || !n.1.aperta()) {
            let voci = aperto.map_or(&[][..], |k| &self.slides[self.cur].commenti[k].voci);
            n.disegna(cx, p, Rect { h: area.h - nh, ..area }, &aperte, voci, false);
            self.nota = Some((d, n));
        }
    }

    /// Le note della diapositiva in `r`, scese quanto serve: dove si scrive, o dove le ha portate la rotella.
    fn paint_note(&mut self, p: &mut Painter, r: Rect, size: i32, th: &crate::theme::Theme, sel: Option<(Field, usize, usize)>, scrive: bool) {
        let n = self.lines.len();
        let tot = wrap(p, &self.slides[self.cur].note, (Field::Note, 0, &Stile::default()), r, size, false, false, &mut self.lines) - size / 4 - r.y;
        self.note_max = (tot - r.h).max(0);
        if let Some(i) = self.line_of(Field::Note, self.caret).filter(|_| scrive) {
            let y = self.lines[i].y - r.y;
            self.note_giu = self.note_giu.min(y).max(y + size * 5 / 4 - r.h);
        }
        self.note_giu = self.note_giu.clamp(0, self.note_max);
        self.lines[n..].iter_mut().for_each(|l| l.y -= self.note_giu);
        let old = p.clip_to(r);
        let t = &self.slides[self.cur].note;
        for l in &self.lines[n..] {
            if let Some((_, a, b)) = sel.filter(|q| q.0 == l.f && q.1 <= l.b && q.2 > l.a) {
                let x0 = x_at(l, t, a.max(l.a));
                let x1 = if b > l.b { x_at(l, t, l.b) + size / 3 } else { x_at(l, t, b) };
                p.fill(Rect::new(x0, l.y, x1 - x0, size * 5 / 4), th.sel_soft);
            }
            p.text_raw(l.x, l.y, size, t.get(l.a..l.b).unwrap_or(""), th.text, Face::Ui, Weight::Regular);
        }
        if let Some(l) = self.line_of(Field::Note, self.caret).filter(|_| scrive).map(|i| &self.lines[i]) {
            p.fill(Rect::new(x_at(l, t, self.caret), l.y, 1, size * 5 / 4), th.text);
        }
        p.restore(old);
        ui::scrollbar(p, Rect::new(r.x, r.y, r.w + 8, r.h), tot, r.h, self.note_giu, th);
    }

    /// Che cosa vede il pubblico: la diapositiva, il nero o il bianco.
    fn paint_show(&self, p: &mut Painter, r: Rect) {
        let Some(sh) = &self.show else { return };
        p.fill(r, if sh.screen == 2 { 0xFFFFFFFF } else { 0xFF000000 });
        if sh.screen == 0 && !sh.end {
            let s = fit(r, 0);
            let una = |p: &mut Painter, i: usize, at: Rect| {
                let lines = lay(p, &self.slides[i], at, i == 0);
                paint_slide(p, &self.slides[i], at, i == 0, self.tinta, &lines, None, &[], 0);
            };
            let Some((prima, _, k)) = sh.da_dove.filter(|d| d.0 < self.slides.len()) else { return una(p, self.cur, s) };
            let old = p.clip_to(s);
            match self.slides[self.cur].passa {
                // La nuova spinge via quella di prima.
                2 => {
                    let dx = s.w * (256 - k) / 256;
                    una(p, prima, s.offset(dx - s.w, 0));
                    una(p, self.cur, s.offset(dx, 0));
                }
                // La nuova si scopre da sinistra.
                3 => {
                    una(p, prima, s);
                    let prima = p.clip_to(Rect::new(s.x, s.y, s.w * k / 256, s.h));
                    una(p, self.cur, s);
                    p.restore(prima);
                }
                // La nuova affiora sopra quella di prima.
                _ => {
                    una(p, prima, s);
                    let o = p.opacity;
                    p.opacity = o * k as u32 / 256;
                    una(p, self.cur, s);
                    p.opacity = o;
                }
            }
            p.restore(old);
        }
    }

    /// La vista di chi presenta: adesso, la prossima, le note e il tempo. In verticale una cosa sotto l'altra, coi
    /// comandi in basso, dove arriva il pollice.
    fn draw_regia(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect) {
        let th = cx.th;
        self.mosse.clear();
        p.fill(r, th.window);
        let (n, g) = (self.slides.len(), (r.w.min(r.h) / 40).clamp(8, 20));
        let (q, bh) = (r.inset((r.w.min(r.h) / 20).clamp(10, 40)), if r.h < 400 { 32 } else { 44 });
        let lato = r.w > r.h;
        let ora = if lato { fit(Rect::new(q.x, q.y, (q.w - g) * 61 / 100, q.h - bh - g), 0) } else { Rect::new(q.x, q.y, q.w, q.w * 9 / 16) };
        // Di fianco il blocco sta in mezzo all'altezza, e le note finiscono dove finiscono i comandi.
        let ora = if lato { Rect::new(q.x, q.y + (q.h - ora.h - g - bh) / 2, ora.w, ora.h) } else { ora };
        let barra = Rect::new(ora.x, if lato { ora.b() + g } else { q.b() - bh }, ora.w, bh);
        let col = if lato { Rect::new(ora.r() + g, ora.y, q.r() - ora.r() - g, barra.b() - ora.y) } else { Rect::new(q.x, ora.b() + g, q.w, barra.y - ora.b() - 2 * g) };
        let sh = self.show.as_ref().map_or((0, false, 0), |s| (s.screen, s.end, s.sec));
        self.paint_show(p, ora);
        let detto = match sh {
            (1, ..) => say("Schermo nero: B per tornare", "Black screen: B to go back"),
            (2, ..) => say("Schermo bianco: W per tornare", "White screen: W to go back"),
            (_, true, _) => say("Fine della presentazione", "End of presentation"),
            _ => "",
        };
        let w = p.width_raw(th.fs, detto, Face::Ui, Weight::Regular);
        p.text_raw(ora.cx() - w / 2, ora.cy() - th.fs / 2, th.fs, detto, 0xFF9A9A9A, Face::Ui, Weight::Regular);
        self.mosse.push((ora, Mossa::Avanti));
        // Poi: quella che viene, o che non ce n'è più.
        let fatta = self.cur + 1 >= n;
        p.text_fit(col.x, col.y, th.fs, if fatta { "È l'ultima" } else { "Poi" }, th.text2, col.w, Weight::Regular);
        let y = col.y + th.fs * 3 / 2 + 4;
        let w = if lato { col.w } else { col.w / 2 }.min((col.h * 6 / 10 - th.fs * 2).max(16) * 16 / 9);
        let poi = Rect::new(col.x, y, w, if fatta { 0 } else { w * 9 / 16 });
        if !fatta {
            let s = &self.slides[self.cur + 1];
            if poi.w < 200 {
                paint_thumb(p, s, poi, false, self.tinta);
            } else {
                let lines = lay(p, s, poi, false);
                paint_slide(p, s, poi, false, self.tinta, &lines, None, &[], 0);
            }
            self.mosse.push((poi, Mossa::Avanti));
        }
        let y = poi.b() + g;
        let nr = Rect::new(col.x, y, col.w - 8, col.b() - y);
        self.lines.clear();
        self.boxes[2] = nr;
        self.paint_note(p, nr, (q.w / 60).clamp(th.fs + 1, 24), th, None, false);
        self.mosse.push((nr, Mossa::Note));
        // I comandi: indietro e avanti, a che punto è, il tempo, fine.
        let b = |k: i32| Rect::new(barra.x + k * (bh + 4), barra.y, bh, bh);
        for (z, s, nome, m) in [(b(0), Sym::Back, "Indietro", Mossa::Indietro), (b(1), Sym::Forward, "Avanti", Mossa::Avanti), (Rect::new(barra.r() - bh, barra.y, bh, bh), Sym::Ferma, "Fine", Mossa::Fine)] {
            ui::icon_button(p, cx.icons, z, s, false, th);
            p.nome(z, crate::lang::tr(nome));
            self.mosse.push((z, m));
        }
        let (fs, x) = (th.fs * 3 / 2, b(1).r() + 12);
        let t = format!("{:02}:{:02}", sh.2 / 60, sh.2 % 60);
        let w = p.width_raw(fs, &t, Face::Mono, Weight::Bold);
        let z = Rect::new(barra.r() - bh - 8 - w - 24, barra.y, w + 24, bh);
        if p.tocco(z) > 0 {
            p.rrect(z, bh / 2, th.hover);
        }
        p.nome(z, crate::lang::tr("Riparti da zero"));
        p.text_raw(z.x + 12, z.cy() - fs * 5 / 8, fs, &t, th.text, Face::Mono, Weight::Bold);
        self.mosse.push((z, Mossa::Tempo));
        let t = format!("{} {} {n}", self.cur + 1, say("di", "of"));
        p.text_fit(x, barra.cy() - th.fs * 5 / 8, th.fs, &t, th.text2, z.x - x, Weight::Regular);
    }

    /// Miniatura `i` con la cornice (spessa e d'accento per quella scelta).
    fn thumb(&mut self, cx: &Ctx, p: &mut Painter, tr: Rect, i: usize) {
        paint_thumb(p, &self.slides[i], tr, i == 0, self.tinta);
        if !self.slides[i].commenti.is_empty() {
            let q = Rect::new(tr.r() - 14, tr.y + 4, 10, 10);
            p.rrect(q, 3, cx.th.yellow);
            p.stroke(q, 3, 1, mix(cx.th.yellow, INK, 90));
        }
        let on = i == self.cur;
        p.stroke(if on { tr.inset(-3) } else { tr }, 0, if on { 2 } else { 1 }, if on { cx.th.accent } else { cx.th.sep });
        self.thumbs.push((tr, i));
    }

    fn draw_sorter(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect) {
        let th = cx.th;
        p.fill(r, th.toolbar);
        let n = self.slides.len();
        let cols = ((r.w - 24) / 230).clamp(1, 8) as usize;
        // Su uno schermo basso (PSP) la diapositiva sta intera in altezza; la griglia al centro.
        let tw = ((r.w - 24) / cols as i32 - 24).min((r.h - 56).max(32) * 16 / 9);
        let (step, x0) = (tw * 9 / 16 + 40, r.x + (r.w - cols as i32 * (tw + 24) + 24) / 2);
        let rows = ((r.h - 16) / step).max(1) as usize;
        let row = self.cur / cols;
        self.top = self.top.min(row).max((row + 1).saturating_sub(rows));
        self.cols = cols;
        for i in self.top * cols..n.min((self.top + rows) * cols) {
            let (c, rw) = ((i % cols) as i32, (i / cols - self.top) as i32);
            let tr = Rect::new(x0 + c * (tw + 24), r.y + 16 + rw * step, tw, tw * 9 / 16);
            self.thumb(cx, p, tr, i);
            let num = format!("{}", i + 1);
            let w = p.width_raw(th.fs_small, &num, Face::Ui, Weight::Regular);
            p.text_raw(tr.cx() - w / 2, tr.b() + 8, th.fs_small, &num, th.text2, Face::Ui, Weight::Regular);
        }
        if let Some((from, to)) = self.moving.filter(|m| m.0 != m.1) {
            if let Some(&(tr, _)) = self.thumbs.iter().find(|t| t.1 == to) {
                p.fill(Rect::new(if to < from { tr.x - 14 } else { tr.r() + 11 }, tr.y, 3, tr.h), th.accent);
            }
        }
    }
}

impl App for Scena {
    fn stato(&self) -> Stato {
        Stato::da(self.file.is_some(), self.dirty)
    }
    fn kind(&self) -> AppKind {
        AppKind::Scena
    }

    fn title(&self, fs: &Fs) -> String {
        self.file.filter(|&f| fs.exists(f)).map(|f| fs.node(f).name.clone()).unwrap_or_else(|| self.nome.into())
    }

    fn size(&self) -> (i32, i32) {
        (960, 600)
    }

    fn min_size(&self) -> (i32, i32) {
        (320, 220)
    }

    fn modelli(&self) -> (&'static [&'static str], (i32, i32)) {
        (&["Vuoto", "Progetto", "Lezione", "Racconto"], (160, 90))
    }

    fn modello(&mut self, k: usize, _ora: u32) {
        let (c, t) = modelli()[k - 1];
        (self.tinta, self.nome) = (c, self.modelli().0[k]);
        self.slides = t.split('\n').map(|l| Slide::from(&l.replace('|', "\n"))).collect();
        self.edit = None;
    }

    fn in_piccolo(&self, p: &mut Painter, r: Rect, _th: &crate::theme::Theme) {
        paint_thumb(p, &self.slides[0], r, true, self.tinta);
    }

    fn typing(&self) -> bool {
        !self.read_failed
    }

    fn campi(&mut self) -> Vec<&mut ui::TextField> {
        self.nota.as_mut().and_then(|n| n.1.campo()).into_iter().collect()
    }

    fn bare(&self) -> bool {
        self.show.is_some()
    }

    fn buio(&self) -> bool {
        self.regia
    }

    fn fuori(&self) -> Option<u32> {
        self.show.as_ref().map(|s| (s.da_dove.map_or(0, |d| d.2 as u32)) << 16 | (self.cur as u32) << 3 | (s.screen as u32) << 1 | s.end as u32)
    }

    fn disegna_fuori(&self, p: &mut Painter, r: Rect) {
        self.paint_show(p, r);
    }

    fn draw(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, focus: bool) {
        let th = cx.th;
        self.thumbs.clear();
        self.fix();
        if let Some(f) = p.fonts.as_ref().filter(|f| !f.famiglie().iter().map(|f| &f.nome).eq(&self.famiglie)) {
            self.famiglie = f.famiglie().iter().take(20).map(|f| f.nome.clone()).collect();
        }
        // Qui e non nel menu: per disegnare le diapositive servono i caratteri.
        if let Some(note) = self.pdf.take() {
            self.export(cx, p, note);
        }
        if self.regia {
            return self.draw_regia(cx, p, r);
        }
        if let Some(sh) = &self.show {
            if sh.end && sh.screen == 0 {
                p.fill(r, 0xFF000000);
                let t = say("Fine della presentazione. Fai clic per uscire.", "End of presentation. Click to exit.");
                let size = (r.w / 60).max(th.fs);
                let w = p.width_raw(size, t, Face::Ui, Weight::Regular);
                p.text_raw(r.cx() - w / 2, r.cy() - size / 2, size, t, 0xFF9A9A9A, Face::Ui, Weight::Regular);
            } else {
                self.paint_show(p, r);
            }
            return;
        }
        if self.read_failed {
            p.fill(r, th.window);
            p.text_fit(r.x + 16, r.y + 20, th.fs, "Impossibile aprire questa presentazione.", th.text, r.w - 32, Weight::Bold);
            p.text_fit(r.x + 16, r.y + 44, th.fs, import_error(), th.text2, r.w - 32, Weight::Regular);
            self.stat = import_error().into();
            return;
        }
        if self.sorter {
            self.draw_sorter(cx, p, r);
        } else {
            self.draw_normal(cx, p, r, focus);
        }
        let layout = if self.cur == 0 { say("Diapositiva titolo", "Title Slide") } else { say("Titolo, contenuto", "Title, Content") };
        self.stat = if self.note.is_empty() {
            format!("{} {} {} {} · {layout}", say("Diapositiva", "Slide"), self.cur + 1, say("di", "of"), self.slides.len())
        } else {
            self.note.clone()
        };
        self.toast_r = Rect::default();
        if let Some((t, _)) = &self.toast {
            self.toast_r = ui::biglietto(p, r, t, true, th);
        }
    }

    fn down(&mut self, cx: &mut Ctx, x: i32, y: i32, clicks: u8, m: Mods) {
        if self.read_failed {
            return;
        }
        if self.show.is_some() {
            let m = self.mosse.iter().rev().find(|m| m.0.contains(x, y)).map(|m| m.1);
            match m.filter(|_| self.regia) {
                None if self.regia => {}
                None | Some(Mossa::Avanti) => self.step(cx, true),
                Some(Mossa::Indietro) => self.step(cx, false),
                Some(Mossa::Fine) => self.stop(cx),
                Some(Mossa::Tempo) => self.show.iter_mut().for_each(|s| (s.da, s.sec) = (cx.now_ms, 0)),
                Some(Mossa::Note) => {}
            }
            return;
        }
        if let Some(m) = self.nota.as_mut().and_then(|n| n.1.premi(x, y)) {
            return self.nota_fa(m);
        }
        // Un tocco sulle parole commentate apre la nota, un altro (o altrove) la chiude.
        let era = self.aperto().filter(|_| self.nota.as_ref().is_some_and(|n| n.1.aperta()));
        let qui = self.evidenze.iter().find(|e| !self.sorter && clicks < 2 && !m.shift && e.0.contains(x, y)).map(|e| e.1);
        self.lascia_nota();
        if let Some(t) = qui.filter(|&k| Some(k) != era).and_then(|k| self.slides[self.cur].commenti.get(k)) {
            self.nota = Some(((CAMPI[t.campo as usize], t.a, t.b), Nota::apri(cx, false, false)));
        }
        self.note.clear();
        if self.toast_r.contains(x, y) {
            return self.undo_redo(true);
        }
        if let Some(&(_, i)) = self.thumbs.iter().find(|(r, _)| r.contains(x, y)) {
            self.go(i);
            if self.sorter && clicks >= 2 {
                self.sorter = false;
            } else {
                self.moving = Some((i, i));
            }
            return;
        }
        if self.sorter {
            return;
        }
        self.fix();
        if self.slide_r.contains(x, y) {
            let sl = &self.slides[self.cur];
            let maniglia = self.scelto.and_then(|i| Some((i, sl.obj.get(i)?.maniglie(self.slide_r).iter().position(|&(a, b)| (a - x).abs() <= 10 && (b - y).abs() <= 10)?)));
            let dentro = |i: usize| self.edit == Some(Field::Obj(i as u8));
            let corpo = || sl.obj.iter().rposition(|o| o.tocca(self.slide_r, x, y)).map(|i| (i, CORPO));
            if let Some((i, h)) = maniglia.or_else(corpo) {
                let o = &sl.obj[i];
                if h == CORPO && (dentro(i) || clicks >= 2 && o.parlante()) {
                    let gia = dentro(i);
                    if !gia {
                        self.begin(Field::Obj(i as u8), None);
                    }
                    if let Some(c) = self.near(Field::Obj(i as u8), x, y).map(|l| self.pos(l, x)) {
                        self.to(c, gia && m.shift);
                    }
                    self.selecting = true;
                    if gia && clicks >= 2 {
                        self.word();
                    }
                    return;
                }
                self.presa = Some((h, o.r, x, y, false));
                (self.scelto, self.edit, self.anchor, self.typing, self.guide) = (Some(i), None, None, false, (false, false));
                return;
            }
        }
        self.scelto = None;
        match self.hit(x, y) {
            Some((f, c)) if self.edit == Some(f) => self.to(c, m.shift),
            Some((f, c)) => self.begin(f, Some(c)),
            None => (self.edit, self.anchor) = (None, None),
        }
        if self.edit.is_some() {
            self.selecting = true;
            if clicks >= 2 {
                self.word();
            }
        }
    }

    fn drag(&mut self, _cx: &mut Ctx, x: i32, y: i32) {
        if let (Some((h, da, x0, y0, mosso)), Some(i)) = (self.presa, self.scelto) {
            if mosso || (x - x0).abs().max((y - y0).abs()) > 3 {
                if !mosso {
                    self.snap(false);
                    self.presa = Some((h, da, x0, y0, true));
                }
                let (dx, dy) = in_pagina(self.slide_r, x - x0, y - y0);
                self.guide = self.slides[self.cur].obj[i].trascina(da, h, dx, dy);
            }
        } else if let Some((from, _)) = self.moving {
            let to = self.thumbs.iter().min_by_key(|(r, _)| (r.cx() - x).abs() + (r.cy() - y).abs()).map_or(from, |&(_, i)| i);
            self.moving = Some((from, to));
        } else if let (true, Some(f)) = (self.selecting, self.edit) {
            if let Some(c) = self.near(f, x, y).map(|l| self.pos(l, x)) {
                self.to(c, true);
            }
        }
    }

    fn up(&mut self, _cx: &mut Ctx, _x: i32, _y: i32) {
        (self.selecting, self.presa) = (false, None);
        if let Some((from, to)) = self.moving.take() {
            if from != to {
                self.cur = from;
                self.shift(to);
            }
        }
    }

    fn hover(&mut self, x: i32, y: i32) -> Cursor {
        if self.show.is_none() && !self.sorter && !self.nota.as_ref().is_some_and(|n| n.1.contiene(x, y)) && self.boxes.iter().any(|b| b.inset(-8).contains(x, y)) && !self.slides[self.cur].obj.iter().any(|o| o.tocca(self.slide_r, x, y)) {
            Cursor::Text
        } else {
            Cursor::Arrow
        }
    }

    fn wheel(&mut self, cx: &mut Ctx, x: i32, y: i32, d: i32) {
        if self.boxes[2].contains(x, y) && (self.regia || self.show.is_none() && !self.sorter) {
            self.note_giu = (self.note_giu - d * cx.th.fs * 2).clamp(0, self.note_max);
        } else if self.show.is_some() {
            self.step(cx, d < 0);
        } else if d != 0 && self.edit.is_none() {
            self.go(if d < 0 { self.cur + 1 } else { self.cur.saturating_sub(1) });
        }
    }

    fn key(&mut self, cx: &mut Ctx, k: Key, m: Mods) -> bool {
        if self.read_failed {
            return false;
        }
        if self.show.is_some() {
            return self.show_key(cx, k);
        }
        if let Some(q) = self.nota.as_mut().and_then(|n| n.1.tasto(k, m)) {
            self.nota_fa(q);
            return true;
        }
        self.note.clear();
        self.fix();
        if k == Key::F(5) {
            self.menu(cx, if m.alt { PROVA } else if m.shift { HERE } else { PLAY });
            return true;
        }
        if m.cmd() && m.alt && matches!(k, Key::Char('m' | 'M')) {
            self.menu(cx, COMMENTA);
            return true;
        }
        if m.ctrl && !m.alt {
            let free = self.edit.is_none() && m.shift;
            let id = match k {
                Key::Char('z' | 'Z') if m.shift => REDO,
                Key::Char('z' | 'Z') => UNDO,
                Key::Char('y' | 'Y') => REDO,
                Key::Char('m' | 'M') | Key::Enter => NEW,
                Key::Char('c' | 'C') => COPY,
                Key::Char('x' | 'X') => CUT,
                Key::Char('v' | 'V') => PASTE,
                Key::Char('a' | 'A') => ALL,
                Key::Char('b' | 'B') => STILE,
                Key::Char('i' | 'I') => STILE + 1,
                Key::Char('u' | 'U') => STILE + 2,
                Key::Char('+' | '=') => STILE + 3,
                Key::Char('-') => STILE + 4,
                Key::Char('l' | 'L') => STILE + 5,
                Key::Char('e' | 'E') => STILE + 6,
                Key::Char('r' | 'R') => STILE + 7,
                // Ctrl+Maiusc+frecce spostano la diapositiva (nel testo scelgono, come sempre).
                Key::Up if free => UP,
                Key::Down if free => DOWN,
                Key::Home if free => FIRST,
                Key::End if free => LAST,
                _ => 0,
            };
            if id != 0 {
                self.menu(cx, id);
                return true;
            }
        }
        if self.sorter {
            return self.sorter_key(cx, k);
        }
        match self.edit {
            Some(f) => self.edit_key(f, k, m),
            None => self.pane_key(cx, k, m),
        }
    }

    fn claims(&self, k: Key, m: Mods) -> bool {
        if self.show.is_some() {
            return !m.sup;
        }
        m.ctrl && !m.sup && !m.alt && !matches!(k, Key::Char('n' | 'w' | 'q' | 's' | ' ') | Key::Tab | Key::PgUp | Key::PgDn) || matches!(k, Key::F(2 | 5))
    }

    fn scelti(&self) -> Option<crate::app::Scelti> {
        // Il testo scelto a video, riga per riga; con una nota aperta si guarda lei.
        if self.nota.is_some() {
            return None;
        }
        let (f, (a, b)) = self.edit.filter(|_| self.show.is_none() && !self.sorter).zip(self.sel())?;
        let t = self.text(f);
        let righe = self.lines.iter().filter(|l| l.f == f && a <= l.b && b > l.a);
        let r = righe.map(|l| (l, x_at(l, t, a.max(l.a)))).map(|(l, x)| Rect::new(x, l.y, x_at(l, t, b.min(l.b)) - x, l.size * 5 / 4)).reduce(|x, y| x.union(&y))?;
        let v = |n, k, id, s| MenuItem::new(n, k, id).sym(s);
        Some(crate::app::Scelti::accanto(if f == Field::Note { self.boxes[2] } else { self.slide_r }, r, vec![v("Taglia", "Ctrl X", CUT, Sym::Cut), v("Copia", "Ctrl C", COPY, Sym::Copy), v("Incolla", "Ctrl V", PASTE, Sym::Paste)].into_iter().chain(matches!(f, Field::Title | Field::Body).then(|| v("Commento", "Ctrl Alt M", COMMENTA, Sym::Bubble))).collect()))
    }

    fn chiede(&mut self) -> Option<Chiede> {
        // Sotto il filo, che è quel che si colora; in Ordine sotto la diapositiva scelta.
        let r = self.thumbs.iter().find(|t| self.sorter && t.1 == self.cur).map_or(rule(self.slide_r, self.cur == 0), |t| t.0);
        if let Some(f) = self.apri.take() {
            return Some(Chiede::Apri(f));
        }
        if core::mem::take(&mut self.inserisci) {
            // Sotto il suo pulsante, in mezzo al titolo.
            return Some(Chiede::Menu(inserire(), self.slide_r.cx() - 90, self.slide_r.y));
        }
        let o = self.scelto.and_then(|i| self.slides[self.cur].obj.get(i)).filter(|o| !matches!(o.forma, IMMAGINE | TESTO | GRAFICO));
        let (sotto, ora, id) = o.map_or((r, self.tinta, 0), |o| (o.su(self.slide_r), o.colore, 1));
        core::mem::take(&mut self.colora).then(|| Chiede::Colore(Colore { sotto, ora: Some(ora), usati: vec![self.tinta, SIGILLO], niente: None, id }))
    }

    fn colore(&mut self, _cx: &mut Ctx, id: u16, c: Option<u32>) {
        if let (1, Some(c), Some(i)) = (id, c, self.scelto) {
            self.snap(true);
            if let Some(o) = self.slides[self.cur].obj.get_mut(i) {
                o.colore = c & 0xFF_FFFF;
            }
        } else if let Some(c) = c.filter(|&c| id == 0 && c != self.tinta) {
            self.snap(true);
            self.tinta = c;
        }
    }

    fn status(&self) -> Option<&str> {
        self.show.is_none().then_some(self.stat.as_str())
    }

    fn autosave(&mut self, cx: &mut Ctx) -> Option<Id> {
        if self.dirty && !self.read_failed {
            self.save(cx);
        }
        self.file.filter(|&f| cx.fs.exists(f))
    }

    fn tick(&mut self, cx: &mut Ctx) -> bool {
        // L'immagine scelta nella finestra di File.
        if self.filo.as_ref().is_some_and(|f| f.borrow().scelto.is_some() || Rc::strong_count(f) == 1) {
            let scelto = self.filo.take().and_then(|f| f.borrow_mut().scelto.take());
            if let Some(Scelto::File(v)) = scelto {
                for id in v {
                    match crate::importa::file_of(cx.fs, id, prisma::image::Format::Jpeg).and_then(Foto::new) {
                        Some(f) => {
                            let n = self.slides[self.cur].obj.len();
                            self.aggiungi(Oggetto::immagine(f, n));
                        }
                        None => self.note = say("L'immagine non si legge.", "The image can't be read.").into(),
                    }
                }
                return true;
            }
        }
        if self.read_failed && !self.notified {
            self.notified = true;
            cx.reqs.push(Req::Notify { app: AppKind::Scena, title: say("Presentazione non aperta", "Presentation not opened").into(), body: import_error().into() });
        }
        if let Some(s) = &mut self.show {
            let mut passando = false;
            if let Some((i, t0, _)) = s.da_dove {
                // A tempo: su una macchina lenta salta dei fotogrammi, non rallenta.
                let k = (cx.now_ms.wrapping_sub(t0).min(PASSA_MS) * 256 / PASSA_MS) as i32;
                s.da_dove = (k < 256).then_some((i, t0, k));
                passando = true;
            }
            let (r, sec) = (s.prova || cx.altro, cx.now_ms.wrapping_sub(s.da) / 1000);
            let cambia = passando || r != self.regia || r && sec != s.sec;
            (self.regia, s.sec) = (r, sec);
            return cambia;
        }
        if commenti::passo(&mut self.nota, cx) {
            return true;
        }
        if self.toast.as_ref().is_some_and(|t| cx.now_ms.wrapping_sub(t.1) >= 8000) {
            self.toast = None;
            return true;
        }
        false
    }

    fn head(&self) -> Vec<MenuItem> {
        if self.read_failed || self.show.is_some() {
            return Vec::new();
        }
        vec![
            MenuItem::new("Nuova", "Ctrl M", NEW).sym(Sym::Plus).enabled(self.slides.len() < MAX_SLIDES),
            MenuItem::new("Inserisci", "", INSERT).sym(Sym::Photo),
            MenuItem::new("Presenta", "F5", PLAY).sym(Sym::Slideshow),
        ]
    }

    fn anchor(&self) -> Option<(i32, i32)> {
        if let Some(i) = self.edit.and_then(|f| self.line_of(f, self.caret)) {
            let l = &self.lines[i];
            return Some((x_at(l, self.text(l.f), self.caret), l.y + l.size));
        }
        let r = self.thumbs.iter().find(|t| t.1 == self.cur).map_or(self.slide_r, |t| t.0);
        Some((r.x + 8, r.b() - 4))
    }

    fn context(&mut self, cx: &mut Ctx, x: i32, y: i32) -> Option<Vec<MenuItem>> {
        if self.read_failed {
            return None;
        }
        if self.show.is_some() {
            // Clic destro torna indietro, come in Impress.
            self.step(cx, false);
            return None;
        }
        let more = self.slides.len() < MAX_SLIDES;
        if let Some(&(_, i)) = self.thumbs.iter().find(|(r, _)| r.contains(x, y)) {
            self.go(i);
            return Some(vec![
                MenuItem::new("Nuova diapositiva", "Ctrl M", NEW).enabled(more),
                MenuItem::new("Duplica la diapositiva", "", DUP).enabled(more),
                MenuItem::new("Elimina la diapositiva", "Canc", DEL).enabled(self.slides.len() > 1),
                MenuItem::sep(),
                MenuItem::new("Taglia", "Ctrl X", CUT).sym(Sym::Cut),
                MenuItem::new("Copia", "Ctrl C", COPY).sym(Sym::Copy),
                MenuItem::new("Incolla", "Ctrl V", PASTE).sym(Sym::Paste),
                MenuItem::sep(),
                MenuItem::new("Presenta da qui", "Maiusc F5", HERE),
                MenuItem::new("Ordine diapositive", "", SORTER).sym(Sym::Grid).on(self.sorter),
            ]);
        }
        if let Some(i) = self.slides[self.cur].obj.iter().rposition(|o| o.tocca(self.slide_r, x, y)).filter(|_| self.slide_r.contains(x, y) && !self.sorter) {
            if self.edit != Some(Field::Obj(i as u8)) {
                (self.scelto, self.edit, self.anchor) = (Some(i), None, None);
                let grafico = self.slides[self.cur].obj[i].forma == GRAFICO;
                let mut voci = vec![
                    MenuItem::new("Taglia", "Ctrl X", CUT).sym(Sym::Cut),
                    MenuItem::new("Copia", "Ctrl C", COPY).sym(Sym::Copy),
                    MenuItem::new("Duplica", "Ctrl D", DUPO),
                    MenuItem::sep(),
                    MenuItem::new("Porta davanti", "", FRONT),
                    MenuItem::new("Porta dietro", "", BACK),
                    MenuItem::new("Colore…", "", COLORE).sym(Sym::Tinta).enabled(!matches!(self.slides[self.cur].obj[i].forma, IMMAGINE | TESTO | GRAFICO)),
                    MenuItem::sep(),
                    MenuItem::new("Elimina", "Canc", DEL).sym(Sym::Trash),
                ];
                if grafico {
                    voci.push(MenuItem::sep());
                    voci.extend(tipi());
                } else if self.slides[self.cur].obj[i].parlante() {
                    voci.push(MenuItem::sep());
                    voci.extend(self.di_stile());
                }
                if self.tabella(Field::Obj(i as u8)) {
                    voci.push(MenuItem::sep());
                    voci.extend(di_tabella());
                }
                return Some(voci);
            }
        }
        // Sul vuoto della diapositiva: che cosa metterci.
        let Some((f, c)) = self.hit(x, y) else { return (self.slide_r.contains(x, y) && !self.sorter).then(inserire) };
        if !(self.edit == Some(f) && self.sel().is_some_and(|(a, b)| a <= c && c <= b)) {
            self.begin(f, Some(c));
        }
        let some = self.sel().is_some();
        Some(vec![
            MenuItem::new("Taglia", "Ctrl X", CUT).sym(Sym::Cut).enabled(some),
            MenuItem::new("Copia", "Ctrl C", COPY).sym(Sym::Copy).enabled(some),
            MenuItem::new("Incolla", "Ctrl V", PASTE).sym(Sym::Paste),
            MenuItem::new("Seleziona tutto", "Ctrl A", ALL),
            MenuItem::sep(),
            MenuItem::new("Commento", "Ctrl Alt M", COMMENTA).sym(Sym::Bubble).enabled(matches!(f, Field::Title | Field::Body)),
            MenuItem::new("Nuova diapositiva", "Ctrl M", NEW).enabled(more),
        ]
        .into_iter()
        .chain((f != Field::Note).then(|| [vec![MenuItem::sep()], self.di_stile()].concat()).into_iter().flatten())
        .collect())
    }

    fn menus(&self, _fs: &Fs) -> Vec<Menu> {
        let ok = !self.read_failed;
        let (n, c, edit) = (self.slides.len(), self.cur, self.edit.is_some());
        let passa = self.slides[self.cur].passa;
        let text = ok && (!edit || self.sel().is_some());
        vec![
            (
                "Archivio",
                vec![MenuItem::new("Nuova presentazione", "Ctrl N", SHEET).sym(Sym::Plus), MenuItem::new("Esporta come PDF", "", PDF).enabled(ok), MenuItem::new("PDF con le note", "", PDF_NOTE).enabled(ok)],
            ),
            (
                "Modifica",
                vec![
                    MenuItem::new(say("Annulla", "Undo"), "Ctrl Z", UNDO).sym(Sym::Undo).enabled(!self.undo.is_empty()),
                    MenuItem::new(say("Ripeti", "Redo"), "Ctrl Y", REDO).sym(Sym::Redo).enabled(!self.redo.is_empty()),
                    MenuItem::sep(),
                    MenuItem::new("Taglia", "Ctrl X", CUT).sym(Sym::Cut).enabled(text),
                    MenuItem::new("Copia", "Ctrl C", COPY).sym(Sym::Copy).enabled(text),
                    MenuItem::new("Incolla", "Ctrl V", PASTE).sym(Sym::Paste).enabled(ok),
                    MenuItem::new("Seleziona tutto", "Ctrl A", ALL).enabled(edit),
                    MenuItem::sep(),
                    MenuItem::new("Commento", "Ctrl Alt M", COMMENTA).sym(Sym::Bubble).enabled(ok && !matches!(self.edit, Some(Field::Note | Field::Obj(_)))),
                    MenuItem::new("Risolvi il commento", "", RISOLVI).enabled(ok && self.aperto().is_some()),
                    MenuItem::new("Prossimo commento", "", PROSSIMO).enabled(self.slides.iter().any(|s| !s.commenti.is_empty())),
                ],
            ),
            ("Inserisci", inserire().into_iter().map(|m| m.enabled(ok)).collect()),
            (
                "Formato",
                self.di_stile().into_iter().map(|m| m.enabled(ok && !matches!(self.edit, Some(Field::Note)) && (edit || self.scelto.is_some()))).collect(),
            ),
            (
                "Diapositiva",
                vec![
                    MenuItem::new("Nuova diapositiva", "Ctrl M", NEW).sym(Sym::Plus).enabled(ok && n < MAX_SLIDES),
                    MenuItem::new("Duplica la diapositiva", "", DUP).enabled(ok && n < MAX_SLIDES),
                    MenuItem::new("Elimina la diapositiva", "Canc", DEL).sym(Sym::Trash).enabled(ok && n > 1),
                    MenuItem::sep(),
                    MenuItem::new("Sposta su", "Ctrl Maiusc ↑", UP).enabled(ok && c > 0),
                    MenuItem::new("Sposta giù", "Ctrl Maiusc ↓", DOWN).enabled(ok && c + 1 < n),
                ],
            ),
            ("Vista", vec![MenuItem::new("Normale", "", NORMAL).on(!self.sorter), MenuItem::new("Ordine diapositive", "", SORTER).sym(Sym::Grid).on(self.sorter), MenuItem::sep(), MenuItem::new("Note per chi presenta", "", NOTE).on(self.boxes[2].h > 0)]),
            (
                "Presentazione",
                vec![
                    MenuItem::new("Presenta dall'inizio", "F5", PLAY).sym(Sym::Slideshow).enabled(ok),
                    MenuItem::new("Presenta da qui", "Maiusc F5", HERE).enabled(ok),
                    MenuItem::new("Prova con le note", "Alt F5", PROVA).enabled(ok),
                    MenuItem::sep(),
                    MenuItem::new("Passaggio: nessuno", "", PASSA).on(passa == 0).enabled(ok),
                    MenuItem::new("Passaggio: dissolvenza", "", PASSA + 1).on(passa == 1).enabled(ok),
                    MenuItem::new("Passaggio: spinta", "", PASSA + 2).on(passa == 2).enabled(ok),
                    MenuItem::new("Passaggio: tendina", "", PASSA + 3).on(passa == 3).enabled(ok),
                    MenuItem::new("Lo stesso passaggio per tutte", "", PASSA_TUTTE).enabled(ok && n > 1),
                    MenuItem::sep(),
                    MenuItem::new("Colore della presentazione…", "", COLORE).sym(Sym::Tinta).enabled(ok),
                ],
            ),
        ]
    }

    fn menu(&mut self, cx: &mut Ctx, id: u16) {
        if self.read_failed && id != SHEET {
            return;
        }
        self.fix();
        match id {
            NEW => {
                if self.insert(Slide::default()) {
                    self.begin(Field::Title, None);
                }
            }
            DUP => {
                let s = self.slides[self.cur].clone();
                self.insert(s);
            }
            DEL if self.scelto.is_some() => self.togli(),
            DEL => self.remove(cx.now_ms),
            DUPO => {
                if let Some(mut o) = self.scelto.and_then(|i| self.slides[self.cur].obj.get(i)).cloned() {
                    o.sposta(24, 24);
                    self.aggiungi(o);
                }
            }
            _ if (PASSA..PASSA_TUTTE).contains(&id) => {
                self.snap(false);
                self.slides[self.cur].passa = (id - PASSA) as u8;
            }
            PASSA_TUTTE => {
                self.snap(false);
                let t = self.slides[self.cur].passa;
                self.slides.iter_mut().for_each(|s| s.passa = t);
            }
            FRONT => self.ordina(true),
            BACK => self.ordina(false),
            INSERT => self.inserisci = true,
            PICTURE => {
                let exts = [".jpg", ".jpeg", ".png", ".gif", ".bmp", ".webp", ".heic", ".avif"];
                let q = Pick { save: false, many: true, folder: false, any: false, title: say("Inserisci un'immagine", "Insert an image").into(), dir: String::new(), name: String::new(), ext: String::new(), kinds: vec![(say("Immagini", "Images").into(), exts.iter().map(|e| String::from(*e)).collect())], kind: 0 };
                let (f, filo) = Files::scegli(AppKind::Scena, q, cx.fs.pictures, cx.fs);
                (self.apri, self.filo) = (Some(Box::new(f)), Some(filo));
            }
            _ if (SHAPE..SHAPE + 6).contains(&id) => self.inserisci_forma((id - SHAPE) as u8),
            _ if (GRAFICI..GRAFICI + 4).contains(&id) => self.grafico(u32::from(id - GRAFICI)),
            _ if (STILE..STILE + 8).contains(&id) => self.stile(id - STILE),
            _ if (CARATTERE..CARATTERE + 21).contains(&id) => self.carattere(id - CARATTERE),
            TABELLA_NUOVA => {
                let mut o = Oggetto::nuovo(TABELLA, self.tinta, self.slides[self.cur].obj.len());
                o.testo = "\t\t\n\t\t\n\t\t".into();
                let n = self.slides[self.cur].obj.len() as u8;
                if self.aggiungi(o) {
                    self.begin(Field::Obj(n), Some(0));
                }
            }
            _ if (RIGHE..RIGHE + 4).contains(&id) => self.righe(id - RIGHE),
            UP => self.shift(self.cur.saturating_sub(1)),
            DOWN => self.shift(self.cur + 1),
            FIRST => self.shift(0),
            LAST => self.shift(usize::MAX),
            PLAY => self.play(cx, 0, false),
            HERE => self.play(cx, self.cur, false),
            PROVA => self.play(cx, self.cur, true),
            NOTE => {
                let on = self.boxes[2].h == 0 || self.sorter;
                (self.note_su, self.sorter) = (Some(on), false);
                if on { self.begin(Field::Note, None) } else if self.edit == Some(Field::Note) { self.edit = None }
            }
            NORMAL => self.sorter = false,
            SORTER => (self.sorter, self.edit, self.anchor) = (!self.sorter, None, None),
            UNDO => self.undo_redo(true),
            REDO => self.undo_redo(false),
            COPY => {
                self.copy(cx);
            }
            CUT => self.cut(cx),
            PASTE => self.paste(cx),
            ALL => {
                if let Some(f) = self.edit {
                    (self.anchor, self.caret) = (Some(0), self.text(f).len());
                }
            }
            PDF | PDF_NOTE => self.pdf = Some(id == PDF_NOTE),
            COMMENTA => self.commenta(cx),
            PROSSIMO => self.prossimo(cx),
            RISOLVI => {
                self.nota_fa(Detto::Risolvi);
                self.nota = None;
            }
            // I passi del foglietto sono uno solo di Annulla.
            COLORE => (self.colora, self.typing) = (true, false),
            SHEET => cx.reqs.push(Req::Launch(AppKind::Scena)),
            _ => {}
        }
    }
}

/// Che cosa si può mettere su una diapositiva.
fn inserire() -> Vec<MenuItem> {
    let v = |n, forma: u8| MenuItem::new(n, "", SHAPE + forma as u16);
    vec![
        MenuItem::new("Immagine…", "", PICTURE).sym(Sym::Photo),
        v("Casella di testo", TESTO),
        MenuItem::new("Tabella", "", TABELLA_NUOVA).sym(Sym::Grid),
        MenuItem::sep(),
        v("Rettangolo", RETT),
        v("Angoli tondi", TONDO),
        v("Ellisse", ELLISSE),
        v("Linea", LINEA),
        v("Freccia", FRECCIA),
        MenuItem::sep(),
    ]
    .into_iter()
    .chain(tipi())
    .collect()
}

fn di_stile(famiglie: &[String], scelto: Option<&Stile>) -> Vec<MenuItem> {
    let v = |n, k: &'static str, i: u16| MenuItem::new(n, k, STILE + i);
    let mut voci = vec![v("Grassetto", "Ctrl B", 0), v("Corsivo", "Ctrl I", 1), v("Sottolineato", "Ctrl U", 2), v("Più grande", "Ctrl +", 3), v("Più piccolo", "Ctrl -", 4), MenuItem::sep(), v("A sinistra", "Ctrl L", 5), v("Al centro", "Ctrl E", 6), v("A destra", "Ctrl R", 7)];
    if let Some(st) = scelto.filter(|_| !famiglie.is_empty()) {
        voci.push(MenuItem::sep());
        voci.push(MenuItem::new("Carattere del tema", "", CARATTERE).on(st.carattere.is_empty()));
        voci.extend(famiglie.iter().enumerate().map(|(i, f)| MenuItem::new(crate::apps::iso::intern(f), "", CARATTERE + 1 + i as u16).on(st.carattere == *f)));
    }
    voci
}

fn di_tabella() -> impl Iterator<Item = MenuItem> {
    ["Aggiungi riga", "Aggiungi colonna", "Togli la riga", "Togli la colonna"].into_iter().enumerate().map(|(k, n)| MenuItem::new(n, "", RIGHE + k as u16))
}

fn tipi() -> impl Iterator<Item = MenuItem> {
    NOMI.iter().enumerate().map(|(k, n)| MenuItem::new(n, "", GRAFICI + k as u16))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::apps::commenti::Voce;

    #[test]
    fn testo_unicode_diapositive_vuote_e_separatori_tornano_uguali() {
        let slides = vec![
            Slide { title: "È scena & luce".into(), body: "caffè\n---\n\n≤ & <".into(), note: "piano, poi & < forte\n\nfine".into(), ..Slide::default() },
            Slide::default(),
            Slide { title: " fine ".into(), body: " Corpo  ".into(), ..Slide::default() },
        ];
        let bytes = package(&slides, 0x208F5A).unwrap();
        assert!(unpack(&bytes).unwrap() == (slides, 0x208F5A));
        assert!(unpack(&bytes[..100]).is_none());
        // Come lo scrive Scena: si salva al suo posto.
        let mut fs = Fs::new();
        let f = fs.add(fs.docs, "Prova.pptx", Kind::Office(bytes), 0, 0);
        assert!(Scena::new(&fs, Some(f)).own);
    }

    #[test]
    fn si_apre_un_odp_di_libreoffice() {
        let b = include_bytes!("../../../office/tests/fixtures/impress.odp");
        let (s, _) = unpack(b).unwrap();
        assert_eq!((s.len(), s[0].title.as_str(), s[1].body.as_str(), s[1].note.as_str()), (3, "Titolo esterno", "uno\ndue\ntre", "nota del relatore"));
        assert_eq!(s[2].obj.iter().map(|o| o.forma).collect::<Vec<_>>(), [RETT, TESTO, IMMAGINE, TABELLA]);
    }

    #[test]
    fn tabella_e_stili_si_scrivono_e_tornano() {
        let mut s = Scena::new(&Fs::new(), None);
        s.slides = vec![Slide::from("Titolo\nun punto")];
        s.edit = Some(Field::Body);
        (s.anchor, s.caret) = (Some(0), 2);
        s.stile(0);
        s.put("Il", true);
        s.stile(3);
        s.stile(7);
        let mut o = Oggetto::nuovo(TABELLA, SIGILLO, 0);
        o.testo = "\t\n\t".into();
        s.aggiungi(o);
        let f = Field::Obj(0);
        s.begin(f, Some(0));
        s.put("a", true);
        s.cella(f, false, false);
        s.put("b\tc", true);
        s.cella(f, false, false);
        s.cella(f, false, false);
        s.cella(f, false, false); // in fondo: una riga in più
        s.put("z", true);
        assert_eq!(s.slides[0].obj[0].testo, "a\tb c\n\t\nz\t");
        s.righe(1);
        s.righe(3);
        s.righe(2);
        assert_eq!(s.slides[0].obj[0].testo, "a\tb c\n\t");
        s.stile(1);
        // La famiglia installata scelta resta nel file, anche in un titolo.
        s.famiglie = vec!["Ditta & <c>".into()];
        s.carattere(1);
        (s.edit, s.scelto) = (Some(Field::Title), None);
        s.carattere(1);
        assert_eq!(s.slides[0].stile[0].carattere, "Ditta & <c>");
        let back = unpack(&package(&s.slides, SIGILLO).unwrap()).unwrap().0;
        assert!(back == s.slides, "{:?} {:?}", back[0].stile, back[0].obj.first().map(|o| (&o.testo, &o.stile, o.r, o.colore)));
    }

    #[test]
    fn il_passaggio_si_salva_e_torna() {
        let mut s = Scena::new(&Fs::new(), None);
        s.slides = vec![Slide::from("Uno"), Slide::from("Due")];
        s.slides[1].passa = 2;
        assert!(unpack(&package(&s.slides, SIGILLO).unwrap()).unwrap().0 == s.slides);
    }

    #[test]
    fn oggetti_tornano_dal_file_e_si_annullano() {
        let mut s = Scena::new(&Fs::new(), None);
        s.edit = None;
        for forma in [TESTO, RETT, FRECCIA] {
            s.inserisci_forma(forma);
        }
        s.edit = None;
        s.scelto = Some(0);
        s.begin(Field::Obj(0), None);
        s.put("Ciao", true);
        let jpg = prisma::image::encode(&prisma::Image { w: 40, h: 20, px: vec![0xFF336699; 800] }, prisma::image::Format::Jpeg, 75).unwrap();
        s.aggiungi(Oggetto::immagine(Foto::new(jpg).unwrap(), 3));
        assert_eq!(s.slides[0].obj.len(), 4);
        s.scelto = None;
        s.grafico(1);
        s.grafico(3);
        assert_eq!((s.slides[0].obj.len(), s.slides[0].obj[4].forma, s.slides[0].obj[4].colore), (5, GRAFICO, 3));
        let bytes = package(&s.slides, s.tinta).unwrap();
        let back = unpack(&bytes).unwrap().0;
        for (a, b) in back[0].obj.iter().zip(&s.slides[0].obj) {
            assert_eq!((a.forma, a.r, a.colore, &a.testo, a.foto.is_some()), (b.forma, b.r, b.colore, &b.testo, b.foto.is_some()));
        }
        assert_eq!((back[0].obj.len(), &back[0].title, &back[0].body), (5, &s.slides[0].title, &s.slides[0].body));
        assert!(back == s.slides);
        s.togli();
        s.undo_redo(true);
        assert_eq!(s.slides[0].obj.len(), 5);
    }

    #[test]
    fn i_commenti_seguono_le_parole_e_viaggiano_in_powerpoint() {
        let voce = |chi: &str, t: &str| Voce { chi: chi.into(), quando: 527_040 + 75, testo: t.into() };
        let mut s = Slide::from("Il porto\nLe navi bianche");
        s.commenti = vec![
            Tratto { campo: 1, a: 3, b: 7, voci: vec![voce("Anna", "Quante sono?"), voce("Ivan", "Tre & <basta>")] },
            Tratto { campo: 0, a: 0, b: 8, voci: vec![voce("Anna", "Più corto?")] },
        ];
        // Prima, dentro, e proprio ai capi delle parole commentate.
        let mut scena = Scena::new(&Fs::new(), None);
        scena.slides = vec![s, Slide::from("Due"), Slide::default()];
        scena.edit = Some(Field::Body);
        let mut prova = |a: usize, b: usize, t: &str| {
            (scena.anchor, scena.caret) = (Some(a), b);
            scena.put(t, false);
            let c = &scena.slides[0].commenti;
            let c = c.iter().find(|t| t.campo == 1).map(|t| scena.slides[0].body[t.a..t.b].to_string());
            c
        };
        assert_eq!(prova(0, 2, "Tutte le").as_deref(), Some("navi"));
        assert_eq!(prova(9, 9, "grandi ").as_deref(), Some("navi"));
        assert_eq!(prova(20, 20, " e barche").as_deref(), Some("navi"));
        assert_eq!(prova(18, 18, "o").as_deref(), Some("naovi"));
        assert_eq!(prova(20, 24, "").as_deref(), Some("naov"));
        // In un file e ritorno, uguali; e il file resta «suo».
        let b = package(&scena.slides, SIGILLO).unwrap();
        assert!(unpack(&b).unwrap().0 == scena.slides);
        // Tolte le parole se ne va il commento; Annulla lo riporta.
        (scena.anchor, scena.caret) = (Some(0), scena.slides[0].body.len());
        scena.put("Niente", false);
        assert_eq!(scena.slides[0].commenti.len(), 1);
        scena.undo_redo(true);
        assert_eq!(scena.slides[0].commenti.len(), 2);
    }

    #[test]
    fn elimina_annulla_e_sposta() {
        let mut s = Scena::new(&Fs::new(), None);
        s.remove(0);
        assert_eq!(s.slides.len(), 1, "resta almeno una diapositiva");
        s.edit = Some(Field::Title);
        s.put("Uno", true);
        s.insert(Slide::from("Due\npunto"));
        s.insert(Slide::from("Tre"));
        s.shift(0);
        let titles = |s: &Scena| s.slides.iter().map(|x| x.title.clone()).collect::<Vec<_>>();
        assert_eq!(titles(&s), ["Tre", "Uno", "Due"]);
        s.remove(0);
        assert_eq!(titles(&s), ["Uno", "Due"]);
        s.undo_redo(true);
        s.undo_redo(true);
        assert_eq!(titles(&s), ["Uno", "Due", "Tre"]);
        s.undo_redo(false);
        assert_eq!(titles(&s), ["Tre", "Uno", "Due"]);
        assert!(s.dirty);
    }
}
