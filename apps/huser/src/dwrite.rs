//! DirectWrite: i caratteri per chi il testo lo mette in fila e lo colora da sé (Chromium, Qt 6). Famiglie, misure, tabelle, disegni in
//! punti di grigio e curve; quelli del sistema e quelli che il programma porta con sé. Mancano i paragrafi (`IDWriteTextLayout`).
use crate::com::{add, ask, id, release, Alien, Com, Id, Ref, Table, BAD, NOT_DONE};
use crate::font::{slice, FILES};
use crate::raster::Mask;
use crate::sfnt::{Data, Matrix, Metrics, Source};
use crate::text::{face as gdi_face, FAMILIES};
use crate::*;
use alloc::sync::Arc;
use core::ptr::null_mut;
use core::sync::atomic::AtomicPtr;

/// Il carattere non c'è, il file non si legge, il pezzo non basta.
const NO_FONT: u32 = 0x8898_5002;
const NOT_READ: u32 = 0x8898_5000;
const SHORT: u32 = 0x8007_007A;

/// Un carattere di una famiglia: il file, com'è, e cosa si finge (1 grassetto, 2 inclinato).
#[derive(Clone)]
struct Style { data: Arc<Data>, weight: u32, stretch: u32, slope: u32, sims: u32 }
struct Coll { fams: Vec<(Vec<u16>, Vec<Style>)> }
struct Fam { coll: Ref<Coll>, i: usize }
struct List { fam: Ref<Fam>, order: Vec<usize> }
struct Font { fam: Ref<Fam>, i: usize }
pub struct Face { data: Arc<Data>, sims: u32 }
struct Names(Vec<u16>);
struct Look { mask: Mask, hard: bool }
struct Params { gamma: f32, contrast: f32, level: f32, geometry: u32, mode: u32 }
struct Stream(Vec<u8>);

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Point(pub f32, pub f32);
#[repr(C)]
pub struct Run { face: *mut Com<Face>, em: f32, n: u32, ids: *const u16, adv: *const f32, off: *const Point, turned: i32, level: u32 }


const FACTORY: [Id; 3] = [(0xb859ee5a, 0x48), (0x30572f99, 0x6a), (0x0439fc60, 0xec)];
const fn fine(n: usize) -> *const () { com::mute::<0>(n) }
const fn none(n: usize) -> *const () { com::mute::<NOT_DONE>(n) }
static FACTORY_T: Table<31> = table!(ask::<()> add::<()> release::<()> all_fonts own_fonts fine(2) fine(2) file_at file_own new_face params params_at params_own fine(2) fine(2)
    none(9) none(2) gdi none(7) none(10) none(3) none(2) none(5) look all_fonts params_1 fallback none(2) none(9) params_2 look_2);
static THE: Com<()> = Com::fixed(&FACTORY_T, &FACTORY, ());
static COLL_T: Table<7> = table!(ask::<Coll> add::<Coll> release::<Coll> coll_n coll_get coll_find coll_of);
static FAM_T: Table<9> = table!(ask::<Fam> add::<Fam> release::<Fam> fam_coll fam_n fam_get fam_names fam_best fam_list);
static LIST_T: Table<6> = table!(ask::<List> add::<List> release::<List> list_coll list_n list_get);
static FONT_T: Table<19> = table!(ask::<Font> add::<Font> release::<Font> font_fam font_weight font_stretch font_slope fine(1) font_names font_info font_sims font_metrics
    font_has font_face font_metrics_1 font_panose font_ranges font_mono fine(1));
static NAMES_T: Table<9> = table!(ask::<Names> add::<Names> release::<Names> one names_find names_place names_place_get names_len names_get);
static FACE_T: Table<35> = table!(ask::<Face> add::<Face> release::<Face> face_kind face_files fine(1) face_sims fine(1) face_metrics face_n face_glyphs face_ids face_table
    fine(2) face_outline face_mode face_metrics_px face_glyphs_px face_metrics_1 face_metrics_px_1 face_caret face_ranges face_mono face_adv face_adv_px face_kern fine(1)
    face_mode_1 face_tall fine(1) fine(1) fine(1) fine(1) no_colors face_mode_2);
static FILE_T: Table<6> = table!(ask::<Source> add::<Source> release::<Source> file_key file_loader file_kind);
static LOADER_T: Table<7> = table!(ask::<()> add::<()> release::<()> load_open load_len load_path load_time);
static LOADER: Com<()> = Com::fixed(&LOADER_T, &[(0x727cad4e, 0x49), (0xb2d9f3ec, 0xa2)], ());
static STREAM_T: Table<7> = table!(ask::<Stream> add::<Stream> release::<Stream> stream_get stream_free stream_len stream_time);
static LOOK_T: Table<6> = table!(ask::<Look> add::<Look> release::<Look> look_box look_ink look_mix);
static PARAMS_T: Table<11> = table!(ask::<Params> add::<Params> release::<Params> p_gamma p_contrast p_level p_geometry p_mode p_contrast p_fit p_mode);
static GDI_T: Table<8> = table!(ask::<()> add::<()> release::<()> gdi_font gdi_log gdi_log_face gdi_face_of none(5));
static GDI: Com<()> = Com::fixed(&GDI_T, &[(0x1edd9491, 0x3a)], ());
static FALL_T: Table<4> = table!(ask::<()> add::<()> release::<()> fall_map);
static FALL: Com<()> = Com::fixed(&FALL_T, &[(0xefa008f9, 0x1f)], ());

