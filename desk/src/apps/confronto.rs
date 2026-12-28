//! Il Confronto (bibbia, «Il linguaggio delle app»): com'era e com'è, riga per riga. Tolto in rosso, aggiunto in
//! verde, le parole esatte più forti; ogni pezzo si riporta da solo. Due colonne se c'è posto, se no una. Senza
//! confronto (`solo`) è il testo di una versione, col segno accanto alle righe diverse da adesso.
use crate::diff::{diff, parole, Pezzo};
use crate::fs::Kind;
use crate::geom::{fade, Rect};
use crate::icons::{Icons, Sym};
use crate::lang::{say, tr};
use crate::paint::Painter;
use crate::text::{Face, Weight};
use crate::theme::Theme;
use crate::ui;
use alloc::{collections::BTreeSet, format, string::String, vec::Vec};
use haiku_carta::rich::{self, Segno, HEAD, RUN_B, RUN_C, RUN_U};

/// Righe uguali che restano intorno a un pezzo; da `PIEGA` in su le altre si piegano.
const INTORNO: usize = 3;
const PIEGA: usize = 4;
/// Quanto sta fra le due colonne, dove compare «Riporta».
const CANALE: i32 = 40;

/// Di che righe è fatto un documento.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Tipo {
    #[default]
    Testo,
    Carta,
    Celle,
    /// Le diapositive: si guardano e basta.
    Punti,
}

/// Di che righe è fatto un documento, dal genere e dal nome; `None` se non è fatto di righe.
pub fn tipo(k: &Kind, nome: &str) -> Option<Tipo> {
    let fine = |e: &str| nome.to_ascii_lowercase().ends_with(e);
    match k {
        Kind::Text(_) if fine(".canvas") || fine(".hbase") => None,
        Kind::Text(_) | Kind::Office(_) if fine(".csv") => Some(Tipo::Celle),
        Kind::Text(_) | Kind::Code(_) => Some(Tipo::Testo),
        Kind::Rich(_) => Some(Tipo::Carta),
        Kind::Office(_) if fine(".pptx") => Some(Tipo::Punti),
        _ => None,
    }
}

/// Le righe di un documento, ognuna bastante a se stessa.
pub fn righe(k: &Kind, nome: &str) -> Option<(Vec<String>, Tipo)> {
    let t = tipo(k, nome)?;
    let taglia = |s: &str| s.split('\n').map(String::from).collect();
    let v = match k {
        Kind::Text(s) | Kind::Code(s) => taglia(s),
        Kind::Rich(s) => rich::righe(s),
        Kind::Office(b) if t == Tipo::Punti => taglia(&super::scena::testo(b)?),
        Kind::Office(b) => taglia(core::str::from_utf8(b).ok()?),
        _ => return None,
    };
    Some((v, t))
}

/// Il documento di nuovo intero, dello stesso genere di `come`.
fn intero(v: &[String], come: &Kind) -> Option<Kind> {
    Some(match come {
        Kind::Text(_) => Kind::Text(v.join("\n")),
        Kind::Code(_) => Kind::Code(v.join("\n")),
        Kind::Rich(_) => Kind::Rich(rich::da_righe(v)),
        Kind::Office(_) => Kind::Office(v.join("\n").into_bytes()),
        _ => return None,
    })
}

/// Una riga come si vede: le parole, il segno di ogni lettera (`RUN_*`), i colori.
#[derive(Default)]
struct Vista {
    s: String,
    segni: Vec<Segno>,
    colori: Vec<u32>,
}

