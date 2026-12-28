//! Commenti a margine nelle app che disegnano da sé (Griglia, Scena); Carta ha i suoi nel cuore (`cartacore/note.rs`),
//! con la stessa regola: quel che è commentato resta solo evidenziato; toccandolo una linea esce e arriva alla nota, un
//! altro tocco e spariscono. L'app tiene i commenti e dice dove stanno; qui c'è la nota aperta.
use crate::app::Ctx;
use crate::geom::*;
use crate::input::{Key, Mods};
use crate::lang::{say, tr};
use crate::paint::Painter;
use crate::text::{Face, Weight};
use crate::theme::Theme;
use crate::ui::{self, TextField};
use alloc::{format, string::String, vec::Vec};
pub use haiku_carta::note::Voce;
use haiku_testo::draw::{NUDO, T_MANDA, T_NUDO};

/// Quanto è larga la nota, in corpi.
const LARGA: i32 = 15;

/// Il fondo di quel che è commentato, su carta `c`.
pub fn evidenza(c: Color, th: &Theme) -> Color {
    mix(c, th.yellow, 70)
}

/// Da quanto è stato scritto un commento (0 = non si sa: prima del 2026).
pub fn quanto_fa(m: u32, ora: u32) -> String {
    match ora.saturating_sub(m) {
        _ if m == 0 => String::new(),
        0 => tr("Adesso").into(),
        n @ 1..=59 => format!("{n} min"),
        _ => crate::fs::date_str(m, ora),
    }
}

/// Che cosa chiede la nota all'app.
pub enum Mossa {
    /// È sua, e ha già fatto.
    Niente,
    /// Una frase nuova.
    Frase(Voce),
    /// Il commento non serve più.
    Risolvi,
}

#[derive(Default)]
pub struct Nota {
    /// Chi scrive e adesso (minuti).
    chi: String,
    ora: u32,
    scrive: Option<TextField>,
    /// Non c'è ancora: si scrive la prima frase.
    pub nuova: bool,
    /// Da 0 a 100: quanto è uscita la linea; `via`: sta rientrando. `giro`: i millisecondi dell'ultimo passo.
    uscita: i32,
    via: bool,
    giro: u32,
    foglio: Rect,
    /// Rispondi o Invia, Risolvi o Annulla.
    tasti: [Rect; 2],
}

fn casella() -> TextField {
    TextField { righe: true, modo: T_NUDO | T_MANDA, ..TextField::default() }
}

impl Nota {
    /// Si apre quella che c'è; `scrive`: per rispondere, o per scrivere la prima.
    pub fn apri(cx: &Ctx, nuova: bool, scrive: bool) -> Nota {
        Nota { chi: cx.user.0.into(), ora: cx.now_min, nuova, scrive: scrive.then(casella), giro: cx.now_ms, ..Nota::default() }
    }

    pub fn aperta(&self) -> bool {
        !self.via
    }

    /// Si scrive qui: il campo è suo.
    pub fn campo(&mut self) -> Option<&mut TextField> {
        self.scrive.as_mut().filter(|_| !self.via)
    }

    pub fn contiene(&self, x: i32, y: i32) -> bool {
        self.uscita == 100 && self.foglio.contains(x, y)
    }

    /// Si chiude; quel che si stava scrivendo non si perde.
    pub fn lascia(&mut self) -> Option<Voce> {
        self.via = true;
        self.detto()
    }

    /// Quel che si è scritto, se c'è.
    fn detto(&mut self) -> Option<Voce> {
        let t = self.scrive.take()?;
        let testo = t.text.trim();
        (!testo.is_empty()).then(|| Voce { chi: self.chi.clone(), quando: self.ora, testo: testo.into() })
    }

    fn manda(&mut self) -> Mossa {
        let v = self.detto();
        self.via |= v.is_none() && self.nuova;
        self.nuova &= v.is_none();
        v.map_or(Mossa::Niente, Mossa::Frase)
    }

    fn annulla(&mut self) -> Mossa {
        self.scrive = None;
        self.via = self.nuova;
        Mossa::Niente
    }

