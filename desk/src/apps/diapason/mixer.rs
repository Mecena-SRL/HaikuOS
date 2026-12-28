//! Il mixer (docs/diapason.md §7): un canale per traccia, sala, eco e uscita; sopra, quando si mixa, il volume
//! del brano istante per istante; di lato il canale scelto.
use super::{finestra, finito, vista, Diapason, Gesto, Zona};
use crate::app::{Ctx, MenuItem};
use crate::banco::{in_db, Banco, CAPO, FAMIGLIE, LATO};
use crate::geom::{fade, Color, Rect};
use crate::icons::{draw_sym, Sym};
use crate::paint::Painter;
use alloc::{boxed::Box, format, string::String, vec, vec::Vec};
use prisma::audio::{fx, fx::Measures, math::to_db};
use suite::diapason::{plugin::Slot, Engine, Song, Track, Watch, ECO, SALA, USCITA};

/// Id di menu: un effetto da aggiungere, e i gesti su quello premuto.
pub const AGGIUNGI: u16 = 4500;
pub const APRI_FX: u16 = 4520;
pub const ACCENDI_FX: u16 = 4521;
pub const SU_FX: u16 = 4522;
pub const GIU_FX: u16 = 4523;
pub const VIA_FX: u16 = 4524;

/// Larghezza di un canale e delle etichette a sinistra.
const LARGO: [i32; 2] = [90, 128];
const ETICHETTE: i32 = 84;
/// Il volume a cui si punta, in LUFS.
pub(super) const OBIETTIVO: f32 = -14.0;
/// A quanto si calcola per misurare: a 16 kHz gli acuti si ripiegano e la misura sale di quasi 3 dB.
pub(super) const HZ: u32 = 24_000;
/// E a quanto nel brano finito, dove si guardano anche gli acuti.
const FINE: u32 = 48_000;
pub(super) const ONDA: u64 = 50;
/// Quanti punti dell'onda in un quarto di secondo.
pub(super) const PASSI: usize = 250 / ONDA as usize;

/// Il volume di tutto il brano, calcolato un pezzetto per volta mentre non suona.
#[derive(Default)]
pub struct Volume {
    motore: Option<(Engine, Measures)>,
    hz: u32,
    /// A quale stato del brano si riferisce.
    pub(super) di: u32,
    /// Il volume ogni quarto di secondo, in LUFS.
    punti: Vec<f32>,
    /// Punta e forza ogni `ONDA` millisecondi: il brano in un'onda.
    pub(super) onda: Vec<[f32; 2]>,
    /// Nel brano finito anche quanto trattiene il limitatore, a ogni punto dell'onda, e ogni quarto di secondo il tono.
    pub(super) stretta: Vec<f32>,
    pub(super) tono: Vec<Box<[(f32, f32); finito::BANDE]>>,
    /// La curva dell'uscita quando si è misurato, e quella della misura di prima: dal punto `fatti` vale ancora lei.
    pub(super) curva: [Vec<f32>; 2],
    pub(super) fatti: usize,
    /// Quanti punti per volta ne regge la macchina.
    passo: usize,
    pub(super) quanti: usize,
    pub tutto: Option<(f32, f32)>,
    /// Com'era prima di rifare il conto.
    pub(super) prima: Option<(f32, f32)>,
    /// Quanto è forte senza gli effetti dell'uscita, in LUFS.
    pub(super) grezzo: Option<f32>,
}

/// Mette al suo posto un punto rifatto, sopra quello di prima.
fn metti<T>(v: &mut Vec<T>, k: usize, x: T) {
    match v.get_mut(k) {
        Some(y) => *y = x,
        None => v.push(x),
    }
}
#[derive(Default)]
pub struct Mixer {
    /// Di quanto si è scorsi di lato.
    pub(super) x: i32,
    /// Il bus scelto: se no è scelta la traccia.
    pub bus: Option<usize>,
    /// L'effetto su cui si è aperto il menu, o il canale a cui aggiungere.
    pub preso: (usize, usize),
    pub volume: Volume,
    /// Le tre viste sono già scritte sopra al volume.
    viste: bool,
    /// I canali sullo schermo, per lasciarci un effetto trascinato.
    pub posti: Vec<(Rect, usize)>,
}

fn colore(s: &Song, c: usize) -> Color {
    s.tracks.get(c).map_or(FAMIGLIE[6], |t| vista::aspetto(t).1)
}