fn vista(s: &str, tipo: Tipo) -> Vista {
    let s = s.trim_end_matches('\r');
    match tipo {
        Tipo::Carta => {
            let (l, rich::Rich { tags: t, runs: mut r, colori, .. }) = rich::decode(s);
            if t[0] & HEAD != 0 {
                r[0].iter_mut().for_each(|k| *k |= RUN_B);
            }
            Vista { s: l.into_iter().next().unwrap_or_default(), segni: r.swap_remove(0), colori }
        }
        // Fra una cella e l'altra un filo, non le virgole.
        Tipo::Celle => {
            let (mut o, mut dentro) = (String::new(), false);
            for c in s.chars() {
                match c {
                    '"' => dentro = !dentro,
                    ',' | ';' if !dentro => o.push_str("  │  "),
                    c => o.push(c),
                }
            }
            Vista { s: o, ..Default::default() }
        }
        _ => Vista { s: s.replace('\t', "    "), ..Default::default() },
    }
}

/// Una riga disegnata: le due metà (in `Confronto::a` e `b`) coi loro a capo, il pezzo di cui fa parte, o quante
/// righe uguali tiene piegate.
#[derive(Default)]
struct Riga {
    y: i32,
    h: i32,
    a: Option<(usize, Vec<usize>)>,
    b: Option<(usize, Vec<usize>)>,
    pezzo: Option<usize>,
    piega: usize,
}

#[derive(Default)]
pub struct Confronto {
    a: Vec<String>,
    b: Vec<String>,
    tipo: Tipo,
    pub pezzi: Vec<Pezzo>,
    /// Il pezzo scelto coi tasti o col clic.
    pub qui: usize,
    /// Le pieghe aperte: la prima riga di ognuna, in `b`.
    aperte: BTreeSet<usize>,
    righe: Vec<Riga>,
    /// Per quale larghezza (e se da solo) sono disposte le righe.
    per: (i32, bool, i32),
    alto: i32,
    pub giu: i32,
    area: Rect,
    /// Porta in vista il pezzo scelto al prossimo disegno.
    vai: bool,
    tondi: Vec<(Rect, usize)>,
}

impl Confronto {
    /// Com'era e com'è; falso se non sono righe da mettere accanto.
    pub fn metti(&mut self, era: Option<(Vec<String>, Tipo)>, ora: Option<(Vec<String>, Tipo)>) -> bool {
        let (giu, qui) = (self.giu, self.qui);
        *self = Confronto { giu, qui, ..Default::default() };
        let (Some((a, ta)), Some((b, tb))) = (era, ora) else { return false };
        if ta != tb {
            return false;
        }
        self.pezzi = diff(&a, &b);
        (self.a, self.b, self.tipo, self.qui) = (a, b, ta, qui.min(self.pezzi.len().saturating_sub(1)));
        true
    }

    /// Quante righe (o paragrafi) sono diverse, a parole.
    pub fn quante(&self) -> String {
        let n: usize = self.pezzi.iter().map(|p| (p[1] - p[0]).max(p[3] - p[2])).sum();
        match (self.tipo, n) {
            (_, 0) => tr("Uguale ad adesso").into(),
            (Tipo::Carta, 1) => tr("1 paragrafo diverso").into(),
            (Tipo::Carta, _) => say("% paragrafi diversi", "% paragraphs differ").replace('%', &format!("{n}")),
            (_, 1) => tr("1 riga diversa").into(),
            _ => say("% righe diverse", "% lines differ").replace('%', &format!("{n}")),
        }
    }

    pub fn si_riporta(&self) -> bool {
        self.tipo != Tipo::Punti
    }

    /// Il documento di adesso (`come`) col pezzo `k` com'era.
    pub fn riporta(&self, k: usize, come: &Kind) -> Option<Kind> {
        let p = self.pezzi.get(k).filter(|_| self.si_riporta())?;
        let mut v = self.b.clone();
        v.splice(p[2]..p[3], self.a[p[0]..p[1]].iter().cloned());
        intero(&v, come)
    }

    /// Il pezzo prima o dopo.
    pub fn passa(&mut self, d: i32) {
        if !self.pezzi.is_empty() {
            self.qui = (self.qui as i32 + d).clamp(0, self.pezzi.len() as i32 - 1) as usize;
            self.vai = true;
        }
    }

