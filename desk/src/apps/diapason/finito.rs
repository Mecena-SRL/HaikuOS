//! Il brano finito (docs/diapason.md §12): è l'uscita guardata da vicino. Tono, larghezza e volume girano le stesse
//! piastre del mixer; la fascia dice dove stanno di solito i brani finiti, l'ambra dove si esce.
use super::{finestra::decimale, mixer, Diapason, Gesto, Zona};
use crate::app::{Chiede, Ctx, MenuItem};
use crate::banco::{in_db, Banco, CAPO, LATO};
use crate::geom::{fade, mix, Rect};
use crate::paint::Painter;
use crate::text::{Face, Weight};
use alloc::{format, string::String, vec::Vec};
use prisma::audio::math;
use suite::diapason::{carattere::CARATTERI, plugin::Slot, Song};

/// Id di menu: il carattere del brano, e quello del limitatore.
pub(super) const CARATTERE: u16 = super::tavola::FINE + 1;
const MODO: u16 = CARATTERE + 4;
pub(super) const FINE: u16 = MODO + 2;
/// Le viste dal menu: il brano finito, la consegna.
pub(super) const VISTE: u16 = FINE;

/// In quante altezze si misura il tono, da 20 Hz a 20 kHz.
pub(super) const BANDE: usize = 72;
/// Quanto è larga la fascia, da una parte e dall'altra, in dB.
const FASCIA: f32 = 4.5;
/// Quanto si può alzare un'altezza tirando il suo punto: chi finisce un brano lavora di fino.
const CORSA: f32 = 12.0;
/// Quanti secondi si vedono nel volume.
const FINESTRA: u64 = 8_000;

/// Che cosa si preme nel brano finito; i valori portano il riquadro in cui si tirano.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Cosa {
    Carattere,
    Era(bool),
    Pari,
    Tono,
    Punto(u8, Rect),
    Bassi(Rect),
    Largo(Rect),
    Spinta(i32, i32),
    Modo,
}

/// Dove stanno di solito i brani finiti: scendono di 5 dB per ottava da 100 Hz a 4 kHz, poi di più, e sotto i 60 Hz
/// quasi niente (Pestana, Ma e Reiss, AES 135, 772 brani). Qui per altezze larghe uguali: 3 dB per ottava in meno.
fn solito(hz: f32) -> f32 {
    // In ottave sopra i cento: un tratto dopo l'altro, con gli angoli arrotondati.
    let o = math::log2(hz / 100.0);
    let tratto = |o: f32| match o {
        _ if o < -0.7 => 14.0 * (o + 0.7),
        _ if o < 0.0 => 0.0,
        _ if o < 5.3 => -2.0 * o,
        _ => -10.6 - 3.2 * (o - 5.3) - 1.6 * (o - 5.3) * (o - 5.3),
    };
    (-3..=3).map(|k| tratto(o + k as f32 * 0.2)).sum::<f32>() / 7.0
}
fn hz_di(q: f32) -> f32 {
    20.0 * math::pow(1000.0, q)
}
fn posto(hz: f32) -> f32 {
    math::log2(hz / 20.0) / math::log2(1000.0)
}
/// «3,1 kHz», «250 Hz».
fn altezza(hz: f32) -> String {
    if hz >= 1000.0 { format!("{} kHz", decimale(hz / 1000.0)) } else { format!("{} Hz", hz as i32) }
}

/// Il tono di un pezzo di brano: per altezza quanto, in dB, e quanto ai lati in media e al massimo (0 al centro, mezzo
/// niente in comune).
type Tono = Vec<(f32, f32, f32)>;

impl Diapason {
    pub(super) fn in_finito(&self) -> bool {
        self.momento == 1 && !self.facile && self.con.vista == 1
    }
    fn valore_fine(&self, id: &str, v: &str) -> Option<f32> {
        let s = self.song.master.fxs.iter().rev().find(|s| s.id == id && s.on)?;
        Some(s.vals[s.index(v)?])
    }
    /// Gira i valori di un effetto dell'uscita, che nasce la prima volta che lo si tocca.
    fn gira_fine(&mut self, id: &str, v: &[(&str, f32)]) {
        let Some(s) = self.song.rifinisce(id).and_then(|i| self.song.master.fxs.get_mut(i)) else { return };
        for (k, v) in v {
            if let Some(k) = s.index(k) {
                s.set(k, *v);
            }
        }
        (self.motore.vecchio, self.modificato) = (true, true);
    }

    // ------------------------------------------------------------ il confronto

    /// Di quanto il brano finito è più forte di com'era.
    fn scarto(&self) -> Option<f32> {
        let v = &self.mx.volume;
        Some(v.tutto.or(v.prima)?.0 - v.grezzo?)
    }
    /// Che cosa si sente al posto del brano: com'era, o com'è ma non più forte.
    pub(super) fn ascolto(&self) -> Option<Song> {
        if self.facile {
            return self.song.senza_carattere();
        }
        let d = self.scarto().filter(|_| self.con.pari).unwrap_or(0.0);
        let mut s = if self.con.era { self.song.grezzo() } else { self.song.clone() };
        let meno = if self.con.era { -d } else { d };
        if meno > 0.1 {
            // Un compressore che non stringe: abbassa e basta, dopo tutti gli altri.
            let mut k = Slot::new("compressore")?;
            for (id, v) in [("rapporto", 1.0), ("recupera", -meno)] {
                k.set(k.index(id)?, v);
            }
            s.master.fxs.push(k);
        }
        Some(s)
    }
    // ------------------------------------------------------------ i gesti