/// Una mandata scritta in dB, e il suo pieno.
fn mandata(v: u8, k: usize) -> (f32, String) {
    let g = v as f32 / 100.0 * [0.7, 0.6][k];
    (v as f32 / 100.0, if v == 0 { "−∞".into() } else { format!("{}", -(-to_db(g) + 0.5) as i32).replace('-', "−") })
}

impl Diapason {
    /// Il canale scelto.
    pub(super) fn scelto(&self) -> usize {
        self.mx.bus.unwrap_or(self.traccia)
    }

    /// Il volume in dB di un canale e i suoi picchi adesso.
    fn livelli(&self, c: usize) -> [f32; 2] {
        match c {
            USCITA => self.motore.livelli.1,
            SALA | ECO => self.motore.bus[c - SALA],
            _ => self.motore.livelli.0.get(c).copied().unwrap_or([-120.0; 2]),
        }
    }

    pub(super) fn mixer(&mut self, cx: &mut Ctx, p: &mut Painter, b: &Banco, r: Rect) {
        p.fill(r, b.carta);
        let n = self.song.tracks.len();
        let canali: Vec<usize> = (0..n).chain([SALA, ECO, USCITA]).collect();
        let et = if r.w >= 620 { ETICHETTE } else { 0 };
        let area = Rect::new(r.x + et, r.y + CAPO, r.w - et, r.h - CAPO);
        let w = (area.w / canali.len() as i32).clamp(LARGO[0], LARGO[1]);
        self.mx.x = self.mx.x.clamp(0, (w * canali.len() as i32 - area.w).max(0));
        // Mixando le tre viste stanno sopra al volume; se lì non c'è posto, qui.
        if self.momento != 1 || self.canta_su() {
            b.testo(p, Rect::new(r.x + 16, r.y, 100, CAPO), 2, "Mixer", b.ink, true);
        } else if !self.mx.viste {
            self.viste(p, b, Rect::new(r.x + 16, r.y, r.w - 32, CAPO));
        }
        // Le righe che ci stanno: si tolgono dalla meno usata.
        let quanti = canali.iter().filter_map(|&c| self.song.canale(c)).map(|t| t.fxs.len()).max().unwrap_or(0).clamp(2, 6) as i32;
        let curva = if area.h >= 480 { 44 } else { 0 };
        let mandate = if area.h >= 440 { 52 } else { 0 };
        let pan = if area.h >= 380 { 42 } else { 0 };
        let fader = 130.min(area.h / 3).max(60);
        let resto = area.h - curva - mandate - pan - 22 - 26 - 30 - fader;
        let vano = (quanti * 23 + 28).min(resto).max(0);
        let y_eff = area.y + curva;
        let y_man = y_eff + vano;
        let y_pan = y_man + mandate;
        let y_db = y_pan + pan;
        let corsa = Rect::new(area.x, y_db + 28, area.w, area.b() - 30 - 26 - y_db - 34);
        if et > 0 {
            for (y, h, s) in [(area.y, curva, "Equalizzatore"), (y_eff, vano.min(23), "Effetti"), (y_man, mandate.min(23), "Mandate"), (y_pan, pan, "Direzione"), (y_db, 22, "dB")] {
                if h > 0 {
                    b.testo(p, Rect::new(r.x + 12, y, et - 14, h), 0, s, b.ink3, false);
                }
            }
            b.scala(p, Rect::new(r.x + 12, corsa.y, et - 22, corsa.h));
        }
        let old = p.clip_to(area);
        let mut zone = Vec::new();
        self.mx.posti.clear();
        let scelto = self.scelto();
        for (k, &c) in canali.iter().enumerate() {
            let q = Rect::new(area.x + k as i32 * w - self.mx.x, area.y, w, area.h);
            if q.r() < area.x || q.x > area.r() {
                continue;
            }
            let Some(t) = self.song.canale(c) else { continue };
            let su = c == scelto;
            let col = colore(&self.song, c);
            if su {
                p.fill(q, b.viva);
            }
            p.fill(Rect::new(q.r() - 1, q.y, 1, q.h), b.giunto);
            zone.push((q, Zona::Canale(c)));
            self.mx.posti.push((q, c));
            let dentro = Rect::new(q.x + 4, q.y, q.w - 9, q.h);
            if curva > 0 {
                self.curva_eq(p, b, t, Rect::new(dentro.x, q.y + 6, dentro.w, curva - 12), col);
            }
            // Il vano degli effetti: disegnato anche vuoto, col «+» sotto l'ultimo.
            if vano > 0 {
                let posto = Rect::new(dentro.x - 2, y_eff, dentro.w + 4, vano - 4);
                p.rrect(posto, 7, b.incavo);
                let stanno = ((posto.h - 24) / 23).max(0) as usize;
                let mostra = if t.fxs.len() > stanno { stanno.saturating_sub(1) } else { t.fxs.len() };
                let mut y = posto.y + 3;
                for (i, s) in t.fxs.iter().enumerate().take(mostra) {
                    let z = Rect::new(posto.x + 2, y, posto.w - 4, 21);
                    let aperto = self.fin.as_ref().is_some_and(|f| (f.c, f.i) == (c, i));
                    let punto = b.piastra(p, z, match s.id.as_str() { "equalizzatore" => "EQ", "compressore" => "Compr.", _ => s.name() }, s.on, aperto);
                    zone.push((z, Zona::Piastra(c, i)));
                    zone.push((punto, Zona::Punto(c, i)));
                    y += 23;
                }
                let z = Rect::new(posto.x + 3, y, posto.w - 6, 19);
                let piu = if mostra < t.fxs.len() { format!("+{}", t.fxs.len() - mostra) } else { String::new() };
                let tc = if p.tocco(z) > 0 { b.ink } else { b.ink3 };
                draw_sym(p, cx.icons, Sym::Plus, Rect::new(z.x + 5, z.y + 4, 11, 11), tc);
                b.testo(p, Rect::new(z.x + 21, z.y, z.w - 22, z.h), 0, &piu, tc, false);
                p.nome(z, "Aggiungi un effetto");
                zone.push((z, Zona::Piu(c)));
            }
            if mandate > 0 && c < n {
                for (k, (nome, v)) in [("Sala", t.fx.reverb), ("Eco", t.fx.echo)].into_iter().enumerate() {
                    let z = Rect::new(dentro.x, y_man + 2 + 24 * k as i32, dentro.w, 21);
                    let (pieno, scritto) = mandata(v, k);
                    b.mandata(p, z, nome, pieno, &scritto);
                    zone.push((z, Zona::Mandata(c, k)));
                }
            }
            if pan > 0 && c < n {
                let z = Rect::new(q.cx() - 14, y_pan + 1, 28, 28);
                b.pomello(p, z.cx(), z.cy(), 12, t.pan_at(self.testina) as f32 / 50.0);
                zone.push((z, Zona::Pan(c)));
                let pan = t.pan_at(self.testina);
                if pan != 0 {
                    let s = format!("{} {}", pan.unsigned_abs(), crate::lang::tr(if pan < 0 { "sin" } else { "des" }));
                    p.center_ex(Rect::new(q.x, y_pan + 29, q.w, 12), b.t[0], &s, b.ink2, crate::text::Face::Ui, crate::text::Weight::Regular);
                }
            }
            let db = vista::db(t.vol_at(self.testina));
            p.center_ex(Rect::new(q.x, y_db, q.w, 22), b.t[2], &in_db(db), b.ink, crate::text::Face::Ui, crate::text::Weight::Regular);
            zone.push((b.fader(p, Rect::new(q.cx() - 42, corsa.y, 64, corsa.h), db, self.livelli(c), false), Zona::Cursore(c)));
            let y = area.b() - 56;
            let lettere: &[(&str, bool, Zona, Color)] = &[("M", t.mute, Zona::Muto(c), b.accento), ("S", t.solo, Zona::Solo(c), b.ambra)];
            let lettere = &lettere[..if c < n { 2 } else if c == USCITA { 0 } else { 1 }];
            let mut x = q.cx() - lettere.len() as i32 * 12;
            for &(s, acceso, z, colore) in lettere {
                let l = Rect::new(x + 2, y + 3, 20, 18);
                b.lettera(p, l, s, acceso.then_some(colore), su);
                zone.push((l, z));
                x += 24;
            }
            p.fill(Rect::new(q.x, area.b() - 30, q.w - 1, 2), col);
            let nome = if c == USCITA { "Uscita" } else { &t.name };
            let nw = p.text_w(b.t[1], nome).min(q.w - 8);
            let z = Rect::new(q.cx() - nw / 2, area.b() - 28, nw + 1, 26);
            if c < n { b.vero(p, z, 1, nome, b.ink, su) } else { b.testo(p, z, 1, nome, b.ink, su) };
        }
        p.restore(old);
        // Ciò che è scorso fuori non si preme.
        zone.iter_mut().for_each(|z| z.0 = z.0.intersect(&area));
        self.zone.extend(zone);
    }

