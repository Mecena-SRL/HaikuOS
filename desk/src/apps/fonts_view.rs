//! Caratteri, come GNOME Caratteri e il Visualizzatore di font di KDE: i caratteri che il sistema ha
//! davvero, ognuno scritto col suo disegno, con alfabeto, misure, prova e che cosa contiene; la mappa dei
//! simboli ed emoji (un clic copia); i file TTF, OTF, WOFF e WOFF2 si aprono, si installano (in
//! `Documenti/Caratteri`) e si rimuovono.
use super::mini::Hits;
use crate::riserva;
use crate::app::*;
use crate::fs::{Fs, Id, Kind};
use crate::geom::*;
use crate::gruppo::{self, Riga};
use crate::icons::Sym;
use crate::input::{Key, Mods};
use crate::lang::{say, tr};
use crate::paint::Painter;
use crate::text::{Face, Weight};
use crate::lato::{El, Lato, Segno, Voce};
use crate::ui;
use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec::Vec;
use alloc::{format, vec};

struct Fam {
    name: &'static str,
    role: &'static str,
    uso: &'static str,
    face: Face,
}

/// I caratteri incorporati (`desk/src/text.rs`, `haiku-gui`), tutti SIL Open Font License 1.1.
const FAMS: [Fam; 7] = [
    Fam { name: "Inter", role: "Interfaccia", uso: "Menu, pulsanti, finestre e testi di tutto il sistema", face: Face::Ui },
    Fam { name: "Atkinson Hyperlegible", role: "Leggibilità", uso: "Pensato per chi vede poco: si usa all'avvio e quando Inter manca", face: Face::Hyper },
    Fam { name: "Source Serif 4", role: "Titoli", uso: "Il nome delle app e i titoli delle pagine", face: Face::Title },
    Fam { name: "JetBrains Mono", role: "Codice", uso: "Terminale e codice, con le cifre allineate", face: Face::Mono },
    Fam { name: "Courier Prime", role: "Macchina da scrivere", uso: "Per lettere e copioni", face: Face::Typewriter },
    Fam { name: "Comic Neue", role: "Fumetto", uso: "Per testi leggeri e giochi", face: Face::Comic },
    Fam { name: "Caveat", role: "A mano", uso: "Per note e dediche come scritte a penna", face: Face::Script },
];

/// Che cosa si controlla che il carattere contenga: nome e una lettera di prova.
const SCRIPTS: [(&str, char); 5] = [("Latino", 'è'), ("Greco", 'α'), ("Cirillico", 'ж'), ("Euro", '€'), ("Frecce", '→')];

