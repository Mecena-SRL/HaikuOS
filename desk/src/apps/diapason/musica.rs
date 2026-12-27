//! Il pannello «Musicisti»: chi suona una traccia, quanto forte e quanto ricco pezzo per pezzo, e la batteria vista
//! dall'alto, con la sua battuta attorno a ogni tamburo. Quanto forte si tira anche sulla traccia: è la stessa cosa.
use super::*;
use crate::banco::{Banco, CAPO};
use crate::geom::{fade, mix, rgb, sinf, Color};
use crate::icons::{draw_sym, Sym};
use crate::text::{Face, Weight};
use suite::diapason::musicisti::{nome, tamburo, Tuoi, TAMBURI};
use suite::diapason::{drummers, gen::Suona as Stile, Note, HATS, KICK, PERC, TOMS};

/// Le voci del menu, da qui in poi: chi suona, e la traccia di cui si parla.
pub(super) const MUSICISTI: u16 = 4654;
const IDEA: u16 = 4655;
const IN_NOTE: u16 = 4656;
const SUONO_IO: u16 = 4657;
const RULLATE: u16 = 4658;
const CHI: u16 = 4660;
const DI: u16 = 4680;
pub(super) const FINE: u16 = DI + 63;

/// Quanto è alto chi suona, nell'elenco, e quanto è largo l'elenco.
const ALTO: i32 = 46;
const GENTE: i32 = 210;
const SCURO: Color = rgb(0x0E141C);
/// Dove sta ogni tamburo di `TAMBURI` (centro, raggio, se è un piatto) in un disegno di 700 per 344.
pub(super) const POSTI: [(i32, i32, i32, bool); 9] =
    [(370, 232, 77, false), (204, 236, 54, false), (58, 212, 55, true), (296, 94, 44, false), (424, 90, 49, false), (540, 222, 59, false), (150, 80, 64, true), (592, 88, 69, true), (662, 236, 34, true)];

/// Che cosa si preme.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Cosa {
    /// Una persona dell'elenco, o chi scrive.
    Chi(u8),
    Io,
    Gente,
    /// La traccia di cui si parla, e chi la suona: aprono un menu.
    Traccia,
    Suona,
    Rullate,
    /// Un pezzo nel quadrato, e la sua linea sulla traccia.
    Punto(usize),
    Linea(usize, usize),
    /// Un tamburo, e un suo colpo.
    Tamburo(usize),
    Colpo(usize, u32),
    /// Un numero nel pannello di lato (`NUMERI`), una parte della batteria, ciò che chi suona ascolta.
    Numero(u8),
    Parte(u8),
    Segue,
    Spazio,
    Togli,
    Idea,
    Note,
}

/// I numeri che si tirano nel pannello di lato.
const NUMERI: [&str; 4] = ["Forza", "Ricchezza", "Dondolio", "Un po' indietro"];

/// Quello che si vede, contato una volta finché non cambia: di che brano, che pezzo, che battuta, come è suonato.
#[derive(Default)]
pub(super) struct Musica {
    di: Option<(u32, Pezzo, u32, Body)>,
    note: Vec<Note>,
    pub colpi: [Vec<u8>; 9],
    /// Il quadrato, e quanto è sceso l'elenco.
    campo: Rect,
    giu: i32,
    /// Chi era scelto: cambiando, l'elenco va da lui.
    chi: Option<u8>,
}

/// Una riga che si accende e si spegne.
fn spunta(p: &mut Painter, b: &Banco, r: Rect, s: &str, su: bool, z: Cosa) -> (Rect, Zona) {
    b.testo(p, r, 1, s, b.ink2, false);
    let punto = Rect::new(r.r() - 8, r.y + 9, 8, 8);
    if su { p.rrect(punto, 4, b.accento) } else { p.stroke(punto, 4, 1, b.ink3) }
    (r, Zona::Musi(z))
}

/// Dove sta la batteria dentro `r`: l'angolo, e quanto è grande.
pub(super) fn posto_batteria(r: Rect) -> (f32, f32, f32) {
    let k = (r.h as f32 / 344.0).min(r.w as f32 / 750.0);
    (r.cx() as f32 - 349.0 * k, r.cy() as f32 - 168.0 * k, k)
}
/// Il tamburo `i` visto dall'alto (centro e raggio), col suo nome; `luce` quanto è appena stato colpito.
#[allow(clippy::too_many_arguments)]
pub(super) fn pelle(p: &mut Painter, b: &Banco, i: usize, (x, y, rag): (f32, f32, f32), piatto: bool, col: Color, luce: u32, vivo: bool) {
    let (cx, cy, rr) = (x as i32, y as i32, rag as i32);
    let velo = |c: Color| if vivo { c } else { mix(b.incavo, c, 90) };
    if piatto {
        p.circle(cx, cy, rr, velo(mix(b.carta, col, (97 + luce).min(255))));
        p.ring(cx, cy, rr, 1, velo(col));
        for q in [0.82f32, 0.64, 0.46, 0.28] {
            p.ring(cx, cy, (rag * q) as i32, 1, velo(mix(b.carta, col, 150)));
        }
        p.circle(cx, cy, rr / 12, velo(col));
    } else {
        p.circle(cx, cy, rr + 3, velo(b.ink3));
        p.circle(cx, cy, rr - 2, velo(mix(b.viva, col, (luce * 3 / 2).min(255))));
        p.ring(cx, cy, rr - 9, 1, velo(b.linea));
    }
    let ty = if piatto { cy + (rag * 0.52) as i32 } else { cy - 9 };
    let pt = b.t[if rag < POSTI[i].2 as f32 * 0.8 { 0 } else { 2 }];
    p.center_ex(Rect::new(cx - rr - 10, ty, 2 * rr + 20, 18), pt, TAMBURI[i].0, if vivo { b.ink } else { b.ink3 }, Face::Ui, Weight::Regular);
}

