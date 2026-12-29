//! Controlli comuni, secondo le scelte del configuratore: pulsante primario solo testo in
//! accento (q053), secondario grigio con bordo (q054), campo di ricerca con lente (q058),
//! switch a capsula (q062), slider a pollice tondo (q063), riga selezionata in accento (q068),
//! barra laterale e ispettore a isole (21/12/2026), scrollbar overlay sottile (q071).
use crate::geom::*;
use crate::icons::{draw_sym, Icons, Sym};
use crate::input::{Key, Mods};
use crate::paint::Painter;
use crate::text::{Face, Weight};
use crate::theme::Theme;
use alloc::string::String;

/// Quanto pesa un pulsante (bibbia, «Azioni»): il principale al più uno per foglio; il grave per ciò
/// che non si annulla; il quieto senza filo; lo spento non si può premere adesso.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Peso {
    Normale,
    Principale,
    Grave,
    Quieto,
    Spento,
    /// I tasti di un tastierino: le cifre, più grandi, e le operazioni, incavate.
    Cifra,
    Incavato,
}

pub fn button(p: &mut Painter, r: Rect, label: &str, primary: bool, th: &Theme) {
    tasto(p, r, label, if primary { Peso::Principale } else { Peso::Normale }, false, th);
}

/// Passaggio e pressione li sa il sistema (`Painter::tocco`): l'app dice solo che c'è un pulsante.
/// `fuoco`: scelto coi tasti, l'anello di luce staccato di 2.
pub fn tasto(p: &mut Painter, r: Rect, label: &str, peso: Peso, fuoco: bool, th: &Theme) {
    let t = if peso == Peso::Spento { 0 } else { p.tocco(r) as usize };
    let k = r.h / 2;
    let (fondo, filo, ink) = match peso {
        Peso::Normale | Peso::Cifra => (mix(th.control, th.text, [0, 18, 36][t]), th.sep, th.text),
        Peso::Incavato => (mix(incavo(th), th.text, [0, 18, 36][t]), 0, th.text),
        Peso::Principale => ([th.accent, mix(th.accent, th.window, 36), mix(th.accent, rgb(0), 46)][t], 0, th.on(th.accent)),
        Peso::Grave => (mix(th.control, th.red, [0, 18, 36][t]), th.red, th.red),
        Peso::Quieto => ([0, th.hover, th.sel_soft][t], 0, th.text),
        Peso::Spento => (0, th.sep, th.spento),
    };
    p.rrect(r, k, fondo);
    p.stroke(r, k, 1, filo);
    if fuoco {
        p.stroke(r.inset(-4), k + 4, 2, th.accent);
    }
    p.text_center(r, if peso == Peso::Cifra { th.fs * 5 / 4 } else { th.fs }, label, ink, if peso == Peso::Principale { Weight::Bold } else { Weight::Regular });
}

/// Carta che sta sopra al resto (menu, foglietti, domande): ombra, fondo e filo.
pub fn foglietto(p: &mut Painter, r: Rect, rad: i32, th: &Theme) {
    p.shadow(r, rad, 12, 2, rgba(th.shadow, if th.dark { 150 } else { 110 }));
    p.rrect(r, rad, th.window);
    p.stroke(r, rad, 1, th.sep);
}

/// Un colore scelto dalla persona, spinto verso l'inchiostro quanto basta per leggerlo sulla carta di quest'ora.
pub fn leggibile(c: Color, th: &Theme) -> Color {
    let lontano = |c: Color| crate::geom::luma(c).abs_diff(crate::geom::luma(th.window)) >= 70;
    (0..8).map(|k| mix(c, th.text, k * 32)).find(|&c| lontano(c)).unwrap_or(th.text)
}

/// Uno sbaglio nel testo: un'onda lunga `w` col centro a `y`, alta 3 punti.
pub fn onda(p: &mut Painter, x: i32, y: i32, w: i32, c: Color) {
    // In sedicesimi: mezzo passo 2 punti, su e giù di 1.
    let passi = (w / 2).max(2);
    for k in 0..passi {
        let (a, b) = if k % 2 == 0 { (16, -16) } else { (-16, 16) };
        p.seg((x + k * 2) * 16, y * 16 + a, (x + k * 2 + 2) * 16, y * 16 + b, 19, c);
    }
}

/// A che punto è un lavoro, o quanto è pieno: `mille` di 1000 nel colore `c`.
pub fn avanza(p: &mut Painter, r: Rect, mille: i32, c: Color, th: &Theme) {
    p.rrect(r, r.h / 2, th.sep);
    p.rrect(Rect::new(r.x, r.y, (r.w * mille.clamp(0, 1000) / 1000).max(r.h), r.h), r.h / 2, c);
}

/// Il velo sul foglio mentre c'è una domanda.
pub fn velo(th: &Theme) -> Color {
    rgba(0, if th.dark { 120 } else { 70 })
}

/// La tendina: un campo col segno ⌄ (bibbia, tavola 14).
pub fn tendina(p: &mut Painter, ic: &mut Icons, r: Rect, valore: &str, fuoco: bool, th: &Theme) {
    let t = p.tocco(r) as usize;
    p.rrect(r, r.h / 2, mix(th.control, th.text, [0, 18, 36][t]));
    p.stroke(r, r.h / 2, if fuoco { 2 } else { 1 }, if fuoco { th.accent } else { th.sep });
    let pad = (r.h / 3).max(6);
    p.fit_raw(r.x + pad, r.y + (r.h - th.fs * 5 / 4) / 2, th.fs, valore, th.text, r.w - pad - 32, Face::Ui, Weight::Regular);
    draw_sym(p, ic, Sym::ChevronDown, Rect::new(r.r() - 26, r.cy() - 8, 16, 16), th.text2);
}

pub fn icon_button(p: &mut Painter, ic: &mut Icons, r: Rect, s: Sym, active: bool, th: &Theme) {
    let t = p.tocco(r);
    if active || t > 0 {
        p.rrect(r, r.h / 2, if active || t > 1 { th.sel_soft } else { th.hover });
    }
    let k = r.h * 55 / 100;
    draw_sym(p, ic, s, r.centered(k, k), if active { th.text } else { th.text2 });
}

/// Controllo segmentato a icone. Ritorna i rettangoli dei segmenti tramite `seg_rect`.
pub fn segmented(p: &mut Painter, ic: &mut Icons, r: Rect, items: &[Sym], sel: usize, th: &Theme) {
    // Piatto (Ivan 21/12/2026): capsula di carta col filo, la scelta è una capsula di luce piena.
    p.rrect(r, r.h / 2, th.control);
    p.stroke(r, r.h / 2, 1, th.sep);
    for (i, s) in items.iter().enumerate() {
        let sr = seg_rect(r, items.len(), i);
        let (k, q, t) = (r.h * 50 / 100, sr.inset(2), p.tocco(sr));
        let c = segmento(p, q, i == sel, t > 0, th);
        draw_sym(p, ic, *s, sr.centered(k, k), c);
    }
}

/// Fondo di un segmento: capsula di luce se scelto (un velo nel foglio dietro), velo al passaggio.
/// Ritorna l'inchiostro.
fn segmento(p: &mut Painter, q: Rect, si: bool, caldo: bool, th: &Theme) -> Color {
    let (fondo, ink) = match (si, p.dietro) {
        (true, false) => (th.accent, th.on(th.accent)),
        (true, true) => (fade(th.accent, 28), th.accent),
        _ if caldo => (th.hover, th.text),
        _ => return th.text,
    };
    p.rrect(q, q.h / 2, fondo);
    ink
}

pub fn seg_rect(r: Rect, n: usize, i: usize) -> Rect {
    let w = r.w / n.max(1) as i32;
    Rect::new(r.x + w * i as i32, r.y, w, r.h)
}

/// Il selettore a parole: capsula di carta col filo, la scelta è una capsula di luce. Ogni parola ha il
/// posto che le serve e il resto si divide in parti uguali. Torna le zone.
pub fn segmenti(p: &mut Painter, r: Rect, parole: &[&str], sel: usize, m: (i32, i32), th: &Theme) -> alloc::vec::Vec<Rect> {
    let n = parole.len().max(1) as i32;
    let l: alloc::vec::Vec<i32> = parole.iter().map(|t| p.text_w(th.fs, t)).collect();
    let aria = r.w - l.iter().sum::<i32>();
    let (mut x, mut v) = (r.x, alloc::vec::Vec::with_capacity(l.len()));
    for (i, w) in l.into_iter().enumerate() {
        let b = if i as i32 == n - 1 { r.r() } else { x + w + aria / n };
        v.push(Rect::new(x, r.y, b - x, r.h));
        x = b;
    }
    segmenti_in(p, &v, parole, sel, th.fs, m, th);
    v
}

/// Il selettore a parole su zone già decise, una accanto all'altra.
pub fn segmenti_in(p: &mut Painter, zone: &[Rect], parole: &[&str], sel: usize, fs: i32, m: (i32, i32), th: &Theme) {
    let Some(r) = zone.iter().copied().reduce(|a, b| a.union(&b)) else { return };
    p.rrect(r, r.h / 2, th.control);
    p.stroke(r, r.h / 2, 1, th.sep);
    for (i, (z, t)) in zone.iter().zip(parole).enumerate() {
        let q = z.inset(2);
        let caldo = p.tocco(*z) > 0 || q.contains(m.0, m.1);
        let c = segmento(p, q, i == sel, caldo, th);
        p.text_center(q, fs, t, c, Weight::Regular);
    }
}

/// Lo stesso coi soli segni, a parti uguali: le pagine di una barra laterale. Il nome lo dice il cartellino.
pub fn segmenti_segni(p: &mut Painter, mut ic: Option<&mut Icons>, r: Rect, voci: &[(Sym, &str)], sel: usize, th: &Theme) -> alloc::vec::Vec<Rect> {
    p.rrect(r, r.h / 2, th.control);
    p.stroke(r, r.h / 2, 1, th.sep);
    let n = voci.len().max(1) as i32;
    let zona = |i: i32| Rect::new(r.x + r.w * i / n, r.y, r.w * (i + 1) / n - r.w * i / n, r.h);
    for (i, &(s, nome)) in voci.iter().enumerate() {
        let z = zona(i as i32);
        let caldo = p.tocco(z) > 0;
        // Velata: piena è la riga scelta lì sotto.
        let c = match i == sel {
            true => {
                p.rrect(z.inset(2), r.h / 2 - 2, fade(th.accent, 40));
                th.accent
            }
            false => segmento(p, z.inset(2), false, caldo, th),
        };
        if let Some(ic) = ic.as_deref_mut() {
            draw_sym(p, ic, s, z.centered(16, 16), c);
        }
        p.nome(z, crate::lang::tr(nome));
    }
    (0..n).map(zona).collect()
}

