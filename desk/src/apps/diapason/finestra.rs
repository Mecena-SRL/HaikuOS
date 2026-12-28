//! La finestra di un effetto (docs/studio/diapason-censimento.md, «Gli effetti di sistema»): una cornice sola
//! per tutti (acceso, Prima e Dopo, Differenza, entra, quanto, a volume pari, esce) e in mezzo il disegno della
//! sua materia. Grigio ciò che entra, il colore del canale ciò che esce, chiaro ciò che si muove, ambra il tolto.
use super::{mixer, vista, Diapason, Gesto, Zona};
use crate::app::Ctx;
use crate::banco::{Banco, FAMIGLIE};
use crate::geom::{fade, Color, Rect};
use crate::icons::Sym;
use crate::paint::Painter;
use crate::text::{Face, Weight};
use alloc::{collections::VecDeque, format, string::String, vec::Vec};
use prisma::audio::{dsp::Probe, fx, math};
use suite::diapason::{plugin::Slot, Place, Watch, ECO, SALA, USCITA};

/// Quante misure si ricordano: a sessanta al secondo sono nove secondi.
const STORIA: usize = 540;

pub struct Finestra {
    pub c: usize,
    pub i: usize,
    /// Di quanto è stata spostata dal centro.
    pos: (i32, i32),
    prima: bool,
    differenza: bool,
    /// Differenza tenuta premuta: si sente solo ciò che l'effetto cambia.
    pub tenuta: bool,
    pari: bool,
    /// Di quante righe di valori si è scesi, e da dove cominciano.
    giu: usize,
    valori: i32,
    /// Il punto dell'equalizzatore o la banda di cui si vedono i valori.
    punto: usize,
    storia: VecDeque<Probe>,
    grafico: Rect,
    tutta: Rect,
}

/// Che cosa c'è in un punto della finestra di un effetto.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Fin {
    Fondo,
    Testa,
    Chiudi,
    Acceso,
    PrimaDopo,
    Differenza,
    Pari,
    /// Un valore, e il posto della sua parola.
    Valore(usize),
    Scelta(usize, u8),
    Banda(usize),
    Quanto(Rect),
    Grafico,
    Punto(usize),
    Soglia,
}

/// Il nome del canale, il suo colore e il posto dell'effetto nella catena di chi suona.
pub(super) fn dove(d: &Diapason, c: usize, i: usize) -> Option<(String, Color, Place, usize)> {
    let t = d.song.canale(c)?;
    let dopo = t.fxs.get(i + 1..)?.iter().filter(|s| s.on && s.sys().is_some()).count();
    Some(match c {
        USCITA => ("Uscita".into(), FAMIGLIE[6], Place::Master, dopo + 1),
        SALA | ECO => (t.name.clone(), FAMIGLIE[6], Place::Bus(c - SALA), dopo),
        _ => (t.name.clone(), vista::aspetto(t).1, Place::Track(c), dopo),
    })
}

/// Un valore scritto: la parola di una scelta, o il numero con la sua unità.
fn scritto(p: &fx::Param, v: f32) -> String {
    if !p.pick.is_empty() {
        return crate::lang::tr(p.pick.get(v as usize).copied().unwrap_or("")).into();
    }
    if p.unit == "Hz" && v >= 1000.0 {
        return format!("{} kHz", decimale(v / 1000.0));
    }
    let n = if p.max - p.min > 60.0 { format!("{}", math::round(v) as i32) } else { decimale(v) };
    if p.unit.is_empty() { n } else { format!("{n} {}", crate::lang::tr(p.unit)) }
}
pub(super) fn decimale(v: f32) -> String {
    let d = math::round(v.abs() * 10.0) as i32;
    let s = if v < 0.0 && d > 0 { "−" } else { "" };
    if d % 10 == 0 { format!("{s}{}", d / 10) } else { format!("{s}{},{}", d / 10, d % 10) }
}

/// Le frequenze si girano in ottave.
fn ottave(p: &fx::Param) -> bool {
    p.min > 0.0 && p.max / p.min > 50.0
}

/// La riga sotto il disegno di cui si sceglie il modo, e il valore che si tira col mouse sul disegno.
fn modo(info: &fx::Info) -> Option<usize> {
    info.params.iter().position(|p| p.pick.len() > 2)
}
fn soglia(id: &str) -> Option<&'static str> {
    Some(match id {
        "compressore" | "sibilanti" => "soglia",
        "limitatore" => "tetto",
        "porta" => "apre",
        _ => return None,
    })
}