const SIZES: [i32; 9] = [12, 16, 20, 24, 28, 36, 48, 64, 96];
const NORMAL_SIZE: usize = 4;
const MAX_TEST: usize = 160;
/// Voci dell'elenco dopo i simboli e i sette di interfaccia: i caratteri per gli altri alfabeti.
const ALTRI: [(&str, &str, &str, &str); 3] = [
    ("Simboli e alfabeti", "Greco, ebraico, arabo…", "Ciò che gli altri caratteri non hanno: simboli, frecce, matematica e altri alfabeti (DejaVu Sans ridotto)", "Bitstream Vera"),
    ("Emoji", "A colori", "Le faccine di tutto il sistema (Twemoji, © Twitter e collaboratori)", "CC-BY 4.0"),
    ("Cinese e giapponese", "E coreano", "Ideogrammi e sillabe asiatiche (WenQuanYi Micro Hei)", "Apache 2.0"),
];
/// Frase di prova e alfabeto dei caratteri di riserva, coi loro segni.
const SAGGI: [(&str, [&str; 3]); 3] = [
    ("Γειά σου · שלום · مرحبا · → ∑ ♞", ["ΑΒΓΔΕΖΗΘΙΚΛΜ αβγδεζηθικλμ", "אבגדהוזחטיכלמנסעפצקרשת", "←↑→↓ ∀∂∑√∞≈≠≤≥ ♠♥♦♣ ✓✗★☆"]),
    ("😀🎉❤️👍🏽👨‍👩‍👧🇮🇹", ["😀😂😍😎🤔😴😭", "🐶🐱🦊🐝🌻🌈🍕🍓", "🚀🏠⚽🎸📚💡🔒"]),
    ("天地玄黄 いろはにほへと 다람쥐", ["一二三四五六七八九十百千万", "あいうえおアイウエオ", "가나다라마바사아자차카타파하"]),
];
/// Mappa dei simboli: nome e intervalli.
type Gruppo = (&'static str, &'static [(u32, u32)]);
const GRUPPI: [Gruppo; 11] = [
    ("Faccine", &[(0x1f600, 0x1f64f), (0x1f910, 0x1f92f), (0x1f970, 0x1f97a)]),
    ("Persone", &[(0x1f442, 0x1f487), (0x1f440, 0x1f440), (0x270a, 0x270d), (0x1f590, 0x1f596), (0x1f918, 0x1f91f)]),
    ("Natura", &[(0x1f400, 0x1f43f), (0x1f330, 0x1f344), (0x1f300, 0x1f32c)]),
    ("Cibo", &[(0x1f345, 0x1f37f), (0x1f950, 0x1f96b)]),
    ("Luoghi", &[(0x1f680, 0x1f6c5), (0x1f3e0, 0x1f3f0), (0x1f30d, 0x1f310)]),
    ("Oggetti", &[(0x1f380, 0x1f3d3), (0x1f488, 0x1f4ff), (0x1f50a, 0x1f53d)]),
    ("Segni", &[(0x2764, 0x2764), (0x2600, 0x26ff), (0x2702, 0x2767)]),
    ("Frecce", &[(0x2190, 0x21ff), (0x27f0, 0x27ff)]),
    ("Matematica", &[(0xb1, 0xb1), (0xd7, 0xd7), (0xf7, 0xf7), (0x2200, 0x22ff)]),
    ("Valute", &[(0x24, 0x24), (0xa2, 0xa5), (0x20a0, 0x20c0)]),
    ("Lettere", &[(0xc0, 0xff), (0x391, 0x3c9), (0x410, 0x44f), (0x5d0, 0x5ea), (0x621, 0x64a)]),
];
/// Voci di menu: fuori da 1-52 e 900-999, che sono del sistema.
const COPY: u16 = 1510;
const BIGGER: u16 = 1511;
const SMALLER: u16 = 1512;
const NORMAL: u16 = 1513;
const CLEAR: u16 = 1514;
const SIDE: u16 = 1515;
const INSTALL: u16 = 1516;
const REMOVE: u16 = 1517;
/// Aree: sotto 100 le voci dell'elenco, poi frecce, gruppi e celle della mappa.
const PREV: u16 = 2000;
const NEXT: u16 = 2001;
const GRUPPO: u16 = 2100;
const CELLA: u16 = 3000;
const BAR_H: i32 = 44;
const SAID: u32 = 2200;

/// Una voce dell'elenco, nell'ordine in cui si vede.
#[derive(Clone, Copy, PartialEq)]
enum Di {
    Simboli,
    Sistema(usize),
    Altro(usize),
    File(Id),
}

pub struct FontsView {
    /// 0 = simboli, poi i caratteri (`voci`).
    pub sel: usize,
    voci: Vec<Di>,
    /// Il file aperto (da File), installato o no.
    aperto: Option<Id>,
    /// Il disegno della voce scelta, se non è uno dei sette.
    disegno: Option<(Di, Option<Rc<web::font::Font>>)>,
    pub gruppo: usize,
    /// Cella scelta nella mappa e quante per riga.
    cella: usize,
    colonne: usize,
    mappa: Vec<char>,
    errore: bool,
    /// Misura della prova (indice in `SIZES`).
    pub size: usize,
    /// Quel che si scrive per provare.
    pub test: String,
    scroll: i32,
    total: i32,
    view: i32,
    barra: Lato,
    /// La famiglia scelta va resa visibile nell'elenco al prossimo disegno.
    reveal: bool,
    wide: bool,
    /// Barra laterale: chiusa dal suo tasto; aperta sopra il contenuto, nel foglio stretto.
    chiusa: bool,
    sopra: bool,
    list: Rect,
    hits: Hits,
    said: Option<u32>,
}

impl FontsView {
    pub fn new() -> FontsView {
        FontsView { sel: 1, voci: voci(None, None), aperto: None, disegno: None, gruppo: 0, cella: 0, colonne: 1, mappa: Vec::new(), errore: false, size: NORMAL_SIZE, test: String::new(), scroll: 0, total: 0, view: 0, barra: Lato::default(), reveal: false, wide: true, chiusa: false, sopra: false, list: Rect::new(0, 0, 0, 0), hits: Hits::default(), said: None }
    }

    /// Aperta su un file di carattere.
    pub fn con(fs: &Fs, file: Option<Id>) -> FontsView {
        let mut v = FontsView::new();
        v.aperto = file;
        v.voci = voci(Some(fs), file);
        if let Some(i) = file.and_then(|f| v.voci.iter().position(|&d| d == Di::File(f))) {
            v.sel = i;
        }
        v
    }

    fn scelta(&self) -> Di {
        self.voci[self.sel.min(self.voci.len() - 1)]
    }