    /// La curva dell'equalizzatore del canale, in piccolo.
    fn curva_eq(&self, p: &mut Painter, b: &Banco, t: &Track, r: Rect, col: Color) {
        let Some(s) = t.fxs.iter().find(|s| s.id == "equalizzatore" && s.on) else { return };
        let punti = self.curve.borrow_mut().entry(s.vals.iter().map(|v| v.to_bits()).collect()).or_insert_with(|| curva(s, 24)).clone();
        p.fill(Rect::new(r.x, r.cy(), r.w, 1), b.linea);
        let at = |k: usize| ((r.x + r.w * k as i32 / 23) * 16, r.cy() * 16 - (punti[k].clamp(-12.0, 12.0) / 12.0 * r.h as f32 * 8.0) as i32);
        for k in 1..punti.len() {
            let (a, z) = (at(k - 1), at(k));
            p.seg(a.0, a.1, z.0, z.1, 24, col);
        }
    }

    /// Il volume del brano istante per istante: grigio finché va bene, ambra dove supera l'obiettivo.
    pub(super) fn volume_brano(&mut self, p: &mut Painter, b: &Banco, r: Rect) {
        p.fill(r, b.carta);
        let nudo = self.facile || self.canta_su();
        let q = if nudo { r } else {
            self.viste(p, b, Rect::new(r.x + 16, r.y, r.w - 240, CAPO));
            b.destra(p, Rect::new(r.r() - 220, r.y, 206, CAPO), 1, &format!("{}  {} LUFS", crate::lang::tr("Obiettivo"), in_db(OBIETTIVO).replace(",0", "")), b.ink2);
            Rect::new(r.x + ETICHETTE, r.y + CAPO, r.w - ETICHETTE - 8, r.h - CAPO - 4)
        };
        p.fill(q, b.incavo);
        let v = &self.mx.volume;
        let tot = v.quanti.max(1) as i32;
        // Da −6 a −30 LUFS.
        let y = |l: f32| q.y + (q.h as f32 * ((-6.0 - l) / 24.0).clamp(0.0, 1.0)) as i32;
        // In Semplice le parole dicono quanto è alto: l'ambra è solo per ciò che è troppo.
        let cima = y(OBIETTIVO + if nudo { 6.0 } else { 0.0 });
        for x in 0..q.w {
            let Some(&l) = v.punti.get((x * tot / q.w.max(1)) as usize) else { break };
            let su = y(l);
            p.fill(Rect::new(q.x + x, su.max(cima), 1, q.b() - su.max(cima)), fade(b.ink3, 190));
            if su < cima {
                p.fill(Rect::new(q.x + x, su, 1, cima - su), b.ambra);
            }
        }
        for x in (q.x..q.r() - 4).step_by(7).filter(|_| !nudo) {
            p.fill(Rect::new(x, cima, 3, 1), b.ink2);
        }
        let fine = self.fine_brano() as i64;
        let x_di = |t: u32| q.x + (t as i64 * q.w as i64 / fine) as i32;
        for m in &self.song.markers {
            let x = x_di(m.at * self.song.bar());
            if x < q.r() {
                p.fill(Rect::new(x, q.y, 1, q.h), b.forte);
                b.vero(p, Rect::new(x + 6, q.y + 2 * nudo as i32, x_di((m.at + m.len) * self.song.bar()) - x - 8, 16), nudo as usize, &m.name, b.ink, true);
            }
        }
        let x = x_di(self.testina);
        if x < q.r() {
            p.fill(Rect::new(x, q.y, 1, q.h), b.ink);
        }
        self.zone.push((q, Zona::Volume(q, fine as u32)));
    }