impl Diapason {
    /// Si stanno guardando i musicisti.
    pub(super) fn con_musica(&self) -> bool {
        self.sotto() == Some(2) || self.sotto() == Some(0) && self.passi_su()
    }
    /// Il pezzo di cui si parla: quello scelto sulla traccia, quello dov'è la testina, o il primo suonato da qualcuno.
    pub(super) fn parte(&self) -> Option<Pezzo> {
        let v = &self.song.tracks.get(self.traccia)?.regions;
        let passi = self.passi_su();
        let suona = |i: usize| v[i].body.chi().is_some() || passi && matches!(v[i].body, Body::Midi(_));
        let scelto = self.scelti.iter().find(|p| p.0 == self.traccia && suona(p.1)).map(|p| p.1);
        let qui = || (0..v.len()).find(|&i| suona(i) && (v[i].at..v[i].end()).contains(&self.testina));
        scelto.or_else(qui).or_else(|| (0..v.len()).find(|&i| suona(i))).map(|i| (self.traccia, i))
    }
    /// La battuta del pezzo che si guarda: dov'è la testina, o la prima.
    pub(super) fn battuta(&self, q: Pezzo) -> u32 {
        let r = &self.song.tracks[q.0].regions[q.1];
        if (r.at..r.end()).contains(&self.testina) { (self.testina - r.at) / self.song.bar() } else { 0 }
    }
    fn conta_musica(&mut self, q: Pezzo) {
        let di = (self.versione, q, self.battuta(q), self.song.tracks[q.0].regions[q.1].body.clone());
        if self.mus.di.as_ref() != Some(&di) {
            self.mus.colpi = self.song.colpi(q, di.2);
            self.mus.note = self.song.suonate(q);
            self.mus.di = Some(di);
        }
    }

    // ------------------------------------------------------------ il disegno

    pub(super) fn pannello_musica(&mut self, cx: &mut Ctx, p: &mut Painter, b: &Banco, r: Rect) {
        p.fill(r, b.carta);
        let (testa, corpo) = r.split_top(CAPO);
        let fine = self.schede(p, b, testa);
        let Some(tr) = self.song.tracks.get(self.traccia) else { return };
        let (nome_t, gente, col) = (tr.name.clone(), tr.gente(), vista::aspetto(tr).1);
        if self.facile {
            self.testa_musica(p, b, Rect::new(fine + 20, r.y, r.r() - fine - 20, CAPO), self.parte());
        } else if r.r() - 220 > fine {
            // Il nome di una traccia lo dà chi scrive: non si traduce.
            let w = p.width_raw(b.t[1], &nome_t, Face::Ui, Weight::Regular).min(160);
            let x = r.r() - 14 - 14 - w;
            b.vero(p, Rect::new(x, r.y, w + 2, CAPO), 1, &nome_t, b.ink, false);
            draw_sym(p, cx.icons, Sym::ChevronDown, Rect::new(r.r() - 24, r.y + CAPO / 2 - 5, 10, 10), b.ink3);
            let x = b.destra(p, Rect::new(x - 110, r.y, 102, CAPO), 1, "Chi suona", b.ink2);
            self.zone.push((Rect::new(x, r.y, r.r() - x, CAPO), Zona::Musi(Cosa::Traccia)));
        }
        p.fill(corpo, b.incavo);
        if gente.is_empty() || corpo.h < 120 {
            b.testo(p, Rect::new(r.x + 16, corpo.y + 8, r.w - 32, 24), 1, "Scegli una traccia di batteria, basso, chitarra o tastiere: qui si vede chi la suona.", b.ink3, false);
            return;
        }
        let q = self.parte();
        let elenco = if corpo.w >= 820 { GENTE } else { 0 };
        // Quanto forte e quanto ricco lo si chiede a chi c'è.
        let lato = if q.is_some_and(|q| self.song.tracks[q.0].regions[q.1].body.chi().is_some()) { (corpo.h - 28).min(340).min(corpo.w * 2 / 5) } else { -28 };
        let mezzo = Rect::new(corpo.x + elenco, corpo.y, corpo.w - elenco - lato - 28, corpo.h);
        if elenco > 0 {
            self.elenco(p, b, Rect::new(corpo.x, corpo.y, elenco - 1, corpo.h), &gente);
            p.fill(Rect::new(mezzo.x - 1, corpo.y, 1, corpo.h), b.giunto);
        }
        let old = p.clip_to(mezzo);
        match q {
            Some(q) => {
                self.conta_musica(q);
                if self.passi_su() {
                    let colpi = core::mem::take(&mut self.mus.colpi);
                    self.passi(p, b, mezzo, q, &colpi, col);
                    self.mus.colpi = colpi;
                } else if matches!(self.song.tracks[q.0].regions[q.1].body, Body::Drums(_)) { self.dall_alto(p, b, mezzo, q, col) } else { self.la_sua_parte(p, b, mezzo, q, col) }
            }
            None => {
                let y = mezzo.cy() - 26;
                p.center_ex(Rect::new(mezzo.x, y, mezzo.w, 24), b.t[2], "Adesso la suoni tu", b.ink, Face::Ui, Weight::Bold);
                p.center_ex(Rect::new(mezzo.x, y + 24, mezzo.w, 20), b.t[1], "Scegli chi la suona al posto tuo: i pezzi restano dove sono.", b.ink3, Face::Ui, Weight::Regular);
            }
        }
        p.restore(old);
        if lato < 0 {
            return;
        }
        let destra = Rect::new(mezzo.r(), corpo.y, corpo.r() - mezzo.r(), corpo.h);
        p.fill(destra, b.carta);
        p.fill(Rect::new(destra.x, destra.y, 1, destra.h), b.giunto);
        self.quadrato(p, b, Rect::new(destra.cx() - lato / 2, destra.cy() - lato / 2, lato, lato), q, col);
    }