fn wide(s: &str) -> Vec<u16> { s.encode_utf16().collect() }
fn same(a: &[u16], b: &[u16]) -> bool {
    let low = |v: &[u16]| String::from_utf16_lossy(v).to_lowercase();
    low(a) == low(b)
}
unsafe fn put<T>(p: *mut T, v: T) { if !p.is_null() { p.write_unaligned(v) } }
fn fixed(c: &'static Com<()>) -> *mut *const usize { c as *const _ as *mut _ }

/// Il file di un percorso: la chiave è il percorso stesso, e lo apre chi apre quelli del disco.
pub fn disk(path: Vec<u16>) -> Source {
    // SAFETY: `LOADER` c'è sempre.
    Source { key: path.iter().chain(&[0]).flat_map(|c| c.to_le_bytes()).collect(), loader: unsafe { Alien::hold(fixed(&LOADER)) } }
}
/// I byte di un file dal suo flusso, tenuti dal programma finché servono.
unsafe fn read(from: Source) -> Option<Data> {
    let (mut s, mut len, mut at, mut k): (*mut *const usize, u64, *const u8, usize) = (null_mut(), 0, null_mut(), 0);
    if call!(from.loader.0, 3, (from.key.as_ptr() => *const u8, from.key.len() as u32 => u32, &mut s => *mut *mut *const usize) -> i32) < 0 || s.is_null() { return None; }
    let s = Alien(s);
    if call!(s.0, 5, (&mut len => *mut u64) -> i32) < 0 || call!(s.0, 3, (&mut at => *mut *const u8, 0 => u64, len => u64, &mut k => *mut usize) -> i32) < 0 { return None; }
    Data::new(core::slice::from_raw_parts(at, len as usize), from, Some((s, k)))
}

/// I nostri quattro file e il grassetto, letti una volta.
fn system() -> &'static [Arc<Data>] {
    static ALL: AtomicPtr<Vec<Arc<Data>>> = AtomicPtr::new(null_mut());
    if ALL.load(Ordering::Acquire).is_null() {
        let v: Vec<_> = FILES.iter().flat_map(|f| [f.0, f.1]).map(|n| if n.is_empty() { None } else {
            Data::new(st(|s| s.fonts.file(n))?.d, disk(wide(&alloc::format!("C:\\Windows\\Fonts\\{n}"))), None).map(Arc::new)
        }).collect();
        // Chi manca vale come il primo; senza neanche quello non c'è niente da dare.
        let v = v.iter().map(|x| x.clone().or_else(|| v[0].clone())).collect::<Option<Vec<_>>>().unwrap_or_default();
        let p = alloc::boxed::Box::into_raw(alloc::boxed::Box::new(v));
        if ALL.compare_exchange(null_mut(), p, Ordering::AcqRel, Ordering::Acquire).is_err() {
            // SAFETY: appena fatto qui, nessun altro lo ha visto.
            drop(unsafe { alloc::boxed::Box::from_raw(p) });
        }
    }
    // SAFETY: scritto una volta sola, resta per sempre.
    unsafe { &*ALL.load(Ordering::Acquire) }
}
/// Le famiglie del sistema: i nomi che i programmi per Windows cercano, ognuno col nostro carattere più vicino.
fn fonts() -> Ref<Coll> {
    static ONE: AtomicPtr<Com<Coll>> = AtomicPtr::new(null_mut());
    if ONE.load(Ordering::Acquire).is_null() {
        let (v, extra) = (system(), ["Calibri", "Cambria", "Georgia", "Inter", "Lucida Console", "Segoe UI Symbol", "Tahoma", "Trebuchet MS", "Verdana"]);
        let mut names: Vec<_> = FAMILIES.iter().map(|f| f.0).chain(extra).collect();
        names.sort_unstable();
        let fams = names.into_iter().filter(|_| !v.is_empty()).map(|n| {
            let f = if n == "Segoe UI Symbol" { 1 } else { st(|s| s.fonts.choose(&wide(n), 0, 400, 0)).file as usize % FILES.len() };
            let real = !FILES[f].1.is_empty();
            let one = |bold: bool, tilt: bool| Style {
                data: v[2 * f + (bold && real) as usize].clone(), weight: if bold { 700 } else { 400 }, stretch: 5, slope: 2 * tilt as u32, sims: (bold && !real) as u32 | 2 * tilt as u32,
            };
            (wide(n), alloc::vec![one(false, false), one(false, true), one(true, false), one(true, true)])
        }).chain(Coll::of(st(|s| s.fonts.own().iter().flat_map(|f| f.1.iter().cloned()).collect())).fams).collect();
        let c = Ref::new(&COLL_T, &[(0xa84cee02, 0xcc)], Coll { fams });
        if ONE.compare_exchange(null_mut(), c.at(), Ordering::AcqRel, Ordering::Acquire).is_ok() {
            core::mem::forget(c);
        }
    }
    // SAFETY: il primo resta per sempre.
    unsafe { Ref::hold(ONE.load(Ordering::Acquire)) }
}