    /// Quanti tick copre il disegno del volume.
    pub(super) fn fine_brano(&self) -> u32 {
        let q = self.mx.volume.quanti as u64;
        if q == 0 { self.dura() } else { self.song.tick_at(q * 250).max(1) }
    }
    fn dura(&self) -> u32 {
        self.song.end().max(8 * self.song.bar())
    }

    /// Un pezzetto del calcolo del volume; vero se c'è da ridisegnare.
    pub(super) fn passo_volume(&mut self, dt: u32) -> bool {
        if self.momento == 0 || self.motore.suona() || self.gesto != Gesto::No {
            return false;
        }
        // Registrando è solo una mappa: quella che c'è va bene.
        if self.canta_su() && self.mx.volume.tutto.is_some() {
            return false;
        }
        let dura = self.dura();
        let limite = self.song.master.fxs.iter().rposition(|s| s.id == "limitatore" && s.on).and_then(|i| finestra::dove(self, USCITA, i));
        let limite = limite.map(|(_, _, place, after)| Watch { place, after, hear: 0, even: false });
        let fino = self.in_finito();
        let v = &mut self.mx.volume;
        if v.di != self.versione || (fino && v.hz != FINE) {
            // I disegni restano quelli di prima, e si rifanno da sinistra a destra.
            (v.di, v.hz, v.fatti) = (self.versione, if fino { FINE } else { HZ }, 0);
            v.prima = v.tutto.take().or(v.prima);
            v.quanti = (self.song.ms(dura) / 250 + 4) as usize;
            v.punti.truncate(v.quanti);
            v.tono.truncate(v.quanti);
            v.onda.truncate(v.quanti * PASSI);
            v.stretta.truncate(v.quanti * PASSI);
            let eq = self.song.master.fxs.iter().rev().find(|s| s.id == "equalizzatore" && s.on);
            v.curva[1] = core::mem::replace(&mut v.curva[0], eq.map_or_else(|| vec![0.0; finito::BANDE], |s| curva(s, finito::BANDE)));
            let s = Song { cycle_on: false, click: false, ..self.song.clone() };
            let mut e = self.motore.fuori_linea(&s, v.hz);
            e.origlia(v.hz);
            v.motore = Some((e, Measures::new(v.hz as f32)));
            return true;
        }
        let Some((e, m)) = &mut v.motore else { return false };
        let limite = limite.filter(|_| fino);
        let n = (v.hz as u64 * ONDA / 1000) as usize;
        let mut q = vec![0f32; n * 2];
        v.passo = if dt > 32 { v.passo / 2 } else if dt < 20 { v.passo + 1 } else { v.passo }.clamp(1, 4 * PASSI);
        for _ in 0..v.passo {
            let k = v.fatti;
            // Il limitatore si guarda ogni dieci millesimi: fra due sguardi non fa in tempo a tornare su.
            let g = q.chunks_mut(n * 2 / 5).fold(0.0f32, |g, q| {
                e.render_f32(q);
                g.max(limite.and_then(|w| e.guarda(w)).map_or(0.0, |p| -p.gain))
            });
            let (a, b): (Vec<f32>, Vec<f32>) = q.chunks_exact(2).map(|f| (f[0], f[1])).unzip();
            m.push(&a, &b);
            let (p, s) = q.iter().fold((0.0f32, 0.0f32), |(p, s), &v| (p.max(v.abs()), s + v * v));
            metti(&mut v.onda, k, [p, prisma::audio::math::sqrt(s / (2 * n) as f32)]);
            if fino {
                metti(&mut v.stretta, k, g);
            }
            v.fatti += 1;
            if v.fatti % PASSI > 0 {
                continue;
            }
            metti(&mut v.punti, k / PASSI, m.loud.momentary().max(-99.0));
            if fino {
                let mut t = Box::new([(0.0, 0.0); finito::BANDE]);
                m.bands(&mut t[..]);
                metti(&mut v.tono, k / PASSI, t);
            }
            if v.fatti >= v.quanti * PASSI {
                (v.tutto, v.grezzo, v.motore) = (Some((m.loud.integrated(), m.peak())), e.origliato(), None);
                break;
            }
        }
        true
    }