    /// Chi può suonare la traccia, uno per riga; in fondo chi scrive.
    fn elenco(&mut self, p: &mut Painter, b: &Banco, r: Rect, gente: &[(u8, &'static str, &'static str)]) {
        p.fill(r, b.carta);
        let chi = self.song.tracks[self.traccia].chi();
        if core::mem::replace(&mut self.mus.chi, chi) != chi {
            let y = gente.iter().position(|g| Some(g.0) == chi).unwrap_or(gente.len()) as i32 * ALTO;
            self.mus.giu = self.mus.giu.clamp(y + 2 * ALTO - r.h, y - ALTO / 2);
        }
        self.mus.giu = self.mus.giu.clamp(0, ((gente.len() as i32 + 1) * ALTO + 12 - r.h).max(0));
        self.zone.push((r, Zona::Musi(Cosa::Gente)));
        let old = p.clip_to(r);
        let righe = gente.iter().map(|&(i, n, d)| (Cosa::Chi(i), n, d, chi == Some(i))).chain([(Cosa::Io, "Suono io", "dalla tastiera o dai pad", chi.is_none())]);
        for (k, (z, n, d, su)) in righe.enumerate() {
            let q = Rect::new(r.x, r.y + 6 + k as i32 * ALTO - self.mus.giu, r.w, ALTO);
            if q.b() < r.y || q.y > r.b() {
                continue;
            }
            if su || p.tocco(q) > 0 {
                p.fill(q, if su { fade(b.accento, 40) } else { b.riga });
            }
            let t = Rect::new(q.x + 16, q.y + 7, q.w - 24, 18);
            if z == Cosa::Io { b.testo(p, t, 2, n, b.ink, su) } else { b.vero(p, t, 2, n, b.ink, su) };
            b.testo(p, Rect::new(t.x, t.y + 18, t.w, 16), 1, d, b.ink3, false);
            self.zone.push((q.intersect(&r), Zona::Musi(z)));
        }
        p.restore(old);
    }

    /// La batteria dall'alto. Attorno a ogni tamburo la battuta gira in senso orario, dal battere in cima.
    fn dall_alto(&mut self, p: &mut Painter, b: &Banco, r: Rect, q: Pezzo, col: Color) {
        let Body::Drums(g) = self.song.tracks[q.0].regions[q.1].body else { return };
        let (ox, oy, k) = posto_batteria(r);
        let passi = self.mus.colpi[0].len().max(1);
        let reg = &self.song.tracks[q.0].regions[q.1];
        // Il sedicesimo che si sente, se la testina è qui.
        let s = self.song.bar() / passi as u32;
        let ora = (reg.at..reg.end()).contains(&self.testina).then(|| ((self.testina - reg.at) % self.song.bar() / s) as usize);
        let suona = self.motore.suona();
        let mut zone = Vec::new();
        for (i, &(x, y, rag, piatto)) in POSTI.iter().enumerate() {
            let colpi = &self.mus.colpi[i];
            let usato = colpi.iter().any(|&c| c > 0);
            if i == 8 && !usato && g.parts & PERC == 0 {
                continue;
            }
            let (x, y, rag) = (ox + x as f32 * k, oy + y as f32 * k, rag as f32 * k);
            let (cx, cy, rr) = (x as i32, y as i32, rag as i32);
            let sotto = Rect::new(cx - rr - 14, cy - rr - 14, 2 * rr + 28, 2 * rr + 28);
            let vivo = usato || p.tocco(sotto) > 0;
            let luce = if !suona { 0 } else { ora.map_or(0, |o| colpi[o].max(colpi[(o + passi - 1) % passi] / 3)) as u32 };
            pelle(p, b, i, (x, y, rag), piatto, col, luce, vivo);
            if vivo {
                for j in 0..passi {
                    let a = j as f32 / passi as f32;
                    let (dx, dy) = (x + sinf(a) * (rag + 11.0), y - sinf(a + 0.25) * (rag + 11.0));
                    let (px, py) = ((dx * 16.0) as i32, (dy * 16.0) as i32);
                    let z = Rect::new(dx as i32 - 9, dy as i32 - 9, 19, 19);
                    let (c, su) = (colpi[j], p.tocco(z) > 0);
                    let mio = (g.tuoi[i].0 | g.tuoi[i].1) >> j & 1 == 1;
                    if ora == Some(j) && (c > 0 || su) {
                        p.seg(px, py, px, py, 200, b.ink);
                    } else if su {
                        p.seg(px, py, px, py, 190, b.linea);
                    }
                    if c > 0 {
                        // Più forte, più grande.
                        p.seg(px, py, px, py, 74 + c as i32 / 2, col);
                    } else {
                        p.seg(px, py, px, py, if j % (passi / 4).max(1) == 0 { 60 } else { 42 }, if mio { b.ink } else { b.ink3 });
                    }
                    if mio && c > 0 {
                        p.seg(px, py, px, py, 40, SCURO);
                    }
                    zone.push((z, Zona::Musi(Cosa::Colpo(i, j as u32))));
                }
            }
            zone.insert(0, (Rect::new(cx - rr, cy - rr, 2 * rr, 2 * rr), Zona::Musi(Cosa::Tamburo(i))));
        }
        self.zone.extend(zone);
    }