/// Il colore dell'incavo: caselle, cartelle di app, fondi in cui sta qualcosa.
pub fn incavo(th: &Theme) -> Color {
    mix(th.toolbar, th.text, 9)
}

/// Un comando tondo a solo segno: `st` è uno dei `haiku_testo::draw::TONDO…`, `caldo` sotto il puntatore.
pub fn tondo(p: &mut Painter, ic: Option<&mut Icons>, r: Rect, s: Sym, st: u8, caldo: bool, th: &Theme) {
    use haiku_testo::draw::{TONDO, TONDO_ACCESO, TONDO_PIENO, TONDO_SPENTO};
    let (fondo, ink) = match st {
        TONDO_ACCESO => (Some(fade(th.accent, 40)), th.accent),
        TONDO_PIENO => (Some(if caldo { mix(th.accent, th.text, 40) } else { th.accent }), th.on(th.accent)),
        TONDO_SPENTO => (None, th.text3),
        TONDO => (Some(incavo(th)), th.text),
        _ => (None, th.text),
    };
    if let Some(c) = fondo {
        p.circle(r.cx(), r.cy(), r.w / 2, c);
    }
    if caldo && st != TONDO_PIENO {
        p.circle(r.cx(), r.cy(), r.w / 2, th.hover);
    }
    if let Some(ic) = ic {
        crate::icons::draw_sym(p, ic, s, r.centered(r.w / 2, r.w / 2), ink);
    }
}

/// Una parte del codice: nel margine `r` (largo 0 = niente) il segno che la piega, al passaggio, che resta se è
/// piegata; allora la capsula `q` dice quante righe (`n`) nasconde. Col dito il segno c'è sempre.
pub fn parte(p: &mut Painter, ic: Option<&mut Icons>, r: Rect, q: Rect, n: i32, th: &Theme) {
    let caldo = r.w > 0 && p.tocco(r) > 0;
    let margine = n == haiku_testo::draw::MARGINE as i32;
    if let Some(ic) = ic.filter(|_| r.w > 0 && !margine && (caldo || n > 0 || th.row_h >= 44)) {
        crate::icons::draw_sym(p, ic, if n > 0 { Sym::Chevron } else { Sym::ChevronDown }, Rect::new(r.r() - 10, r.cy() - 5, 10, 10), if caldo { th.text } else { th.text2 });
    }
    if q.w > 0 {
        let t = p.tocco(q);
        p.rrect(q, q.h / 2, if t > 0 { th.sel_soft } else { incavo(th) });
        p.text_center(q, th.fs_small, &crate::lang::say("% righe", "% lines").replace('%', &alloc::format!("{n}")), th.text2, Weight::Regular);
    }
}

/// Un risultato di Cerca: `t` con le lettere trovate (`q`, già minuscole) in grassetto, al più largo `w`.
pub fn trovato(p: &mut Painter, x: i32, y: i32, fs: i32, t: &str, q: &str, c: Color, w: i32) {
    let t = crate::lang::tr(t);
    let v: alloc::vec::Vec<(usize, char)> = t.char_indices().collect();
    let n = q.chars().count();
    let i = (0..(v.len() + 1).saturating_sub(n)).find(|&i| n > 0 && v[i..i + n].iter().zip(q.chars()).all(|(a, b)| a.1.to_lowercase().next() == Some(b)));
    let Some(i) = i else {
        p.text_fit(x, y, fs, t, c, w, Weight::Regular);
        return;
    };
    let (a, b) = (v[i].0, v.get(i + n).map_or(t.len(), |e| e.0));
    let mut da = x;
    for (pezzo, peso) in [(&t[..a], Weight::Regular), (&t[a..b], Weight::Bold), (&t[b..], Weight::Regular)] {
        if !pezzo.is_empty() && da < x + w {
            da += p.fit_ex(da, y, fs, pezzo, c, x + w - da, crate::text::Face::Ui, peso);
        }
    }
}