    pub(super) fn giu_finito(&mut self, c: Cosa, r: Rect, x: i32, y: i32, clicks: u8) {
        let due = clicks == 2;
        match c {
            Cosa::Era(_) | Cosa::Pari => {
                let (prima, pari) = if self.fac.era.is_some() { (self.con.era, self.con.pari) } else { (false, false) };
                // La prima volta che si torna a com'era il volume è pari, se no vince il più forte.
                (self.con.era, self.con.pari) = match c {
                    Cosa::Era(si) => (si, pari || self.fac.era.is_none()),
                    _ => (prima, !pari),
                };
                self.fac.era = if self.con.era || self.con.pari { self.ascolto() } else { None };
                self.motore.vecchio = true;
            }
            Cosa::Carattere => {
                let ora = self.song.carattere().map(|c| c.0);
                let v = CARATTERI.iter().enumerate().map(|(i, c)| MenuItem::new(c.0, "", CARATTERE + i as u16).on(ora == Some(i))).collect();
                self.chiede = Some(Chiede::Menu(v, r.x, r.b() + 4));
            }
            Cosa::Modo => {
                let ora = self.valore_fine("limitatore", "carattere").unwrap_or(0.0) as usize;
                let v = MODI.iter().enumerate().map(|(i, m)| MenuItem::new(m, "", MODO + i as u16).on(ora == i)).collect();
                self.chiede = Some(Chiede::Menu(v, r.x, r.b() + 4));
            }
            // Due clic aggiungono un punto lì, due clic sul punto lo tolgono.
            Cosa::Tono if due => {
                let libero = (0..16).find(|k| self.valore_fine("equalizzatore", &format!("{k}.acceso")).unwrap_or(0.0) == 0.0);
                if let Some(k) = libero {
                    self.ricorda();
                    self.con.punto = k;
                    self.gira_fine("equalizzatore", &[(&format!("{k}.acceso"), 1.0), (&format!("{k}.forma"), 0.0), (&format!("{k}.largo"), 1.0)]);
                    self.gesto = Gesto::Fine(Cosa::Punto(k, r));
                    self.tira_fine(x, y);
                }
            }
            Cosa::Punto(k, _) => {
                self.con.punto = k;
                self.ricorda();
                self.gesto = Gesto::Fine(c);
                if due {
                    self.gira_fine("equalizzatore", &[(&format!("{k}.acceso"), 0.0)]);
                }
            }
            Cosa::Largo(_) | Cosa::Spinta(..) | Cosa::Bassi(_) => {
                self.ricorda();
                self.gesto = Gesto::Fine(match c {
                    Cosa::Spinta(..) => Cosa::Spinta(y, (self.valore_fine("limitatore", "spinta").unwrap_or(0.0) * 10.0) as i32),
                    c => c,
                });
                match c {
                    Cosa::Largo(_) if due => self.gira_fine("larghezza", &[("largo", 100.0)]),
                    Cosa::Spinta(..) if due => self.gira_fine("limitatore", &[("spinta", 0.0)]),
                    Cosa::Largo(_) => self.tira_fine(x, y),
                    _ => return,
                }
                if due {
                    self.toccato();
                    self.gesto = Gesto::No;
                }
            }
            _ => {}
        }
    }
    pub(super) fn tira_fine(&mut self, x: i32, y: i32) {
        let Gesto::Fine(c) = self.gesto else { return };
        let q = |a: i32, da: i32, w: i32| ((a - da) as f32 / w.max(1) as f32).clamp(0.0, 1.0);
        match c {
            Cosa::Punto(k, g) => {
                let db = (g.cy() - y) as f32 / (g.h / 2) as f32 * CORSA;
                self.gira_fine("equalizzatore", &[(&format!("{k}.dove"), math::round(hz_di(q(x, g.x, g.w)))), (&format!("{k}.quanto"), math::round(db.clamp(-CORSA, CORSA) * 10.0) / 10.0)]);
            }
            Cosa::Bassi(g) => self.gira_fine("larghezza", &[("bassi", math::round(hz_di(q(g.b() - y, 0, g.h)).min(500.0)))]),
            Cosa::Largo(g) => self.gira_fine("larghezza", &[("largo", math::round(q(x, g.x, g.w) * 200.0))]),
            // Un punto di mano, un decimo di decibel.
            Cosa::Spinta(da, v) => self.gira_fine("limitatore", &[("spinta", ((v + da - y) as f32 / 10.0).clamp(0.0, 30.0))]),
            _ => {}
        }
    }
    /// La rotella allarga e stringe il punto scelto.
    pub(super) fn rotella_fine(&mut self, d: i32) {
        let id = format!("{}.largo", self.con.punto);
        if let Some(v) = self.valore_fine("equalizzatore", &id) {
            self.ricorda();
            self.gira_fine("equalizzatore", &[(&id, math::round(v * math::pow(1.1, -d.signum() as f32) * 100.0) / 100.0)]);
            self.toccato();
        }
    }
    pub(super) fn menu_finito(&mut self, id: u16) {
        if id < MODO {
            return self.cambia(|s| s.dai_carattere((id - CARATTERE) as usize, 60));
        }
        self.ricorda();
        self.gira_fine("limitatore", &[("carattere", (id - MODO) as f32)]);
        self.toccato();
    }

    // ------------------------------------------------------------ il disegno