    /// Che cosa suona chi non suona la batteria: le sue note, quattro battute per volta, sotto agli accordi che segue.
    fn la_sua_parte(&mut self, p: &mut Painter, b: &Banco, r: Rect, q: Pezzo, col: Color) {
        let reg = &self.song.tracks[q.0].regions[q.1];
        let bar = self.song.bar();
        let da = self.battuta(q) / 4 * 4 * bar;
        let a = (da + 4 * bar).min(reg.len.max(da + bar));
        let x = |t: u32| r.x + 14 + ((t.clamp(da, a) - da) as i64 * (r.w - 28) as i64 / (a - da) as i64) as i32;
        for t in (da..=a).step_by(self.song.beat() as usize) {
            p.fill(Rect::new(x(t), r.y + if t % bar == 0 { 8 } else { 34 }, 1, r.h - 16 - if t % bar == 0 { 0 } else { 26 }), if t % bar == 0 { b.linea } else { b.riga });
        }
        for &(i, z, c) in self.song.accordi().iter().filter(|c| c.1 > reg.at + da && c.0 < reg.at + a) {
            let (i, z) = (i.max(reg.at + da) - reg.at, z.min(reg.at + a) - reg.at);
            b.vero(p, Rect::new(x(i) + 7, r.y + 6, x(z) - x(i) - 8, 24), 2, &c.scritto(), b.ink, true);
        }
        let v = &self.mus.note;
        let (Some(giu), Some(su)) = (v.iter().map(|n| n.key).min(), v.iter().map(|n| n.key).max()) else { return };
        let campo = Rect::new(r.x, r.y + 42, r.w, r.h - 60);
        let passo = (campo.h as f32 / (su - giu + 1).max(12) as f32).min(14.0);
        let alto = (passo - 1.5).clamp(3.0, 11.0) as i32;
        let base = campo.cy() as f32 + (su - giu) as f32 * passo / 2.0;
        for n in v.iter().filter(|n| n.at < a && n.end() > da) {
            let (x0, x1) = (x(n.at), x(n.end()));
            let ora = (reg.at + n.at..reg.at + n.end()).contains(&self.testina);
            let c = if ora { b.ink } else { mix(b.incavo, col, (110 + n.vel as u32 * 9 / 8).min(255)) };
            p.rrect(Rect::new(x0 + 1, (base - (n.key - giu) as f32 * passo) as i32 - alto / 2, (x1 - x0 - 1).max(4), alto), (alto / 2).min(3), c);
        }
        if (reg.at + da..reg.at + a).contains(&self.testina) {
            p.fill(Rect::new(x(self.testina - reg.at), r.y + 34, 1, r.h - 42), b.ink);
        }
    }

    /// Piano o forte, semplice o ricco: un punto numerato per pezzo, così si vede come cresce il brano.
    fn quadrato(&mut self, p: &mut Painter, b: &Banco, r: Rect, q: Option<Pezzo>, col: Color) {
        self.mus.campo = r.inset(16);
        p.rrect(r, 12, b.incavo);
        p.fill(Rect::new(r.cx(), r.y, 1, r.h), b.linea);
        p.fill(Rect::new(r.x, r.cy(), r.w, 1), b.linea);
        b.testo(p, Rect::new(r.cx() + 7, r.y + 5, r.w / 2 - 10, 16), 0, "forte", b.ink3, false);
        b.testo(p, Rect::new(r.cx() + 7, r.b() - 21, r.w / 2 - 10, 16), 0, "piano", b.ink3, false);
        b.testo(p, Rect::new(r.x + 9, r.cy() - 20, r.w / 2 - 10, 16), 0, "semplice", b.ink3, false);
        b.destra(p, Rect::new(r.cx(), r.cy() - 20, r.w / 2 - 9, 16), 0, "ricco", b.ink3);
        let parti = self.song.parti(self.traccia);
        let c = self.mus.campo;
        let mut posti: Vec<(i32, i32, usize)> = Vec::new();
        for &(i, _) in &parti {
            let (x, y) = self.song.tracks[self.traccia].regions[i].body.dove().unwrap_or_default();
            let (mut x, y) = (c.x + x as i32 * c.w / 100, c.b() - y as i32 * c.h / 100);
            // Due pezzi suonati uguale stanno uno accanto all'altro.
            while posti.iter().any(|v| (v.0 - x).abs() < 22 && (v.1 - y).abs() < 14) {
                x += 25;
            }
            posti.push((x, y, i));
        }
        // Quello di cui si parla sta sopra agli altri.
        let mut v: Vec<usize> = (0..posti.len()).collect();
        v.sort_by_key(|&k| q == Some((self.traccia, posti[k].2)));
        for k in v {
            let (x, y, i) = posti[k];
            let mio = q == Some((self.traccia, i));
            p.circle(x, y, 12, if mio { col } else { b.carta });
            if !mio {
                p.ring(x, y, 12, 1, col);
            }
            let n = format!("{}", k + 1);
            let w = p.width_raw(b.t[1], &n, Face::Ui, Weight::Bold);
            p.text_raw(x - w / 2, y - b.t[1] * 5 / 8, b.t[1], &n, if mio { SCURO } else { b.ink }, Face::Ui, Weight::Bold);
            let (nome, wt) = (&parti[k].1, if mio { Weight::Bold } else { Weight::Regular });
            let w = p.width_raw(b.t[1], nome, Face::Ui, wt);
            // A destra se c'è posto, se no a sinistra; se no il numero basta.
            let libero = |a: i32| a > r.x + 4 && a + w < r.r() - 4 && !posti.iter().any(|v| v.2 != i && v.1.abs_diff(y) < 16 && v.0 + 14 > a && v.0 - 14 < a + w);
            if let Some(tx) = [x + 19, x - 19 - w].into_iter().find(|&a| libero(a)) {
                p.text_raw(tx, y - b.t[1] * 5 / 8, b.t[1], nome, if mio { b.ink } else { b.ink2 }, Face::Ui, wt);
            }
            self.zone.push((Rect::new(x - 13, y - 13, 26, 26), Zona::Musi(Cosa::Punto(i))));
        }
    }