impl Coll {
    /// Le famiglie di file qualunque, dai nomi che hanno dentro.
    fn of(all: Vec<Arc<Data>>) -> Coll {
        let mut fams: Vec<(Vec<u16>, Vec<Style>)> = Vec::new();
        for data in all {
            let n = data.name(16).or_else(|| data.name(1)).unwrap_or_else(|| wide("?"));
            let s = Style { weight: data.weight, stretch: data.stretch, slope: 2 * data.italic as u32, sims: 0, data };
            match fams.iter_mut().find(|f| same(&f.0, &n)) { Some(f) => f.1.push(s), None => fams.push((n, alloc::vec![s])) }
        }
        Coll { fams }
    }
    fn find(&self, n: &[u16]) -> Option<usize> { self.fams.iter().position(|f| same(&f.0, n)) }
}
impl Fam {
    fn styles(&self) -> &[Style] { &self.coll.fams[self.i].1 }
    /// Dal più vicino al più lontano.
    fn order(&self, weight: u32, stretch: u32, slope: u32) -> Vec<usize> {
        let far = |s: &Style| s.stretch.abs_diff(stretch) * 100_000 + ((s.slope != 0) != (slope != 0)) as u32 * 10_000 + s.weight.abs_diff(weight);
        let mut v: Vec<_> = (0..self.styles().len()).collect();
        v.sort_by_key(|&i| far(&self.styles()[i]));
        v
    }
}
impl Font { fn style(&self) -> &Style { &self.fam.styles()[self.i] } }

fn family(coll: Ref<Coll>, i: usize) -> Ref<Fam> { Ref::new(&FAM_T, &[(0x1a0d8438, 0xcb), (0xda20d8ef, 0xdd)], Fam { coll, i }) }
fn font(fam: Ref<Fam>, i: usize) -> Ref<Font> { Ref::new(&FONT_T, &[(0xacd16696, 0x37), (0xacd16696, 0x38), (0x29748ed6, 0x44)], Font { fam, i }) }
fn face(data: Arc<Data>, sims: u32) -> Ref<Face> { Ref::new(&FACE_T, &[(0x5f49804d, 0x49), (0xa71efdb4, 0xaf), (0xd8b768ff, 0xf7)], Face { data, sims }) }
fn names(v: Vec<u16>) -> Ref<Names> { Ref::new(&NAMES_T, &[(0x08256209, 0x71)], Names(v)) }
fn file(s: &Source) -> Ref<Source> { Ref::new(&FILE_T, &[(0x739d886a, 0xb0)], Source { key: s.key.clone(), loader: s.loader.clone() }) }
/// Punti di grigio, uguali per rosso, verde e blu: così scrive tutto il sistema.
fn plain(mode: u32) -> Params { Params { gamma: 1.8, contrast: 0.5, level: 0.0, geometry: 0, mode } }
unsafe fn give_params(p: Params, o: *mut *mut Com<Params>) -> u32 {
    Ref::new(&PARAMS_T, &[(0x2f0da53a, 0x75), (0x94413cf4, 0xd3), (0xf9d711c3, 0x48), (0xb7924baa, 0xdc)], p).give(o)
}

/// Dove va ogni disegno di una fila che parte da zero, con la `y` in giù.
unsafe fn places(f: &Data, em: f32, n: u32, ids: *const u16, adv: *const f32, off: *const Point, back: bool) -> Vec<(u16, (f32, f32))> {
    let mut x = 0.0;
    (0..n as usize).map(|i| {
        let g = *ids.add(i);
        let a = if adv.is_null() { f.font.advance(g) as f32 * em / f.font.upem as f32 } else { *adv.add(i) };
        let o = if off.is_null() { Point(0.0, 0.0) } else { *off.add(i) };
        if back { x -= a; }
        let at = (if back { x - o.0 } else { x + o.0 }, -o.1);
        if !back { x += a; }
        (g, at)
    }).collect()
}
/// I punti di grigio di una fila di disegni che parte da (`x`, `y`).
pub unsafe fn ink(r: *const Run, zoom: f32, m: &Matrix, x: f32, y: f32) -> Mask {
    let (r, f) = (&*r, &(*(*r).face).it);
    let mut run = places(&f.data, r.em, r.n, r.ids, r.adv, r.off, r.level & 1 != 0);
    run.iter_mut().for_each(|g| g.1 = ((g.1 .0 + x) * zoom, (g.1 .1 + y) * zoom));
    f.data.ink(&run, r.em * zoom, f.sims, m)
}
pub const STILL: Matrix = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];
unsafe fn paint(r: *const Run, zoom: f32, m: *const Matrix, hard: bool, x: f32, y: f32, o: *mut *mut Com<Look>) -> u32 {
    let mut mask = ink(r, zoom, m.as_ref().unwrap_or(&STILL), x, y);
    if hard { mask.a.iter_mut().for_each(|a| *a = if *a > 127 { 255 } else { 0 }); }
    Ref::new(&LOOK_T, &[(0x7d97dbf7, 0x18)], Look { mask, hard }).give(o)
}

w! {
    fn DWriteCreateFactory(_how: u32, g: *const u8, o: *mut *mut Com<()>) -> u32 { ask(fixed(&THE) as *mut Com<()>, g, o) }
}