    pub fn scorri(&mut self, d: i32) {
        self.giu = (self.giu + d).clamp(0, (self.alto - self.area.h).max(0));
    }

    pub fn pagina(&self) -> i32 {
        self.area.h * 9 / 10
    }

    /// Un clic: il pezzo da riportare, se ha premuto il suo tasto; se no sceglie il pezzo o apre la piega.
    pub fn premi(&mut self, x: i32, y: i32) -> Option<usize> {
        if let Some(t) = self.tondi.iter().find(|t| t.0.contains(x, y)) {
            return Some(t.1);
        }
        let dy = y - self.area.y + self.giu;
        let r = self.righe.iter().find(|r| self.area.contains(x, y) && (r.y..r.y + r.h).contains(&dy))?;
        if r.piega > 0 {
            self.aperte.extend(r.b.as_ref().map(|b| b.0));
            self.per.0 = 0;
        }
        self.qui = r.pezzo.unwrap_or(self.qui);
        None
    }

    fn faccia(&self) -> Face {
        if matches!(self.tipo, Tipo::Testo | Tipo::Celle) { Face::Mono } else { Face::Ui }
    }

    /// Dove comincia e finisce ogni lettera di `v`, coi suoi grassetti.
    fn misura(&self, p: &mut Painter, fs: i32, v: &Vista) -> Vec<i32> {
        let mut o = alloc::vec![0];
        for (a, b, k) in tratti(&v.segni, v.s.chars().count()) {
            let da = o.last().copied().unwrap_or(0);
            let s: String = v.s.chars().skip(a).take(b - a).collect();
            o.extend(p.stops(fs, &s, self.faccia(), peso(k))[1..].iter().map(|x| da + x));
        }
        o
    }

    /// Le lettere da cui comincia ogni riga a capo, all'ultimo spazio se c'è.
    fn a_capo(&self, p: &mut Painter, fs: i32, s: &str, w: i32) -> Vec<usize> {
        let v = vista(s, self.tipo);
        let st = self.misura(p, fs, &v);
        let (mut o, mut spazio) = (alloc::vec![0], 0);
        for (i, c) in v.s.chars().enumerate() {
            let da = o[o.len() - 1];
            if i > da && st[i + 1] - st[da] > w && c != ' ' {
                o.push(if spazio > da { spazio } else { i });
            }
            if c == ' ' {
                spazio = i + 1;
            }
        }
        o
    }