    /// Sulla corsia `q` della traccia `t`: chi la suona, e quanto forte, pezzo per pezzo.
    pub(super) fn linee(&self, p: &mut Painter, b: &Banco, t: usize, q: Rect, zone: &mut Vec<(Rect, Zona)>) {
        if !self.con_musica() || self.facile || self.gesto != Gesto::No && !matches!(self.gesto, Gesto::Musica(..)) {
            return;
        }
        let v: Vec<(i32, i32, i32, usize)> = self.song.tracks[t].regions.iter().enumerate().filter_map(|(i, r)| {
            let y = q.b() - 9 - r.body.dove()?.1 as i32 * (q.h - 18) / 100;
            Some((self.x_di(r.at) + 7, self.x_di(r.end()) - 9, y, i))
        }).collect();
        let Some(primo) = v.first() else { return };
        let mut punti: Vec<(i32, i32)> = Vec::new();
        for (k, &(x0, x1, y, i)) in v.iter().enumerate() {
            punti.extend([(x0, y), (x1, y)]);
            zone.push((Rect::new(x0 - 6, y - 5, x1 - x0 + 12, 11), Zona::Musi(Cosa::Linea(t, i))));
            // Fra due pezzi staccati la linea si ferma.
            if v.get(k + 1).is_none_or(|n| n.0 - x1 > 24) {
                for (largo, c) in [(64, fade(SCURO, 140)), (24, rgb(0xF2F4F6))] {
                    punti.windows(2).for_each(|w| p.seg(w[0].0 * 16, w[0].1 * 16, w[1].0 * 16, w[1].1 * 16, largo, c));
                }
                punti.iter().for_each(|&(x, y)| {
                    p.seg(x * 16, y * 16, x * 16, y * 16, 116, SCURO);
                    p.seg(x * 16, y * 16, x * 16, y * 16, 88, rgb(0xF2F4F6));
                });
                punti.clear();
            }
        }
        let tr = &self.song.tracks[t];
        let batteria = matches!(tr.regions[primo.3].body, Body::Drums(_));
        let s = nome(batteria, tr.chi().unwrap_or(0));
        // Il nome sta dove la linea non passa.
        let y = if primo.2 < q.cy() { q.b() - 19 } else { q.y + 4 };
        let (fondo, segno) = b.pezzo(vista::aspetto(tr).1);
        let w = p.width_raw(b.t[0], s, Face::Ui, Weight::Bold);
        p.rrect(Rect::new(primo.0 - 3, y - 1, w + 8, 17), 4, fondo);
        p.text_raw(primo.0 + 1, y, b.t[0], s, segno, Face::Ui, Weight::Bold);
    }

    /// Il pannello di lato, mentre si parla di chi suona. Falso se nessuno suona.
    pub(super) fn lato_musica(&mut self, cx: &mut Ctx, p: &mut Painter, b: &Banco, r: Rect) -> bool {
        let Some(q) = self.parte() else { return false };
        let tr = &self.song.tracks[q.0];
        let mut reg = tr.regions[q.1].clone();
        let (x, w) = (r.x + 16, r.w - 32);
        let mut zone: Vec<(Rect, Zona)> = Vec::new();
        let old = p.clip_to(r);
        let (seg, col) = vista::aspetto(tr);
        draw_sym(p, cx.icons, seg, Rect::new(x, r.y + 8, 16, 16), col);
        b.vero(p, Rect::new(x + 25, r.y, w - 25, CAPO), 2, &tr.name, b.ink, true);
        let mut y = r.y + CAPO + 4;
        let voce = |p: &mut Painter, y: i32, s: &str| _ = b.testo(p, Rect::new(x, y, w, 26), 1, s, b.ink2, false);
        let riga = |p: &mut Painter, y: &mut i32| {
            *y += 6;
            p.fill(Rect::new(r.x, *y, r.w, 1), b.giunto);
            *y += 4;
        };
        let batteria = matches!(reg.body, Body::Drums(_));
        let chi = reg.body.chi().unwrap_or(0);
        voce(p, y, "La suona");
        zone.push((b.tendina(p, cx.icons, Rect::new(x + 60, y, w - 60, 26), nome(batteria, chi)), Zona::Musi(Cosa::Suona)));
        voce(p, y + 26, "Suono");
        zone.push((b.tendina(p, cx.icons, Rect::new(x + 60, y + 26, w - 60, 26), tr.patch().name), Zona::Suono));
        y += 52;
        riga(p, &mut y);
        let bar = self.song.bar();
        let sezione = self.song.parti(q.0).into_iter().find(|v| v.0 == q.1).map(|v| v.1).unwrap_or_default();
        b.vero(p, Rect::new(x, y, w - 90, 30), 1, &sezione, b.ink, true);
        b.destra(p, Rect::new(x + 60, y, w - 60, 30), 1, &format!("{} {}–{}", crate::lang::tr("battute"), reg.at / bar + 1, reg.end().div_ceil(bar)), b.ink3);
        y += 30;
        for (k, n) in NUMERI.iter().enumerate() {
            // Una macchina dondola quanto si vuole; una persona come sa lei.
            if k == 2 && !(batteria && matches!(drummers()[chi as usize].suona, Stile::Macchina(..))) {
                continue;
            }
            let v = self.numero(q, k as u8);
            voce(p, y, n);
            b.destra(p, Rect::new(x + 60, y, w - 60, 26), 1, &match k { 2 => format!("{v}%"), 3 => format!("{v} ms"), _ => format!("{v}") }, b.ink);
            zone.push((Rect::new(x, y, w, 26), Zona::Musi(Cosa::Numero(k as u8))));
            y += 26;
        }
        let modo = *reg.body.modo().unwrap();
        if let Body::Drums(g) = &reg.body {
            voce(p, y, "Rullate");
            let t = b.tendina(p, cx.icons, Rect::new(x + 60, y, w - 60, 26), if g.fill < 20 { "Mai" } else { "Ogni 8 battute" });
            y += 26;
            riga(p, &mut y);
            for (s, k) in [("Cassa e rullante", KICK), ("Piatti", HATS), ("Tom", TOMS), ("Shaker", PERC)] {
                zone.push(spunta(p, b, Rect::new(x, y, w, 26), s, g.parts & k != 0, Cosa::Parte(k)));
                y += 26;
            }
            zone.push((t, Zona::Musi(Cosa::Rullate)));
        }
        riga(p, &mut y);
        b.testo(p, Rect::new(x, y, w, 30), 1, "Che cosa ascolta", b.ink, true);
        y += 30;
        zone.push(spunta(p, b, Rect::new(x, y, w, 26), "Dove si canta lascia spazio", modo.spazio, Cosa::Spazio));
        y += 26;
        if !batteria {
            zone.push(spunta(p, b, Rect::new(x, y, w, 26), "Va dietro al batterista", modo.segue, Cosa::Segue));
        }
        if let Body::Drums(g) = &reg.body {
            let n: u32 = g.tuoi.iter().map(|t| t.0.count_ones() + t.1.count_ones()).sum();
            if n > 0 && y + 70 < r.b() - 100 {
                riga(p, &mut y);
                b.testo(p, Rect::new(x, y, w, 30), 1, "Colpi tuoi", b.ink, true);
                b.destra(p, Rect::new(x + 60, y, w - 60, 30), 1, &format!("{n}"), b.ink3);
                y += 28;
                b.testo(p, Rect::new(x, y, w, 18), 0, "Restano, anche se cambia idea.", b.ink3, false);
                let t = Rect::new(x, y + 20, w, 24);
                b.testo(p, t, 1, "Toglili", b.accento, false);
                zone.push((t, Zona::Musi(Cosa::Togli)));
            }
        }
        let fondo = r.b() - 100;
        p.fill(Rect::new(r.x, fondo, r.w, 100), b.carta);
        p.fill(Rect::new(r.x, fondo, r.w, 1), b.giunto);
        for (k, (s, z)) in [("Un'altra idea", Cosa::Idea), ("Fallo diventare note", Cosa::Note)].into_iter().enumerate() {
            let q = Rect::new(x, fondo + 14 + 40 * k as i32, w, 32);
            let fondo = if p.tocco(q) > 0 { b.viva } else { b.incavo };
            p.rrect(q, 8, fondo);
            p.stroke(q, 8, 1, b.linea);
            p.center_ex(q, b.t[2], s, b.ink, Face::Ui, Weight::Regular);
            zone.push((q, Zona::Musi(z)));
        }
        p.restore(old);
        self.zone.extend(zone);
        true
    }