    /// Nome e riga sotto di una voce.
    fn nome(fs: &Fs, d: Di) -> (String, String) {
        match d {
            Di::Simboli => (tr("Simboli ed emoji").into(), tr("Un clic copia").into()),
            Di::Sistema(i) => (FAMS[i].name.into(), tr(FAMS[i].role).into()),
            Di::Altro(i) => (tr(ALTRI[i].0).into(), tr(ALTRI[i].1).into()),
            Di::File(f) => {
                let file = fs.get(f).map_or_else(String::new, |n| n.name.clone());
                let n = web::font::sfnt(fs.testo(f), riserva::MASSIMO).and_then(|d| riserva::nome(&d, 1));
                (n.unwrap_or(file), tr(if installato(fs, f) { "Installato" } else { "Da installare" }).into())
            }
        }
    }

    /// L'elenco nell'isola di sistema: ogni nome col suo disegno, sotto a che serve.
    fn elenco(&mut self, cx: &mut Ctx, p: &mut Painter, l: Rect) {
        self.list = l;
        if core::mem::take(&mut self.reveal) {
            self.barra.mostra = Some(self.sel as u16);
        }
        let grande = cx.th.fs + 3;
        let nomi: Vec<(String, String)> = self.voci.iter().map(|&d| Self::nome(cx.fs, d)).collect();
        let els: Vec<El> = nomi.iter().enumerate().map(|(i, n)| {
            let faccia = match self.voci[i] {
                Di::Sistema(k) => FAMS[k].face,
                _ => Face::Ui,
            };
            El::Voce(Voce::new(i as u16, Segno::No, &n.0, i == self.sel).sotto(n.1.clone().into(), false).carattere(faccia, grande))
        }).collect();
        self.barra.righe(cx, p, l.y + 6, &els);
    }

    fn pick(&mut self, i: usize) {
        let i = i.min(self.voci.len() - 1);
        if i != self.sel {
            (self.sel, self.scroll, self.reveal) = (i, 0, true);
        }
    }

    /// Scrive il carattere del file aperto in `Documenti/Caratteri`.
    fn installa(&mut self, cx: &mut Ctx) {
        let Di::File(f) = self.scelta() else { return };
        if installato(cx.fs, f) || riserva::apri(cx.fs.testo(f)).is_none() {
            return;
        }
        let (nome, dati) = (cx.fs.node(f).name.clone(), cx.fs.testo(f).to_vec());
        let dove = format!("{}/{}", riserva::CARTELLA, nome);
        self.errore = cx.office_store.is_some_and(|w| !w(&dove, &dati, true));
        let now = cx.now_min;
        let dir = cx.fs.mkdirs(cx.fs.docs, riserva::CARTELLA, now);
        let n = dati.len() as u64;
        let nuovo = match cx.fs.lookup(dir, &nome) {
            Some(id) => {
                cx.fs.node_mut(id).kind = Kind::Office(dati);
                id
            }
            None => cx.fs.add(dir, &nome, Kind::Office(dati), n, now),
        };
        (self.aperto, self.disegno) = (None, None);
        self.voci = voci(Some(cx.fs), None);
        self.sel = self.voci.iter().position(|&d| d == Di::File(nuovo)).unwrap_or(1);
        self.reveal = true;
    }

    fn rimuovi(&mut self, cx: &mut Ctx) {
        let Di::File(f) = self.scelta() else { return };
        if !installato(cx.fs, f) {
            return;
        }
        // Un file vuoto, sul disco, vuol dire tolto.
        let dove = format!("{}/{}", riserva::CARTELLA, cx.fs.node(f).name);
        self.errore = cx.office_store.is_some_and(|w| !w(&dove, &[], true));
        cx.fs.remove(f);
        (self.aperto, self.disegno) = (None, None);
        self.voci = voci(Some(cx.fs), None);
        self.sel = self.sel.min(self.voci.len() - 1);
    }

    fn copia(&mut self, cx: &mut Ctx) {
        match self.scelta() {
            Di::Simboli => {
                let Some(c) = self.mappa.get(self.cella) else { return };
                *cx.clip = (*c).into();
            }
            d => *cx.clip = Self::nome(cx.fs, d).0,
        }
        self.said = Some(cx.now_ms);
    }