impl Diapason {
    pub(super) fn apri(&mut self, c: usize, i: usize) {
        if self.song.canale(c).and_then(|t| t.fxs.get(i)).is_some() {
            let pos = self.fin.as_ref().map_or((0, 0), |f| f.pos);
            self.fin = Some(Finestra { c, i, pos, prima: false, differenza: false, tenuta: false, pari: true, punto: 0, giu: 0, valori: 0, storia: VecDeque::new(), grafico: Rect::default(), tutta: Rect::default() });
            self.ascolta();
        }
    }
    pub(super) fn chiudi(&mut self) {
        if self.fin.take().is_some() {
            self.motore.guarda(None);
        }
    }
    /// Dice a chi suona quale effetto si sta guardando e che cosa far sentire.
    pub(super) fn ascolta(&mut self) {
        let Some(f) = &self.fin else { return };
        match dove(self, f.c, f.i) {
            Some((_, _, place, after)) => {
                let hear = if f.tenuta { 2 } else { f.prima as u8 };
                self.motore.guarda(Some(Watch { place, after, hear, even: f.pari }));
            }
            None => self.chiudi(),
        }
    }
    pub(super) fn misura_effetto(&mut self) {
        let m = self.motore.probe;
        if let (Some(f), Some(m)) = (&mut self.fin, m.filter(|_| self.motore.suona())) {
            if f.storia.len() == STORIA {
                f.storia.pop_front();
            }
            f.storia.push_back(m);
        }
    }

    fn slot(&self) -> Option<&Slot> {
        let f = self.fin.as_ref()?;
        self.song.canale(f.c)?.fxs.get(f.i)
    }
    /// Cambia i valori dell'effetto aperto, senza toccare l'annulla: lo fa chi comincia il gesto.
    fn gira(&mut self, v: &[(usize, f32)]) {
        let Some((c, i)) = self.fin.as_ref().map(|f| (f.c, f.i)) else { return };
        if let Some(s) = self.song.canale_mut(c).and_then(|t| t.fxs.get_mut(i)) {
            v.iter().for_each(|&(k, v)| s.set(k, v));
        }
        (self.motore.vecchio, self.modificato) = (true, true);
    }