    /// Dispone le righe nella larghezza `w`; `solo`: tutta la versione, senza l'altra e senza pieghe.
    fn disponi(&mut self, p: &mut Painter, w: i32, solo: bool, fs: i32) {
        if self.per == (w, solo, fs) {
            return;
        }
        self.per = (w, solo, fs);
        let (lh, due) = (fs * 20 / 13, !solo && w >= 620);
        // In una colonna sola a destra c'è il posto di «Riporta»; fra un paragrafo e l'altro un po' d'aria.
        let largo = colonna(w, due) - self.numeri(p, fs) - if due || solo { 8 } else { 40 };
        let aria = if self.tipo == Tipo::Carta { fs / 2 } else { 0 };
        let mut v: Vec<Riga> = Vec::new();
        let mut y = 8;
        let mut metti = |s: &Self, p: &mut Painter, a: Option<usize>, b: Option<usize>, pezzo: Option<usize>| {
            let mut capo = |t: &[String], i: Option<usize>| i.map(|i| (i, s.a_capo(p, fs, &t[i], largo)));
            let (a, b) = (capo(&s.a, a), capo(&s.b, b));
            let h = a.iter().chain(&b).map(|r| r.1.len() as i32).max().unwrap_or(1) * lh + aria;
            v.push(Riga { y, h, a, b, pezzo, piega: 0 });
            y += h;
            v.len() - 1
        };
        let (mut i, mut j) = (0, 0);
        let fine = [self.a.len(), self.a.len(), self.b.len(), self.b.len()];
        let mut pieghe = Vec::new();
        for (k, q) in self.pezzi.iter().chain([&fine]).enumerate() {
            // Le righe uguali fino al pezzo: vicino ai pezzi si vedono, le altre si piegano.
            let n = q[0] - i;
            let (su, giu) = (if k == 0 { 0 } else { INTORNO }, if k == self.pezzi.len() { 0 } else { INTORNO });
            let piega = if solo || self.pezzi.is_empty() || self.aperte.contains(&(j + su)) { 0 } else { n.saturating_sub(su + giu) };
            for t in 0..n {
                if piega >= PIEGA && (su..su + piega).contains(&t) {
                    if t == su {
                        let r = metti(self, p, None, Some(j + t), None);
                        pieghe.push((r, piega));
                    }
                    continue;
                }
                metti(self, p, if due || solo { Some(i + t) } else { None }, (!solo).then_some(j + t), None);
            }
            let (na, nb) = (q[1] - q[0], q[3] - q[2]);
            if k < self.pezzi.len() {
                if solo {
                    (0..na).for_each(|t| drop(metti(self, p, Some(q[0] + t), None, Some(k))));
                } else if due {
                    (0..na.max(nb)).for_each(|t| drop(metti(self, p, (t < na).then_some(q[0] + t), (t < nb).then_some(q[2] + t), Some(k))));
                } else {
                    (0..na).for_each(|t| drop(metti(self, p, Some(q[0] + t), None, Some(k))));
                    (0..nb).for_each(|t| drop(metti(self, p, None, Some(q[2] + t), Some(k))));
                }
            }
            (i, j) = (q[1], q[3]);
        }
        // Una piega è alta una riga e un po'.
        let (mut giu, mut p) = (0, pieghe.into_iter().peekable());
        for (n, r) in v.iter_mut().enumerate() {
            r.y += giu;
            if let Some((_, q)) = p.next_if(|q| q.0 == n) {
                giu += lh + 12 - r.h;
                (r.h, r.piega) = (lh + 12, q);
            }
        }
        (self.righe, self.alto) = (v, y + giu + 8);
    }

    /// Quanto prende il numero di riga, solo dove le righe si contano.
    fn numeri(&self, p: &mut Painter, fs: i32) -> i32 {
        if self.tipo != Tipo::Testo {
            return 16;
        }
        let n = format!("{}", self.a.len().max(self.b.len()));
        p.width_raw(fs - 2, &n, Face::Mono, Weight::Regular) + 22
    }