    /// La mappa dei simboli: i gruppi in cima, sotto le celle; un clic copia.
    fn simboli(&mut self, cx: &mut Ctx, p: &mut Painter, x: i32, mut y: i32, w: i32, view: Rect) -> i32 {
        let th = *cx.th;
        let (mut cx0, h) = (x, 28);
        for (i, g) in GRUPPI.iter().enumerate() {
            let bw = p.text_w(th.fs_small, g.0) + 22;
            if cx0 + bw > x + w && cx0 > x {
                (cx0, y) = (x, y + h + 6);
            }
            let b = Rect::new(cx0, y, bw, h);
            if b.b() > view.y && b.y < view.b() {
                self.hits.button(p, &th, b, g.0, i == self.gruppo, GRUPPO + i as u16);
            }
            cx0 += bw + 6;
        }
        y += h + 14;
        // Solo i segni che qualche carattere disegna davvero.
        if self.mappa.is_empty() {
            let Some(fonts) = p.fonts.as_deref_mut() else { return y };
            self.mappa = GRUPPI[self.gruppo].1.iter().flat_map(|&(a, b)| a..=b).filter_map(char::from_u32).filter(|&c| fonts.glyph(Face::Ui, c, 24, Weight::Regular).is_some_and(|g| !g.strati.is_empty() || !g.mask.a.is_empty()) && fonts.disegnato(c)).collect();
        }
        let lato = 44;
        self.colonne = (w / lato).max(1) as usize;
        self.cella = self.cella.min(self.mappa.len().saturating_sub(1));
        let x0 = x + (w - self.colonne as i32 * lato) / 2;
        for (i, &c) in self.mappa.iter().enumerate() {
            let b = Rect::new(x0 + (i % self.colonne) as i32 * lato, y + (i / self.colonne) as i32 * lato, lato, lato);
            if b.b() <= view.y || b.y >= view.b() {
                continue;
            }
            if i == self.cella {
                p.rrect(b.inset(2), th.radius.min(8), th.hover);
            }
            p.center_ex(b, 24, c.encode_utf8(&mut [0; 4]), th.text, Face::Ui, Weight::Regular);
            self.hits.area(b, CELLA + i as u16);
        }
        y + self.mappa.len().div_ceil(self.colonne) as i32 * lato + 8
    }
}

fn installato(fs: &Fs, f: Id) -> bool {
    fs.get(f).is_some_and(|n| fs.lookup(fs.docs, riserva::CARTELLA) == Some(n.parent))
}

/// L'elenco: simboli, i sette, le riserve, gli installati e il file aperto.
fn voci(fs: Option<&Fs>, aperto: Option<Id>) -> Vec<Di> {
    let mut v = vec![Di::Simboli];
    v.extend((0..FAMS.len()).map(Di::Sistema));
    v.extend((0..ALTRI.len()).map(Di::Altro));
    if let Some(fs) = fs {
        let dir = fs.lookup(fs.docs, riserva::CARTELLA);
        v.extend(dir.map(|d| fs.children(d)).unwrap_or_default().into_iter().filter(|&f| !fs.testo(f).is_empty()).map(Di::File));
        v.extend(aperto.filter(|&f| fs.get(f).is_some() && !v.contains(&Di::File(f))).map(Di::File));
    }
    v
}

impl Default for FontsView {
    fn default() -> Self {
        Self::new()
    }
}

/// Il testo a capo entro `w` (punti) nel carattere `face`, una stringa per riga.
fn wrap(p: &mut Painter, w: i32, px: i32, s: &str, face: Face) -> Vec<String> {
    let ch: Vec<char> = s.chars().collect();
    let st = p.stops(px, s, face, Weight::Regular);
    let mut out = Vec::new();
    let mut a = 0;
    while a < ch.len() {
        let (mut b, mut sp) = (a, None);
        while b < ch.len() && st[b + 1] - st[a] <= w {
            if ch[b] == ' ' {
                sp = Some(b);
            }
            b += 1;
        }
        let cut = if b >= ch.len() { b } else { sp.map_or(b.max(a + 1), |i| i + 1) };
        out.push(String::from(ch[a..cut].iter().collect::<String>().trim_end()));
        a = cut;
    }
    out
}

/// Righe a capo di `s` dentro una scheda: la disegna se `draw`, e ritorna dove finisce.
#[allow(clippy::too_many_arguments)]
fn lines(p: &mut Painter, x: i32, y: i32, w: i32, px: i32, s: &str, c: Color, face: Face, draw: bool) -> i32 {
    let lh = px * 5 / 4 + 3;
    let rows = wrap(p, w, px, s, face);
    if draw {
        for (i, l) in rows.iter().enumerate() {
            p.text_raw(x, y + i as i32 * lh, px, l, c, face, Weight::Regular);
        }
    }
    y + rows.len() as i32 * lh
}