    pub(super) fn finestra(&mut self, cx: &mut Ctx, p: &mut Painter, b: &Banco, area: Rect) {
        let Some(f) = &self.fin else { return };
        let (c, i, pos, prima, differenza, pari, punto) = (f.c, f.i, f.pos, f.prima, f.differenza, f.pari, f.punto);
        let (Some((canale, col, ..)), Some(s)) = (dove(self, c, i), self.slot().cloned()) else { return self.chiudi() };
        let w = 760.min(area.w - 12);
        let h = 480.min(area.h - 12);
        let q = Rect::new((area.cx() - w / 2 + pos.0).clamp(area.x, area.r() - w), (area.cy() - h / 2 + pos.1).clamp(area.y, area.b() - h), w, h);
        p.shadow(q, 12, 24, 8, crate::geom::rgba(0, 120));
        p.rrect(q, 12, b.carta);
        p.stroke(q, 12, 1, b.forte);
        let mut z = Vec::new();
        z.push((q, Fin::Fondo));
        // La testata.
        let testa = Rect::new(q.x, q.y, q.w, 40);
        z.push((testa, Fin::Testa));
        let chiudi = Rect::new(q.x + 10, q.y + 10, 20, 20);
        let su = p.tocco(chiudi) > 0;
        crate::desk::cerchio_chiudi(p, chiudi.cx(), chiudi.cy(), su);
        p.nome(chiudi, "Chiudi · Esc");
        z.push((chiudi, Fin::Chiudi));
        let punto_z = Rect::new(q.x + 38, q.y + 10, 20, 20);
        if s.on { p.rrect(punto_z.centered(9, 9), 4, b.accento) } else { p.stroke(punto_z.centered(9, 9), 4, 1, b.ink3) }
        p.nome(punto_z, "Acceso");
        z.push((punto_z, Fin::Acceso));
        // Il nome sta a destra, come nel titolo del sistema: l'effetto, poi il canale.
        let nw = p.text_w_ex(b.t[2], s.name(), Face::Ui, Weight::Bold) + 1;
        let cw = if w >= 560 && canale != s.name() { p.width_raw(b.t[1], &canale, Face::Ui, Weight::Regular).min(110) + 1 } else { 0 };
        let tx = q.r() - 14 - nw - if cw > 0 { cw + 18 } else { 0 };
        b.testo(p, Rect::new(tx, q.y, nw, 40), 2, s.name(), b.ink, true);
        if cw > 0 {
            p.rrect(Rect::new(tx + nw + 7, q.y + 19, 3, 3), 1, b.ink3);
            b.vero(p, Rect::new(q.r() - 14 - cw, q.y, cw, 40), 1, &canale, col, false);
        }
        let info = s.sys();
        if info.is_some() {
            // Prima, Dopo e Differenza al centro, finché il nome lascia posto.
            let dif = p.text_w(b.t[2], crate::lang::tr("Differenza")) + 22;
            let parole = [(None, crate::lang::tr("Prima")), (None, crate::lang::tr("Dopo"))];
            let larghe: i32 = parole.iter().map(|v| p.text_w(b.t[2], v.1) + 26).sum();
            let gw = larghe + 8 + dif;
            let gx = (q.cx() - gw / 2).min(tx - 12 - gw).max(q.x + 66);
            let d = Rect::new(gx + larghe + 8, q.y + 8, dif, 24);
            p.rrect(d, 8, if differenza { b.linea } else { b.incavo });
            p.center_ex(d, b.t[2], crate::lang::tr("Differenza"), if differenza { b.ink } else { b.ink2 }, Face::Ui, Weight::Regular);
            z.push((d, Fin::Differenza));
            for r in b.gruppo(p, cx.icons, Rect::new(gx, d.y, larghe, 24), &parole, !prima as usize) {
                z.push((r, Fin::PrimaDopo));
            }
        }
        p.fill(Rect::new(q.x, testa.b(), q.w, 1), b.giunto);
        let mut y = testa.b() + 1;
        // Il modo: una parola fra le altre.
        if let Some(k) = info.and_then(modo) {
            let Some(pa) = s.param(k) else { return };
            let voci: Vec<(Option<Sym>, &str)> = pa.pick.iter().map(|v| (None, crate::lang::tr(v))).collect();
            let larghe: i32 = voci.iter().map(|v| p.text_w(b.t[2], v.1) + 26).sum();
            let old = p.clip_to(Rect::new(q.x + 8, y, q.w - 16, 36));
            for (n, r) in b.gruppo(p, cx.icons, Rect::new(q.x + 12, y + 6, larghe, 24), &voci, s.vals[k] as usize).into_iter().enumerate() {
                z.push((r.intersect(&q), Fin::Scelta(k, n as u8)));
            }
            p.restore(old);
            y += 36;
        }
        // I punti o le bande di cui si vedono i valori.
        let a_bande = info.is_some_and(|f| f.n > 0 && (f.id == "equalizzatore" || f.index("bande").is_some_and(|k| s.vals[k] > 0.0)));
        if let Some(f) = info.filter(|f| a_bande && f.id != "equalizzatore") {
            let voci: Vec<(Option<Sym>, &str)> = ["1", "2", "3", "4"][..f.n.min(4)].iter().map(|v| (None, *v)).collect();
            for (n, r) in b.gruppo(p, cx.icons, Rect::new(q.r() - 130, y - 30, 120, 24), &voci, punto).into_iter().enumerate() {
                z.push((r, Fin::Banda(n)));
            }
        }
        // I valori di sotto.
        let mut mostrati: Vec<usize> = match info {
            Some(f) => {
                let mut v: Vec<usize> = (0..f.params.len()).filter(|&k| Some(k) != modo(f)).collect();
                if a_bande {
                    // Il «Punto» acceso o spento lo dice il disegno.
                    v.extend((0..f.each.len()).filter(|&j| f.each[j].id != "acceso").map(|j| f.params.len() + punto * f.each.len() + j));
                }
                v
            }
            None => (0..s.vals.len()).collect(),
        };
        // L'eco conta in figure o in millesimi: si mostra solo il «quanto» che vale.
        if let Some(k) = s.index(if s.index("a_tempo").is_some_and(|k| s.vals[k] == 0.0) { "ms" } else { "ogni" }).filter(|_| s.id == "eco") {
            mostrati.retain(|&m| m != k);
        }
        let colonne = (q.w / 112).max(2) as usize;
        let righe_max = ((q.b() - y - 40 - 110) / 36).max(1) as usize;
        // Quelli che non ci stanno si raggiungono con la rotella.
        let tutte = mostrati.len().div_ceil(colonne);
        let viste = tutte.min(righe_max.min(3));
        let giu = self.fin.as_ref().map_or(0, |f| f.giu).min(tutte - viste);
        let mostrati: Vec<usize> = mostrati.into_iter().skip(giu * colonne).take(viste * colonne).collect();
        let righe = viste as i32;
        let piede = Rect::new(q.x, q.b() - 40, q.w, 40);
        let grafico = Rect::new(q.x + 12, y + 4, q.w - 24, piede.y - righe * 36 - y - 10);
        p.rrect(grafico, 8, b.incavo);
        z.push((grafico, Fin::Grafico));
        if grafico.h > 30 {
            let old = p.clip_to(grafico);
            self.disegno(p, b, &s, grafico, col, &mut z);
            p.restore(old);
        }
        let cella = (q.w - 16) / colonne as i32;
        for (n, &k) in mostrati.iter().enumerate() {
            let Some(pa) = s.param(k) else { continue };
            let r = Rect::new(q.x + 8 + (n % colonne) as i32 * cella, grafico.b() + 4 + (n / colonne) as i32 * 36, cella, 34);
            if p.tocco(r) > 0 {
                p.rrect(r, 6, b.riga);
            }
            b.testo(p, Rect::new(r.x + 6, r.y + 2, r.w - 8, 14), 0, pa.name, b.ink3, false);
            b.testo(p, Rect::new(r.x + 6, r.y + 16, r.w - 8, 16), 1, &scritto(pa, s.vals[k]), b.ink, false);
            z.push((r, Fin::Valore(k)));
        }
        if tutte > viste {
            let (h, alto) = (righe * 36, grafico.b() + 4);
            p.rrect(Rect::new(q.r() - 6, alto + h * giu as i32 / tutte as i32, 3, h * viste as i32 / tutte as i32), 1, b.forte);
        }
        // Il piede: entra, quanto effetto, a volume pari, esce.
        p.fill(Rect::new(q.x, piede.y, q.w, 1), b.giunto);
        let m = self.fin.as_ref().and_then(|f| f.storia.back().copied()).filter(|_| self.motore.suona());
        let livello = |v: [f32; 2]| math::to_db(v[0].max(v[1]));
        let parte = (q.w - 24) / 4;
        let voce = |k: i32| Rect::new(q.x + 12 + k * parte, piede.y + 1, parte - 12, 39);
        for (k, nome, v) in [(0, "Entra", m.map(|m| livello(m.input))), (3, "Esce", m.map(|m| livello(m.output)))] {
            let r = voce(k);
            let x = b.testo(p, r, 0, nome, b.ink3, false) + 8;
            b.misura(p, Rect::new(x, r.y, r.r() - x, r.h), v.unwrap_or(-120.0), b.linea);
        }
        let quanto = s.vals.len() - 1;
        if info.is_some() {
            let r = voce(1);
            let x = b.testo(p, r, 0, "Quanto", b.ink3, false) + 8;
            let barra = Rect::new(x, r.cy() - 2, (r.r() - x - 36).max(10), 4);
            p.rrect(barra, 2, b.linea);
            let k = barra.x + (barra.w as f32 * s.vals[quanto] / 100.0) as i32;
            p.rrect(Rect::new(barra.x, barra.y, k - barra.x, 4), 2, b.ink3);
            p.rrect(Rect::new(k - 4, r.cy() - 7, 8, 14), 3, b.pomo);
            b.destra(p, r, 0, &format!("{}%", s.vals[quanto] as i32), b.ink2);
            z.push((Rect::new(barra.x - 6, r.y, barra.w + 12, r.h), Fin::Quanto(barra)));
            let r = voce(2);
            let x = b.testo(p, r, 0, "A volume pari", b.ink2, false) + 8;
            let pallino = Rect::new(x, r.cy() - 4, 8, 8);
            if pari { p.rrect(pallino, 4, b.accento) } else { p.stroke(pallino, 4, 1, b.ink3) }
            z.push((r, Fin::Pari));
        }
        if let Some(f) = &mut self.fin {
            (f.grafico, f.tutta, f.giu, f.valori) = (grafico, q, giu, grafico.b());
        }
        self.zone.extend(z.into_iter().map(|(r, f)| (r, Zona::Fin(f))));
    }