    /// Di lato quando si mixa: il canale scelto, i suoi effetti e le mandate, in fondo l'uscita.
    pub(super) fn di_lato_mixa(&mut self, cx: &mut Ctx, p: &mut Painter, b: &Banco, r: Rect) {
        p.fill(r, b.carta);
        let (x, w) = (r.x + 16, r.w - 32);
        b.testo(p, Rect::new(x, r.y, w, CAPO), 2, "Aspetto", b.ink, true);
        let c = if self.in_finito() { USCITA } else { self.scelto() };
        let Some(t) = self.song.canale(c) else { return };
        let mut y = r.y + CAPO;
        if let Some(tr) = self.song.tracks.get(c) {
            let (seg, col) = vista::aspetto(tr);
            draw_sym(p, cx.icons, seg, Rect::new(x, y + 4, 16, 16), col);
            b.vero(p, Rect::new(x + 25, y, w - 30, 24), 2, &tr.name, b.ink, true);
        } else {
            b.testo(p, Rect::new(x, y, w, 24), 2, if c == USCITA { "Uscita" } else { &t.name }, b.ink, true);
        }
        y += 32;
        for (i, s) in t.fxs.iter().enumerate() {
            if y + 25 > r.b() - 264 {
                break;
            }
            let z = Rect::new(x - 4, y, w + 8, 23);
            let punto = b.piastra(p, z, s.name(), s.on, self.fin.as_ref().is_some_and(|f| (f.c, f.i) == (c, i)));
            self.zone.push((z, Zona::Piastra(c, i)));
            self.zone.push((punto, Zona::Punto(c, i)));
            y += 25;
        }
        let z = Rect::new(x - 4, y, w + 8, 24);
        draw_sym(p, cx.icons, Sym::Plus, Rect::new(x + 1, y + 6, 12, 12), b.ink3);
        let tc = if p.tocco(z) > 0 { b.ink } else { b.ink3 };
        b.testo(p, Rect::new(x + 17, y, w - 20, 24), 1, "Effetto", tc, false);
        self.zone.push((z, Zona::Piu(c)));
        y += 32;
        if c < self.song.tracks.len() && y + 90 < r.b() - 184 {
            p.fill(Rect::new(r.x, y, r.w, 1), b.giunto);
            b.testo(p, Rect::new(x, y + 6, w, 24), 1, "Mandate", b.ink, true);
            y += 34;
            for (k, (nome, v)) in [("Sala", t.fx.reverb), ("Eco", t.fx.echo)].into_iter().enumerate() {
                let z = Rect::new(x, y, w, 23);
                let (pieno, scritto) = mandata(v, k);
                b.mandata(p, z, nome, pieno, &scritto);
                self.zone.push((z, Zona::Mandata(c, k)));
                y += 26;
            }
        }
        // In fondo il brano esce; sopra l'uscita: adesso, e tutto il brano.
        let q = Rect::new(x, r.b() - 48, w, 32);
        self.bottone_condividi(p, b, q);
        let y = q.y - 116;
        p.fill(Rect::new(r.x, y, r.w, 1), b.giunto);
        b.testo(p, Rect::new(x, y + 6, w, 22), 1, "Uscita", b.ink, true);
        for (k, l) in self.motore.livelli.1.into_iter().enumerate() {
            b.misura(p, Rect::new(x, y + 32 + 5 * k as i32, w, 4), l, b.linea);
        }
        let (nuovo, tutto) = (self.mx.volume.tutto.is_some(), self.mx.volume.tutto.or(self.mx.volume.prima));
        for (k, (nome, v)) in [("Tutto il brano, LUFS", tutto.map(|t| t.0)), ("Picco, dB", tutto.map(|t| t.1))].into_iter().enumerate() {
            let z = Rect::new(x, y + 46 + 24 * k as i32, w, 24);
            b.testo(p, z, 1, nome, b.ink2, false);
            b.destra(p, Rect::new(z.x + 90, z.y, w - 90, 24), 1, &v.map_or_else(|| "…".into(), in_db), if nuovo { b.ink } else { b.ink3 });
        }
    }