    /// Il tono dei tre secondi intorno alla testina mentre suona, se no di tutto il brano. La curva girata dopo la
    /// misura si aggiunge a conto fatto: si vede subito, e la misura vera arriva dopo.
    fn tono(&self, curva: &[f32]) -> Option<Tono> {
        let v = &self.mx.volume;
        let qui = (self.song.ms(self.testina) / 250) as usize;
        let (da, a) = if self.motore.suona() { (qui.saturating_sub(6), qui + 6) } else { (0, v.tono.len()) };
        let pezzi = v.tono.get(da..a.min(v.tono.len())).filter(|t| !t.is_empty())?;
        let piu = |fatta: &[f32]| -> Vec<f32> { (0..BANDE).map(|i| math::pow(10.0, (curva[i] - fatta.get(i).copied().unwrap_or(curva[i])) / 10.0)).collect() };
        let peso = [piu(&v.curva[0]), piu(&v.curva[1])];
        let mut t = [(0.0f32, 0.0f32, 0.0f32); BANDE];
        let n = pezzi.len() as f32;
        for (k, p) in pezzi.iter().enumerate() {
            let w = &peso[(da + k >= v.fatti / mixer::PASSI) as usize];
            for (i, (t, &(e, s))) in t.iter_mut().zip(p.iter()).enumerate() {
                (t.0, t.1) = (t.0 + e * w[i] / n, t.1 + s * w[i] / n);
            }
        }
        // Quanto si allarga al massimo, contando solo quando a quell'altezza c'è davvero qualcosa.
        for (i, t) in t.iter_mut().enumerate() {
            t.2 = pezzi.iter().map(|p| p[i]).filter(|q| q.0 > t.0 * 0.5).fold(0.0, |m, (e, s)| f32::max(m, s / e));
        }
        // Un poco di ogni vicina: l'orecchio non sente gli scalini fra due altezze.
        let vicine = |i: usize| [t[i.saturating_sub(1)], t[i], t[i], t[(i + 1).min(BANDE - 1)]];
        Some((0..BANDE).map(|i| {
            let (e, s, m) = vicine(i).iter().fold((0.0, 0.0, 0.0), |a, t| (a.0 + t.0 / 4.0, a.1 + t.1 / 4.0, a.2 + t.2 / 4.0));
            (3.0103 * math::log2(e + 1e-12), if e > 0.0 { s / e } else { 0.0 }, m)
        }).collect())
    }

    pub(super) fn finito(&mut self, cx: &mut Ctx, p: &mut Painter, b: &Banco, r: Rect) {
        let lato = if self.lato && r.w >= 720 { LATO } else { 0 };
        let br = Rect::new(r.x, r.y, r.w - lato - (lato > 0) as i32, r.h);
        if lato > 0 {
            self.di_lato_mixa(cx, p, b, Rect::new(br.r() + 1, r.y, lato, r.h));
        }
        p.fill(Rect::new(br.x, br.y, br.w, CAPO), b.carta);
        self.viste(p, b, Rect::new(br.x + 16, br.y, br.w - 380, CAPO));
        self.confronto(cx, p, b, Rect::new(br.x, br.y, br.w, CAPO));
        let mut y = br.y + CAPO;
        if br.h >= 560 {
            let q = Rect::new(br.x, y, br.w, br.h / 8);
            self.mappa(p, b, q);
            self.trattenuto(p, b, q);
            y += q.h + 1;
        }
        let sotto = if br.h >= 480 { (br.h * 25 / 100).clamp(172, 240) } else { 0 };
        let alto = br.b() - sotto - y - (sotto > 0) as i32;
        let largo = if br.w >= 700 { (br.w * 27 / 100).clamp(240, 460) } else { 0 };
        let w = br.w - largo - (largo > 0) as i32;
        let curva = self.song.master.fxs.iter().find(|s| s.id == "equalizzatore" && s.on).map_or_else(|| alloc::vec![0.0; BANDE], |s| mixer::curva(s, BANDE));
        let tono = self.tono(&curva);
        self.tono_tessera(p, b, Rect::new(br.x, y, w, alto), &tono);
        if largo > 0 {
            self.larghezza(p, b, Rect::new(br.x + w + 1, y, largo, alto), &tono);
        }
        if sotto > 0 {
            let q = Rect::new(br.x, br.b() - sotto, w, sotto);
            self.volume_fine(cx, p, b, q);
            if largo > 0 {
                self.arriva(p, b, Rect::new(q.r() + 1, q.y, largo, sotto), &tono);
            }
        }
    }

    /// Il carattere, e com'era accanto a com'è.
    fn confronto(&mut self, cx: &mut Ctx, p: &mut Painter, b: &Banco, r: Rect) {
        let su = self.fac.era.is_some();
        let (era, pari) = (su && self.con.era, su && self.con.pari);
        let voci = [(None, crate::lang::tr("Com'era")), (None, crate::lang::tr("Adesso"))];
        let w: i32 = voci.iter().map(|v| p.text_w(b.t[2], v.1) + 26).sum();
        let g = Rect::new(r.r() - 12 - w, r.y + 4, w, 24);
        for (k, z) in b.gruppo(p, cx.icons, g, &voci, !era as usize).into_iter().enumerate() {
            self.zone.push((z, Zona::Fine(Cosa::Era(k == 0))));
        }
        let mut x = g.x - 14;
        if r.w >= 640 {
            let q = Rect::new(x - 8, r.cy() - 4, 8, 8);
            if pari { p.rrect(q, 4, b.accento) } else { p.stroke(q, 4, 1, b.ink3) }
            let da = b.destra(p, Rect::new(x - 180, r.y, 164, r.h), 1, "A volume pari", if pari { b.ink } else { b.ink2 });
            self.zone.push((Rect::new(da - 4, r.y, x - da + 8, r.h), Zona::Fine(Cosa::Pari)));
            x = da - 20;
        }
        if r.w >= 560 {
            let nome = self.song.carattere().map_or(if self.song.fila().is_some() { "Su misura" } else { "Scegli un carattere" }, |c| CARATTERI[c.0].0);
            let q = b.tendina(p, cx.icons, Rect::new(x - 150, r.y, 150, r.h), nome);
            self.zone.push((q, Zona::Fine(Cosa::Carattere)));
        }
    }