    /// Il disegno della materia dell'effetto.
    fn disegno(&self, p: &mut Painter, b: &Banco, s: &Slot, r: Rect, col: Color, z: &mut Vec<(Rect, Fin)>) {
        let Some(f) = &self.fin else { return };
        let val = |id: &str| s.index(id).map_or(0.0, |k| s.vals[k]);
        let chiaro = b.ink;
        let linea = |p: &mut Painter, a: (i32, i32), z: (i32, i32), w: i32, c: Color| p.seg(a.0 * 16, a.1 * 16, z.0 * 16, z.1 * 16, w, c);
        let etichetta = |p: &mut Painter, x: i32, y: i32, t: &str| _ = b.testo(p, Rect::new(x, y, 320.min(r.r() - x), 14), 0, t, b.ink3, false);
        match s.id.as_str() {
            "equalizzatore" => {
                let x_hz = |hz: f32| r.x + (r.w as f32 * math::log2(hz / 20.0) / math::log2(1000.0)) as i32;
                let y_db = |db: f32| r.cy() - (db.clamp(-24.0, 24.0) / 24.0 * (r.h / 2 - 8) as f32) as i32;
                for (hz, t) in [(100.0, "100"), (1000.0, "1 k"), (10_000.0, "10 k")] {
                    p.fill(Rect::new(x_hz(hz), r.y, 1, r.h), b.linea);
                    etichetta(p, x_hz(hz) + 4, r.b() - 16, t);
                }
                p.fill(Rect::new(r.x, r.cy(), r.w, 1), b.forte);
                let n = (r.w / 4).max(8) as usize;
                let v = mixer::curva(s, n);
                for k in 0..n {
                    let at = |k: usize| (r.x + r.w * k as i32 / (n as i32 - 1), y_db(v[k]));
                    let (x, y) = at(k);
                    p.fill(Rect::new(x, y.min(r.cy()), 4, (y - r.cy()).abs()), fade(col, 50));
                    if k > 0 {
                        linea(p, at(k - 1), (x, y), 28, col);
                    }
                }
                let Some(info) = s.sys() else { return };
                for k in 0..info.n {
                    let at = info.params.len() + k * info.each.len();
                    if s.vals[at] == 0.0 {
                        continue;
                    }
                    let (hz, db) = (val(&format!("{k}.dove")), val(&format!("{k}.quanto")));
                    let q = Rect::new(x_hz(hz) - 7, y_db(db) - 7, 14, 14);
                    if k == f.punto {
                        p.rrect(q, 7, chiaro);
                    } else {
                        p.rrect(q, 7, b.carta);
                        p.stroke(q, 7, 2, chiaro);
                    }
                    z.push((q.inset(-4), Fin::Punto(k)));
                }
                etichetta(p, r.x + 8, r.y + 6, "Due clic aggiungono un punto, la rotella lo allarga");
            }
            "riverbero" => {
                // La coda: quanto resta, col passare del tempo, a tre altezze.
                let dura = val("dura");
                let lungo = 8f32.min(dura * val("bassi").max(100.0) / 100.0).max(0.5);
                for (k, (percento, c)) in [(val("bassi"), b.ink3), (100.0, col), (val("acuti"), chiaro)].into_iter().enumerate() {
                    let t = dura * percento / 100.0;
                    let fine = r.x + ((r.w - 8) as f32 * (t / lungo).min(1.0)) as i32;
                    if k == 1 {
                        for x in r.x + 8..fine {
                            let h = (r.h - 24) * (fine - x) / (fine - r.x - 8).max(1);
                            p.fill(Rect::new(x, r.b() - 8 - h, 1, h), fade(col, 46));
                        }
                    }
                    linea(p, (r.x + 8, r.y + 16), (fine, r.b() - 8), 24, c);
                    etichetta(p, r.r() - 78, r.y + 6 + 16 * k as i32, ["Bassi", "Medi", "Acuti"][k]);
                    p.fill(Rect::new(r.r() - 92, r.y + 12 + 16 * k as i32, 10, 2), c);
                }
                etichetta(p, r.x + 8, r.b() - 18, &format!("{} s", decimale(lungo)));
            }
            "eco" => {
                // Le ripetizioni sulla griglia del brano, ognuna più piccola della precedente.
                let a_tempo = val("a_tempo") == 0.0;
                let passo = if a_tempo { val("ogni") } else { val("ms") * self.song.bpm as f32 / 15_000.0 };
                let torna = val("torna") / 100.0;
                for k in 0..=32 {
                    let x = r.x + 12 + (r.w - 24) * k / 32;
                    p.fill(Rect::new(x, r.y, 1, r.h), if k % 16 == 0 { b.forte } else if k % 4 == 0 { b.linea } else { b.riga });
                }
                let mut forza = 1.0f32;
                for k in 0..40 {
                    let dove = k as f32 * passo;
                    if dove > 32.0 || forza < 0.03 {
                        break;
                    }
                    let h = ((r.h - 20) as f32 * forza.min(1.0)) as i32;
                    p.rrect(Rect::new(r.x + 10 + ((r.w - 24) as f32 * dove / 32.0) as i32, r.b() - 8 - h, 5, h), 2, if k == 0 { b.ink3 } else { col });
                    forza *= torna;
                }
                etichetta(p, r.r() - 84, r.y + 6, "Due battute");
            }
            "movimento" => {
                let (hz, fondo) = (if val("da") == 1.0 { val("hz") } else { 1.0 }, val("profondo") / 100.0);
                let n = r.w / 3;
                let at = |k: i32| (r.x + r.w * k / n, r.cy() - (math::sin(core::f32::consts::TAU * hz * 4.0 * k as f32 / n as f32) * fondo * (r.h / 2 - 10) as f32) as i32);
                p.fill(Rect::new(r.x, r.cy(), r.w, 1), b.linea);
                (1..=n).for_each(|k| linea(p, at(k - 1), at(k), 28, col));
                etichetta(p, r.x + 8, r.y + 6, "Quattro secondi");
            }
            "larghezza" => {
                // Il ventaglio intorno a chi ascolta: un raggio sta dritto, stretto è al centro.
                let largo = val("largo") / 200.0;
                let centro = (r.cx(), r.b() - 16);
                let raggio = (r.h - 32).min(r.w / 2 - 8) as f32;
                for k in -12i32..=12 {
                    let a = k as f32 / 12.0 * largo * core::f32::consts::FRAC_PI_2;
                    let fine = (centro.0 + (math::sin(a) * raggio) as i32, centro.1 - (math::cos(a) * raggio) as i32);
                    linea(p, centro, fine, if k.abs() == 12 { 32 } else { 12 }, if k.abs() == 12 { chiaro } else { col });
                }
                p.rrect(Rect::new(centro.0 - 6, centro.1 - 6, 12, 12), 6, chiaro);
            }
            _ => self.storia(p, b, s, r, col, z),
        }
    }