    /// Disegna in `r`; `dito`: il tasto «Riporta» si vede sempre, se no al passaggio e sul pezzo scelto.
    pub fn draw(&mut self, p: &mut Painter, ic: &mut Icons, r: Rect, th: &Theme, solo: bool, dito: bool) {
        self.area = r;
        let fs = th.fs;
        self.disponi(p, r.w, solo, fs);
        let lh = fs * 20 / 13;
        if core::mem::take(&mut self.vai) {
            let suo = |q: &&Riga| q.pezzo == Some(self.qui);
            if let (Some(a), Some(b)) = (self.righe.iter().find(suo), self.righe.iter().rev().find(suo)) {
                let (su, giu) = (a.y - 3 * lh - self.giu, b.y + b.h + 3 * lh - self.giu - r.h);
                self.giu += if giu > 0 { giu.min(su) } else { su.min(0) };
            }
        }
        self.scorri(0);
        self.tondi.clear();
        let old = p.clip_to(r);
        let (due, nw) = (!solo && r.w >= 620, self.numeri(p, fs));
        let aria = if self.tipo == Tipo::Carta { fs / 2 } else { 0 };
        let cw = colonna(r.w, due);
        // Dove comincia ogni pezzo, e quanto è alto.
        let mut blocchi: Vec<(usize, i32, i32)> = Vec::new();
        for q in &self.righe {
            let y = r.y + q.y - self.giu;
            if let Some(k) = q.pezzo {
                match blocchi.last_mut() {
                    Some(b) if b.0 == k => b.2 = y + q.h - b.1,
                    _ => blocchi.push((k, y, q.h)),
                }
            }
            if y > r.b() || y + q.h < r.y {
                continue;
            }
            if q.piega > 0 {
                let f = Rect::new(r.x + 8, y + 4, r.w - 16 - SEGNI, q.h - 8);
                let t = p.tocco(f);
                p.rrect(f, 7, if t > 0 { th.sel_soft } else { ui::incavo(th) });
                let s = say("% righe uguali", "% equal lines").replace('%', &format!("{}", q.piega));
                p.text_center(f, th.fs_small, &s, th.text2, Weight::Regular);
                continue;
            }
            let forti = q.pezzo.filter(|_| !solo).map_or(Default::default(), |k| self.forti(q, k));
            for (dx, meta, t, tinta, forti) in [(0, &q.a, &self.a, th.red, forti.0), (if due { cw + CANALE } else { 0 }, &q.b, &self.b, th.green, forti.1)] {
                let x = r.x + dx;
                let sua = q.pezzo.is_some() && !solo;
                let Some((i, capi)) = meta else {
                    // Il posto vuoto di fronte a righe che dall'altra parte non ci sono.
                    if sua && due {
                        p.fill(Rect::new(x, y, cw, q.h), fade(th.text, 8));
                    }
                    continue;
                };
                if sua {
                    p.fill(Rect::new(x, y, cw, q.h), fade(tinta, 26));
                } else if q.pezzo.is_some() {
                    p.fill(Rect::new(x, y, 3, q.h), th.accent);
                }
                if self.tipo == Tipo::Testo {
                    let n = format!("{}", i + 1);
                    let w = p.width_raw(fs - 2, &n, Face::Mono, Weight::Regular);
                    p.text_raw(x + nw - 10 - w, y + (lh - fs) / 2 + 1, fs - 2, &n, if sua { th.text2 } else { th.text3 }, Face::Mono, Weight::Regular);
                }
                let v = vista(&t[*i], self.tipo);
                let st = self.misura(p, fs, &v);
                let ink = |k: Segno| v.colori.get((((k & haiku_carta::rich::RUN_C) >> 3) as usize).wrapping_sub(1)).map_or(th.text, |&c| crate::geom::rgb(c));
                for (n, &da) in capi.iter().enumerate() {
                    let (a, x0) = (capi.get(n + 1).copied().unwrap_or(st.len() - 1), x + nw);
                    let ry = y + aria / 2 + n as i32 * lh;
                    for &(u, w) in &forti {
                        let (u, w) = (u.max(da), w.min(a));
                        if u < w {
                            p.rrect(Rect::new(x0 + st[u] - st[da] - 1, ry + 1, st[w] - st[u] + 2, lh - 2), 3, fade(tinta, 84));
                        }
                    }
                    for (u, w, k) in tratti(&v.segni, st.len() - 1) {
                        let (u, w) = (u.max(da), w.min(a));
                        if u < w {
                            let s: String = v.s.chars().skip(u).take(w - u).collect();
                            let x1 = x0 + st[u] - st[da];
                            p.text_raw(x1, ry + (lh - fs) / 2 - 1, fs, &s, ink(k), self.faccia(), peso(k));
                            if k & RUN_U != 0 {
                                p.fill(Rect::new(x1, ry + lh - 4, st[w] - st[u], 1), ink(k));
                            }
                        }
                    }
                }
            }
        }
        if !solo {
            for &(k, y, h) in &blocchi {
                let scelto = k == self.qui;
                let b = Rect::new(r.x, y, r.w - SEGNI, h);
                let caldo = p.tocco(b) > 0;
                if scelto {
                    p.fill(Rect::new(r.x, y, 3, h), th.accent);
                }
                if self.si_riporta() && (scelto || caldo || dito) && y < r.b() && y + h > r.y {
                    let x = if due { r.x + cw + CANALE / 2 } else { r.r() - SEGNI - 20 };
                    let t = Rect::new(x - 14, (y + (lh + aria) / 2).clamp(r.y + 16, (r.b() - 16).max(r.y + 16)) - 14, 28, 28);
                    let caldo = p.tocco(t) > 0;
                    p.circle(t.cx(), t.cy(), 15, th.window);
                    ui::tondo(p, Some(ic), t, if due { Sym::Forward } else { Sym::Undo }, if scelto { haiku_testo::draw::TONDO_PIENO } else { haiku_testo::draw::TONDO }, caldo, th);
                    p.nome(t, tr("Riporta questo pezzo"));
                    self.tondi.push((t, k));
                }
            }
        }
        // I pezzi in tutto il documento, accanto alla barra che scorre.
        if self.alto > r.h {
            for &(k, y, h) in &blocchi {
                let q = self.pezzi[k];
                let (y0, h) = (r.y + (y - r.y + self.giu) * r.h / self.alto, (h * r.h / self.alto).max(3));
                let c = if solo { th.accent } else if q[0] == q[1] { th.green } else if q[2] == q[3] { th.red } else { th.accent };
                p.fill(Rect::new(r.r() - 4, y0, 3, h), c);
            }
            ui::scrollbar(p, Rect::new(r.x, r.y, r.w - 5, r.h), self.alto, r.h, self.giu, th);
        }
        p.restore(old);
    }