    /// Dove il limitatore ha lavorato, in cima all'onda.
    fn trattenuto(&self, p: &mut Painter, b: &Banco, r: Rect) {
        let v = &self.mx.volume;
        let n = (self.song.ms(self.song.end().max(1)) / mixer::ONDA).max(1) as usize;
        for x in 0..r.w {
            let (da, a) = (x as usize * n / r.w as usize, ((x as usize + 1) * n).div_ceil(r.w as usize));
            let g = v.stretta.get(da..a.min(v.stretta.len())).map_or(0.0, |s| s.iter().fold(0.0f32, |m, g| m.max(*g)));
            if g > 1.0 {
                p.fill(Rect::new(r.x + x, r.y + 20, 1, (g * 1.5).min(8.0) as i32), b.ambra);
            }
        }
    }

    /// Il tono: il pieno è il brano, la fascia dove stanno di solito gli altri, la curva quello che si cambia.
    fn tono_tessera(&mut self, p: &mut Painter, b: &Banco, r: Rect, tono: &Option<Tono>) {
        p.fill(r, b.carta);
        let fine = b.testo(p, Rect::new(r.x + 16, r.y, 100, CAPO), 2, "Tono", b.ink, true);
        // I numeri del punto scelto, o come se ne mette uno.
        let (k, e) = (self.con.punto, "equalizzatore");
        let val = |d: &Diapason, k: u8, v: &str| d.valore_fine(e, &format!("{k}.{v}"));
        let scelto = val(self, k, "acceso").is_some_and(|v| v > 0.0);
        let dice = if scelto {
            format!("{}    {} dB    {} {}", altezza(val(self, k, "dove").unwrap_or(0.0)), in_db(val(self, k, "quanto").unwrap_or(0.0)), decimale(val(self, k, "largo").unwrap_or(0.0)), crate::lang::tr("ottave"))
        } else {
            crate::lang::tr("Due clic aggiungono un punto").into()
        };
        let x = b.destra(p, Rect::new(r.x + 100, r.y, r.w - 116, CAPO), 1, &dice, if scelto { b.ink } else { b.ink3 });
        let legenda = crate::lang::tr("Dove stanno gli altri brani");
        let lw = p.text_w(b.t[1], legenda);
        if x - 30 - lw - 26 > fine {
            (0..3).for_each(|i| p.fill(Rect::new(fine + 24 + i * 7, r.y + CAPO / 2, 4, 2), mix(b.carta, b.accento, 170)));
            b.testo(p, Rect::new(fine + 50, r.y, lw + 4, CAPO), 1, legenda, b.ink3, false);
        }
        let piede = if r.h >= 260 { 54 } else { 0 };
        let q = Rect::new(r.x, r.y + CAPO, r.w, r.h - CAPO - piede);
        p.fill(q, b.incavo);
        let old = p.clip_to(q);
        let g = Rect::new(q.x, q.y, q.w, q.h - 20);
        let x_hz = |hz: f32| g.x + (g.w as f32 * posto(hz)) as i32;
        for (hz, t) in [(30.0, "30"), (60.0, "60"), (120.0, "120"), (250.0, "250"), (500.0, "500"), (1000.0, "1k"), (2000.0, "2k"), (4000.0, "4k"), (8000.0, "8k"), (16_000.0, "16k")] {
            p.fill(Rect::new(x_hz(hz), g.y, 1, g.h), b.linea);
            p.center_ex(Rect::new(x_hz(hz) - 20, g.b() + 1, 40, 18), b.t[0], t, b.ink3, Face::Ui, Weight::Regular);
        }
        // Il livello del brano si toglie: qui conta la forma, non quanto è forte.
        let alt = |i: usize| hz_di((i as f32 + 0.5) / BANDE as f32);
        let scarti: Option<Vec<f32>> = tono.as_ref().map(|t| {
            let mezzo = (0..BANDE).filter(|&i| (100.0..4000.0).contains(&alt(i)));
            let d: Vec<f32> = (0..BANDE).map(|i| t[i].0 - solito(alt(i))).collect();
            let (s, n) = mezzo.fold((0.0, 0.0), |(s, n), i| (s + d[i], n + 1.0));
            d.into_iter().map(|x| x - s / n).collect()
        });
        // Da 14 dB sopra a 42 sotto.
        let y = |v: f32| (g.y as f32 + g.h as f32 * ((14.0 - v) / 56.0).clamp(0.0, 1.0)) as i32;
        let (fondo, tuo, fuori) = (mix(b.incavo, b.accento, 46), mix(b.incavo, b.ink3, 120), b.ambra);
        for x in 0..g.w {
            let q = x as f32 / g.w as f32;
            let s = solito(hz_di(q));
            let (su, giu) = (y(s + FASCIA), y(s - FASCIA));
            p.fill(Rect::new(g.x + x, su, 1, giu - su), fondo);
            if let Some(d) = &scarti {
                let k = (q * BANDE as f32 - 0.5).clamp(0.0, (BANDE - 1) as f32);
                let (i, f) = (k as usize, k - k as usize as f32);
                let f = f * f * (3.0 - 2.0 * f);
                let cima = y(s + d[i] + (d[(i + 1).min(BANDE - 1)] - d[i]) * f);
                p.fill(Rect::new(g.x + x, cima.max(giu), 1, g.b() - cima.max(giu)), tuo);
                p.fill(Rect::new(g.x + x, cima.clamp(su, giu), 1, giu - cima.clamp(su, giu)), mix(fondo, b.ink3, 120));
                p.fill(Rect::new(g.x + x, cima, 1, su - cima), fade(fuori, 200));
            }
        }
        // La curva, sulla sua scala.
        let y_db = |db: f32| g.cy() - (db.clamp(-CORSA, CORSA) / CORSA * (g.h / 2) as f32) as i32;
        for db in [6.0, 0.0, -6.0] {
            p.fill(Rect::new(g.x, y_db(db), g.w, 1), if db == 0.0 { b.forte } else { b.linea });
            b.destra(p, Rect::new(g.x, y_db(db) - 15, g.w - 8, 14), 0, &in_db(db).replace(",0", ""), b.ink3);
        }
        for x in (0..g.w).filter(|x| x % 7 < 4) {
            p.fill(Rect::new(g.x + x, y(solito(hz_di(x as f32 / g.w as f32))), 1, 1), mix(b.incavo, b.accento, 170));
        }
        self.zone.push((g, Zona::Fine(Cosa::Tono)));
        let era = self.fac.era.is_some() && self.con.era;
        let chiaro = if era { b.ink3 } else { b.ink };
        if let Some(s) = self.song.master.fxs.iter().rev().find(|s| s.id == e && s.on) {
            let n = (g.w / 4).max(8) as usize;
            let v = mixer::curva(s, n);
            let at = |k: usize| ((g.x + g.w * k as i32 / (n as i32 - 1)) * 16, g.cy() * 16 - (v[k].clamp(-CORSA, CORSA) / CORSA * (g.h * 8) as f32) as i32);
            for k in 1..n {
                let (a, z) = (at(k - 1), at(k));
                p.seg(a.0, a.1, z.0, z.1, 28, chiaro);
            }
        }
        for n in 0..16 {
            if val(self, n, "acceso").unwrap_or(0.0) == 0.0 {
                continue;
            }
            // Un taglio non ha un quanto: il suo punto sta sullo zero.
            let db = if val(self, n, "forma").is_some_and(|f| (3.0..5.0).contains(&f)) { 0.0 } else { val(self, n, "quanto").unwrap_or(0.0) };
            let c = (x_hz(val(self, n, "dove").unwrap_or(1000.0)), y_db(db));
            let z = Rect::new(c.0 - 12, c.1 - 12, 24, 24);
            let sopra = p.tocco(z) > 0;
            p.circle(c.0, c.1, if sopra { 8 } else { 7 }, chiaro);
            if n != k {
                p.circle(c.0, c.1, if sopra { 6 } else { 5 }, b.incavo);
            }
            self.zone.push((z, Zona::Fine(Cosa::Punto(n, g))));
        }
        p.restore(old);
        if piede == 0 {
            return;
        }
        for (i, (nome, da, a)) in [("Bassi", 40.0, 150.0), ("Corpo", 150.0, 500.0), ("Voce", 500.0, 2000.0), ("Presenza", 2000.0, 6000.0), ("Aria", 6000.0, 16_000.0)].into_iter().enumerate() {
            let q = Rect::new(r.x + 16 + (r.w - 16) * i as i32 / 5, q.b() + 4, (r.w - 16) / 5, 46);
            b.testo(p, Rect::new(q.x, q.y, q.w, 20), 1, nome, b.ink3, false);
            let d = scarti.as_ref().map(|d| {
                let (s, n) = (0..BANDE).filter(|&i| (da..a).contains(&alt(i))).fold((0.0, 0.0), |(s, n), i| (s + d[i], n + 1.0));
                s / n
            });
            let c = if d.is_some_and(|d| d.abs() > FASCIA) { b.ambra } else { b.ink };
            b.vero(p, Rect::new(q.x, q.y + 19, q.w, 24), 2, &d.map_or_else(|| "…".into(), in_db), c, false);
        }
    }