com! {
    fn one(_t: usize) -> u32 { 1 }
    /// Quello che non facciamo: niente al posto di quello chiesto non si può scrivere, perché ognuna lo vuole altrove.
    fn no_colors(_t: usize, _i: u32, _f: u32, _n: u32, _o: usize) -> u32 { NO_FONT }

    // ---- Chi dà tutto il resto ----
    fn all_fonts(_t: usize, o: *mut *mut Com<Coll>, _new: i32) -> u32 { fonts().give(o) }
    /// Una raccolta del programma: i suoi file, uno per volta.
    fn own_fonts(_t: usize, by: *mut *const usize, key: *const u8, n: u32, o: *mut *mut Com<Coll>) -> u32 {
        *o = null_mut();
        let mut e = null_mut();
        let r = call!(by, 3, (fixed(&THE) => *mut *const usize, key => *const u8, n => u32, &mut e => *mut *mut *const usize) -> i32);
        if r < 0 { return r as u32; }
        let (e, mut all) = (Alien(e), Vec::new());
        loop {
            let (mut more, mut f) = (0, null_mut::<Com<Source>>());
            let r = call!(e.0, 3, (&mut more => *mut i32) -> i32);
            if r < 0 { return r as u32; }
            if more == 0 { break; }
            let r = call!(e.0, 4, (&mut f => *mut *mut Com<Source>) -> i32);
            if r < 0 { return r as u32; }
            all.extend(open(f));
            release(f);
        }
        Ref::new(&COLL_T, &[(0xa84cee02, 0xcc)], Coll::of(all)).give(o)
    }
    fn file_at(_t: usize, p: *const u16, _when: usize, o: *mut *mut Com<Source>) -> u32 { file(&disk(units(p).to_vec())).give(o) }
    fn file_own(_t: usize, key: *const u8, n: u32, by: *mut *const usize, o: *mut *mut Com<Source>) -> u32 {
        if by.is_null() { return BAD; }
        file(&Source { key: core::slice::from_raw_parts(key, n as usize).to_vec(), loader: Alien::hold(by) }).give(o)
    }
    fn new_face(_t: usize, _kind: u32, n: u32, f: *const *mut Com<Source>, i: u32, sims: u32, o: *mut *mut Com<Face>) -> u32 {
        *o = null_mut();
        if n != 1 || i != 0 { return BAD; }
        match open(*f) { Some(d) => face(d, sims).give(o), None => NOT_READ }
    }
    fn params(_t: usize, o: *mut *mut Com<Params>) -> u32 { give_params(plain(0), o) }
    fn params_at(_t: usize, _m: usize, o: *mut *mut Com<Params>) -> u32 { give_params(plain(0), o) }
    fn params_own(_t: usize, gamma: f32, contrast: f32, level: f32, geometry: u32, mode: u32, o: *mut *mut Com<Params>) -> u32 { give_params(Params { gamma, contrast, level, geometry, mode }, o) }
    fn params_1(_t: usize, gamma: f32, contrast: f32, _gray: f32, level: f32, geometry: u32, mode: u32, o: *mut *mut Com<Params>) -> u32 { give_params(Params { gamma, contrast, level, geometry, mode }, o) }
    fn params_2(_t: usize, gamma: f32, contrast: f32, _gray: f32, level: f32, geometry: u32, mode: u32, _fit: u32, o: *mut *mut Com<Params>) -> u32 { give_params(Params { gamma, contrast, level, geometry, mode }, o) }
    fn gdi(_t: usize, o: *mut *mut Com<()>) -> u32 { *o = fixed(&GDI) as _; 0 }
    fn fallback(_t: usize, o: *mut *mut Com<()>) -> u32 { *o = fixed(&FALL) as _; 0 }
    fn look(_t: usize, r: *const Run, zoom: f32, m: *const Matrix, mode: u32, _how: u32, x: f32, y: f32, o: *mut *mut Com<Look>) -> u32 { paint(r, zoom, m, mode == 1, x, y, o) }
    fn look_2(_t: usize, r: *const Run, m: *const Matrix, mode: u32, _how: u32, _fit: u32, _aa: u32, x: f32, y: f32, o: *mut *mut Com<Look>) -> u32 { paint(r, 1.0, m, mode == 1, x, y, o) }

    // ---- Raccolte, famiglie, caratteri ----
    fn coll_n(t: &Com<Coll>) -> u32 { t.it.fams.len() as u32 }
    fn coll_get(t: &Com<Coll>, i: u32, o: *mut *mut Com<Fam>) -> u32 {
        *o = null_mut();
        if i as usize >= t.it.fams.len() { return BAD; }
        family(Ref::hold(t), i as usize).give(o)
    }
    fn coll_find(t: &Com<Coll>, n: *const u16, i: *mut u32, yes: *mut i32) -> u32 {
        let r = t.it.find(units(n));
        put(i, r.map_or(!0, |i| i as u32));
        put(yes, r.is_some() as i32);
        0
    }
    fn coll_of(t: &Com<Coll>, f: &Com<Face>, o: *mut *mut Com<Font>) -> u32 {
        *o = null_mut();
        let f = &f.it;
        let hit = t.it.fams.iter().enumerate().find_map(|(k, x)| x.1.iter().position(|s| s.data.from == f.data.from && s.sims == f.sims).map(|i| (k, i)));
        match hit { Some((k, i)) => font(family(Ref::hold(t), k), i).give(o), None => NO_FONT }
    }
    fn fam_coll(t: &Com<Fam>, o: *mut *mut Com<Coll>) -> u32 { t.it.coll.clone().give(o) }
    fn fam_n(t: &Com<Fam>) -> u32 { t.it.styles().len() as u32 }
    fn fam_get(t: &Com<Fam>, i: u32, o: *mut *mut Com<Font>) -> u32 {
        *o = null_mut();
        if i as usize >= t.it.styles().len() { return BAD; }
        font(Ref::hold(t), i as usize).give(o)
    }
    fn fam_names(t: &Com<Fam>, o: *mut *mut Com<Names>) -> u32 { let f = &t.it; names(f.coll.fams[f.i].0.clone()).give(o) }
    fn fam_best(t: &Com<Fam>, weight: u32, stretch: u32, slope: u32, o: *mut *mut Com<Font>) -> u32 { font(Ref::hold(t), t.it.order(weight, stretch, slope)[0]).give(o) }
    fn fam_list(t: &Com<Fam>, weight: u32, stretch: u32, slope: u32, o: *mut *mut Com<List>) -> u32 {
        Ref::new(&LIST_T, &[(0x1a0d8438, 0xcb)], List { fam: Ref::hold(t), order: t.it.order(weight, stretch, slope) }).give(o)
    }
    fn list_coll(t: &Com<List>, o: *mut *mut Com<Coll>) -> u32 { t.it.fam.coll.clone().give(o) }
    fn list_n(t: &Com<List>) -> u32 { t.it.order.len() as u32 }
    fn list_get(t: &Com<List>, i: u32, o: *mut *mut Com<Font>) -> u32 {
        *o = null_mut();
        match t.it.order.get(i as usize) { Some(&i) => font(t.it.fam.clone(), i).give(o), None => BAD }
    }
    fn font_fam(t: &Com<Font>, o: *mut *mut Com<Fam>) -> u32 { t.it.fam.clone().give(o) }
    fn font_weight(t: &Com<Font>) -> u32 { t.it.style().weight }
    fn font_stretch(t: &Com<Font>) -> u32 { t.it.style().stretch }
    fn font_slope(t: &Com<Font>) -> u32 { t.it.style().slope }
    fn font_sims(t: &Com<Font>) -> u32 { t.it.style().sims }
    fn font_names(t: &Com<Font>, o: *mut *mut Com<Names>) -> u32 { names(kind(&t.it)).give(o) }
    /// Una scritta del carattere (diritti, versione, nome intero…): il numero di DirectWrite, e quello della tabella dei nomi.
    fn font_info(t: &Com<Font>, i: u32, o: *mut *mut Com<Names>, yes: *mut i32) -> u32 {
        const AT: [u16; 18] = [99, 0, 5, 7, 8, 9, 12, 10, 11, 13, 14, 1, 2, 16, 17, 19, 4, 6];
        let f = &t.it;
        let fam = &f.fam.coll.fams[f.fam.i].0;
        let full = || fam.iter().copied().chain([32]).chain(kind(f)).collect::<Vec<u16>>();
        let v = match i {
            11 | 13 => Some(fam.clone()),
            12 | 14 => Some(kind(f)),
            16 => Some(full()),
            17 => Some(full().into_iter().filter(|c| *c != 32).collect()),
            _ => AT.get(i as usize).and_then(|n| f.style().data.name(*n)),
        };
        put(yes, v.is_some() as i32);
        *o = null_mut();
        v.map_or(0, |v| names(v).give(o))
    }
    fn font_metrics(t: &Com<Font>, o: *mut [u8; 20]) { *o = *(&t.it.style().data.m as *const Metrics as *const [u8; 20]) }
    fn font_metrics_1(t: &Com<Font>, o: *mut Metrics) { *o = t.it.style().data.m }
    fn font_has(t: &Com<Font>, c: u32, yes: *mut i32) -> u32 { *yes = (t.it.style().data.font.glyph_id(c) != 0) as i32; 0 }
    fn font_face(t: &Com<Font>, o: *mut *mut Com<Face>) -> u32 { let s = t.it.style(); face(s.data.clone(), s.sims).give(o) }
    fn font_panose(t: &Com<Font>, o: *mut [u8; 10]) { *o = slice(t.it.style().data.d, b"OS/2").and_then(|b| b.get(32..42)?.try_into().ok()).unwrap_or_default() }
    fn font_ranges(t: &Com<Font>, max: u32, o: *mut [u32; 2], n: *mut u32) -> u32 { ranges(&t.it.style().data, max, o, n) }
    fn font_mono(t: &Com<Font>) -> i32 { t.it.style().data.mono as i32 }

    // ---- Scritte: una sola lingua ----
    fn names_find(_t: usize, l: *const u16, i: *mut u32, yes: *mut i32) -> u32 {
        let ok = same(units(l), &wide("en-us"));
        put(i, if ok { 0 } else { !0 });
        put(yes, ok as i32);
        0
    }
    fn names_place(_t: usize, _i: u32, n: *mut u32) -> u32 { *n = 5; 0 }
    fn names_place_get(_t: usize, _i: u32, o: *mut u16, n: u32) -> u32 { text(&wide("en-us"), o, n) }
    fn names_len(t: &Com<Names>, _i: u32, n: *mut u32) -> u32 { *n = t.it.0.len() as u32; 0 }
    fn names_get(t: &Com<Names>, _i: u32, o: *mut u16, n: u32) -> u32 { text(&t.it.0, o, n) }

    // ---- Il carattere da disegnare ----
    fn face_kind(_t: usize) -> u32 { 1 }
    fn face_files(t: &Com<Face>, n: *mut u32, o: *mut *mut Com<Source>) -> u32 {
        if o.is_null() { *n = 1; return 0; }
        if *n < 1 { return SHORT; }
        *n = 1;
        file(&t.it.data.from).give(o)
    }
    fn face_sims(t: &Com<Face>) -> u32 { t.it.sims }
    fn face_metrics(t: &Com<Face>, o: *mut [u8; 20]) { *o = *(&t.it.data.m as *const Metrics as *const [u8; 20]) }
    fn face_metrics_1(t: &Com<Face>, o: *mut Metrics) { *o = t.it.data.m }
    fn face_metrics_px(t: &Com<Face>, _em: f32, _zoom: f32, _m: usize, o: *mut [u8; 20]) -> u32 { face_metrics(t, o); 0 }
    fn face_metrics_px_1(t: &Com<Face>, _em: f32, _zoom: f32, _m: usize, o: *mut Metrics) -> u32 { face_metrics_1(t, o); 0 }
    fn face_n(t: &Com<Face>) -> u16 { t.it.data.glyphs }
    fn face_glyphs(t: &Com<Face>, g: *const u16, n: u32, o: *mut [i32; 7], _turned: i32) -> u32 {
        let d = &t.it.data;
        for i in 0..n as usize {
            let (g, up, tall) = (*g.add(i), d.m.asc as i32, d.m.asc as i32 + d.m.desc as i32);
            let ([l, b, r, t], w) = (d.extent(g), d.font.advance(g));
            *o.add(i) = [l, w, w - r, up - t, tall, tall - up + b, up];
        }
        0
    }
    fn face_glyphs_px(t: &Com<Face>, _em: f32, _zoom: f32, _m: usize, _natural: i32, g: *const u16, n: u32, o: *mut [i32; 7], turned: i32) -> u32 { face_glyphs(t, g, n, o, turned) }
    fn face_ids(t: &Com<Face>, c: *const u32, n: u32, o: *mut u16) -> u32 { (0..n as usize).for_each(|i| *o.add(i) = t.it.data.font.glyph_id(*c.add(i))); 0 }
    fn face_table(t: &Com<Face>, tag: u32, o: *mut *const u8, n: *mut u32, k: *mut usize, yes: *mut i32) -> u32 {
        let b = slice(t.it.data.d, &tag.to_le_bytes());
        put(o, b.map_or(null_mut(), |b| b.as_ptr() as *mut u8));
        put(n, b.map_or(0, |b| b.len() as u32));
        put(k, 0);
        put(yes, b.is_some() as i32);
        0
    }
    /// Le curve di una fila di disegni, dette una per una a chi le raccoglie (`ID2D1SimplifiedGeometrySink`).
    fn face_outline(t: &Com<Face>, em: f32, ids: *const u16, adv: *const f32, off: *const Point, n: u32, _turned: i32, back: i32, to: *mut *const usize) -> u32 {
        let f = &t.it;
        call!(to, 3, (1 => u32) -> ());
        for (g, o) in places(&f.data, em, n, ids, adv, off, back != 0) {
            let (mut open, at) = (false, |p: (f32, f32)| Point(p.0 + o.0, p.1 + o.1));
            f.data.trace(g, em, f.sims & 2 != 0, |new, a, c, z| {
                if new {
                    if open { call!(to, 8, (1 => u32) -> ()) }
                    open = true;
                    call!(to, 5, (at(a) => Point, 0 => u32) -> ());
                }
                let (a, z) = (at(a), at(z));
                match c.map(at) {
                    // Da due punti e uno che piega a due che piegano.
                    Some(c) => {
                        let mid = |p: Point| Point(p.0 + (c.0 - p.0) * 2.0 / 3.0, p.1 + (c.1 - p.1) * 2.0 / 3.0);
                        call!(to, 7, (&[mid(a), mid(z), z] => *const [Point; 3], 1 => u32) -> ())
                    }
                    None => call!(to, 6, (&z => *const Point, 1 => u32) -> ()),
                }
            });
            if open { call!(to, 8, (1 => u32) -> ()) }
        }
        0
    }
    fn face_mode(_t: usize, _em: f32, _zoom: f32, _how: u32, _p: usize, o: *mut u32) -> u32 { *o = 5; 0 }
    fn face_mode_1(_t: usize, _em: f32, _x: f32, _y: f32, _m: usize, _turned: i32, _edge: u32, _how: u32, o: *mut u32) -> u32 { *o = 5; 0 }
    fn face_mode_2(_t: usize, _em: f32, _x: f32, _y: f32, _m: usize, _turned: i32, _edge: u32, _how: u32, _p: usize, o: *mut u32, fit: *mut u32) -> u32 { *o = 5; put(fit, 1); 0 }
    fn face_caret(t: &Com<Face>, o: *mut [i16; 3]) { *o = [t.it.data.m.upem as i16, 0, 0] }
    fn face_ranges(t: &Com<Face>, max: u32, o: *mut [u32; 2], n: *mut u32) -> u32 { ranges(&t.it.data, max, o, n) }
    fn face_mono(t: &Com<Face>) -> i32 { t.it.data.mono as i32 }
    fn face_adv(t: &Com<Face>, n: u32, g: *const u16, o: *mut i32, _turned: i32) -> u32 { (0..n as usize).for_each(|i| *o.add(i) = t.it.data.font.advance(*g.add(i))); 0 }
    fn face_adv_px(t: &Com<Face>, _em: f32, _zoom: f32, _m: usize, _natural: i32, turned: i32, n: u32, g: *const u16, o: *mut i32) -> u32 { face_adv(t, n, g, o, turned) }
    fn face_kern(_t: usize, n: u32, _g: usize, o: *mut i32) -> u32 { (0..n as usize).for_each(|i| *o.add(i) = 0); 0 }
    fn face_tall(_t: usize, n: u32, g: *const u16, o: *mut u16) -> u32 { core::ptr::copy_nonoverlapping(g, o, n as usize); 0 }

    // ---- File ----
    fn file_key(t: &Com<Source>, o: *mut *const u8, n: *mut u32) -> u32 { *o = t.it.key.as_ptr(); *n = t.it.key.len() as u32; 0 }
    fn file_loader(t: &Com<Source>, o: *mut *mut *const usize) -> u32 { let l = t.it.loader.clone(); *o = l.0; core::mem::forget(l); 0 }
    /// Si legge? E com'è fatto: solo i caratteri con le curve di TrueType, uno per file.
    fn file_kind(t: &Com<Source>, yes: *mut i32, kind: *mut u32, shape: *mut u32, n: *mut u32) -> u32 {
        let ok = open(t).is_some();
        put(yes, ok as i32);
        put(kind, if ok { 2 } else { 0 });
        put(shape, if ok { 1 } else { 6 });
        put(n, ok as u32);
        0
    }
    fn load_open(_t: usize, key: *const u16, _n: u32, o: *mut *mut Com<Stream>) -> u32 {
        *o = null_mut();
        let h = CreateFileW(key, 1 << 31, 1, 0, 3, 0, 0);
        if h == usize::MAX { return 0x8898_5003; }
        let (mut b, mut got) = (Vec::new(), 1);
        while got > 0 {
            let n = b.len();
            b.resize(n + (1 << 16), 0u8);
            got = 0;
            ReadFile(h, b[n..].as_mut_ptr(), 1 << 16, &mut got, 0);
            b.truncate(n + got as usize);
        }
        CloseHandle(h);
        Ref::new(&STREAM_T, &[(0x6d4865fe, 0xe0)], Stream(b)).give(o)
    }
    fn load_len(_t: usize, _key: usize, n: u32, o: *mut u32) -> u32 { *o = n / 2 - 1; 0 }
    fn load_path(_t: usize, key: *const u16, n: u32, o: *mut u16, max: u32) -> u32 { text(core::slice::from_raw_parts(key, n as usize / 2 - 1), o, max) }
    fn load_time(_t: usize, _key: usize, _n: u32, o: *mut u64) -> u32 { *o = 0; 0 }
    fn stream_get(t: &Com<Stream>, o: *mut *const u8, at: u64, n: u64, k: *mut usize) -> u32 {
        *k = 0;
        match t.it.0.get(at as usize..).and_then(|b| b.get(..n as usize)) { Some(b) => { *o = b.as_ptr(); 0 } None => { *o = null_mut(); BAD } }
    }
    fn stream_free(_t: usize, _k: usize) {}
    fn stream_len(t: &Com<Stream>, o: *mut u64) -> u32 { *o = t.it.0.len() as u64; 0 }
    fn stream_time(_t: usize, o: *mut u64) -> u32 { *o = 0; 0 }

    // ---- Punti di grigio ----
    /// `kind` 0: un byte per punto; 1: tre (rosso, verde, blu). A chi li vuole solo neri i tre non si danno.
    fn look_box(t: &Com<Look>, kind: u32, o: *mut [i32; 4]) -> u32 {
        let (m, hard) = (&t.it.mask, t.it.hard);
        *o = if m.w <= 0 || hard && kind == 1 { [0; 4] } else { [m.ox, m.oy, m.ox + m.w, m.oy + m.h] };
        0
    }
    fn look_ink(t: &Com<Look>, kind: u32, b: *const [i32; 4], o: *mut u8, n: u32) -> u32 {
        let (m, [x0, y0, x1, y1], k) = (&t.it.mask, *b, if kind == 1 { 3 } else { 1 });
        if ((x1 - x0).max(0) as usize * (y1 - y0).max(0) as usize * k) > n as usize { return SHORT; }
        let mut o = o;
        for y in y0 - m.oy..y1 - m.oy {
            for x in x0 - m.ox..x1 - m.ox {
                let a = if x < 0 || y < 0 || x >= m.w || y >= m.h { 0 } else { m.a[(y * m.w + x) as usize] };
                for _ in 0..k { *o = a; o = o.add(1); }
            }
        }
        0
    }
    fn look_mix(_t: usize, p: &Com<Params>, gamma: *mut f32, contrast: *mut f32, level: *mut f32) -> u32 { let p = &p.it; (*gamma, *contrast, *level) = (p.gamma, p.contrast, p.level); 0 }
    fn p_gamma(t: &Com<Params>) -> f32 { t.it.gamma }
    fn p_contrast(t: &Com<Params>) -> f32 { t.it.contrast }
    fn p_level(t: &Com<Params>) -> f32 { t.it.level }
    fn p_geometry(t: &Com<Params>) -> u32 { t.it.geometry }
    fn p_mode(t: &Com<Params>) -> u32 { t.it.mode }
    fn p_fit(_t: usize) -> u32 { 0 }

    // ---- Da e verso `LOGFONT` ----
    /// Un nome che non c'è diventa quello di sistema, come fa GDI.
    fn gdi_font(_t: usize, l: *const u8, o: *mut *mut Com<Font>) -> u32 {
        let (c, weight) = (fonts(), (l.add(16) as *const i32).read_unaligned());
        let n = core::slice::from_raw_parts(l.add(28) as *const u16, 32);
        let n = &n[..n.iter().position(|c| *c == 0).unwrap_or(32)];
        let Some(i) = c.find(n).or_else(|| c.find(&wide("Segoe UI"))) else { return NO_FONT };
        let f = family(c, i);
        let k = f.order(if weight == 0 { 400 } else { weight as u32 }, 5, 2 * (*l.add(20) != 0) as u32)[0];
        font(f, k).give(o)
    }
    fn gdi_log(_t: usize, f: &Com<Font>, l: *mut u8, ours: *mut i32) -> u32 { let f = &f.it; log(&f.fam.coll.fams[f.fam.i].0, f.style(), l); put(ours, 1); 0 }
    fn gdi_log_face(_t: usize, f: &Com<Face>, l: *mut u8) -> u32 {
        let f = &f.it;
        let s = Style { data: f.data.clone(), weight: if f.sims & 1 != 0 { 700 } else { f.data.weight }, stretch: 5, slope: f.sims & 2, sims: f.sims };
        let c = fonts();
        let n = c.fams.iter().find(|x| x.1.iter().any(|s| s.data.from == f.data.from)).map_or_else(|| f.data.name(1).unwrap_or_default(), |x| x.0.clone());
        log(&n, &s, l);
        0
    }
    fn gdi_face_of(_t: usize, dc: usize, o: *mut *mut Com<Face>) -> u32 {
        *o = null_mut();
        let (Some((f, _)), v) = (st(|s| gdi_face(s, dc)), system()) else { return BAD };
        if let Some(d) = st(|s| s.fonts.near(&f)) {
            let sims = (f.bold && d.weight < 600) as u32 | 2 * (f.italic && !d.italic) as u32;
            return face(d, sims).give(o);
        }
        let k = f.file as usize % FILES.len();
        let real = !FILES[k].1.is_empty();
        match v.get(2 * k + (f.bold && real) as usize) { Some(d) => face(d.clone(), (f.bold && !real) as u32 | 2 * f.italic as u32).give(o), None => NO_FONT }
    }

    // ---- Chi scrive quello che un carattere non ha ----
    /// Il carattere per il testo da `at`: quello chiesto finché basta, poi il primo dei nostri che ce l'ha; e per quante lettere vale.
    fn fall_map(_t: usize, src: *mut *const usize, at: u32, n: u32, c: *mut Com<Coll>, fam: *const u16, weight: u32, slope: u32, stretch: u32, len: *mut u32, o: *mut *mut Com<Font>, scale: *mut f32) -> u32 {
        (*o, *scale, *len) = (null_mut(), 1.0, n);
        let (mut p, mut k) = (core::ptr::null::<u16>(), 0);
        let r = call!(src, 3, (at => u32, &mut p => *mut *const u16, &mut k => *mut u32) -> i32);
        if r < 0 { return r as u32; }
        if p.is_null() || k == 0 || n == 0 { return 0; }
        let t = core::slice::from_raw_parts(p, k.min(n) as usize);
        // Lettere vere: due unità insieme quando servono, e i segni che non si vedono vanno bene a tutti.
        let all: Vec<(u32, u32)> = char::decode_utf16(t.iter().copied()).map(|c| c.map_or((0xFFFD, 1), |c| (c as u32, c.len_utf16() as u32))).collect();
        let hidden = |c: u32| c < 33 || matches!(c, 0x7F..=0xA0 | 0x200B..=0x200F | 0x2028..=0x202E | 0x2060..=0x206F | 0xFE00..=0xFE0F | 0xFEFF);
        let first = all.iter().find(|c| !hidden(c.0)).map_or(32, |c| c.0);
        let ours = fonts();
        let base = if c.is_null() { ours.clone() } else { Ref::hold(c) };
        let want = if fam.is_null() { None } else { base.find(units(fam)).map(|i| (base.clone(), i)) };
        let rest = ["Segoe UI", "Times New Roman", "Segoe UI Symbol"].iter().filter_map(|n| ours.find(&wide(n)).map(|i| (ours.clone(), i)));
        let hit = want.into_iter().chain(rest).map(|(c, i)| family(c, i)).find(|f| f.styles()[0].data.font.glyph_id(first) != 0);
        let has = |c: u32| hidden(c) || hit.as_ref().is_some_and(|f| f.styles()[0].data.font.glyph_id(c) != 0);
        *len = all.iter().take_while(|c| if hit.is_some() { has(c.0) } else { c.0 == first || hidden(c.0) }).map(|c| c.1).sum::<u32>().max(1);
        match hit { Some(f) => { let k = f.order(weight, stretch, slope)[0]; font(f, k).give(o) } None => 0 }
    }
}