impl App for FontsView {
    fn kind(&self) -> AppKind {
        AppKind::Fonts
    }
    fn title(&self, _fs: &Fs) -> String {
        tr("Caratteri").into()
    }
    fn size(&self) -> (i32, i32) {
        (760, 580)
    }
    fn min_size(&self) -> (i32, i32) {
        (240, 240)
    }
    fn typing(&self) -> bool {
        true
    }
    fn draw(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, _focus: bool) {
        let th = *cx.th;
        self.hits.clear();
        self.view = r.h;
        self.wide = crate::stile::lato_a_fianco(r.w);
        self.sopra &= !self.wide;
        self.list = Rect::default();
        self.barra.togli();
        let ora = self.scelta();
        self.voci = voci(Some(cx.fs), self.aperto);
        self.sel = self.voci.iter().position(|&d| d == ora).unwrap_or(self.sel.min(self.voci.len() - 1));
        let (l, det) = r.split_left(ui::larghi(p, r.w, [self.wide && !self.chiusa, false])[0]);
        if !l.is_empty() {
            let l = self.barra.isola(p, l, &th);
            self.elenco(cx, p, l);
        }
        let top = det.y + if self.wide { 0 } else { BAR_H };
        let view = Rect::new(det.x, top, det.w, det.b() - top);
        self.scroll = self.scroll.clamp(0, (self.total - view.h).max(0));
        let m = if det.w >= 340 { 24 } else { 12 };
        let d = self.scelta();
        let colw = (det.w - 2 * m).min(560);
        let x = det.x + (det.w - colw) / 2;
        let old = p.clip_to(view);
        let mut y = top + 14 - self.scroll;
        let (nome, ruolo) = Self::nome(cx.fs, d);
        // Il disegno di un file o di una riserva si apre una volta sola.
        if !matches!(d, Di::Sistema(_) | Di::Simboli) && self.disegno.as_ref().is_none_or(|g| g.0 != d) {
            let f = match d {
                Di::Altro(i) => riserva::di_sistema(i),
                Di::File(f) => riserva::apri(cx.fs.testo(f)),
                _ => None,
            };
            self.disegno = Some((d, f.map(Rc::new)));
        }
        let (face, titolo) = match d {
            Di::Sistema(i) => (FAMS[i].face, FAMS[i].face),
            Di::Simboli => (Face::Ui, Face::Ui),
            _ => (Face::Altro, if matches!(d, Di::File(_)) { Face::Altro } else { Face::Ui }),
        };
        let rotto = face == Face::Altro && self.disegno.as_ref().is_none_or(|g| g.1.is_none());
        if let Some(fo) = p.fonts.as_deref_mut() {
            fo.mostra = self.disegno.as_ref().and_then(|g| g.1.clone());
        }
        // Nome nel suo carattere, sotto a che serve e quali pesi ha.
        if self.wide {
            p.fit_raw(x, y, 28, &nome, th.text, colw, if rotto { Face::Ui } else { titolo }, Weight::Regular);
            y += 38;
        }
        let sotto = match d {
            Di::Sistema(i) => format!("{ruolo} · {}", tr(if FAMS[i].face == Face::Ui { "Regular e Semigrassetto" } else { "Regular" })),
            _ => ruolo,
        };
        p.text_fit(x, y, th.fs_small, &sotto, th.text2, colw, Weight::Regular);
        y += th.fs_small + 24;
        let pad = 14;
        if d == Di::Simboli {
            y = self.simboli(cx, p, x, y - 8, colw, view);
        } else if rotto {
            y = lines(p, x, y, colw, th.fs, tr("Questo file non è un carattere che si possa leggere."), th.text, Face::Ui, true) + 12;
        }
        if let Di::File(f) = d {
            let inst = installato(cx.fs, f);
            if inst || !rotto {
                let l = if inst { "Rimuovi" } else { "Installa" };
                let b = Rect::new(x, y - 10, p.text_w(th.fs_small, l) + 32, 30);
                self.hits.button(p, &th, b, l, !inst, if inst { REMOVE } else { INSTALL });
                y = b.b() + 16;
            }
        }
        if self.errore {
            y = lines(p, x, y, colw, th.fs_small, tr("Resta solo finché il computer è acceso: il disco non l'ha salvato."), th.text2, Face::Ui, true) + 12;
        }
        if d != Di::Simboli && !rotto {
        let iw = colw - 2 * pad;
        // Prova: quel che si scrive, alla misura scelta; se nulla, una frase d'esempio.
        let tw = ui::occhiello(p, x + 4, y, colw, "Prova", &th) + 12;
        let (bw, by) = (34, y - 6);
        let (minus, plus) = (Rect::new(x + colw - 2 * bw - 6, by, bw, 26), Rect::new(x + colw - bw, by, bw, 26));
        p.text_raw(minus.x - 52, y, th.fs_small, &format!("{} px", SIZES[self.size]), th.text3, Face::Ui, Weight::Regular);
        for (b, l, id) in [(minus, "A−", SMALLER), (plus, "A+", BIGGER)] {
            if b.b() > view.y && b.y < view.b() {
                self.hits.button(p, &th, b, l, false, id);
            }
        }
        if self.test.is_empty() {
            let hint = tr("scrivi per cambiare il testo");
            p.text_fit(x + 4 + tw, y, th.fs_small, hint, th.text3, (minus.x - 60 - x - 4 - tw).max(0), Weight::Regular);
        }
        y += 28;
        let saggio = if let Di::Altro(i) = d { Some(&SAGGI[i]) } else { None };
        let frase = saggio.map_or_else(|| say("Quel fez sghembo copre davanti.", "The quick brown fox jumps over the lazy dog."), |s| s.0);
        let txt = if self.test.is_empty() { frase } else { self.test.as_str() };
        let h = (lines(p, 0, 0, iw, SIZES[self.size], txt, 0, face, false) + 2 * pad - 3).max(60);
        let card = Rect::new(x, y, colw, h);
        ui::group(p, card, &th);
        lines(p, card.x + pad, card.y + pad - 3, iw, SIZES[self.size], txt, th.text, face, true);
        y = card.b() + 18;
        // Alfabeto e cifre.
        y = gruppo::titolo(p, x, y, colw, "Alfabeto", &th);
        let px = if colw < 300 { 16 } else { 22 };
        let abc = saggio.map_or(["ABCDEFGHIJKLMNOPQRSTUVWXYZ", "abcdefghijklmnopqrstuvwxyz", "0123456789 .,;:!?&@€%()"], |s| s.1);
        let hh = abc.iter().fold(0, |y, s| lines(p, 0, y, iw, px, s, 0, face, false));
        let card = Rect::new(x, y, colw, hh + 2 * pad - 3);
        ui::group(p, card, &th);
        let mut ly = card.y + pad - 3;
        for s in abc {
            ly = lines(p, card.x + pad, ly, iw, px, s, th.text, face, true);
        }
        y = card.b() + 18;
        // Misure.
        y = gruppo::titolo(p, x, y, colw, "Misure", &th);
        let sample = frase;
        let sizes: &[i32] = if colw < 300 { &[12, 18, 28] } else { &[12, 18, 24, 36] };
        let lw = 34;
        let hh = sizes.iter().fold(0, |y, &s| lines(p, 0, y, iw - lw, s, sample, 0, face, false) + 8);
        let card = Rect::new(x, y, colw, hh + 2 * pad - 8);
        ui::group(p, card, &th);
        let mut ly = card.y + pad;
        for &s in sizes {
            p.text_raw(card.x + pad, ly + (s * 5 / 4 - th.fs_small) / 2, th.fs_small, &format!("{s}"), th.text3, Face::Ui, Weight::Regular);
            ly = lines(p, card.x + pad + lw, ly, iw - lw, s, sample, th.text, face, true) + 8;
        }
        y = card.b() + 18;
        // Che contiene.
        let found: Vec<&str> = SCRIPTS.iter().filter(|s| p.fonts.as_ref().is_some_and(|fo| fo.covers(face, s.1))).map(|s| tr(s.0)).collect();
        let (uso, licenza): (String, String) = match d {
            Di::Sistema(i) => (tr(FAMS[i].uso).into(), "SIL Open Font License 1.1".into()),
            Di::Altro(i) => (tr(ALTRI[i].2).into(), ALTRI[i].3.into()),
            Di::File(f) => {
                let dati = web::font::sfnt(cx.fs.testo(f), riserva::MASSIMO);
                (format!("{} · {} KB", cx.fs.node(f).name, cx.fs.testo(f).len().div_ceil(1024)), dati.and_then(|d| riserva::nome(&d, 13)).unwrap_or_else(|| tr("Non indicata nel file").into()))
            }
            Di::Simboli => Default::default(),
        };
        let primo = if matches!(d, Di::File(_)) { "File" } else { "Si usa per" };
        let v = [Riga::dato(primo, uso), Riga::dato("Contiene", found.join(", ")), Riga::dato("Licenza", licenza)];
        y = gruppo::righe(p, cx.icons, (x, y, colw), &v, &th).1 + 4;
        }
        self.total = y + self.scroll - top;
        p.restore(old);
        ui::scrollbar(p, view, self.total, view.h, self.scroll, &th);
        // Finestra stretta: niente elenco, le frecce passano da un carattere all'altro.
        if !self.wide {
            let bar = Rect::new(det.x, det.y, det.w, BAR_H);
            p.fill(bar, th.window);
            p.rrect(Rect::new(bar.x, bar.b() - 1, bar.w, 1), 0, th.sep);
            p.center_ex(Rect::new(bar.x + 48, bar.y, bar.w - 96, BAR_H), th.fs + 3, &nome, th.text, if rotto { Face::Ui } else { titolo }, Weight::Regular);
            for (i, id) in [(0, PREV), (1, NEXT)] {
                let b = Rect::new(if i == 0 { bar.x + 4 } else { bar.r() - 44 }, bar.y, 40, BAR_H);
                let on = if i == 0 { self.sel > 0 } else { self.sel + 1 < self.voci.len() };
                let (cx0, cy, d) = (b.cx(), b.cy(), if i == 0 { -1 } else { 1 });
                let c = if on { th.text } else { th.spento };
                p.line(cx0 - 3 * d, cy - 7, cx0 + 3 * d, cy, 36, c);
                p.line(cx0 + 3 * d, cy, cx0 - 3 * d, cy + 7, 36, c);
                self.hits.area(b, id);
            }
        }
        if self.sopra {
            let (_, l) = ui::sopra(p, r, 0, &th);
            self.barra.sul(l);
            self.elenco(cx, p, l);
        }
        if self.said.is_some_and(|t| cx.now_ms.wrapping_sub(t) < SAID) {
            ui::biglietto(p, r, tr(if d == Di::Simboli { "Copiato" } else { "Nome copiato" }), false, &th);
        }
    }
    fn down(&mut self, cx: &mut Ctx, x: i32, y: i32, _c: u8, _m: Mods) {
        // Aperta sopra: la riga sceglie, fuori si chiude.
        if core::mem::take(&mut self.sopra) {
            return self.pick(self.barra.hit(x, y).map_or(self.sel, usize::from));
        }
        match self.hits.at(x, y).or(self.barra.hit(x, y)) {
            Some(i) if (i as usize) < self.voci.len() => self.pick(i as usize),
            Some(i) if i >= CELLA => {
                self.cella = (i - CELLA) as usize;
                self.copia(cx);
            }
            Some(i) if i >= GRUPPO => {
                (self.gruppo, self.cella, self.scroll) = ((i - GRUPPO) as usize, 0, 0);
                self.mappa.clear();
            }
            Some(i @ (INSTALL | REMOVE)) => self.menu(cx, i),
            Some(PREV) => self.pick(self.sel.saturating_sub(1)),
            Some(NEXT) => self.pick(self.sel + 1),
            Some(SMALLER) => self.menu(cx, SMALLER),
            Some(BIGGER) => self.menu(cx, BIGGER),
            _ => {}
        }
    }
    fn wheel(&mut self, _cx: &mut Ctx, x: i32, y: i32, d: i32) {
        if !self.barra.wheel(x, y, d) {
            self.scroll = (self.scroll - d * 16).clamp(0, (self.total - self.view).max(0));
        }
    }
    fn claims(&self, k: Key, m: Mods) -> bool {
        m.ctrl && !m.sup && !m.alt && matches!(k, Key::Char('c' | '+' | '=' | '-' | '0'))
    }
    fn key(&mut self, cx: &mut Ctx, k: Key, m: Mods) -> bool {
        if m.ctrl || m.sup || m.alt {
            match k {
                Key::Char('c') if m.ctrl => self.menu(cx, COPY),
                Key::Char('+' | '=') if m.ctrl => self.menu(cx, BIGGER),
                Key::Char('-') if m.ctrl => self.menu(cx, SMALLER),
                Key::Char('0') if m.ctrl => self.menu(cx, NORMAL),
                _ => return false,
            }
            return true;
        }
        let (max, page) = ((self.total - self.view).max(0), (self.view - 40).max(40));
        // Nella mappa le frecce scelgono il simbolo e Invio lo copia; Tab cambia gruppo.
        if self.scelta() == Di::Simboli {
            let (n, c) = (self.mappa.len() as i32, self.colonne as i32);
            let passo = match k {
                Key::Left => -1,
                Key::Right => 1,
                Key::Up => -c,
                Key::Down => c,
                Key::Enter => {
                    self.copia(cx);
                    return true;
                }
                Key::Tab => {
                    (self.gruppo, self.cella, self.scroll) = ((self.gruppo + 1) % GRUPPI.len(), 0, 0);
                    self.mappa.clear();
                    return true;
                }
                Key::PgDn if self.wide => {
                    self.pick(1);
                    return true;
                }
                _ => 0,
            };
            if passo != 0 {
                self.cella = (self.cella as i32 + passo).clamp(0, (n - 1).max(0)) as usize;
                let riga = self.cella as i32 / c.max(1) * 44;
                self.scroll = self.scroll.clamp((riga + 180 - self.view).max(0), riga);
                return true;
            }
        }
        match k {
            Key::Char(c) if !c.is_control() => {
                if self.test.chars().count() < MAX_TEST {
                    self.test.push(c);
                    self.scroll = self.scroll.min(max);
                }
            }
            Key::Backspace => {
                self.test.pop();
            }
            Key::Esc if self.sopra => self.sopra = false,
            Key::Esc if !self.test.is_empty() => self.test.clear(),
            Key::Left => self.pick(self.sel.saturating_sub(1)),
            Key::Right => self.pick(self.sel + 1),
            Key::Tab => self.pick((self.sel + 1) % self.voci.len()),
            Key::Up if self.wide => self.pick(self.sel.saturating_sub(1)),
            Key::Down if self.wide => self.pick(self.sel + 1),
            Key::Up => self.scroll = (self.scroll - 40).max(0),
            Key::Down => self.scroll = (self.scroll + 40).min(max),
            Key::PgUp => self.scroll = (self.scroll - page).max(0),
            Key::PgDn => self.scroll = (self.scroll + page).min(max),
            Key::Delete => self.menu(cx, REMOVE),
            Key::Enter => self.menu(cx, INSTALL),
            Key::Home => self.scroll = 0,
            Key::End => self.scroll = max,
            _ => return false,
        }
        true
    }
    fn tick(&mut self, cx: &mut Ctx) -> bool {
        self.said.is_some_and(|t| cx.now_ms.wrapping_sub(t) < SAID + 100)
    }
    fn menus(&self, _fs: &Fs) -> Vec<Menu> {
        vec![(
            "Carattere",
            vec![
                MenuItem::new("Copia il nome", "Ctrl C", COPY).sym(Sym::Copy),
                MenuItem::new("Installa", "Invio", INSTALL).sym(Sym::Download).enabled(matches!(self.scelta(), Di::File(f) if !installato(_fs, f))),
                MenuItem::new("Rimuovi", "Canc", REMOVE).sym(Sym::Trash).enabled(matches!(self.scelta(), Di::File(f) if installato(_fs, f))),
                MenuItem::sep(),
                MenuItem::new("Più grande", "Ctrl +", BIGGER).sym(Sym::Plus).enabled(self.size + 1 < SIZES.len()),
                MenuItem::new("Più piccola", "Ctrl −", SMALLER).sym(Sym::Minus).enabled(self.size > 0),
                MenuItem::new("Misura predefinita", "Ctrl 0", NORMAL).enabled(self.size != NORMAL_SIZE),
                MenuItem::sep(),
                MenuItem::new("Cancella la prova", "Esc", CLEAR).enabled(!self.test.is_empty()),
                MenuItem::new("Barra laterale", "F9", SIDE).on(if self.wide { !self.chiusa } else { self.sopra }),
            ],
        )]
    }
    fn lati(&self) -> [Option<(u16, bool)>; 3] {
        [Some((SIDE, if self.wide { !self.chiusa } else { self.sopra })), None, None]
    }
    fn head(&self) -> Vec<MenuItem> {
        vec![MenuItem::new("Copia il nome", "", COPY).sym(Sym::Copy)]
    }
    fn menu(&mut self, cx: &mut Ctx, id: u16) {
        match id {
            COPY => self.copia(cx),
            INSTALL => self.installa(cx),
            REMOVE => self.rimuovi(cx),
            BIGGER => self.size = (self.size + 1).min(SIZES.len() - 1),
            SMALLER => self.size = self.size.saturating_sub(1),
            NORMAL => self.size = NORMAL_SIZE,
            CLEAR => self.test.clear(),
            SIDE if self.wide => self.chiusa = !self.chiusa,
            SIDE => self.sopra = !self.sopra,
            _ => {}
        }
    }
}