    /// Le lettere cambiate nelle due metà di una riga del pezzo `k`: solo se qualche parola è rimasta, se no è
    /// un'altra riga.
    fn forti(&self, q: &Riga, k: usize) -> (Vec<(usize, usize)>, Vec<(usize, usize)>) {
        let z = self.pezzi[k];
        let i = q.a.as_ref().map(|a| a.0 - z[0]).or(q.b.as_ref().map(|b| b.0 - z[2])).unwrap_or(0);
        if z[0] + i >= z[1] || z[2] + i >= z[3] {
            return Default::default();
        }
        let (a, b) = (vista(&self.a[z[0] + i], self.tipo).s, vista(&self.b[z[2] + i], self.tipo).s);
        let (pa, pb) = (parole(&a), parole(&b));
        fn nude<'a>(v: &[(&'a str, usize, usize)]) -> Vec<&'a str> {
            v.iter().map(|p| p.0).collect()
        }
        let d = diff(&nude(&pa), &nude(&pb));
        let peso = |v: &[(&str, usize, usize)]| v.iter().filter(|p| p.0.chars().any(char::is_alphanumeric)).map(|p| p.2 - p.1).sum::<usize>();
        let diverse: usize = d.iter().map(|q| peso(&pa[q[0]..q[1]])).sum();
        if (peso(&pa) - diverse) * 3 < peso(&pa).max(peso(&pb)) {
            return Default::default();
        }
        let lato = |v: &[(&str, usize, usize)], t: usize| {
            let mut o: Vec<(usize, usize)> = Vec::new();
            for q in d.iter().filter(|q| q[t] < q[t + 1]) {
                let (da, a) = (v[q[t]].1, v[q[t + 1] - 1].2);
                // Due parole cambiate di fila sono un segno solo.
                match o.last_mut() {
                    Some(u) if da <= u.1 + 1 => u.1 = a,
                    _ => o.push((da, a)),
                }
            }
            o
        };
        (lato(&pa, 0), lato(&pb, 2))
    }

    /// I tasti «Riporta» in vista e i loro pezzi, per le prove.
    pub fn tondi(&self) -> &[(Rect, usize)] {
        &self.tondi
    }
}

/// Il posto dei segni e della barra a destra.
const SEGNI: i32 = 12;

fn colonna(w: i32, due: bool) -> i32 {
    if due { (w - SEGNI - CANALE) / 2 } else { w - SEGNI }
}

fn peso(k: Segno) -> Weight {
    if k & RUN_B != 0 { Weight::Bold } else { Weight::Regular }
}