    // ------------------------------------------------------------ la mano

    fn numero(&self, q: Pezzo, k: u8) -> i32 {
        let mut c = self.song.tracks[q.0].regions[q.1].body.clone();
        match k {
            0 => c.dove().map_or(0, |d| d.1 as i32),
            1 => c.dove().map_or(0, |d| d.0 as i32),
            2 => if let Body::Drums(g) = c { g.swing as i32 } else { 0 },
            _ => c.modo().map_or(0, |m| m.dietro as i32),
        }
    }
    /// Quanto vale ciò che si sta per tirare nel pannello di lato, e dove lo porta la mano.
    pub(super) fn valore_musica(&self, z: Cosa) -> i32 {
        match (z, self.parte()) {
            (Cosa::Numero(k), Some(q)) => self.numero(q, k),
            _ => 0,
        }
    }
    pub(super) fn tira_valore(&mut self, z: Cosa, v: i32) {
        let (Cosa::Numero(k), Some(q)) = (z, self.parte()) else { return };
        let c = &mut self.song.tracks[q.0].regions[q.1].body;
        let v = v.clamp(0, if k == 3 { 40 } else { 100 }) as u8;
        match k {
            0 => c.campo().into_iter().for_each(|d| *d.1 = v),
            1 => c.campo().into_iter().for_each(|d| *d.0 = v),
            2 => if let Body::Drums(g) = c { g.swing = v },
            _ => c.modo().into_iter().for_each(|m| m.dietro = v),
        }
        self.sentito(q);
    }
    /// Un pezzo suonato diversamente: le sue note si ridisegnano e si sentono subito.
    pub(super) fn sentito(&mut self, q: Pezzo) {
        self.forme.get_mut().retain(|k, _| (k.0, k.1) != q);
        self.motore.vecchio = true;
    }
    /// La mano sul quadrato o sulla linea di una traccia (`r`: la corsia).
    pub(super) fn tira_musica(&mut self, z: Cosa, r: Rect, x: i32, y: i32) {
        let cento = |v: i32, l: i32| (v * 100 / l.max(1)).clamp(0, 100) as u8;
        let (q, nx, ny) = match z {
            Cosa::Punto(i) => {
                let c = self.mus.campo;
                ((self.traccia, i), Some(cento(x - c.x, c.w)), cento(c.b() - y, c.h))
            }
            Cosa::Linea(t, i) => ((t, i), None, cento(r.b() - 9 - y, r.h - 18)),
            _ => return,
        };
        if let Some((a, b)) = self.song.tracks[q.0].regions[q.1].body.campo() {
            (*a, *b) = (nx.unwrap_or(*a), ny);
        }
        self.sentito(q);
    }