/// Righe di testo a capo, ognuna non più larga di `w`.
pub fn a_capo(p: &mut Painter, size: i32, s: &str, w: i32) -> alloc::vec::Vec<String> {
    let mut out = alloc::vec::Vec::new();
    let mut cur = String::new();
    for word in s.split_whitespace() {
        let t = if cur.is_empty() { String::from(word) } else { alloc::format!("{cur} {word}") };
        if !cur.is_empty() && p.text_w(size, &t) > w {
            out.push(core::mem::take(&mut cur));
            cur = String::from(word);
        } else {
            cur = t;
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// Casella di Cerca, una sola in tutto il sistema (titolo, Indice, filtri delle app): capsula incavata,
/// lente al centro della curva, testo (o `hint`), `stato` in fondo («2 di 7») e, appena c'è del testo,
/// la × di Cancella: ne ritorna il posto. `mouse` serve al velo sotto la ×.
#[allow(clippy::too_many_arguments)]
pub fn search_field(p: &mut Painter, ic: &mut Icons, r: Rect, q: &TextField, focus: bool, hint: &str, stato: &str, mouse: (i32, i32), th: &Theme) -> Option<Rect> {
    let (k, c) = ((r.h - 6) * 6 / 10, r.h / 2);
    // Scrivendo diventa come ogni campo: carta viva col filo di luce.
    p.rrect(r, c, if focus { th.field } else { incavo(th) });
    if focus {
        p.stroke(r, c, 2, th.accent);
    }
    draw_sym(p, ic, Sym::Search, Rect::new(r.x + c - k / 2, r.y + (r.h - k) / 2, k, k), th.text2);
    // Un tondo di 20 concentrico alla fine della capsula.
    let canc = (!q.text.is_empty()).then(|| Rect::new(r.r() - c - 10, r.cy() - 10, 20, 20));
    if let Some(x) = canc {
        let su = x.contains(mouse.0, mouse.1);
        if su {
            p.circle(x.cx(), x.cy(), 10, th.hover);
        }
        draw_sym(p, ic, Sym::Close, x.inset(5), if su { th.text } else { th.text3 });
    }
    let tx = r.x + r.h;
    let fine = canc.map_or(r.r() - c, |x| x.x - 4);
    // Lo stato solo se lascia al testo almeno metà della casella.
    let sw = if stato.is_empty() { 0 } else { p.text_w(th.fs_small, stato) + 10 };
    let sw = if sw * 2 > fine - tx { 0 } else { sw };
    if sw > 0 {
        p.text(fine - sw + 10, r.y + (r.h - th.fs_small * 5 / 4) / 2, th.fs_small, stato, th.text3);
    }
    let testo = (tx, fine - sw - tx);
    q.scrivi(p, r, testo, hint, false, focus, th);
    let old = p.clip_to(Rect::new(testo.0 - 1, r.y, testo.1 + 3, r.h));
    for (g, ..) in &q.vista.borrow().gettoni {
        draw_sym(p, ic, Sym::Close, Rect::new(g.r() - 17, g.cy() - 4, 9, 9), th.text2);
    }
    p.restore(old);
    q.vista.borrow_mut().canc = canc.unwrap_or_default();
    canc
}

pub fn toggle(p: &mut Painter, r: Rect, on: bool, th: &Theme) {
    toggle_moto(p, r, on, 1024, th)
}

/// L'interruttore mentre scatta: `t` 0..=1024 porta il pomo dall'altra parte al posto suo.
pub fn toggle_moto(p: &mut Painter, r: Rect, on: bool, t: i32, th: &Theme) {
    let r = Rect::new(r.r() - 34, r.y + (r.h - 20) / 2, 34, 20);
    let caldo = i32::from(p.tocco(r) > 0);
    // Piatto, senza ombre: spento carta col filo e pomo grigio, acceso luce piena e pomo bianco.
    p.rrect(r, 10, if on { th.accent } else { th.control });
    if !on {
        p.stroke(r, 10, 1, th.sep);
    }
    let (da, a) = if on { (r.x + 4, r.r() - 16) } else { (r.r() - 16, r.x + 4) };
    let kx = da + (a - da) * t / 1024;
    p.circle(kx + 6, r.y + 10, 6 + caldo, if on { th.on(th.accent) } else { th.text3 });
}

/// Il cursore del sistema: `v` 0..=1000.
pub fn slider(p: &mut Painter, r: Rect, v: i32, th: &Theme) {
    slider_foc(p, r, v, false, th);
}

/// Il cursore, con l'anello del fuoco attorno al pomo se è scelto coi tasti.
pub fn slider_foc(p: &mut Painter, r: Rect, v: i32, fuoco: bool, th: &Theme) {
    let cy = r.cy();
    let tr = Rect::new(r.x, cy - 2, r.w, 4);
    // Piatto: traccia incavata col filo, parte piena di luce, pomo di luce con l'anello di carta.
    p.rrect(tr, 2, th.field);
    p.stroke(tr, 2, 1, th.sep);
    let x = r.x + r.w * v.clamp(0, 1000) / 1000;
    p.rrect(Rect::new(r.x, cy - 2, x - r.x, 4), 2, th.accent);
    if fuoco {
        p.circle(x, cy, 13, th.accent);
    }
    p.circle(x, cy, 11, th.window);
    p.circle(x, cy, 8, th.accent);
}

/// Un cursore coi suoi pezzi: il segno a sinistra, largo `segno` (0 = senza), la traccia, e 44 punti
/// a destra per il valore in numeri. Torna segno e traccia.
pub fn slider_zone(r: Rect, segno: i32) -> (Rect, Rect) {
    let x = r.x + segno + 8;
    (Rect::new(r.x, r.cy() - 14, segno, 28), Rect::new(x, r.y, r.r() - 48 - x, r.h))
}

/// Il cursore con le sue parole (bibbia, «Controlli»): il segno (un clic: muto, o la luce al minimo),
/// la traccia e il valore `n` in numeri a destra. Torna la traccia.
#[allow(clippy::too_many_arguments)]
pub fn slider_num(p: &mut Painter, ic: &mut Icons, r: Rect, v: i32, segno: Option<(Sym, bool)>, n: &str, fuoco: bool, th: &Theme) -> Rect {
    let (s, t) = slider_zone(r, if segno.is_some() { 28 } else { 0 });
    if let Some((sy, caldo)) = segno {
        if caldo {
            p.circle(s.cx(), s.cy(), 14, th.hover);
        }
        draw_sym(p, ic, sy, s.centered(18, 18), th.text);
    }
    slider_foc(p, t, v, fuoco, th);
    let w = p.text_w(th.fs_small, n);
    p.text(r.r() - w, r.y + (r.h - th.fs_small * 5 / 4) / 2, th.fs_small, n, th.text2);
    t
}

/// Il segno del volume: muto, basso, alto.
pub fn segno_volume(v: i32) -> Sym {
    match v {
        ..=0 => Sym::Mute,
        1..=499 => Sym::VolumeLow,
        _ => Sym::Volume,
    }
}

pub fn slider_value(r: Rect, x: i32) -> i32 {
    ((x - r.x) * 1000 / r.w.max(1)).clamp(0, 1000)
}

// ------------------------------------------------------------ barra laterale e ispettore

/// Barra laterale (a sinistra, per spostarsi) e ispettore (a destra, su ciò che è scelto, sempre con
/// la ×): isole di carta staccate `ISOLA` punti dai bordi del foglio, con gli angoli concentrici ai
/// suoi (21/12/2026). Larghezze delle colonne: l'isola sta `ISOLA` punti dentro da ogni lato.
pub use crate::stile::{ISOLA, ISPETTORE, LATO, SOTTO_MIN, INTERO};

/// Disegna l'isola nella colonna `col` e la restituisce.
pub fn isola(p: &mut Painter, col: Rect, th: &Theme) -> Rect {
    let r = col.inset(ISOLA);
    p.rrect(r, th.radius, th.sidebar | 0xFF00_0000);
    r
}

/// Larghezza di barra laterale e ispettore a fianco in un foglio largo `w` (`su` = quali si vedono).
pub fn larghi(p: &Painter, w: i32, su: [bool; 2]) -> [i32; 2] {
    haiku_testo::posti::larghezze(w, [LATO, ISPETTORE], [p.posti[0], p.posti[1]], su)
}

/// L'isola di un posto a fianco (`k` 0 barra laterale, 1 ispettore): il suo bordo si trascina.
pub fn posto(p: &mut Painter, k: u8, col: Rect, th: &Theme) -> Rect {
    bordo(p, k, col, th);
    isola(p, col, th)
}

/// Un posto (0 barra laterale, 1 ispettore) aperto sopra il contenuto, dove a fianco non ci sta: velo,
/// ombra e isola, dal suo lato. Torna la colonna e l'isola.
pub fn sopra(p: &mut Painter, r: Rect, k: usize, th: &Theme) -> (Rect, Rect) {
    p.fill(r, rgba(0, 40));
    let w = [LATO, ISPETTORE][k].min(r.w * 4 / 5);
    let col = Rect::new(if k == 0 { r.x } else { r.r() - w }, r.y, w, r.h);
    p.shadow(col.inset(ISOLA), th.radius, 12, 3, th.shadow);
    (col, isola(p, col, th))
}

/// Altezza del posto sotto in un'area alta `h`: di partenza un terzo, poi quella voluta dalla persona,
/// anche tutta (due clic sulla sua testa).
pub fn alto(p: &Painter, h: i32) -> i32 {
    alto_di(p.posti[2], h)
}

pub fn alto_di(voluto: i32, h: i32) -> i32 {
    let v = match voluto {
        0 => (h / 3).min(260),
        INTERO => h,
        v => v.min(h - SOTTO_MIN),
    };
    v.max(SOTTO_MIN).min(h)
}

/// Il posto sotto (tempo, risultato, console) nella zona `col`: un'isola come le altre, nella prima riga
/// il nome e la ×. Torna dove si disegna, sotto la prima riga, e la ×.
pub fn sotto(p: &mut Painter, ic: &mut Icons, col: Rect, nome: &str, th: &Theme) -> (Rect, Rect) {
    let r = isola(p, col, th);
    let (testa, dentro) = r.split_top(36);
    if p.strato != 0 {
        p.bordi.push((p.strato, 3, p.dev(testa), col.h));
    }
    bordo(p, 2, col, th);
    occhiello(p, r.x + 14, r.y + 21 - th.fs_small * 5 / 8, r.w - 60, nome, th);
    (Rect { h: dentro.h - ISOLA, ..dentro }, chiudi(p, ic, r, th))
}

/// Il bordo del posto `k` nella colonna `col`, nel vuoto accanto all'isola: lo tira il sistema
/// (`Drag::Bordo`), l'app riceve solo la larghezza nuova. Sotto il puntatore mostra una maniglia.
pub fn bordo(p: &mut Painter, k: u8, col: Rect, th: &Theme) {
    let aria = if th.row_h >= 44 { 8 } else { 2 };
    // Il vuoto di 6 accanto all'isola, e la maniglia nel suo mezzo.
    let (vuoto, m) = if k == 2 {
        (Rect::new(col.x, col.y, col.w, ISOLA), Rect::new(col.cx() - 18, col.y + 1, 36, ISOLA - 2))
    } else {
        let x = if k == 0 { col.r() - ISOLA } else { col.x };
        (Rect::new(x, col.y, ISOLA, col.h), Rect::new(x + 1, col.cy() - 18, ISOLA - 2, 36))
    };
    let zona = if k == 2 { vuoto.inset_xy(0, -aria) } else { vuoto.inset_xy(-aria, 0) };
    let (sopra, tira) = (p.tocco(zona) > 0, p.tira == Some(k));
    if p.strato != 0 {
        p.bordi.push((p.strato, k, p.dev(zona), if k == 2 { col.h } else { col.w }));
    }
    if sopra || tira {
        p.rrect(m, 2, if tira { th.accent } else { th.text3 });
    }
}

/// Titolo di un gruppo: occhiello maiuscolo del colore della luce (manuale §3).
pub fn occhiello(p: &mut Painter, x: i32, y: i32, w: i32, s: &str, th: &Theme) -> i32 {
    p.text_fit(x, y, th.fs_small, &crate::lang::tr(s).to_uppercase(), th.accent, w, Weight::Bold)
}

/// Stato del titolo di una sezione: è piegata, si piega, ha il «+» in fondo (largo `PIU_W`).
pub const PIEGATA: u8 = 1;
pub const PIEGA: u8 = 8;
pub const PIU: u8 = 16;
const PIU_W: i32 = 28;

/// Il titolo di una sezione della barra laterale. A riposo dice il nome; la freccia e quante righe ha compaiono
/// al passaggio, o quando è piegata (col dito la freccia resta sempre).
pub fn sezione(p: &mut Painter, mut ic: Option<&mut Icons>, r: Rect, nome: &str, quante: &str, st: u8, th: &Theme) {
    let (piega, chiusa) = (st & PIEGA != 0, st & PIEGATA != 0);
    let su = piega && p.tocco(r) > 0;
    let mut dx = r.r() - 6;
    let mut segno = |p: &mut Painter, s: Sym, q: Rect, c: Color| {
        if let Some(ic) = ic.as_deref_mut() {
            draw_sym(p, ic, s, q, c);
        }
    };
    if st & PIU != 0 {
        let b = Rect::new(r.r() - PIU_W, r.y, PIU_W, r.h);
        let c = if p.tocco(b) > 0 { th.text } else { th.text2 };
        segno(p, Sym::Plus, b.centered(12, 12), c);
        p.nome(b, crate::lang::tr("Aggiungi"));
        dx = b.x;
    }
    if piega && (chiusa || su || th.row_h >= 44) {
        segno(p, if chiusa { Sym::Chevron } else { Sym::ChevronDown }, Rect::new(dx - 12, r.cy() - 5, 10, 10), th.text2);
        dx -= 18;
        if chiusa || su {
            dx -= p.text_w(th.fs_small, quante);
            p.text(dx, r.cy() - th.fs_small * 5 / 8, th.fs_small, quante, th.text3);
            dx -= 6;
        }
    }
    occhiello(p, r.x + 8, r.cy() - th.fs_small * 5 / 8, dx - r.x - 8, nome, th);
}

/// Fondo di una riga: pillola d'accento se scelta, velo se sotto il puntatore. Restituisce l'inchiostro.
pub fn riga(p: &mut Painter, r: Rect, sel: bool, hot: bool, th: &Theme) -> Color {
    // Righe alte (due righe di testo): lo stesso angolo di una riga sola.
    let k = r.h.min(th.row_h + 2) / 2;
    // Col foglio dietro la riga scelta è morbida: velo di luce, parole di luce (bibbia).
    if sel && p.dietro {
        p.rrect(r, k, fade(th.accent, 28));
        return th.accent;
    }
    if sel {
        p.rrect(r, k, th.accent);
        return th.on(th.accent);
    }
    if hot || p.tocco(r) > 0 {
        p.rrect(r, k, th.hover);
    }
    th.text
}

/// Scelta e passaggio dentro il contenuto (file, messaggi, persone): velo e filo di luce, grigia se
/// il foglio non ha il fuoco. La capsula piena (`riga`) è solo della barra laterale e dei menu.
pub fn scelta(p: &mut Painter, r: Rect, th: &Theme, sel: bool, active: bool, hot: bool) {
    let rad = crate::stile::CURVA_RIQUADRO;
    if sel {
        p.rrect(r, rad, if active { fade(th.accent, 56) } else { th.sel_soft });
        if active {
            p.stroke(r, rad, 1, fade(th.accent, 150));
        }
    } else if hot {
        p.rrect(r, rad, fade(th.accent, 20));
        p.stroke(r, rad, 1, fade(th.accent, 80));
    }
}

/// L'anello attorno a una figura scelta (foto, album) di raggio `rad`: 2 di luce, staccato di 2.
pub fn anello(p: &mut Painter, r: Rect, rad: i32, th: &Theme) {
    p.stroke(r.inset(-4), rad + 4, 2, th.accent);
}

/// L'andamento di un numero nel tempo: una linea di 2 punti col velo sotto e il punto di adesso. I valori da 0 a 254
/// vanno da sinistra a destra, 255 = lì non si sa; con `griglia` un filo a ogni quarto.
pub fn andamento(p: &mut Painter, r: Rect, v: &[u8], griglia: bool, c: Color, th: &Theme) {
    use crate::raster::Seg;
    if griglia {
        (0..=4).for_each(|k| p.fill(Rect::new(r.x, r.y + (r.h - 1) * k / 4, r.w, 1), th.sep));
    }
    let passi = v.len().max(2) as i32 - 1;
    // In sedicesimi di punto: con 120 valori in 100 punti gli interi farebbero i gradini.
    let at = |i: usize| (r.x * 16 + r.w * 16 * i as i32 / passi, r.y * 16 + 16 + (r.h - 2) * 16 * (254 - v[i].min(254) as i32) / 254);
    let f = |(x, y): (i32, i32)| (x as f32 / 16.0, y as f32 / 16.0);
    let mut i = 0;
    while i < v.len() {
        let n = v[i..].iter().take_while(|&&x| x != 255).count();
        if n > 0 {
            let (a, b, fondo) = (f(at(i)).0, f(at(i + n - 1)).0, r.b() as f32);
            let mut segs = alloc::vec![Seg::M(a, fondo)];
            segs.extend((i..i + n).map(|k| f(at(k))).map(|(x, y)| Seg::L(x, y)));
            segs.extend([Seg::L(b, fondo), Seg::Z]);
            p.path(Rect::new(0, 0, 1024, 1024), 1024.0, &segs, fade(c, 32));
            for k in i + 1..i + n {
                let (a, b) = (at(k - 1), at(k));
                p.seg(a.0, a.1, b.0, b.1, 28, c);
            }
        }
        i += n + 1;
    }
    if v.last().is_some_and(|&x| x != 255) {
        let (x, y) = at(v.len() - 1);
        p.circle(x / 16, y / 16, 5, th.window);
        p.circle(x / 16, y / 16, 3, c);
    }
}

/// × dell'ispettore, in alto a destra dell'isola `r`: restituisce dove cliccarla.
pub fn chiudi(p: &mut Painter, ic: &mut Icons, r: Rect, th: &Theme) -> Rect {
    let x = Rect::new(r.r() - 32, r.y + 10, 22, 22);
    let c = if p.tocco(x) > 0 { mix(th.sel_soft, th.text, 40) } else { th.sel_soft };
    p.circle(x.cx(), x.cy(), 11, c);
    draw_sym(p, ic, Sym::Close, x.inset(6), th.text2);
    x
}

/// Campo dell'ispettore: etichetta piccola sopra il valore. Restituisce dove va il campo dopo.
pub fn campo(p: &mut Painter, x: i32, y: i32, w: i32, label: &str, value: &str, th: &Theme) -> i32 {
    p.text_fit(x, y, th.fs_small, label, th.text3, w, Weight::Regular);
    p.text_fit(x, y + th.fs_small + 4, th.fs, value, th.text, w, Weight::Regular);
    y + th.fs_small + th.fs + 16
}

/// Scrollbar overlay: `total` e `view` in punti, `off` lo scorrimento.
pub fn scrollbar(p: &mut Painter, r: Rect, total: i32, view: i32, off: i32, th: &Theme) {
    if total <= view || view <= 0 {
        return;
    }
    let h = (r.h * view / total).max(24);
    let y = r.y + (r.h - h) * off / (total - view).max(1);
    p.rrect(Rect::new(r.r() - 7, y, 5, h), 3, if th.dark { rgba(0xFFFFFF, 90) } else { rgba(0x000000, 80) });
}

pub fn checkbox(p: &mut Painter, ic: &mut Icons, r: Rect, on: bool, th: &Theme) {
    let b = Rect::new(r.x, r.y + (r.h - 16) / 2, 16, 16);
    if on {
        p.rrect(b, 3, th.accent);
        draw_sym(p, ic, Sym::Check, b.inset(3), rgb(0xFFFFFF));
    } else {
        p.rrect(b, 3, th.control);
        p.stroke(b, 3, 1, th.sep);
    }
}

pub fn radio(p: &mut Painter, r: Rect, on: bool, th: &Theme) {
    let (cx, cy) = (r.x + 8, r.cy());
    if on {
        p.circle(cx, cy, 8, th.accent);
        p.circle(cx, cy, 3, rgb(0xFFFFFF));
    } else {
        p.circle(cx, cy, 8, th.control);
        p.ring(cx, cy, 8, 1, th.sep);
    }
}

/// Riquadro raggruppato (stile pannelli delle impostazioni).
/// Gruppo di righe: un foglio appena più scuro della carta, angoli di 6 punti (Carta e luce).
pub fn group(p: &mut Painter, r: Rect, th: &Theme) {
    p.rrect(r, 8, th.sidebar | 0xFF00_0000);
}

/// Dove un campo è stato disegnato l'ultima volta: il sistema ci porta clic, trascinamento, puntatore e
/// Copia/Incolla (`App::campi`) senza che l'app faccia nulla. Le copie del campo la condividono.
#[derive(Default, Debug)]
pub struct Vista {
    pub r: Rect,
    pub canc: Rect,
    pub fuoco: bool,
    /// Password: si vede a puntini e non si copia.
    pub segreto: bool,
    /// Inizio del testo (già scorso) e bordi delle lettere da lì.
    x: i32,
    bordi: alloc::vec::Vec<i32>,
    /// I gettoni dei filtri: dove, e quali lettere sono.
    pub gettoni: alloc::vec::Vec<(Rect, usize, usize)>,
    /// A più righe (`TextField::riquadro`): di ogni riga la prima lettera e i bordi.
    righe: alloc::vec::Vec<(usize, alloc::vec::Vec<i32>)>,
    /// Cima della prima riga, altezza di riga e di quel che si vede, scorrimento, cursore già portato in vista.
    y: i32,
    lh: i32,
    h: i32,
    su: i32,
    cur: usize,
}

impl Vista {
    /// La lettera più vicina a `x` (dal bordo del testo) nella riga `k`: a capo per parole si resta sulla riga.
    fn vicina(&self, k: usize, x: i32) -> usize {
        let Some((da, b)) = self.righe.get(k) else { return 0 };
        let i = b.windows(2).position(|w| x < (w[0] + w[1]) / 2).unwrap_or(b.len() - 1);
        let stessa = self.righe.get(k + 1).is_some_and(|r| r.0 == da + b.len() - 1);
        da + i.min(b.len() - 1 - stessa as usize)
    }
    fn max(&self) -> i32 {
        (self.righe.len() as i32 * self.lh - self.h).max(0)
    }
}

/// Il sistema ha cambiato da sé un campo a più righe (Incolla, Annulla): l'app se lo prende.
pub const SCRITTO: Key = Key::Char('\0');

/// I passi da annullare di un campo: testo e cursore com'erano. Le lettere di una parola fanno un passo.
#[derive(Default, Debug)]
pub struct Storia {
    prima: alloc::vec::Vec<(String, usize)>,
    dopo: alloc::vec::Vec<(String, usize)>,
    /// L'ultima modifica: 1 lettere, 2 cancellature; la prossima uguale si unisce.
    fila: u8,
    /// Il sistema sta riscrivendo un passo annullato.
    ferma: bool,
}

/// Ctrl+Maiusc: con Backspace cancella tutto il campo, dovunque sia il cursore; lo manda la × di Cerca.
pub const TUTTO: Mods = Mods { ctrl: true, shift: true, ..Mods::NONE };

/// Campo di testo con cursore. Gestisce i tasti di modifica comuni.
#[derive(Clone, Default, Debug)]
pub struct TextField {
    pub text: String,
    /// Indice del cursore in caratteri.
    pub cur: usize,
    /// Àncora della selezione: il testo scelto sta tra `anc` e `cur` (Maiusc+frecce, Maiusc+clic, doppio clic).
    pub anc: Option<usize>,
    /// Lettere a passo fisso: una password che si legge (l, I, 1).
    pub fisso: bool,
    /// Le parole in testa coi due punti sono filtri (`App::filtri`): si vedono come gettoni, pezzi interi.
    pub filtri: bool,
    /// Le persone chiuse da una virgola sono gettoni col ritratto (`haiku_testo::persone`).
    pub persone: bool,
    /// Pezzi del testo col loro colore, in caratteri: i riferimenti di una formula.
    pub tinte: alloc::vec::Vec<(usize, usize, Color)>,
    /// A più righe: Invio va a capo, ↑ e ↓ passano di riga (`riquadro`).
    pub righe: bool,
    /// Come sta il riquadro: `haiku_testo::draw::{T_NUDO, T_MANDA}`.
    pub modo: u8,
    /// Da che punto si sale e si scende di riga: resta finché si va su e giù.
    pub(crate) mira: Option<i32>,
    pub vista: alloc::rc::Rc<core::cell::RefCell<Vista>>,
    pub(crate) storia: alloc::rc::Rc<core::cell::RefCell<Storia>>,
}

impl TextField {
    pub fn new(s: &str) -> TextField {
        TextField { text: s.into(), cur: s.chars().count(), ..TextField::default() }
    }
    pub fn set(&mut self, s: &str) {
        *self = TextField { vista: self.vista.clone(), fisso: self.fisso, filtri: self.filtri, persone: self.persone, righe: self.righe, modo: self.modo, ..TextField::new(s) };
    }
    /// Sceglie tutto (Ctrl+A).
    pub fn tutto(&mut self) {
        (self.anc, self.cur) = (Some(0), self.text.chars().count());
    }
    /// Quante lettere prendono i gettoni in testa.
    fn testa(&self) -> usize {
        self.pezzi().iter().map(|g| g.1).sum()
    }
    /// I gettoni in testa: che cosa dicono e quante lettere prendono.
    fn pezzi(&self) -> alloc::vec::Vec<(&str, usize)> {
        let (v, n) = match (self.filtri, self.persone) {
            (true, _) => (haiku_testo::filtri(&self.text).0, 1),
            (_, true) => (haiku_testo::persone(&self.text).0, 2),
            _ => Default::default(),
        };
        v.into_iter().map(|g| (g, g.chars().count() + n)).collect()
    }
    fn byte(&self, i: usize) -> usize {
        self.text.char_indices().nth(i).map_or(self.text.len(), |(b, _)| b)
    }
    /// Il tratto scelto, in caratteri (vuoto = nessuno).
    pub fn scelta(&self) -> Option<(usize, usize)> {
        self.anc.filter(|&a| a != self.cur).map(|a| (a.min(self.cur), a.max(self.cur)))
    }
    /// Il testo scelto.
    pub fn scelto(&self) -> Option<String> {
        self.scelta().map(|(a, b)| self.text[self.byte(a)..self.byte(b)].into())
    }
    /// Toglie il tratto scelto; vero se c'era.
    fn taglia(&mut self) -> bool {
        let Some((a, b)) = self.scelta() else { return false };
        let (ba, bb) = (self.byte(a), self.byte(b));
        self.text.replace_range(ba..bb, "");
        (self.cur, self.anc) = (a, None);
        true
    }
    /// Inizio della parola prima di `i`, e fine di quella dopo.
    fn parola(&self, i: usize, avanti: bool) -> usize {
        let v: alloc::vec::Vec<char> = self.text.chars().collect();
        let w = |c: char| c.is_alphanumeric() || c == '_';
        let mut i = i.min(v.len());
        if avanti {
            while i < v.len() && !w(v[i]) { i += 1 }
            while i < v.len() && w(v[i]) { i += 1 }
        } else {
            while i > 0 && !w(v[i - 1]) { i -= 1 }
            while i > 0 && w(v[i - 1]) { i -= 1 }
        }
        i
    }
    /// Prima di ogni disegno: chi non si ridisegna non c'è più. A più righe resta lo scorrimento.
    pub fn togli(&self) {
        let v = &mut *self.vista.borrow_mut();
        (v.r, v.canc, v.fuoco) = Default::default();
    }
    /// Il campo è disegnato sotto (x, y)?
    pub fn sotto(&self, x: i32, y: i32) -> bool {
        self.vista.borrow().r.contains(x, y)
    }
    /// Lettera più vicina a (x, y).
    fn lettera(&self, x: i32, y: i32) -> usize {
        let v = self.vista.borrow();
        if self.righe {
            let k = (y - v.y + v.su).div_euclid(v.lh.max(1)).clamp(0, (v.righe.len() as i32 - 1).max(0));
            return v.vicina(k as usize, x - v.x).min(self.text.chars().count());
        }
        let i = v.bordi.windows(2).position(|w| x - v.x < (w[0] + w[1]) / 2).unwrap_or(v.bordi.len().saturating_sub(1));
        i.max(self.testa()).min(self.text.chars().count())
    }
    /// La rotella sopra un campo a più righe: vero se scorre.
    pub fn rotola(&self, d: i32) -> bool {
        let v = &mut *self.vista.borrow_mut();
        let su = (v.su - d * v.lh * 2).clamp(0, v.max());
        self.righe && core::mem::replace(&mut v.su, su) != su
    }
    /// Incolla `t` al posto di quel che è scelto, in un passo solo di Annulla.
    /// Gli sbagli del testo a più righe (in caratteri dall'inizio), non nelle righe citate.
    fn sbagli(&self) -> alloc::vec::Vec<(usize, usize, Option<String>)> {
        let (mut v, mut da) = (alloc::vec::Vec::new(), 0);
        for par in self.text.split('\n') {
            if !par.starts_with('>') {
                v.extend(haiku_testo::rivedi::prosa(par).into_iter().map(|n| (da + n.da, da + n.a, n.giusto)));
            }
            da += par.chars().count() + 1;
        }
        v
    }
    /// Alt+Invio: corregge l'ultimo sbaglio prima del cursore, se no il primo dopo.
    pub fn correggi(&mut self) {
        let mut v: alloc::vec::Vec<_> = self.sbagli().into_iter().filter(|s| s.2.is_some()).collect();
        v.sort_by_key(|s| s.0);
        let k = v.iter().rposition(|s| s.0 <= self.cur).unwrap_or(0);
        let Some((a, b, Some(g))) = v.into_iter().nth(k) else { return };
        let (cur, nuove) = (self.cur, g.chars().count());
        (self.anc, self.cur) = (Some(a), b);
        self.incolla(&g);
        // Il cursore resta dov'era nel testo.
        self.cur = if cur < a { cur } else { (cur.max(b) + nuove).saturating_sub(b - a) };
    }
    pub fn incolla(&mut self, t: &str) {
        let prima = (self.text.clone(), self.cur);
        self.taglia();
        let b = self.byte(self.cur);
        self.text.insert_str(b, t);
        (self.cur, self.anc) = (self.cur + t.chars().count(), None);
        self.segna(prima);
    }
    /// Dove si arriva salendo o scendendo di `d` righe; oltre i capi, il capo.
    fn riga(&mut self, d: i32) -> usize {
        let (v, n) = (self.vista.borrow(), self.text.chars().count());
        let Some(k) = v.righe.iter().rposition(|r| r.0 <= self.cur) else { return self.cur };
        let (da, b) = &v.righe[k];
        let x = *self.mira.get_or_insert(b[(self.cur - da).min(b.len() - 1)]);
        match usize::try_from(k as i32 + d) {
            Err(_) => 0,
            Ok(j) if j >= v.righe.len() => n,
            Ok(j) => v.vicina(j, x).min(n),
        }
    }
    /// Clic in (x, y): mette il cursore; Maiusc allarga la scelta, il doppio clic prende la parola, il
    /// triplo tutta la riga.
    pub fn premi(&mut self, x: i32, y: i32, shift: bool, clicks: u8) {
        let i = self.lettera(x, y);
        self.mira = None;
        match clicks {
            0 | 1 => {
                if shift { self.anc.get_or_insert(self.cur); } else { self.anc = Some(i) }
                self.cur = i;
            }
            2 => (self.anc, self.cur) = self.intorno(i),
            _ if self.righe => {
                let v: alloc::vec::Vec<char> = self.text.chars().collect();
                let i = i.min(v.len());
                self.anc = Some(v[..i].iter().rposition(|&c| c == '\n').map_or(0, |k| k + 1));
                self.cur = v[i..].iter().position(|&c| c == '\n').map_or(v.len(), |k| i + k);
            }
            _ => self.tutto(),
        }
    }
    /// Trascinando dopo il clic: la scelta arriva a (x, y).
    pub fn trascina(&mut self, x: i32, y: i32) {
        self.anc.get_or_insert(self.cur);
        self.cur = self.lettera(x, y);
    }
    /// La parola (o gli spazi e i segni) sotto la lettera `i`.
    fn intorno(&self, i: usize) -> (Option<usize>, usize) {
        let v: alloc::vec::Vec<bool> = self.text.chars().map(|c| c.is_alphanumeric() || c == '_').collect();
        let Some(&w) = v.get(i.min(v.len().saturating_sub(1))) else { return (None, 0) };
        let i = i.min(v.len() - 1);
        (Some(v[..i].iter().rposition(|&c| c != w).map_or(0, |k| k + 1)), v[i..].iter().position(|&c| c != w).map_or(v.len(), |k| i + k))
    }
    /// Annulla (o ripete): il testo e il cursore del passo, che lascia il posto a quello di adesso.
    pub fn passo(&self, ripeti: bool) -> Option<(String, usize)> {
        let s = &mut *self.storia.borrow_mut();
        let (da, a) = if ripeti { (&mut s.dopo, &mut s.prima) } else { (&mut s.prima, &mut s.dopo) };
        let p = da.pop()?;
        a.push((self.text.clone(), self.cur));
        s.fila = 0;
        Some(p)
    }
    /// Mentre il sistema riscrive un passo annullato (`Desk::campo_annulla`) non se ne segnano altri.
    pub fn ferma(&self, si: bool) {
        self.storia.borrow_mut().ferma = si;
    }
    /// Ritorna true se il tasto ha modificato il testo o il cursore.
    pub fn key(&mut self, k: Key, m: Mods) -> bool {
        if m.cmd() && matches!(k, Key::Char('z' | 'Z' | 'y')) {
            let Some((t, c)) = self.passo(m.shift || k == Key::Char('y')) else { return false };
            (self.text, self.cur, self.anc) = (t, c, None);
            return true;
        }
        let (prima, scelta) = ((self.text.clone(), self.cur), self.scelta().is_some());
        let testa = self.testa();
        // Dopo i gettoni Backspace toglie l'ultimo intero.
        let r = if testa > 0 && k == Key::Backspace && self.cur <= testa && !scelta && !m.cmd() {
            let ultimo = self.pezzi().last().map_or(0, |g| g.1);
            (self.anc, self.cur) = (Some(testa - ultimo), testa);
            self.taglia()
        } else {
            self.tasto(k, m)
        };
        self.cur = self.cur.max(self.testa());
        let (f, ferma) = { let s = self.storia.borrow(); (s.fila, s.ferma) };
        if self.text == prima.0 || ferma {
            self.storia.borrow_mut().fila = 0;
            return r;
        }
        let fila = match k {
            Key::Char(c) if c != ' ' => 1,
            Key::Backspace | Key::Delete if !m.cmd() && !m.alt => 2,
            _ => 0,
        };
        if fila == 0 || fila != f || scelta {
            self.segna(prima);
        }
        let s = &mut *self.storia.borrow_mut();
        s.dopo.clear();
        s.fila = fila;
        r
    }
    /// Un passo di Annulla: il campo com'era prima. Una password non lascia copie in giro.
    pub fn segna(&self, prima: (String, usize)) {
        if self.text == prima.0 || self.fisso || self.vista.borrow().segreto {
            return;
        }
        let s = &mut *self.storia.borrow_mut();
        // Un testo lungo tiene meno passi: al più mezzo mega.
        while s.prima.len() >= (500_000 / (self.text.len() + 1)).clamp(8, 100) {
            s.prima.remove(0);
        }
        s.prima.push(prima);
        s.dopo.clear();
        s.fila = 0;
    }
    fn tasto(&mut self, k: Key, m: Mods) -> bool {
        let n = self.text.chars().count();
        self.anc = self.anc.filter(|&a| a != self.cur);
        if !matches!(k, Key::Up | Key::Down | Key::PgUp | Key::PgDn) {
            self.mira = None;
        }
        // Spostamenti: con Maiusc allargano la scelta, senza la chiudono.
        let vai = |s: &mut TextField, to: usize| {
            if m.shift { s.anc.get_or_insert(s.cur); } else { s.anc = None }
            s.cur = to;
        };
        match k {
            Key::Char('a' | 'A') if m.cmd() => self.tutto(),
            Key::Enter if self.righe && !m.cmd() => return self.tasto(Key::Char('\n'), Mods::NONE),
            Key::Up | Key::Down | Key::PgUp | Key::PgDn if self.righe => {
                let pagina = { let v = self.vista.borrow(); (v.h / v.lh.max(1) - 1).max(1) };
                let d = match k { Key::Up => -1, Key::Down => 1, Key::PgUp => -pagina, _ => pagina };
                let t = self.riga(d);
                vai(self, t)
            }
            Key::Home | Key::End if self.righe && !m.cmd() => {
                let inizio = k == Key::Home;
                let t = {
                    let v = self.vista.borrow();
                    let k = v.righe.iter().rposition(|r| r.0 <= self.cur).unwrap_or(0);
                    v.vicina(k, if inizio { i32::MIN / 2 } else { i32::MAX / 2 })
                };
                vai(self, t.min(n))
            }
            Key::Char(c) if !m.cmd() => {
                self.taglia();
                let b = self.byte(self.cur);
                self.text.insert(b, c);
                self.cur += 1;
            }
            // Ctrl+Maiusc+Backspace: tutto (è anche quel che fa la × di Cerca).
            Key::Backspace if m.ctrl && m.shift => {
                self.tutto();
                self.taglia();
            }
            Key::Backspace | Key::Delete if self.taglia() => {}
            // Alt+Backspace (Mac) o Ctrl+Backspace (PC): la parola prima; Super: tutto fino all'inizio.
            Key::Backspace if self.cur > 0 && (m.alt || m.ctrl) && !m.sup => {
                let (a, b) = (self.parola(self.cur, false), self.cur);
                (self.anc, self.cur) = (Some(a), b);
                self.taglia();
            }
            Key::Delete if self.cur < n && (m.alt || m.ctrl) && !m.sup => {
                let (a, b) = (self.cur, self.parola(self.cur, true));
                (self.anc, self.cur) = (Some(b), a);
                self.taglia();
            }
            Key::Backspace if self.cur > 0 => {
                let a = if m.cmd() { 0 } else { self.cur - 1 };
                self.anc = Some(a);
                self.taglia();
            }
            Key::Delete if self.cur < n => {
                let b = self.byte(self.cur);
                self.text.remove(b);
            }
            Key::Left if m.cmd() || m.alt => { let t = self.parola(self.cur, false); vai(self, t) }
            Key::Right if m.cmd() || m.alt => { let t = self.parola(self.cur, true); vai(self, t) }
            Key::Left => {
                let t = match self.scelta() { Some((a, _)) if !m.shift => a, _ => self.cur.saturating_sub(1) };
                vai(self, t)
            }
            Key::Right => {
                let t = match self.scelta() { Some((_, b)) if !m.shift => b, _ => (self.cur + 1).min(n) };
                vai(self, t)
            }
            Key::Home => vai(self, 0),
            Key::End => vai(self, n),
            _ => return false,
        }
        true
    }

    pub fn draw(&self, p: &mut Painter, r: Rect, focus: bool, th: &Theme) {
        self.campo(p, r, "", false, focus, th);
    }
    /// Il campo dei moduli: capsula di carta col filo (di luce col fuoco), segnaposto, puntini se segreto.
    pub fn campo(&self, p: &mut Painter, r: Rect, hint: &str, segreto: bool, focus: bool, th: &Theme) {
        p.scrivibile(r);
        p.rrect(r, r.h / 2, th.field);
        p.stroke(r, r.h / 2, if focus { 2 } else { 1 }, if focus { th.accent } else { th.sep });
        // Il testo comincia dove la curva è finita anche all'occhio.
        let pad = (r.h * 2 / 5).max(8);
        self.scrivi(p, r, (r.x + pad, r.w - 2 * pad), hint, segreto, focus, th);
    }
    /// Il campo a più righe: lo stesso filo su un riquadro. Va a capo per parole, scorre col cursore e con la
    /// rotella; le righe citate di un messaggio («> ») sono più tenui.
    pub fn riquadro(&self, p: &mut Painter, r: Rect, hint: &str, focus: bool, th: &Theme) {
        p.scrivibile(r);
        let nudo = self.modo & haiku_testo::draw::T_NUDO != 0;
        let [mx, my] = if nudo { haiku_testo::draw::NUDO } else { [14, 8] };
        if !nudo {
            p.rrect(r, 14, th.field);
            p.stroke(r, 14, if focus { 2 } else { 1 }, if focus { th.accent } else { th.sep });
        }
        let (x, w, y, h, lh) = (r.x + mx, r.w - 2 * mx, r.y + my, r.h - 2 * my, th.fs * 3 / 2);
        let v: alloc::vec::Vec<char> = self.text.chars().collect();
        let (mut righe, mut tenui, mut da) = (alloc::vec::Vec::new(), alloc::vec::Vec::new(), 0);
        for par in v.split(|&c| c == '\n') {
            let b = p.stops(th.fs, &par.iter().collect::<String>(), Face::Ui, Weight::Regular);
            let mut i = 0;
            loop {
                let mut e = i + b[i + 1..].iter().take_while(|&&q| q - b[i] <= w).count();
                if e < par.len() {
                    e = par[i..=e].iter().rposition(|&c| c == ' ').map_or(e.max(i + 1), |s| i + s + 1);
                }
                righe.push((da + i, b[i..=e].iter().map(|q| q - b[i]).collect::<alloc::vec::Vec<i32>>()));
                tenui.push(par.first() == Some(&'>'));
                if e >= par.len() {
                    break;
                }
                i = e;
            }
            da += par.len() + 1;
        }
        let vista = &mut *self.vista.borrow_mut();
        let k = righe.iter().rposition(|q| q.0 <= self.cur).unwrap_or(0) as i32;
        // Il cursore resta in vista quando si muove; se no comanda la rotella.
        let su = if vista.cur == self.cur && !vista.righe.is_empty() { vista.su } else { vista.su.clamp((k + 1) * lh - h, k * lh) };
        *vista = Vista { r, fuoco: focus, x, righe, y, lh, h, su, cur: self.cur, ..Vista::default() };
        vista.su = su.clamp(0, vista.max());
        if v.is_empty() {
            p.text_fit(x + 2 * focus as i32, y + (lh - th.fs * 5 / 4) / 2, th.fs, hint, th.text3, w, Weight::Regular);
        }
        let old = p.clip_to(Rect::new(x - 1, y, w + 3, h));
        let scelta = self.scelta().unwrap_or((0, 0));
        // La parola che si sta scrivendo non si segna.
        let sbagli: alloc::vec::Vec<_> = self.sbagli().into_iter().filter(|s| !focus || s.1 != self.cur).collect();
        let prima = vista.su / lh;
        for (j, (da, b)) in vista.righe.iter().enumerate().skip(prima as usize).take((h / lh + 2) as usize) {
            let (ry, n) = (y + j as i32 * lh - vista.su, b.len() - 1);
            let (a, z) = (scelta.0.max(*da), scelta.1.min(da + n + 1));
            if a < z {
                // Anche l'a capo scelto si vede: un pezzetto oltre l'ultima lettera.
                let fine = b[(z - da).min(n)] + if z - da > n { th.fs / 3 } else { 0 };
                p.fill(Rect::new(x + b[a - da], ry, fine - b[a - da], lh), fade(th.accent, if focus { 64 } else { 36 }));
            }
            let c = if tenui[j] { fade(th.text, 150) } else { th.text };
            p.text_raw(x, ry + (lh - th.fs * 5 / 4) / 2, th.fs, &v[*da..da + n].iter().collect::<String>(), c, Face::Ui, Weight::Regular);
            for s in &sbagli {
                let (a, z) = (s.0.max(*da), s.1.min(da + n));
                if a < z {
                    onda(p, x + b[a - da], ry + lh - 2, b[z - da] - b[a - da], th.red);
                }
            }
            if focus && j as i32 == k {
                p.fill(Rect::new(x + b[(self.cur - da).min(n)], ry, 1, lh), th.accent);
            }
        }
        p.restore(old);
        scrollbar(p, Rect::new(r.x, y, r.w - 2, h), vista.righe.len() as i32 * lh, h, vista.su, th);
    }
    /// Il testo dentro `r`, largo `w` da `x`: scorre perché il cursore resti in vista; sotto, la scelta.
    #[allow(clippy::too_many_arguments)]
    pub fn scrivi(&self, p: &mut Painter, r: Rect, (x, w): (i32, i32), hint: &str, segreto: bool, focus: bool, th: &Theme) {
        let ty = r.y + (r.h - th.fs * 5 / 4) / 2;
        let punti;
        let t = if segreto { punti = "•".repeat(self.text.chars().count()); &punti } else { &self.text };
        let face = if self.fisso { Face::Mono } else { Face::Ui };
        let testa = self.testa();
        let t = &t[self.byte(testa).min(t.len())..];
        let (mut bordi, mut gettoni, mut gx) = (alloc::vec::Vec::new(), alloc::vec::Vec::new(), 0);
        let volto = if self.persone { r.h - 14 } else { 0 };
        for (g, n) in self.pezzi() {
            let nome = if self.persone { g.split(" <").next().unwrap_or(g).into() } else { crate::app::Filtro::nome(g) };
            let w = p.text_w(th.fs, &nome) + if self.persone { volto + 18 } else { 30 };
            gettoni.push((Rect::new(gx, r.y + 5, w, r.h - 10), bordi.len(), bordi.len() + n, nome));
            bordi.extend(core::iter::repeat_n(gx, n));
            gx += w + 5;
        }
        bordi.extend(p.stops(th.fs, t, face, Weight::Regular).into_iter().map(|b| b + gx));
        let di = |k: usize| bordi[k.min(bordi.len() - 1)];
        let x0 = x - (di(self.cur) - w + 2).max(0);
        if t.is_empty() && testa == 0 {
            // Col fuoco il segnaposto lascia posto al cursore.
            p.text_fit(x + 2 * focus as i32, ty, th.fs, hint, th.text3, w, Weight::Regular);
        }
        let old = p.clip_to(Rect::new(x - 1, r.y, w + 3, r.h));
        let sh = (th.fs * 8 / 5).min(r.h - 6);
        // La scelta: velo di luce, più denso col fuoco.
        if let Some((a, b)) = self.scelta() {
            p.fill(Rect::new(x0 + di(a), r.cy() - sh / 2, di(b) - di(a), sh), fade(th.accent, if focus { 64 } else { 36 }));
        }
        for (g, .., nome) in &mut gettoni {
            g.x += x0;
            let su = p.tocco(*g) > 0;
            p.rrect(*g, g.h / 2, fade(th.accent, if su { 64 } else { 40 }));
            if self.persone {
                crate::anteprima::ritratto(p, None, Rect::new(g.x + 2, g.y + 2, volto, volto), nome, None, th);
                p.text_raw(g.x + volto + 8, ty, th.fs, nome, th.text, Face::Ui, Weight::Regular);
            } else {
                p.text(g.x + 9, ty, th.fs, nome, th.text);
            }
        }
        // Ogni pezzo nel suo colore; il resto in inchiostro.
        let (mut da, fine) = (testa, bordi.len() - 1);
        // Sulle lettere che si vedono: una parola segreta è fatta di punti.
        let byte = |k: usize| t.char_indices().nth(k - testa).map_or(t.len(), |c| c.0);
        for &(a, b, c) in self.tinte.iter().chain([&(fine, fine, th.text)]) {
            for (a, b, c) in [(da, a, th.text), (a, b, c)] {
                if a < b && b <= fine {
                    p.text_raw(x0 + di(a), ty, th.fs, &t[byte(a)..byte(b)], c, face, Weight::Regular);
                }
            }
            da = b;
        }
        if focus {
            p.fill(Rect::new(x0 + di(self.cur), r.cy() - sh / 2, 1, sh), th.accent);
        }
        p.restore(old);
        *self.vista.borrow_mut() = Vista { r, canc: Rect::default(), fuoco: focus, segreto, x: x0, bordi, gettoni: gettoni.into_iter().map(|g| (g.0, g.1, g.2)).collect(), ..Vista::default() };
    }
}

/// Il biglietto rovesciato, uno solo per la scrivania e per le app (bibbia, «Avvisi e stato»): capsula
/// d'inchiostro alta 36 in basso al centro di `area`, larga quanto le parole; con `annulla` il verbo sta in
/// grassetto nella sua capsula da 28. Ritorna il biglietto: si preme tutto.
pub fn biglietto(p: &mut Painter, area: Rect, t: &str, annulla: bool, th: &Theme) -> Rect {
    // «Annulla» qui è Undo, non Cancel: stessa parola in italiano.
    biglietto_verbo(p, area, t, annulla.then(|| crate::lang::say("Annulla", "Undo")), th)
}

/// Il biglietto col suo verbo (la conferma di ciò che non torna: «Svuota»).
pub fn biglietto_verbo(p: &mut Painter, area: Rect, t: &str, verbo: Option<&str>, th: &Theme) -> Rect {
    let (fs, h) = (th.fs, th.fs * 36 / 13);
    let v = verbo.unwrap_or_default();
    let vw = if verbo.is_some() { p.width_raw(fs, v, crate::text::Face::Ui, Weight::Bold) + h - 8 } else { 0 };
    let coda = if verbo.is_some() { vw + 16 } else { h / 2 };
    let w = (h / 2 + p.text_w(fs, t) + coda).min(area.w - 16);
    let r = Rect::new(area.cx() - w / 2, area.b() - h - 12, w, h);
    p.rrect(r, h / 2, th.text);
    p.text_fit(r.x + h / 2, r.y + (h - fs * 5 / 4) / 2, fs, t, th.window, w - h / 2 - coda, Weight::Regular);
    if verbo.is_some() {
        let vr = Rect::new(r.r() - vw - 4, r.y + 4, vw, h - 8);
        p.rrect(vr, vr.h / 2, fade(th.window, 51));
        p.text_center(vr, fs, v, th.window, Weight::Bold);
    }
    r
}

/// Quanto spazio lascia in fondo un elenco perché la capsula dei comandi non copra le ultime righe.
pub fn scelti_h(th: &Theme) -> i32 {
    alta_scelti(th) + 20
}

fn alta_scelti(th: &Theme) -> i32 {
    if th.row_h >= 44 { 52 } else { th.fs * 40 / 13 }
}

/// La capsula della scelta multipla (bibbia, «Scelta multipla»): il conto, i comandi, la ×. Ritorna dove si
/// preme ognuno; per ultima la capsula intera, col comando 0.
pub fn scelti(p: &mut Painter, ic: &mut Icons, s: &crate::app::Scelti, th: &Theme) -> alloc::vec::Vec<(Rect, u16)> {
    if let Some(r) = s.accanto {
        return accanto(p, ic, s, r, th);
    }
    let (fs, h) = (th.fs, alta_scelti(th));
    let (b, seg, tr) = (h - 12, fs * 16 / 13, crate::lang::tr);
    let conto = p.text_w_ex(fs, &s.conto, crate::text::Face::Ui, Weight::Bold);
    let nome = |v: &crate::app::MenuItem| String::from(tr(&v.label).trim_end_matches('…'));
    // Con le parole se ci stanno, se no solo i segni; sempre col puntatore sopra il cartellino dice il nome.
    let largo = |p: &mut Painter, parole: usize| s.verbi.iter().enumerate().map(|(k, v)| if k < parole { 24 + seg + p.text_w(fs, &nome(v)) } else { b + 2 }).sum::<i32>();
    let fisso = 16 + conto + 19 + 11 + b + 6;
    let posto = s.area.w - 24;
    let parole = [2, 1, 0].into_iter().find(|&n| fisso + largo(p, n) <= posto).unwrap_or(0);
    // Dove non ci stanno nemmeno i segni restano i primi e l'ultimo; gli altri sono nel menu.
    let via = ((fisso + largo(p, parole) - posto).max(0) + b + 1) / (b + 2);
    let (n, w) = (s.verbi.len() as i32, fisso + largo(p, parole) - via * (b + 2));
    let r = Rect::new(s.area.cx() - w / 2, s.area.b() - h - 12, w, h);
    p.shadow(r, h / 2, 16, 3, rgba(th.shadow, if th.dark { 150 } else { 90 }));
    p.rrect(r, h / 2, th.window);
    p.stroke(r, h / 2, 1, th.sep);
    _ = p.tocco(r);
    p.text_b(r.x + 16, r.cy() - fs * 5 / 8, fs, &s.conto, th.text);
    let filo = |p: &mut Painter, x: i32| p.fill(Rect::new(x, r.cy() - 9, 1, 18), th.sep);
    let mut x = r.x + 16 + conto + 12;
    filo(p, x);
    x += 7;
    let mut v = alloc::vec::Vec::new();
    for (k, m) in s.verbi.iter().enumerate().filter(|v| (v.0 as i32) < n - 1 - via || v.0 as i32 == n - 1) {
        let n = if k < parole { nome(m) } else { String::new() };
        let q = Rect::new(x, r.y + 6, if n.is_empty() { b } else { 22 + seg + p.text_w(fs, &n) }, b);
        let su = if m.enabled { p.tocco(q) as usize } else { 0 };
        p.rrect(q, b / 2, [0, th.hover, th.sel_soft][su]);
        let ink = if !m.enabled { th.spento } else { th.text };
        if let Some(sy) = m.sym {
            draw_sym(p, ic, sy, Rect::new(if n.is_empty() { q.cx() - seg / 2 } else { q.x + 8 }, q.cy() - seg / 2, seg, seg), ink);
        }
        p.text(q.x + 14 + seg, q.cy() - fs * 5 / 8, fs, &n, ink);
        if m.enabled {
            v.push((q, m.id));
        }
        x += q.w + 2;
    }
    x += 4;
    filo(p, x);
    let q = Rect::new(x + 7, r.y + 6, b, b);
    let su = p.tocco(q) as usize;
    p.rrect(q, b / 2, [0, th.hover, th.sel_soft][su]);
    draw_sym(p, ic, Sym::Close, q.centered(10, 10), if su > 0 { th.text } else { th.text2 });
    v.push((q, s.lascia));
    v.push((r, 0));
    v
}

/// Gli strumenti accanto alla scelta (bibbia, «Strumenti accanto alla scelta»): sopra `sel`, sotto se sopra non
/// c'è posto, e mai fuori dal foglio.
fn accanto(p: &mut Painter, ic: &mut Icons, s: &crate::app::Scelti, sel: Rect, th: &Theme) -> alloc::vec::Vec<(Rect, u16)> {
    let h = if th.row_h >= 44 { 48 } else { th.fs * 34 / 13 };
    let (fs, b, seg, filo) = (th.fs, h - 8, th.fs * 16 / 13, 11);
    let w = 6 + s.verbi.iter().map(|m| if m.label.is_empty() { filo } else { b + 2 }).sum::<i32>();
    let a = s.area.inset(8);
    let y = [sel.y - h - 8, sel.b() + 8].into_iter().find(|&y| y >= a.y && y + h <= a.b()).unwrap_or(a.y);
    let r = Rect::new((sel.cx() - w / 2).min(a.r() - w).max(a.x), y, w, h);
    p.shadow(r, 10, 14, 3, rgba(th.shadow, if th.dark { 150 } else { 90 }));
    p.rrect(r, 10, th.window);
    p.stroke(r, 10, 1, th.sep);
    _ = p.tocco(r);
    let (mut x, mut v) = (r.x + 4, alloc::vec::Vec::new());
    for m in &s.verbi {
        if m.label.is_empty() {
            p.fill(Rect::new(x + filo / 2 - 1, r.cy() - 8, 1, 16), th.sep);
            x += filo;
            continue;
        }
        let q = Rect::new(x, r.y + 4, b, b);
        let su = if m.enabled { p.tocco(q) as usize } else { 0 };
        p.rrect(q, 7, if m.checked { th.sel_soft } else { [0, th.hover, th.sel_soft][su] });
        let ink = if !m.enabled { th.spento } else if m.checked { th.accent } else { th.text };
        match m.sym {
            Some(sy) => draw_sym(p, ic, sy, q.centered(seg, seg), ink),
            None => {
                // La lettera come verrà il testo: grassa, inclinata, col filo sotto.
                let (l, k) = (m.label.chars().take(1).collect::<String>(), m.key.chars().last());
                let (peso, dim) = (if k == Some('B') { Weight::Bold } else { Weight::Regular }, fs * 15 / 13);
                let lw = p.text_w_ex(dim, &l, crate::text::Face::Ui, peso);
                p.slant = if k == Some('I') { 200 } else { 0 };
                p.text_raw(q.cx() - lw / 2, q.cy() - dim * 5 / 8, dim, &l, ink, crate::text::Face::Ui, peso);
                p.slant = 0;
                if k == Some('U') {
                    p.fill(Rect::new(q.cx() - lw / 2, q.cy() + dim / 2 + 1, lw, 1), ink);
                }
            }
        }
        if m.enabled {
            v.push((q, m.id));
        }
        x += b + 2;
    }
    v.push((r, 0));
    v
}

/// Alta quanto serve alla fascia, col suo margine.
pub fn fascia_h(th: &Theme) -> i32 {
    th.fs * 40 / 13 + 12
}

/// Fascia sotto il titolo (bibbia, «Fascia»): in `r` meno 6 di margine, angolo 14. Ritorna il pulsante e la ×.
pub fn fascia(p: &mut Painter, ic: &mut Icons, r: Rect, f: &crate::app::Fascia, th: &Theme) -> [Rect; 2] {
    let (r, fs) = (r.inset(6), th.fs);
    p.rrect(r, 14, if f.avviso { mix(th.window, th.yellow, 46) } else { fade(th.accent, if th.dark { 41 } else { 31 }) });
    let mut fine = r.r() - 8;
    let mut x = Rect::default();
    if f.chiudi.is_some() {
        x = Rect::new(fine - 24, r.cy() - 12, 24, 24);
        let su = p.tocco(x) as usize;
        p.circle(x.cx(), x.cy(), 12, [0, th.hover, th.sel_soft][su]);
        draw_sym(p, ic, Sym::Close, x.inset(7), if su > 0 { th.text } else { th.text2 });
        fine = x.x - 6;
    }
    let mut b = Rect::default();
    if let Some((v, _, peso)) = &f.verbo {
        let w = p.text_w(fs, v) + 28;
        b = Rect::new(fine - w, r.y + 6, w, r.h - 12);
        tasto(p, b, v, *peso, false, th);
        fine = b.x - 10;
    }
    draw_sym(p, ic, f.sym, Rect::new(r.x + 14, r.cy() - fs * 5 / 8, fs * 5 / 4, fs * 5 / 4), if f.avviso { th.text } else { th.accent });
    let tx = r.x + 24 + fs * 5 / 4;
    // Dove è stretto la frase va su due righe piccole, mai fuori dalla fascia.
    let testo = crate::lang::tr(&f.testo);
    if p.text_w(fs, testo) <= fine - tx {
        p.text(tx, r.cy() - fs * 5 / 8, fs, testo, th.text);
    } else {
        let righe = a_capo(p, th.fs_small, testo, fine - tx);
        let (n, lh) = (righe.len().min(2) as i32, th.fs_small * 5 / 4 + 1);
        for (k, l) in righe.iter().take(2).enumerate() {
            p.text_fit(tx, r.cy() - n * lh / 2 + k as i32 * lh, th.fs_small, l, th.text, fine - tx, Weight::Regular);
        }
    }
    [b, x]
}

/// Quando non c'è niente (bibbia, «Vuoto»): il segno in un tondo, che cosa manca, una frase che dice che cosa
/// succede qui e, se c'è, un tasto solo per cominciare. Dove è basso resta senza segno. Ritorna il tasto.
pub fn vuoto(p: &mut Painter, ic: &mut Icons, r: Rect, s: Sym, titolo: &str, frase: &str, azione: Option<&str>, th: &Theme) -> Rect {
    let Some(a) = azione.map(crate::lang::tr) else {
        vuoto_in(p, Some(ic), r, Some(s), titolo, frase, false, th);
        return Rect::default();
    };
    let bh = th.fs * 32 / 13;
    let y = vuoto_in(p, Some(ic), Rect::new(r.x, r.y, r.w, r.h - bh - 12), Some(s), titolo, frase, false, th);
    let w = p.text_w_ex(th.fs, a, crate::text::Face::Ui, Weight::Bold) + 36;
    let b = Rect::new(r.cx() - w / 2, y + 12, w, bh);
    tasto(p, b, a, Peso::Principale, false, th);
    b
}

/// Segno, titolo e frase del vuoto, in mezzo a `r` o in fondo (`giu`). Torna dove finiscono.
pub(crate) fn vuoto_in(p: &mut Painter, ic: Option<&mut Icons>, r: Rect, s: Option<Sym>, titolo: &str, frase: &str, giu: bool, th: &Theme) -> i32 {
    let (fs, fp) = (th.fs, th.fs_small);
    let righe = if frase.is_empty() { alloc::vec::Vec::new() } else { a_capo(p, fp, crate::lang::tr(frase), (r.w - 32).min(fp * 26)) };
    let lh = fp * 3 / 2;
    let testo = fs * 3 / 2 + righe.len() as i32 * lh;
    let segno = s.zip(ic).filter(|_| r.h >= testo + 90);
    let alto = testo + if segno.is_some() { fs * 4 + 10 } else { 0 };
    let mut y = if giu { r.b() - alto } else { r.cy() - alto / 2 };
    if let Some((s, ic)) = segno {
        let d = fs * 4;
        p.circle(r.cx(), y + d / 2, d / 2, 0x1200_0000 | th.text & 0xFF_FFFF); // Un velo: si vede anche su un'isola.
        draw_sym(p, ic, s, Rect::new(r.cx() - d / 4, y + d / 4, d / 2, d / 2), th.text3);
        y += d + 10;
    }
    p.text_center(Rect::new(r.x, y, r.w, fs * 3 / 2), fs, crate::lang::tr(titolo), th.text, Weight::Bold);
    y += fs * 3 / 2;
    for l in &righe {
        p.text_center(Rect::new(r.x, y, r.w, lh), fp, l, th.text2, Weight::Regular);
        y += lh;
    }
    y
}

/// Fuoco della tastiera su celle in ordine di lettura (griglie ed elenchi; console e PSP senza
/// puntatore). La prima freccia lo mostra, le altre lo muovono: su e giù alla riga vicina, nella
/// colonna più vicina. `None`: tasto non usato; `Some(Some(t))`: Invio su `t`.
pub fn focus<T: Copy>(kb: &mut Option<usize>, cells: &[(T, Rect)], k: Key, scroll: &mut i32, view: Rect, total: i32) -> Option<Option<T>> {
    let n = cells.len();
    let Some(i) = kb.filter(|_| n > 0).map(|i| i.min(n - 1)) else {
        *kb = (n > 0 && k != Key::Enter).then_some(0);
        return kb.map(|_| None);
    };
    let c = |j: usize| cells[j].1;
    let j = match k {
        Key::Enter => return Some(Some(cells[i].0)),
        Key::Left => i.saturating_sub(1),
        Key::Right => (i + 1).min(n - 1),
        _ => {
            let y = if k == Key::Down { (i..n).map(|j| c(j).y).find(|&y| y > c(i).y) } else { (0..i).rev().map(|j| c(j).y).find(|&y| y < c(i).y) };
            y.and_then(|y| (0..n).filter(|&j| c(j).y == y).min_by_key(|&j| (c(j).x - c(i).x).abs())).unwrap_or(i)
        }
    };
    let r = c(j);
    *kb = Some(j);
    *scroll = (*scroll + if r.y < view.y { r.y - view.y - 48 } else { (r.b() + 48 - view.b()).max(0) }).clamp(0, (total - view.h).max(0));
    Some(None)
}

#[cfg(test)]
mod campo_tests {
    use super::*;
    #[test]
    fn il_campo_sceglie_e_sostituisce() {
        let mut t = TextField::new("ciao mondo");
        let sh = Mods { shift: true, ..Mods::NONE };
        t.key(Key::Left, sh);
        t.key(Key::Left, sh);
        assert_eq!(t.scelto().as_deref(), Some("do"));
        t.key(Key::Char('X'), Mods::NONE);
        assert_eq!(t.text, "ciao monX");
        t.key(Key::Char('a'), Mods { ctrl: true, ..Mods::NONE });
        assert_eq!(t.scelto().as_deref(), Some("ciao monX"));
        t.key(Key::Backspace, Mods::NONE);
        assert_eq!(t.text, "");
        t.set("uno due");
        t.key(Key::Left, Mods { ctrl: true, shift: true, ..Mods::NONE });
        assert_eq!(t.scelto().as_deref(), Some("due"));
    }

    #[test]
    fn il_campo_annulla_a_parole() {
        let (ctrl, su) = (Mods { ctrl: true, ..Mods::NONE }, Mods { ctrl: true, shift: true, ..Mods::NONE });
        let mut t = TextField::new("casa");
        let mut passi = |t: &mut TextField, k: Key, m: Mods| {
            t.key(k, m);
            t.text.clone()
        };
        for c in " bella mia".chars() {
            t.key(Key::Char(c), Mods::NONE);
        }
        t.key(Key::Backspace, TUTTO);
        assert_eq!(t.text, "");
        let v: alloc::vec::Vec<String> = (0..5).map(|_| passi(&mut t, Key::Char('z'), ctrl)).collect();
        assert_eq!(v, ["casa bella mia", "casa bella ", "casa bella", "casa ", "casa"]);
        assert_eq!((passi(&mut t, Key::Char('Z'), su), t.cur), ("casa ".into(), 5));
        assert_eq!(passi(&mut t, Key::Char('y'), ctrl), "casa bella");
        // Scrivere dopo aver annullato: quel che c'era dopo non torna.
        t.key(Key::Char('!'), Mods::NONE);
        assert!(!t.key(Key::Char('y'), ctrl) && t.text == "casa bella!");
        // Un testo messo dall'app ricomincia da capo; le password non si segnano.
        t.set("nuovo");
        assert!(!t.key(Key::Char('z'), ctrl));
        t.vista.borrow_mut().segreto = true;
        t.key(Key::Char('x'), Mods::NONE);
        assert!(!t.key(Key::Char('z'), ctrl) && t.text == "nuovox");
    }
}

#[cfg(test)]
mod campo_parole_tests {
    use super::*;
    #[test]
    fn alt_cancella_la_parola() {
        let alt = Mods { alt: true, ..Mods::NONE };
        let mut t = TextField::new("uno due tre");
        t.key(Key::Backspace, alt);
        assert_eq!(t.text, "uno due ");
        t.key(Key::Left, alt);
        t.key(Key::Delete, alt);
        assert_eq!(t.text, "uno  ");
        t.key(Key::Home, Mods::NONE);
        t.key(Key::Backspace, Mods { ctrl: true, shift: true, ..Mods::NONE });
        assert_eq!(t.text, "");
        // Con una scelta Ctrl+Canc toglie quella, non una parola.
        t.set("uno due tre");
        (t.anc, t.cur) = (Some(0), 2);
        t.key(Key::Delete, Mods { ctrl: true, ..Mods::NONE });
        assert_eq!(t.text, "o due tre");
    }
}