    pub(super) fn rotella_mixer(&mut self, d: i32) {
        self.mx.x -= d * 8;
    }

    /// Le voci del «+»: gli effetti di sistema, una famiglia dopo l'altra.
    pub(super) fn voci_effetti() -> Vec<MenuItem> {
        let mut v = Vec::new();
        for (i, e) in fx::EFFECTS.iter().enumerate() {
            if i > 0 && fx::EFFECTS[i - 1].family != e.family {
                v.push(MenuItem::sep());
            }
            v.push(MenuItem::new(e.name, "", AGGIUNGI + i as u16));
        }
        v
    }

    pub(super) fn voci_piastra(&self) -> Vec<MenuItem> {
        let (c, i) = self.mx.preso;
        let n = self.song.canale(c).map_or(0, |t| t.fxs.len());
        let on = self.song.canale(c).and_then(|t| t.fxs.get(i)).is_some_and(|s| s.on);
        vec![
            MenuItem::new("Apri", "", APRI_FX), MenuItem::new("Acceso", "", ACCENDI_FX).on(on), MenuItem::sep(),
            MenuItem::new("Prima nella catena", "", SU_FX).enabled(i > 0), MenuItem::new("Dopo nella catena", "", GIU_FX).enabled(i + 1 < n), MenuItem::sep(),
            MenuItem::new("Togli l'effetto", "", VIA_FX),
        ]
    }