    /// Ciò che è passato negli ultimi secondi, con la soglia da tirare; il compressore ha anche la sua piega.
    fn storia(&self, p: &mut Painter, b: &Banco, s: &Slot, r: Rect, col: Color, z: &mut Vec<(Rect, Fin)>) {
        let Some(f) = &self.fin else { return };
        let curva = if s.id == "compressore" && r.w >= 420 { r.h.min(200) } else { 0 };
        let q = Rect::new(r.x, r.y, r.w - curva, r.h);
        let y = |db: f32| q.y + (q.h as f32 * (-db / 48.0).clamp(0.0, 1.0)) as i32;
        for db in [-12.0, -24.0, -36.0] {
            p.fill(Rect::new(q.x, y(db), q.w, 1), b.linea);
            b.testo(p, Rect::new(q.x + 6, y(db) - 14, 40, 14), 0, &format!("−{}", -db as i32), b.ink3, false);
        }
        let n = f.storia.len() as i32;
        let db = |v: [f32; 2]| math::to_db(v[0].max(v[1]));
        for x in 0..q.w {
            let k = x * STORIA as i32 / q.w - (STORIA as i32 - n);
            let Some(m) = usize::try_from(k).ok().and_then(|k| f.storia.get(k)) else { continue };
            let (prima, dopo) = (y(db(m.input)), y(db(m.output)));
            // Con la Differenza si vedono tutte e due, davanti quella che si ascolta.
            let mut due = [(prima, fade(b.ink3, 120), !f.prima), (dopo, fade(col, 150), f.prima)];
            if f.prima {
                due.swap(0, 1);
            }
            for (su, c, sotto) in due {
                if !sotto || f.differenza {
                    p.fill(Rect::new(q.x + x, su, 1, q.b() - su), if sotto { fade(c, 90) } else { c });
                }
            }
            // Quanto sta stringendo, dall'alto.
            if m.gain.abs() > 0.1 && !f.prima {
                p.fill(Rect::new(q.x + x, q.y, 1, (m.gain.abs().min(24.0) / 48.0 * q.h as f32) as i32), fade(b.ink, 60));
            }
        }
        if n == 0 {
            p.center_ex(q, b.t[1], crate::lang::tr("Premi Spazio: qui passa il suono"), b.ink3, Face::Ui, Weight::Regular);
        }
        if let Some(k) = soglia(&s.id).and_then(|id| s.index(id)) {
            let at = y(s.vals[k]);
            p.fill(Rect::new(q.x, at, q.w, 1), b.ink);
            let t = format!("{} {} dB", crate::lang::tr("soglia"), decimale(s.vals[k]));
            b.destra(p, Rect::new(q.x, at - 16, q.w - 22, 14), 0, &t, b.ink);
            p.rrect(Rect::new(q.r() - 14, at - 8, 8, 16), 3, b.pomo);
            z.push((Rect::new(q.x, at - 6, q.w, 12), Fin::Soglia));
        }
        if let Some(info) = s.sys().filter(|_| curva > 0) {
            let mut e = fx::Fx::new(info, 48_000.0);
            let v: Vec<(usize, f32)> = s.vals.iter().copied().take(info.len()).enumerate().collect();
            e.load(&v);
            let c = Rect::new(q.r(), r.y, curva, curva).inset(10);
            p.fill(Rect::new(q.r(), r.y, 1, r.h), b.giunto);
            let at = |k: i32| {
                let x = -48.0 + 48.0 * k as f32 / 24.0;
                let esce = e.curve(None, x).clamp(-48.0, 0.0);
                ((c.x + c.w * k / 24) * 16, (c.b() - (c.h as f32 * (esce + 48.0) / 48.0) as i32) * 16)
            };
            p.seg(c.x * 16, c.b() * 16, c.r() * 16, c.y * 16, 12, b.forte);
            for k in 1..=24 {
                let (a, z) = (at(k - 1), at(k));
                p.seg(a.0, a.1, z.0, z.1, 32, b.ink);
            }
        }
    }