    pub(super) fn giu_musica(&mut self, z: Cosa, r: Rect, y: i32) {
        let sotto = |v: Vec<MenuItem>| Some(Chiede::Menu(v, r.x, r.b() + 4));
        let q = self.parte();
        let t = self.traccia;
        match z {
            Cosa::Gente => {}
            Cosa::Chi(i) => {
                if self.song.tracks[t].chi() != Some(i) {
                    self.cambia(|s| s.affida(t, i));
                }
            }
            Cosa::Io => self.verbo_musica(SUONO_IO),
            Cosa::Traccia => {
                let v = self.song.tracks.iter().enumerate().take(63).filter(|k| k.1.mestiere().is_some());
                self.chiede = sotto(v.map(|(i, k)| MenuItem::vera(k.name.clone(), DI + i as u16).on(i == t)).collect());
            }
            Cosa::Suona => {
                let tr = &self.song.tracks[t];
                let mut v: Vec<MenuItem> = tr.gente().into_iter().map(|(i, n, d)| MenuItem::vera(format!("{n}, {}", crate::lang::tr(d).to_lowercase()), CHI + i as u16).on(tr.chi() == Some(i))).collect();
                v.extend([MenuItem::sep(), MenuItem::new("Suono io", "", SUONO_IO)]);
                self.chiede = sotto(v);
            }
            Cosa::Rullate => {
                let mai = q.is_some_and(|q| matches!(self.song.tracks[q.0].regions[q.1].body, Body::Drums(g) if g.fill < 20));
                self.chiede = sotto(vec![MenuItem::new("Mai", "", RULLATE).on(mai), MenuItem::new("Ogni 8 battute", "", RULLATE + 1).on(!mai)]);
            }
            Cosa::Punto(i) | Cosa::Linea(_, i) => {
                let t = if let Cosa::Linea(t, _) = z { t } else { t };
                (self.traccia, self.scelti) = (t, vec![(t, i)]);
                self.rullo.fuoco = true;
                self.ricorda();
                self.gesto = Gesto::Musica(z, Rect::new(0, self.corsie.y - self.y0 + self.giu_di(t), 1, vista::ALTA - 1));
            }
            Cosa::Numero(_) => {
                self.ricorda();
                self.gesto = Gesto::Tira(Zona::Musi(z), y, self.valore_musica(z));
            }
            Cosa::Tamburo(i) => {
                let key = self.mus.note.iter().map(|n| n.key).find(|&k| tamburo(k) == i).unwrap_or(TAMBURI[i].1);
                self.tocca(t, Some((key, 100)));
            }
            Cosa::Colpo(i, s) => {
                if let Some(q) = q {
                    let b = self.battuta(q);
                    self.cambia(|k| k.tocca_colpo(q, b, i, s));
                    if self.song.colpi(q, b)[i][s as usize] > 0 && !self.motore.suona() {
                        self.giu_musica(Cosa::Tamburo(i), r, y);
                    }
                }
            }
            Cosa::Parte(k) => self.su_pezzo(|c| if let Body::Drums(g) = c { g.parts ^= k }),
            Cosa::Segue => self.su_pezzo(|c| c.modo().into_iter().for_each(|m| m.segue ^= true)),
            Cosa::Spazio => self.su_pezzo(|c| c.modo().into_iter().for_each(|m| m.spazio ^= true)),
            Cosa::Togli => self.su_pezzo(|c| if let Body::Drums(g) = c { g.tuoi = Tuoi::default() }),
            Cosa::Idea => self.verbo_musica(IDEA),
            Cosa::Note => self.verbo_musica(IN_NOTE),
        }
    }
    fn su_pezzo(&mut self, f: impl FnOnce(&mut Body)) {
        if let Some((t, i)) = self.parte() {
            self.cambia(|s| f(&mut s.tracks[t].regions[i].body));
        }
    }

    pub(super) fn tasto_musica(&mut self, k: Key, m: Mods) -> bool {
        if !self.con_musica() || !self.rullo.fuoco || m.cmd() || m.alt {
            return false;
        }
        match (k, self.parte()) {
            (Key::Left | Key::Right, Some(q)) => {
                let v: Vec<usize> = self.song.parti(q.0).into_iter().map(|v| v.0).collect();
                let i = v.iter().position(|&i| i == q.1).unwrap_or(0);
                let i = v[if k == Key::Left { i.saturating_sub(1) } else { (i + 1).min(v.len() - 1) }];
                self.scelti = vec![(q.0, i)];
                self.vai(self.song.tracks[q.0].regions[i].at);
            }
            (Key::Char('i'), Some(_)) => self.verbo_musica(IDEA),
            _ => return false,
        }
        true
    }