    /// I comandi del «+» e del menu di una piastra.
    pub(super) fn menu_effetti(&mut self, id: u16) -> bool {
        let (c, i) = self.mx.preso;
        let Some(n) = self.song.canale(c).map(|t| t.fxs.len()) else { return false };
        match id {
            APRI_FX => self.apri(c, i),
            ACCENDI_FX if i < n => self.cambia(|s| s.canale_mut(c).into_iter().for_each(|t| t.fxs[i].on ^= true)),
            SU_FX | GIU_FX if i < n && (id == SU_FX && i > 0 || id == GIU_FX && i + 1 < n) => self.sposta_effetto((c, i), (c, if id == SU_FX { i - 1 } else { i + 1 }), false),
            VIA_FX if i < n => {
                self.chiudi();
                self.cambia(|s| s.canale_mut(c).into_iter().for_each(|t| drop(t.fxs.remove(i))));
            }
            AGGIUNGI..APRI_FX if n < 16 => {
                let Some(s) = fx::EFFECTS.get((id - AGGIUNGI) as usize).and_then(|e| Slot::new(e.id)) else { return false };
                self.cambia(|b| {
                    if let Some(t) = b.canale_mut(c) {
                        t.fxs.push(s);
                    }
                });
                self.apri(c, n);
            }
            _ => return false,
        }
        true
    }

    /// Porta un effetto in un altro posto, anche di un altro canale; con `copia` resta anche dov'era.
    pub(super) fn sposta_effetto(&mut self, da: (usize, usize), a: (usize, usize), copia: bool) {
        let Some(s) = self.song.canale(da.0).and_then(|t| t.fxs.get(da.1)).cloned() else { return };
        self.chiudi();
        self.cambia(|b| {
            if !copia {
                b.canale_mut(da.0).into_iter().for_each(|t| drop(t.fxs.remove(da.1)));
            }
            if let Some(t) = b.canale_mut(a.0) {
                t.fxs.insert(a.1.min(t.fxs.len()), s);
            }
        });
    }

    /// Dove sta il mixer quando si mixa: il volume sopra, i canali sotto, il canale scelto di lato.
    pub(super) fn disegna_mixa(&mut self, cx: &mut Ctx, p: &mut Painter, b: &Banco, r: Rect) {
        if self.facile {
            return self.mixa_facile(cx, p, b, r);
        }
        if self.in_consegna() {
            return self.tavola(cx, p, b, r);
        }
        if self.in_finito() {
            return self.finito(cx, p, b, r);
        }
        let lato = if self.lato && r.w >= 720 { LATO } else { 0 };
        let br = Rect::new(r.x, r.y, r.w - lato - (lato > 0) as i32, r.h);
        if lato > 0 {
            self.di_lato_mixa(cx, p, b, Rect::new(br.r() + 1, r.y, lato, r.h));
        }
        let alto = if br.h >= 560 { 116 } else { 0 };
        self.mx.viste = alto > 0;
        if alto > 0 {
            self.volume_brano(p, b, Rect::new(br.x, br.y, br.w, alto));
        }
        self.mixer(cx, p, b, Rect::new(br.x, br.y + alto + (alto > 0) as i32, br.w, br.h - alto - (alto > 0) as i32));
    }
}

/// La risposta in frequenza di un equalizzatore, in `n` punti da 20 Hz a 20 kHz.
pub(super) fn curva(s: &Slot, n: usize) -> Vec<f32> {
    let Some(info) = s.sys() else { return vec![0.0; n] };
    let mut f = fx::Fx::new(info, 48_000.0);
    let v: Vec<(usize, f32)> = s.vals.iter().copied().take(info.len()).enumerate().collect();
    f.load(&v);
    (0..n).map(|k| f.curve(None, 20.0 * prisma::audio::math::pow(1000.0, k as f32 / (n - 1) as f32))).collect()
}