/// Il file già letto se è uno dei nostri, se no letto adesso.
unsafe fn open(f: *const Com<Source>) -> Option<Arc<Data>> {
    let f = &(*f).it;
    system().iter().find(|d| d.from == *f).cloned().or_else(|| read(Source { key: f.key.clone(), loader: f.loader.clone() }).map(Arc::new))
}
/// Come si chiama nella sua famiglia.
fn kind(f: &Font) -> Vec<u16> {
    let s = f.style();
    if s.data.held.is_some() {
        if let Some(n) = s.data.name(17).or_else(|| s.data.name(2)) { return n; }
    }
    wide(match (s.weight >= 600, s.slope != 0) { (true, true) => "Bold Italic", (true, _) => "Bold", (_, true) => "Italic", _ => "Regular" })
}
unsafe fn text(v: &[u16], o: *mut u16, n: u32) -> u32 {
    if (n as usize) <= v.len() { return SHORT; }
    core::ptr::copy_nonoverlapping(v.as_ptr(), o, v.len());
    *o.add(v.len()) = 0;
    0
}
unsafe fn log(n: &[u16], s: &Style, l: *mut u8) {
    core::ptr::write_bytes(l, 0, 92);
    (l.add(16) as *mut i32).write_unaligned(s.weight as i32);
    *l.add(20) = (s.slope != 0) as u8;
    *l.add(23) = 1;
    core::ptr::copy_nonoverlapping(n.as_ptr(), l.add(28) as *mut u16, n.len().min(31));
}
/// Le lettere che ha, a tratti (prima, ultima).
unsafe fn ranges(d: &Data, max: u32, o: *mut [u32; 2], n: *mut u32) -> u32 {
    let mut v: Vec<[u32; 2]> = Vec::new();
    for c in (32..0x3000).chain(0xE000..0x1_0000).chain(0x1_F000..0x1_FB00).filter(|&c| d.font.glyph_id(c) != 0) {
        match v.last_mut() { Some(r) if r[1] + 1 == c => r[1] = c, _ => v.push([c, c]) }
    }
    *n = v.len() as u32;
    if !o.is_null() { core::ptr::copy_nonoverlapping(v.as_ptr(), o, v.len().min(max as usize)); }
    if v.len() > max as usize { SHORT } else { 0 }
}