/// I tratti con lo stesso segno: da, a, segno. Senza segni è un tratto solo.
fn tratti(segni: &[Segno], n: usize) -> Vec<(usize, usize, Segno)> {
    let k = |i: usize| segni.get(i).copied().unwrap_or(0) & (RUN_B | RUN_U | RUN_C);
    let mut v: Vec<(usize, usize, Segno)> = Vec::new();
    for i in 0..n {
        match v.last_mut() {
            Some(t) if t.2 == k(i) => t.1 = i + 1,
            _ => v.push((i, i + 1, k(i))),
        }
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    fn di(a: &str, b: &str) -> Confronto {
        let mut c = Confronto::default();
        assert!(c.metti(righe(&Kind::Text(a.into()), "a.txt"), righe(&Kind::Text(b.into()), "b.txt")));
        c
    }

    #[test]
    fn un_pezzo_alla_volta() {
        let (a, b) = ("uno\ndue\ntre\nquattro", "uno\nDUE\ntre\nquattro\ncinque");
        let c = di(a, b);
        assert_eq!((c.pezzi.len(), c.quante().as_str()), (2, "2 righe diverse"));
        let k = c.riporta(0, &Kind::Text(b.into()));
        assert_eq!(k, Some(Kind::Text("uno\ndue\ntre\nquattro\ncinque".into())));
        assert_eq!(c.riporta(1, &Kind::Text(b.into())), Some(Kind::Text("uno\nDUE\ntre\nquattro".into())));
        assert_eq!(c.riporta(2, &Kind::Text(b.into())), None);
        // Generi diversi non si confrontano; le celle senza virgole.
        assert!(!Confronto::default().metti(righe(&Kind::Text(a.into()), "a.txt"), righe(&Kind::Rich("@a".into()), "a.hdoc")));
        assert_eq!(vista("a,\"b,c\",d\r", Tipo::Celle).s, "a  │  b,c  │  d");
    }

    #[test]
    fn le_parole_cambiate() {
        let c = di("il gatto nero dorme", "il gatto bianco dorme");
        let q = Riga { a: Some((0, alloc::vec![0])), pezzo: Some(0), ..Default::default() };
        assert_eq!(c.forti(&q, 0), (alloc::vec![(9, 13)], alloc::vec![(9, 15)]));
        let c = di("tutta un'altra cosa", "niente che le somigli");
        assert_eq!(c.forti(&q, 0), Default::default());
    }

    #[test]
    fn le_righe_uguali_si_piegano() {
        let a: Vec<String> = (0..40).map(|i| format!("riga {i}")).collect();
        let mut b = a.clone();
        b[20] = "cambiata".into();
        let mut c = di(&a.join("\n"), &b.join("\n"));
        let (mut px, mut fonts) = (alloc::vec![0u32; 4], crate::text::Fonts::new());
        let mut p = Painter::new(&mut px, 2, 2, 2, 256, Some(&mut fonts));
        c.disponi(&mut p, 800, false, 13);
        assert_eq!(c.righe.iter().filter(|r| r.piega > 0).map(|r| r.piega).collect::<Vec<_>>(), [17, 16]);
        assert_eq!(c.righe.len(), 2 + 6 + 1);
        c.aperte.insert(0);
        c.per.0 = 0;
        c.disponi(&mut p, 800, false, 13);
        assert_eq!(c.righe.len(), 20 + 1 + 3 + 1);
        // In una colonna il pezzo sono due righe, prima com'era e poi com'è; da solo, tutta la versione.
        c.aperte.clear();
        c.disponi(&mut p, 400, false, 13);
        assert_eq!(c.righe.iter().filter(|r| r.pezzo.is_some()).count(), 2);
        c.disponi(&mut p, 800, true, 13);
        assert_eq!(c.righe.len(), 40);
        assert!(c.righe.windows(2).all(|w| w[0].y + w[0].h == w[1].y));
    }
}