    /// Un tocco: `None` se non è sulla nota.
    pub fn premi(&mut self, x: i32, y: i32) -> Option<Mossa> {
        if self.via || !self.contiene(x, y) {
            return None;
        }
        Some(match (self.tasti.iter().position(|t| t.contains(x, y)), self.scrive.is_some()) {
            (Some(0), true) => self.manda(),
            (Some(0), false) => {
                self.scrive = Some(casella());
                Mossa::Niente
            }
            (Some(_), true) => self.annulla(),
            (Some(_), false) => {
                self.via = true;
                Mossa::Risolvi
            }
            _ => Mossa::Niente,
        })
    }

    /// Un tasto: `None` se è dell'app.
    pub fn tasto(&mut self, k: Key, m: Mods) -> Option<Mossa> {
        if self.via {
            return None;
        }
        let Some(t) = self.scrive.as_mut() else {
            self.via = k == Key::Esc;
            return self.via.then_some(Mossa::Niente);
        };
        match k {
            Key::Esc => Some(self.annulla()),
            Key::Enter if !m.shift => Some(self.manda()),
            _ if m.cmd() || m.alt => t.key(k, m).then_some(Mossa::Niente),
            _ => {
                if k != ui::SCRITTO {
                    t.key(k, m);
                }
                Some(Mossa::Niente)
            }
        }
    }