    pub(super) fn menu_musica(&self) -> Vec<MenuItem> {
        let su = self.parte().is_some();
        vec![
            MenuItem::new("Un'altra idea", "I", IDEA).enabled(su), MenuItem::sep(),
            MenuItem::new("Fallo diventare note", "", IN_NOTE).enabled(su), MenuItem::new("Suono io", "", SUONO_IO).enabled(self.song.tracks.get(self.traccia).is_some_and(|t| t.mestiere().is_some())),
        ]
    }
    pub(super) fn verbo_musica(&mut self, id: u16) {
        let t = self.traccia;
        match (id, self.parte()) {
            (MUSICISTI, _) => {
                let su = !self.con_musica();
                (self.rullo.su, self.rullo.scheda, self.rullo.fuoco) = (su, 2, su);
            }
            (IDEA, Some(q)) => self.cambia(|s| s.altra_idea(q)),
            (IN_NOTE, Some(q)) => {
                self.cambia(|s| s.scrivi(q, s.suonate(q)));
                self.scelti = vec![q];
            }
            (SUONO_IO, _) if t < self.song.tracks.len() => {
                if self.song.tracks[t].chi().is_some() {
                    self.cambia(|s| s.suono_io(t));
                }
                self.dal_vivo(true);
            }
            (RULLATE | 4659, _) => self.su_pezzo(|c| if let Body::Drums(g) = c { g.fill = if id == RULLATE { 0 } else { 50 } }),
            (CHI..DI, _) if t < self.song.tracks.len() => self.giu_musica(Cosa::Chi((id - CHI) as u8), Rect::default(), 0),
            (DI..=FINE, _) if ((id - DI) as usize) < self.song.tracks.len() => {
                (self.traccia, self.scelti) = ((id - DI) as usize, Vec::new());
                self.mostra_traccia();
            }
            _ => {}
        }
    }
    pub(super) fn rotella_musica(&mut self, x: i32, y: i32, d: i32) {
        if matches!(self.zona(x, y), Some((_, Zona::Musi(Cosa::Chi(_) | Cosa::Io | Cosa::Gente)))) {
            self.mus.giu -= d * 8;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::Event;

    /// Si sceglie chi suona, si tirano il punto e la linea, si mette un colpo, si cambia idea, si fanno note: ogni gesto
    /// è un solo Annulla e il brano torna com'era.
    #[test]
    fn ognuno_suona_come_gli_si_dice() {
        let mut d = crate::Desk::new(1680, 1050, 256);
        let id = d.open(AppKind::Diapason, None);
        d.app_of(id).unwrap().modello(1, 0);
        d.settle();
        fn io(d: &mut crate::Desk, id: u32) -> &mut Diapason {
            d.frame(&mut vec![0; (d.dw * d.dh) as usize], d.dw as usize);
            unsafe { &mut *(d.app_of(id).unwrap().as_mut() as *mut dyn App as *mut Diapason) }
        }
        fn dove(d: &mut crate::Desk, id: u32, c: Cosa) -> Rect {
            io(d, id).zone.iter().rev().find(|z| z.1 == Zona::Musi(c)).unwrap_or_else(|| panic!("{c:?} si vede")).0
        }
        let (no, ctrl) = (Mods::NONE, Mods { ctrl: true, ..Mods::NONE });
        io(&mut d, id).motore = suona::tests::diretta();
        let intero = io(&mut d, id).song.clone();
        d.key(Key::Char('p'), no);
        let a = io(&mut d, id);
        assert!(a.con_musica() && a.traccia == 0 && a.parte().is_some());
        let torna = |d: &mut crate::Desk| {
            assert!(io(d, id).song != intero, "qualcosa è cambiato");
            d.key(Key::Char('z'), ctrl);
            assert!(io(d, id).song == intero, "un solo Annulla lo riporta");
        };
        // Un'altra persona: pezzi e forze restano dove sono.
        let chi = io(&mut d, id).song.tracks[0].chi().unwrap();
        let altra = if chi == 2 { 1 } else { 2 };
        let z = dove(&mut d, id, Cosa::Chi(altra));
        d.click(z.cx(), z.cy());
        let a = io(&mut d, id);
        assert_eq!((a.song.tracks[0].chi(), a.song.tracks[0].regions[0].body.dove()), (Some(altra), intero.tracks[0].regions[0].body.dove()));
        torna(&mut d);
        // Il punto della prima strofa in alto a destra: più forte e più ricco, solo lei.
        let i = io(&mut d, id).song.parti(0)[0].0;
        let z = dove(&mut d, id, Cosa::Punto(i));
        let prima = intero.tracks[0].regions[i].body.dove().unwrap();
        d.drag_mouse(z.cx(), z.cy(), z.cx() + 60, z.cy() - 60);
        let a = io(&mut d, id);
        let ora = a.song.tracks[0].regions[i].body.dove().unwrap();
        assert!(ora.0 > prima.0 && ora.1 > prima.1 && a.scelti == vec![(0, i)], "{prima:?} {ora:?}");
        assert_eq!(a.song.tracks[0].regions[i + 1], intero.tracks[0].regions[i + 1]);
        torna(&mut d);
        // La linea sulla traccia è la stessa forza; la ricchezza non si muove.
        let z = dove(&mut d, id, Cosa::Linea(0, i));
        d.drag_mouse(z.cx(), z.cy(), z.cx() + 30, z.cy() - 14);
        let ora = io(&mut d, id).song.tracks[0].regions[i].body.dove().unwrap();
        assert!(ora.0 == prima.0 && ora.1 > prima.1, "{prima:?} {ora:?}");
        torna(&mut d);
        // Un colpo di cassa dove non c'era: c'è in ogni battuta, e resta anche con un'altra idea.
        let v = io(&mut d, id).mus.colpi[0].clone();
        let s = v.iter().position(|&c| c == 0).unwrap() as u32;
        let z = dove(&mut d, id, Cosa::Colpo(0, s));
        d.click(z.cx(), z.cy());
        assert!(io(&mut d, id).mus.colpi[0][s as usize] > 0);
        d.key(Key::Char('i'), no);
        let a = io(&mut d, id);
        assert!(a.mus.colpi[0][s as usize] > 0 && a.song.tracks[0].regions[i].body.clone().modo().unwrap().idea > 0);
        d.key(Key::Char('z'), ctrl);
        torna(&mut d);
        // Tenere un tamburo lo fa sentire.
        let z = dove(&mut d, id, Cosa::Tamburo(1));
        d.event(Event::Motion(z.cx() - d.mx, z.cy() - d.my));
        d.event(Event::Button { left: true, right: false, middle: false });
        assert_eq!(io(&mut d, id).motore.giu().count_ones(), 1);
        d.event(Event::Button { left: false, right: false, middle: false });
        assert!(io(&mut d, id).motore.giu() == 0 && io(&mut d, id).song == intero);
        // Diventa note, le stesse che si sentivano; e «Suono io» le lascia dove sono.
        let sue = io(&mut d, id).song.suonate((0, i));
        let z = dove(&mut d, id, Cosa::Note);
        d.click(z.cx(), z.cy());
        assert!(matches!(&io(&mut d, id).song.tracks[0].regions[i].body, Body::Midi(v) if *v == sue));
        torna(&mut d);
        // Il basso l'ha scritto qualcuno: affidato a Rocco va dietro al batterista finché si vuole.
        d.menu_action(DI + 2);
        assert!(io(&mut d, id).traccia == 2 && io(&mut d, id).parte().is_none());
        for c in [Cosa::Chi(0), Cosa::Segue] {
            let z = dove(&mut d, id, c);
            d.click(z.cx(), z.cy());
        }
        let a = io(&mut d, id);
        assert!(a.song.tracks[2].chi() == Some(0) && !a.song.tracks[2].regions[0].body.clone().modo().unwrap().segue);
        d.key(Key::Char('z'), ctrl);
        torna(&mut d);
    }
}