    pub(super) fn giu_finestra(&mut self, f: Fin, r: Rect, x: i32, y: i32, clicks: u8) {
        let Some(s) = self.slot().cloned() else { return self.chiudi() };
        let Some((c, i, grafico, pos)) = self.fin.as_ref().map(|f| (f.c, f.i, f.grafico, f.pos)) else { return };
        match f {
            Fin::Chiudi => self.chiudi(),
            Fin::Testa => self.gesto = Gesto::Finestra { x: x - pos.0, y: y - pos.1 },
            Fin::Acceso => self.cambia(|b| b.canale_mut(c).into_iter().for_each(|t| t.fxs[i].on ^= true)),
            Fin::PrimaDopo | Fin::Differenza | Fin::Pari => {
                if let Some(w) = &mut self.fin {
                    match f {
                        Fin::PrimaDopo => w.prima ^= true,
                        Fin::Differenza => (w.differenza, w.tenuta) = (!w.differenza, true),
                        _ => w.pari ^= true,
                    }
                }
                if f == Fin::Differenza {
                    self.gesto = Gesto::Differenza;
                }
                self.ascolta();
            }
            Fin::Banda(n) => {
                if let Some(w) = &mut self.fin {
                    w.punto = n;
                }
            }
            Fin::Scelta(k, v) => {
                self.ricorda();
                self.muovi_effetto(&[(k, v as f32)]);
            }
            Fin::Valore(k) => {
                let Some(pa) = s.param(k) else { return };
                if pa.pick.len() > 2 {
                    let voci = pa.pick.iter().enumerate().map(|(n, v)| crate::app::MenuItem::new(v, "", super::SCELTA + n as u16).on(n == s.vals[k] as usize)).collect();
                    self.scelta = k;
                    self.chiede = Some(crate::app::Chiede::Menu(voci, r.x, r.b() + 4));
                    return;
                }
                self.ricorda();
                if !pa.pick.is_empty() {
                    self.muovi_effetto(&[(k, 1.0 - s.vals[k])]);
                } else if clicks == 2 {
                    let def = Slot::new(&s.id).map_or(pa.def, |n| n.vals[k]);
                    self.muovi_effetto(&[(k, def)]);
                } else {
                    self.gesto = Gesto::Valore { k, y, v: s.vals[k] };
                }
            }
            Fin::Quanto(barra) => {
                self.ricorda();
                self.gesto = Gesto::Quanto(barra);
                self.tira_finestra(x, y);
            }
            Fin::Punto(n) => {
                if let Some(w) = &mut self.fin {
                    w.punto = n;
                }
                self.ricorda();
                let Some(info) = s.sys() else { return };
                if clicks == 2 {
                    self.muovi_effetto(&[(info.params.len() + n * info.each.len(), 0.0)]);
                } else {
                    self.gesto = Gesto::Punto(n);
                }
            }
            Fin::Soglia => {
                self.ricorda();
                self.gesto = Gesto::Soglia;
            }
            // Due clic sul disegno dell'equalizzatore: un punto nuovo lì.
            Fin::Grafico if clicks == 2 && s.id == "equalizzatore" => {
                let Some(info) = s.sys() else { return };
                let libero = (0..info.n).find(|&n| s.vals[info.params.len() + n * info.each.len()] == 0.0);
                if let Some(n) = libero {
                    if let Some(w) = &mut self.fin {
                        w.punto = n;
                    }
                    self.ricorda();
                    self.muovi_effetto(&[(info.params.len() + n * info.each.len(), 1.0)]);
                    self.porta_punto(n, x, y, grafico);
                }
            }
            _ => {}
        }
    }