    /// La larghezza, letta come un albero: in fondo i bassi, in cima l'aria.
    fn larghezza(&mut self, p: &mut Painter, b: &Banco, r: Rect, tono: &Option<Tono>) {
        p.fill(r, b.carta);
        b.testo(p, Rect::new(r.x + 16, r.y, 120, CAPO), 2, "Larghezza", b.ink, true);
        let piede = if r.h >= 260 { 54 } else { 40 };
        let q = Rect::new(r.x, r.y + CAPO, r.w, r.h - CAPO - piede);
        p.fill(q, b.incavo);
        let g = Rect::new(q.x, q.y + 6, q.w, q.h - 26);
        p.fill(Rect::new(g.cx(), g.y, 1, g.h), b.forte);
        let (largo, bassi) = (self.valore_fine("larghezza", "largo").unwrap_or(100.0), self.valore_fine("larghezza", "bassi").unwrap_or(20.0));
        let y_hz = |hz: f32| g.b() - (g.h as f32 * posto(hz)) as i32;
        if let Some(t) = tono {
            // Due suoni senza niente in comune riempiono tutto lo spazio.
            let w = |s: f32| (math::pow((s * 2.0).clamp(0.0, 1.0), 0.75) * (g.w / 2 - 46) as f32) as i32 + 1;
            for y in (0..g.h).step_by(4) {
                let k = (y as f32 / g.h as f32 * BANDE as f32 - 0.5).clamp(0.0, (BANDE - 1) as f32);
                let (i, f) = (k as usize, k - k as usize as f32);
                let (a, z) = (t[i], t[(i + 1).min(BANDE - 1)]);
                let (media, punta) = (w(a.1 + (z.1 - a.1) * f), w(a.2 + (z.2 - a.2) * f));
                let c = if a.1 > 0.1 && y as f32 / (g.h as f32) < posto(120.0) { b.ambra } else { b.ink2 };
                p.fill(Rect::new(g.cx() - punta, g.b() - y - 2, 2 * punta, 2), mix(b.incavo, b.ink3, 120));
                p.fill(Rect::new(g.cx() - media, g.b() - y - 2, 2 * media, 2), c);
            }
            let (e, s) = t.iter().fold((0.0, 0.0), |(e, s), t| { let x = math::pow(10.0, t.0 / 10.0); (e + x, s + x * t.1) });
            b.destra(p, Rect::new(r.x + 130, r.y, r.w - 146, CAPO), 1, &format!("{} {}", crate::lang::tr("Fase"), in_db(1.0 - 2.0 * s / f32::max(e, 1e-9))), b.ink2);
        }
        for (hz, t) in [(60.0, "60"), (250.0, "250"), (1000.0, "1k"), (4000.0, "4k"), (16_000.0, "16k")] {
            b.vero(p, Rect::new(g.x + 10, y_hz(hz) - 8, 34, 16), 0, t, b.ink3, false);
        }
        for (x, t) in [(g.x + g.w / 4, "Sinistra"), (g.x + g.w * 3 / 4, "Destra")] {
            p.center_ex(Rect::new(x - 50, q.b() - 19, 100, 18), b.t[0], crate::lang::tr(t), b.ink3, Face::Ui, Weight::Regular);
        }
        // Sotto questa linea tutto resta al centro.
        let (y, attiva) = (y_hz(bassi), bassi > 20.0);
        let z = Rect::new(g.x, y - 7, g.w, 14);
        let c = if attiva || p.tocco(z) > 0 { b.accento } else { b.ink3 };
        p.fill(Rect::new(g.x + 46, y - 1, g.w - 58, 2), c);
        p.rrect(Rect::new(g.r() - 18, y - 5, 10, 10), 3, c);
        let dice = if attiva { format!("{} {}, {}", crate::lang::tr("sotto"), altezza(bassi), crate::lang::tr("al centro")) } else { crate::lang::tr("tira su: i bassi al centro").into() };
        let dw = p.width_raw(b.t[0], &dice, Face::Ui, Weight::Regular);
        let q = Rect::new(g.r() - 34 - dw, if attiva { y + 6 } else { y - 24 }, dw + 12, 18);
        p.rrect(q, 5, b.incavo);
        b.vero(p, Rect::new(q.x + 6, q.y, dw + 2, 18), 0, &dice, b.ink2, false);
        self.zone.push((z, Zona::Fine(Cosa::Bassi(g))));
        let y = r.b() - piede;
        b.testo(p, Rect::new(r.x + 16, y, 80, piede), 1, "Quanto", b.ink2, false);
        b.destra(p, Rect::new(r.r() - 60, y, 44, piede), 1, &format!("{}%", largo as i32), b.ink);
        let corsa = Rect::new(r.x + 80, y, r.w - 80 - 70, piede);
        b.cursa(p, corsa, largo / 200.0);
        self.zone.push((corsa, Zona::Fine(Cosa::Largo(corsa))));
    }