#[cfg(test)]
mod prove {
    use super::*;

    #[test]
    fn installa_e_rimuovi() {
        let mut d = crate::Desk::new(1080, 800, 256);
        d.office_store = Some(|n, _, replace| n == "Caratteri/Prova.ttf" && replace);
        let dati = include_bytes!("../../../fonts/Gelasio/Gelasio-Roman.ttf").to_vec();
        let f = d.fs.add(d.fs.downloads, "Prova.ttf", Kind::Office(dati), 1, 0);
        d.open_file(f);
        d.settle();
        let menu = |d: &mut crate::Desk, id: u16| {
            d.key(if id == REMOVE { Key::Delete } else { Key::Enter }, Mods::NONE);
            d.settle();
        };
        menu(&mut d, INSTALL);
        let dir = d.fs.lookup(d.fs.docs, riserva::CARTELLA).expect("cartella");
        assert!(d.fs.lookup(dir, "Prova.ttf").is_some(), "non installato");
        // Li rilegge il disegno della scrivania.
        d.fonts.carica(&d.fs);
        assert_eq!(d.fonts.riserva.installati.len(), 1);
        menu(&mut d, REMOVE);
        assert!(d.fs.lookup(dir, "Prova.ttf").is_none(), "non rimosso");
        d.fonts.carica(&d.fs);
        assert!(d.fonts.riserva.installati.is_empty());
    }
}