    fn muovi_effetto(&mut self, v: &[(usize, f32)]) {
        self.gira(v);
        self.toccato();
    }

    fn porta_punto(&mut self, n: usize, x: i32, y: i32, g: Rect) {
        let Some(s) = self.slot() else { return };
        let (Some(dove), Some(quanto)) = (s.index(&format!("{n}.dove")), s.index(&format!("{n}.quanto"))) else { return };
        let hz = 20.0 * math::pow(1000.0, ((x - g.x) as f32 / g.w.max(1) as f32).clamp(0.0, 1.0));
        let db = (g.cy() - y) as f32 / (g.h / 2 - 8).max(1) as f32 * 24.0;
        self.gira(&[(dove, math::round(hz)), (quanto, math::round(db * 10.0) / 10.0)]);
    }

    pub(super) fn tira_finestra(&mut self, x: i32, y: i32) {
        let Some(g) = self.fin.as_ref().map(|f| f.grafico) else { return };
        match self.gesto {
            Gesto::Finestra { x: x0, y: y0 } => {
                if let Some(f) = &mut self.fin {
                    f.pos = (x - x0, y - y0);
                }
            }
            Gesto::Punto(n) => self.porta_punto(n, x, y, g),
            Gesto::Soglia => {
                let Some(k) = self.slot().and_then(|s| s.index(soglia(&s.id)?)) else { return };
                let db = -48.0 * (y - g.y) as f32 / g.h.max(1) as f32;
                self.gira(&[(k, math::round(db * 2.0) / 2.0)]);
            }
            Gesto::Quanto(b) => {
                let Some(k) = self.slot().map(|s| s.vals.len() - 1) else { return };
                self.gira(&[(k, math::round((x - b.x) as f32 * 100.0 / b.w.max(1) as f32))]);
            }
            Gesto::Valore { k, y: y0, v } => {
                let Some(pa) = self.slot().and_then(|s| s.param(k)) else { return };
                // Centosessanta punti di mano fanno tutta la corsa.
                let t = (y0 - y) as f32 / 160.0;
                let nuovo = if ottave(pa) { v * math::pow(pa.max / pa.min, t) } else { v + t * (pa.max - pa.min) };
                let passo = if pa.max - pa.min > 60.0 { 1.0 } else { 10.0 };
                self.gira(&[(k, math::round(nuovo * passo) / passo)]);
            }
            _ => {}
        }
    }

    /// La rotella sulla finestra scorre i valori; sul disegno allarga il punto dell'equalizzatore.
    pub(super) fn rotella_finestra(&mut self, y: i32, d: i32) {
        if let Some(f) = self.fin.as_mut().filter(|f| y >= f.valori) {
            f.giu = f.giu.saturating_add_signed(-d.signum() as isize);
            return;
        }
        let Some(n) = self.fin.as_ref().map(|f| f.punto) else { return };
        let Some((k, v)) = self.slot().filter(|s| s.id == "equalizzatore").and_then(|s| {
            let k = s.index(&format!("{n}.largo"))?;
            Some((k, s.vals[k]))
        }) else { return };
        self.ricorda();
        self.muovi_effetto(&[(k, math::round(v * math::pow(1.1, -d.signum() as f32) * 100.0) / 100.0)]);
    }

    pub(super) fn scegli(&mut self, v: u16) {
        self.ricorda();
        self.muovi_effetto(&[(self.scelta, v as f32)]);
    }

    pub(super) fn sopra_finestra(&self, x: i32, y: i32) -> bool {
        self.fin.as_ref().is_some_and(|f| f.tutta.contains(x, y))
    }
}