    /// Il volume: una manopola sola, e quello che il limitatore trattiene, dall'alto.
    fn volume_fine(&mut self, cx: &mut Ctx, p: &mut Painter, b: &Banco, r: Rect) {
        p.fill(r, b.carta);
        b.testo(p, Rect::new(r.x + 16, r.y, 120, CAPO), 2, "Volume", b.ink, true);
        let l = |v| self.valore_fine("limitatore", v);
        let (spinta, tetto, modo) = (l("spinta").unwrap_or(0.0), l("tetto").unwrap_or(-1.0), l("carattere").unwrap_or(0.0));
        let v = &self.mx.volume;
        let max = v.stretta.iter().fold(0.0f32, |m, g| m.max(*g));
        let dice = if max < 0.1 { crate::lang::tr("Non trattiene niente").into() } else { format!("{} {} dB", crate::lang::tr("Trattiene fino a"), decimale(max)) };
        b.destra(p, Rect::new(r.x + 130, r.y, r.w - 146, CAPO), 1, &dice, b.ink2);
        let col = 132;
        let k = Rect::new(r.x, r.y + CAPO, col, r.h - CAPO);
        let rag = ((k.h - 74) / 2).clamp(20, 38);
        b.manopola(p, k.cx(), k.y + rag + 6, rag, -1.0, spinta / 15.0 - 1.0, b.accento);
        let y = k.y + rag * 2 + 4;
        p.center_ex(Rect::new(k.x, y, k.w, 18), b.t[1], crate::lang::tr("Spinta"), b.ink, Face::Ui, Weight::Regular);
        p.center_ex(Rect::new(k.x, y + 17, k.w, 18), b.t[1], &format!("{} dB", in_db(spinta)), b.ink3, Face::Ui, Weight::Regular);
        let m = MODI[modo as usize % 3];
        let mw = p.text_w(b.t[1], crate::lang::tr(m)) + 16;
        let z = b.tendina(p, cx.icons, Rect::new(k.cx() - mw / 2, y + 34, mw, 24), m);
        // Gli otto secondi intorno alla testina.
        let q = Rect::new(r.x + col, r.y + CAPO, r.w - col, r.h - CAPO);
        p.fill(q, b.incavo);
        let old = p.clip_to(q);
        let cima = q.y + 26;
        let y = |a: f32| q.b() - (a / math::pow(10.0, tetto / 20.0) * (q.b() - cima) as f32) as i32;
        let da = self.song.ms(self.testina) as i64 - FINESTRA as i64 / 2;
        let x_ms = |ms: i64| q.x + ((ms - da) * q.w as i64 / FINESTRA as i64) as i32;
        let primo = da.div_euclid(mixer::ONDA as i64);
        for k in primo..=primo + (FINESTRA / mixer::ONDA) as i64 {
            let Some((o, g)) = usize::try_from(k).ok().and_then(|k| Some((v.onda.get(k)?, v.stretta.get(k).copied().unwrap_or(0.0)))) else { continue };
            let (x, x1) = (x_ms(k * mixer::ONDA as i64), x_ms((k + 1) * mixer::ONDA as i64));
            let w = (x1 - x - 1).max(1);
            p.fill(Rect::new(x, y(o[0]), w, q.b() - y(o[0])), mix(b.incavo, b.ink3, 120));
            p.fill(Rect::new(x, y(o[1]), w, q.b() - y(o[1])), b.ink3);
            if g > 0.1 {
                p.fill(Rect::new(x, q.y, w, (g * 5.0) as i32 + 1), b.ambra);
            }
        }
        (q.x..q.r()).step_by(7).for_each(|x| p.fill(Rect::new(x, cima, 4, 1), b.ink2));
        b.destra(p, Rect::new(q.x, cima - 17, q.w - 10, 16), 0, &format!("{} {} dB", crate::lang::tr("tetto"), in_db(tetto)), b.ink2);
        p.fill(Rect::new(q.cx(), q.y, 1, q.h), b.ink);
        p.restore(old);
        self.zone.push((Rect::new(k.x, k.y, k.w, rag * 2 + 40), Zona::Fine(Cosa::Spinta(0, 0))));
        self.zone.push((z, Zona::Fine(Cosa::Modo)));
    }