    /// La linea sotto a `tratti` (dove sta quel che è commentato, una zona per riga) e la nota, in `v`. `fianco`: subito
    /// accanto; se no in fondo a destra, che lì una riga di testo non passa quasi mai. Dove non c'è posto va sotto.
    pub fn disegna(&mut self, cx: &mut Ctx, p: &mut Painter, v: Rect, tratti: &[Rect], voci: &[Voce], fianco: bool) {
        (self.ora, self.foglio, self.tasti) = (cx.now_min, Rect::default(), Default::default());
        self.scrive.iter().for_each(TextField::togli);
        let (Some(&uno), th) = (tratti.first(), cx.th) else { return };
        let (fs, sm) = (th.fs, th.fs_small);
        let (riga, d, pad) = (fs * 18 / 13, fs * 24 / 13, 12);
        let w = (fs * LARGA).min(v.w - 16);
        let dentro = w - 2 * pad;
        let destra = tratti.iter().map(Rect::r).max().unwrap_or(uno.r());
        // Dove comincia: a destra, a sinistra, o sotto (sopra, se sotto non ci sta).
        let x = if fianco { destra + 22 } else { v.r() - w - 8 };
        let x = [x, if fianco { uno.x - 22 - w } else { i32::MIN }].into_iter().find(|&x| (x > destra + 8 || x + w < uno.x) && x >= v.x + 8 && x + w <= v.r() - 8);
        // Le frasi e quel che si scrive, a righe.
        let righe: Vec<Vec<String>> = voci.iter().map(|v| ui::a_capo(p, fs, &v.testo, dentro)).collect();
        let campo = self.scrive.as_ref().map(|s| (ui::a_capo(p, fs, &s.text, dentro - 2 * NUDO[0] - 2).len() as i32).clamp(1, 6) * (fs * 3 / 2) + 2 * NUDO[1]);
        let piede = fs * 2;
        let sotto = campo.map_or(0, |c| c + if self.nuova { d + 6 } else { 0 }) + piede + 4;
        let alta = |da: usize| pad + sotto + righe[da..].iter().map(|r| d + 6 + r.len() as i32 * riga + 10).sum::<i32>();
        // In un foglio basso restano le ultime frasi.
        let da = (0..voci.len()).find(|&i| alta(i) <= v.h - 16).unwrap_or(voci.len().saturating_sub(1));
        let h = alta(da);
        let y = match x {
            Some(_) => uno.b() - pad - d / 2,
            None if uno.b() + 8 + h > v.b() && uno.y - 8 - h >= v.y => uno.y - 8 - h,
            None => uno.b() + 8,
        };
        let r = Rect::new(x.unwrap_or(uno.x.min(v.r() - w - 8).max(v.x + 8)), y.min(v.b() - h - 8).max(v.y + 8), w, h);
        // La linea: sotto a tutte le zone, e dalla prima fino alla nota.
        for (i, t) in tratti.iter().enumerate() {
            let (da, a) = match x.filter(|_| i == 0) {
                Some(x) if x < t.x => (x + w, t.r()),
                Some(x) => (t.x, x),
                None => (t.x, t.r()),
            };
            let l = (a - da) * self.uscita / 100;
            // Esce sempre dalla parola.
            p.fill(Rect::new(if da < t.x { a - l } else { da }, t.b() - 1, l, 2), th.yellow);
        }
        if self.uscita < 100 {
            return;
        }
        self.foglio = r;
        ui::foglietto(p, r, 12, th);
        let x = r.x + pad;
        let mut y = r.y + pad;
        let testa = |p: &mut Painter, y: i32, chi: &str, quando: &str| {
            crate::anteprima::ritratto(p, None, Rect::new(x, y, d, d), chi, None, th);
            let l = p.width_raw(sm, quando, Face::Ui, Weight::Regular);
            p.fit_raw(x + d + 8, y + (d - fs * 5 / 4) / 2, fs, chi, th.text, dentro - d - 12 - l, Face::Ui, Weight::Bold);
            p.text_raw(x + dentro - l, y + (d - sm * 5 / 4) / 2, sm, quando, th.text3, Face::Ui, Weight::Regular);
        };
        for (v, righe) in voci.iter().zip(&righe).skip(da) {
            testa(p, y, &v.chi, &quanto_fa(v.quando, self.ora));
            y += d + 6;
            for r in righe {
                p.text_raw(x, y, fs, r, th.text, Face::Ui, Weight::Regular);
                y += riga;
            }
            y += 10;
        }
        if let (Some(c), Some(s)) = (campo, &self.scrive) {
            if self.nuova {
                testa(p, y, &self.chi, "");
                y += d + 6;
            }
            let q = Rect::new(x, y, dentro, c);
            p.rrect(q, 8, ui::incavo(th));
            s.riquadro(p, q, if self.nuova { "Scrivi un commento" } else { "Rispondi" }, true, th);
            y += c;
        }
        let scrive = self.scrive.is_some();
        let spento = self.scrive.as_ref().is_some_and(|s| s.text.trim().is_empty());
        let nomi = if scrive { [tr("Invia"), say("Annulla", "Cancel")] } else { [tr("Rispondi"), tr("Risolvi")] };
        let (mut bx, ty) = (x, y + (piede - sm * 5 / 4) / 2 + 2);
        for (k, s) in nomi.into_iter().enumerate() {
            let l = p.width_raw(sm + 1, s, Face::Ui, Weight::Regular);
            let z = Rect::new(bx - 6, y + 2, l + 12, piede);
            let via = k == 0 && spento;
            if !via {
                if p.tocco(z) > 0 {
                    p.rrect(z, z.h / 2, th.hover);
                }
                self.tasti[k] = z;
            }
            p.text_raw(bx, ty, sm + 1, s, if via { th.text3 } else if scrive && k == 1 { th.text2 } else { th.accent }, Face::Ui, Weight::Regular);
            bx += l + 18;
        }
    }
}

/// La linea esce e rientra; quando è rientrata la nota non c'è più. Vero se c'è da ridisegnare.
pub fn passo<K>(n: &mut Option<(K, Nota)>, cx: &Ctx) -> bool {
    let Some((_, q)) = n else { return false };
    let ms = cx.now_ms.wrapping_sub(core::mem::replace(&mut q.giro, cx.now_ms)).min(50);
    let d = (ms * 100).checked_div(cx.cfg.anim_ms).map_or(100, |d| d.clamp(1, 100) as i32);
    let prima = q.uscita;
    q.uscita = (q.uscita + if q.via { -d } else { d }).clamp(0, 100);
    let (via, dopo) = (q.via && q.uscita == 0, q.uscita);
    if via {
        *n = None;
    }
    via || dopo != prima
}