    /// Che cosa gli succede dove lo ascoltano.
    fn arriva(&self, p: &mut Painter, b: &Banco, r: Rect, tono: &Option<Tono>) {
        p.fill(r, b.carta);
        b.testo(p, Rect::new(r.x + 16, r.y, r.w - 32, CAPO), 2, "Come arriverà", b.ink, true);
        let v = &self.mx.volume;
        let fresco = v.tutto.is_some() && v.di == self.versione;
        let misura = v.tutto.or(v.prima);
        // I bassi ai lati fanno saltare la puntina.
        let larghi = tono.as_ref().is_some_and(|t| t[..(posto(120.0) * BANDE as f32) as usize].iter().any(|t| t.1 > 0.1));
        let righe = [("Musica in rete", Some(-14.0)), ("Televisione", Some(-23.0)), ("Cinema", Some(-27.0)), ("Disco e file", None), ("Vinile", None)];
        let alta = ((r.h - CAPO - 6) / 5).min(30);
        for (i, (nome, dove)) in righe.into_iter().enumerate() {
            let q = Rect::new(r.x + 16, r.y + CAPO + alta * i as i32, r.w - 32, alta);
            let x = b.testo(p, q, 1, nome, b.ink, false);
            let dice = match (dove, misura) {
                (_, None) => "…".into(),
                (Some(a), Some((l, picco))) => {
                    let (dice, d) = cambia(a, l, picco);
                    // Dove le parole non stanno, il numero.
                    if r.w < 300 { format!("{} dB", in_db(d)) } else if d == 0.0 { crate::lang::tr(dice).into() } else { format!("{} {} dB", crate::lang::tr(dice), decimale(d.abs())) }
                }
                (None, _) if i == 4 => crate::lang::tr(if larghi { "bassi larghi, stringili" } else { "bassi al centro, va bene" }).into(),
                _ => crate::lang::tr("resta com'è").into(),
            };
            let c = if i == 4 && larghi { b.ambra } else if fresco { b.ink2 } else { b.ink3 };
            let da = b.destra(p, q, 1, &dice, c);
            let num = dove.map_or(crate::lang::tr("libero").into(), |a| in_db(a).replace(",0", ""));
            let nw = p.width_raw(b.t[1], &num, Face::Ui, Weight::Regular);
            let nx = (q.x + 150).min(da - nw - 14);
            if nx > x + 8 {
                b.vero(p, Rect::new(nx, q.y, nw + 2, alta), 1, &num, b.ink3, false);
            }
        }
    }
}

const MODI: [&str; 3] = ["Trasparente", "Morbido", "Deciso"];

/// Che cosa fa chi porta tutti allo stesso volume `a`, e di quanto: abbassa sempre, alza finché il picco lascia un
/// decibel.
fn cambia(a: f32, l: f32, picco: f32) -> (&'static str, f32) {
    let d = a - l;
    let su = d.min(-1.0 - picco).max(0.0);
    match d {
        _ if d < -0.5 => ("lo abbassano di", d),
        _ if d <= 0.5 => ("resta com'è", 0.0),
        _ if su > 0.5 => ("lo alzano di", su),
        _ => ("resta più piano di", -d),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn come_arriva() {
        // L'esempio di Spotify: −20 LUFS col picco a −5 sale solo di 4.
        assert_eq!(cambia(-14.0, -20.0, -5.0), ("lo alzano di", 4.0));
        assert_eq!(cambia(-14.0, -9.0, -0.5), ("lo abbassano di", -5.0));
        assert_eq!(cambia(-14.0, -17.0, -1.0), ("resta più piano di", -3.0));
        assert_eq!(cambia(-14.0, -14.2, -1.0), ("resta com'è", 0.0));
        // La fascia non ha gradini.
        let v: Vec<f32> = (0..=200).map(|i| solito(hz_di(i as f32 / 200.0))).collect();
        assert!(v.windows(2).all(|w| (w[0] - w[1]).abs() < 1.0), "{v:?}");
    }

    /// Il brano si misura e si rifinisce: gli effetti nascono toccandoli, ognuno al suo posto, e com'era si sente a
    /// volume pari.
    #[test]
    fn il_brano_si_finisce() {
        use crate::app::{App, AppKind};
        fn io(d: &mut crate::Desk, id: u32) -> &mut Diapason {
            d.frame(&mut vec![0; (d.dw * d.dh) as usize], d.dw as usize);
            unsafe { &mut *(d.app_of(id).unwrap().as_mut() as *mut dyn App as *mut Diapason) }
        }
        fn dove(d: &mut crate::Desk, id: u32, f: impl Fn(Cosa) -> bool) -> Rect {
            io(d, id).zone.iter().rev().find(|z| matches!(z.1, Zona::Fine(c) if f(c))).expect("si vede").0
        }
        fn conta(d: &mut crate::Desk, id: u32) {
            (0..400).for_each(|_| _ = d.tick(d.now + 16));
            let v = &io(d, id).mx.volume;
            assert!(v.tutto.is_some() && v.tono.len() == v.quanti && v.onda.len() == v.stretta.len());
        }
        let mut d = crate::Desk::new(1680, 1050, 256);
        d.cfg.dia_facile = false;
        let id = d.open(AppKind::Diapason, None);
        d.app_of(id).unwrap().modello(1, 0);
        d.settle();
        d.menu_action(VISTE + 1);
        let s = io(&mut d, id);
        assert!(s.in_finito());
        let corto = 4 * s.song.bar();
        s.song.tracks.iter_mut().for_each(|t| t.regions.retain(|r| r.at < corto));
        s.song.tracks.iter_mut().flat_map(|t| &mut t.regions).for_each(|r| r.len = r.len.min(corto - r.at));
        s.versione += 1;
        s.song.master.fxs.clear();
        conta(&mut d, id);
        let prima = io(&mut d, id).mx.volume.tutto.unwrap().0;
        // Un punto nuovo a un quarto del disegno, poi annullato.
        let g = dove(&mut d, id, |c| c == Cosa::Tono);
        d.double_click(g.x + g.w / 4, g.y + g.h / 4);
        let s = io(&mut d, id);
        let eq = &s.song.master.fxs[0];
        assert_eq!((&*eq.id, eq.vals[eq.index("0.quanto").unwrap()]), ("equalizzatore", 6.0));
        assert!((eq.vals[eq.index("0.dove").unwrap()] - 112.0).abs() < 2.0);
        // Prima che la misura torni, il disegno sa già quanto cambia.
        let i = (posto(112.0) * BANDE as f32) as usize;
        let nuda = s.tono(&vec![0.0; BANDE]).unwrap()[i].0;
        assert!(s.tono(&mixer::curva(&s.song.master.fxs[0], BANDE)).unwrap()[i].0 - nuda > 4.0);
        // La spinta: ogni punto di mano è un decimo, e il limitatore sta in fondo.
        let k = dove(&mut d, id, |c| matches!(c, Cosa::Spinta(..)));
        d.drag_mouse(k.cx(), k.cy(), k.cx(), k.cy() - 80);
        let c = dove(&mut d, id, |c| matches!(c, Cosa::Largo(_)));
        d.click(c.x + c.w * 3 / 4, c.cy());
        let s = io(&mut d, id);
        assert_eq!(s.song.master.fxs.iter().map(|s| &*s.id).collect::<Vec<_>>(), ["equalizzatore", "larghezza", "limitatore"]);
        assert_eq!((s.valore_fine("limitatore", "spinta"), s.valore_fine("larghezza", "largo"), s.fatte.len()), (Some(8.0), Some(150.0), 3));
        conta(&mut d, id);
        let s = io(&mut d, id);
        let dopo = s.mx.volume.tutto.unwrap().0;
        assert!(dopo > prima + 4.0 && s.mx.volume.prima.is_some(), "{prima} {dopo}");
        // Com'era, e poi adesso: nessuno dei due vince perché è più forte.
        assert!((s.scarto().unwrap() - (dopo - prima)).abs() < 0.5, "{prima} {dopo} {:?}", s.scarto());
        let z = dove(&mut d, id, |c| c == Cosa::Era(true));
        d.click(z.cx(), z.cy());
        assert!(io(&mut d, id).fac.era.as_ref().unwrap().master.fxs.is_empty());
        let z = dove(&mut d, id, |c| c == Cosa::Era(false));
        d.click(z.cx(), z.cy());
        let s = io(&mut d, id);
        let ultimo = s.fac.era.as_ref().unwrap().master.fxs.last().unwrap();
        assert!((ultimo.vals[ultimo.index("recupera").unwrap()] + s.scarto().unwrap()).abs() < 0.1);
        let z = dove(&mut d, id, |c| c == Cosa::Pari);
        d.click(z.cx(), z.cy());
        assert!(io(&mut d, id).fac.era.is_none());
    }
}
