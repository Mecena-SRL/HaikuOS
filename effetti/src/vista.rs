//! La finestra di un effetto negli altri programmi: è quella di Diapason (`diapason::finestra`), coi suoi colori
//! di sera perché chi la ospita è quasi sempre scuro. Qui si traducono la mano e i valori; il vetro su cui si
//! dipinge lo dà il sistema (`vetro`). Tutto sul filo della finestra.
use crate::comandi::Muove;
use crate::plugin::{Plugin, FINE, INIZIO, VALE};
use haiku_desk::apps::diapason::finestra::{Fin, Finestra, Vede, Vuole};
use haiku_desk::banco::{Banco, FAMIGLIE};
use haiku_desk::config::{Config, Mode};
use haiku_desk::{geom::Rect, icons::Icons, paint::Painter, text::Fonts, theme::Theme};
use std::time::{Duration, Instant};
use suite::diapason::plugin::Slot;

/// Quanto è grande quando si apre, e quanto può diventarlo, in punti.
pub const APERTA: (i32, i32) = (760, 480);
pub const MINIMA: (i32, i32) = (520, 340);
pub const MASSIMA: (i32, i32) = (1600, 1000);
/// Ogni quanto si guarda se c'è qualcosa di nuovo.
pub const PASSO_MS: u32 = 33;

/// Che cosa succede sul vetro, in pixel dall'alto a sinistra.
#[derive(Clone, Copy, Debug)]
pub enum Tocco {
    Passa(i32, i32),
    Giu(i32, i32),
    Su,
    Via,
    /// Uno scatto della rotella: positivo verso chi la gira.
    Rotella(i32),
}

pub struct Vista {
    f: Finestra,
    s: Slot,
    icone: Icons,
    caratteri: Fonts,
    b: Banco,
    pub zone: Vec<(Rect, Fin)>,
    pub px: Vec<u32>,
    /// Larga e alta in pixel, e quanti pixel fanno un punto.
    pub misura: (i32, i32),
    pub scala: f64,
    mano: Option<(i32, i32)>,
    giu: Option<(i32, i32)>,
    clic: Option<(Instant, (i32, i32))>,
    /// I comandi che la mano sta tirando.
    tirati: Vec<usize>,
    letto: u32,
    /// Da quante misure c'è silenzio, e da quanti passi non ne arrivano.
    silenzio: usize,
    fermo: u32,
    sporca: bool,
}

impl Vista {
    pub fn nuova(p: &Plugin, scala: f64) -> Vista {
        let punti = |v: i32| (v as f64 * scala).round() as i32;
        Vista {
            f: Finestra::nuova(),
            s: Slot::new(p.voce.info.id).unwrap_or(Slot { id: p.voce.info.id.into(), on: true, vals: vec![0.0] }),
            icone: Icons::new(),
            caratteri: Fonts::interfaccia(),
            b: Banco::di(&Theme::new(&Config { mode: Mode::Dark, ..Config::from_configurator() }, 21, 900)),
            zone: Vec::new(),
            px: Vec::new(),
            misura: (punti(APERTA.0), punti(APERTA.1)),
            scala,
            mano: None,
            giu: None,
            clic: None,
            tirati: Vec::new(),
            letto: p.misure.scritte(),
            silenzio: usize::MAX / 2,
            fermo: 0,
            sporca: true,
        }
    }

    pub fn grande(&mut self, misura: (i32, i32), scala: f64) {
        if (self.misura, self.scala) != (misura, scala) && misura.0 > 0 && misura.1 > 0 {
            (self.misura, self.scala, self.sporca) = (misura, scala, true);
        }
    }

    /// Guarda i valori e le misure; dice se il disegno è nuovo.
    pub fn passo(&mut self, p: &Plugin) -> bool {
        self.segui(p);
        let prima = self.letto;
        while let Some(m) = p.misure.leggi(&mut self.letto) {
            let zitto = m.input.iter().chain(&m.output).all(|v| *v < 1e-5);
            self.silenzio = if zitto { self.silenzio.saturating_add(1) } else { 0 };
            // Passato tutto il silenzio che ci sta, il disegno si ferma e non costa niente.
            if self.silenzio < 600 {
                self.f.passa(m);
                self.sporca = true;
            }
        }
        self.fermo = if self.letto == prima { self.fermo.saturating_add(1) } else { 0 };
        self.sporca |= self.fermo == 8;
        if !core::mem::take(&mut self.sporca) {
            return false;
        }
        self.dipingi(p);
        true
    }

    fn segui(&mut self, p: &Plugin) {
        let mut nuovo = false;
        let mut metti = |a: &mut f32, v: f32| nuovo |= core::mem::replace(a, v) != v;
        let ultimo = self.s.vals.len() - 1;
        let (mut on, mut sente, mut pari) = (self.s.on as u8 as f32, self.f.prima as u8 as f32, self.f.pari as u8 as f32);
        for (k, c) in p.voce.comandi.iter().enumerate() {
            let v = p.valore(k);
            match c.muove {
                Muove::Valore(i) => metti(&mut self.s.vals[i], v),
                Muove::Quanto => metti(&mut self.s.vals[ultimo], v),
                Muove::Spento => metti(&mut on, 1.0 - v),
                Muove::Sente if !self.f.tenuta => metti(&mut sente, (v == 1.0) as u8 as f32),
                Muove::Pari => metti(&mut pari, v),
                _ => {}
            }
        }
        (self.s.on, self.f.prima, self.f.pari) = (on > 0.5, sente > 0.5, pari > 0.5);
        self.sporca |= nuovo;
    }

    fn dipingi(&mut self, p: &Plugin) {
        let ((w, h), scala) = (self.misura, (self.scala * 256.0) as i32);
        self.px.resize((w * h) as usize, 0);
        let mut d = Painter::new(&mut self.px, w, h, w as usize, scala, Some(&mut self.caratteri));
        d.mano = self.mano.map(|m| (m, self.giu));
        let area = Rect::new(0, 0, (w * 256 + scala - 1) / scala, (h * 256 + scala - 1) / scala);
        let altra = p.voce.comandi.iter().position(|c| c.muove == Muove::Ascolta).map(|k| p.valore(k) > 0.5);
        let col = FAMIGLIE[p.voce.info.family as usize];
        let v = Vede { s: &self.s, canale: "", col, bpm: p.bpm(), suona: self.fermo < 8, sola: true, altra };
        self.zone = self.f.disegna(&mut d, &self.b, &mut self.icone, area, &v);
    }

    pub fn tocco(&mut self, p: &Plugin, t: Tocco) {
        self.sporca = true;
        let punti = |(x, y): (i32, i32)| ((x as f64 / self.scala) as i32, (y as f64 / self.scala) as i32);
        match t {
            Tocco::Passa(x, y) => {
                self.mano = Some((x, y));
                if self.giu.is_some() {
                    let (x, y) = punti((x, y));
                    let v = self.f.tira(&self.s, x, y);
                    self.cambia(p, &v, VALE);
                }
            }
            Tocco::Giu(x, y) => {
                (self.mano, self.giu) = (Some((x, y)), Some((x, y)));
                let ora = Instant::now();
                let due = self.clic.take().is_some_and(|(t, (x0, y0))| ora - t < Duration::from_millis(400) && (x - x0).abs().max((y - y0).abs()) < 6);
                if !due {
                    self.clic = Some((ora, (x, y)));
                }
                let (x, y) = punti((x, y));
                if let Some(&(r, f)) = self.zone.iter().rev().find(|(r, _)| r.contains(x, y)) {
                    let v = self.f.giu(&self.s, f, r, x, y, 1 + due as u8);
                    self.vuole(p, v);
                }
            }
            Tocco::Su => {
                self.giu = None;
                let v = self.f.lascia();
                for k in core::mem::take(&mut self.tirati) {
                    p.muovi(k, None, FINE);
                }
                if let Vuole::Ascolta = v {
                    self.vuole(p, v);
                }
            }
            Tocco::Via => self.mano = None,
            Tocco::Rotella(d) => {
                let y = self.mano.map_or(i32::MAX, |m| punti(m).1);
                let v = self.f.rotella(&self.s, y, d);
                self.cambia(p, &v, INIZIO | VALE | FINE);
            }
        }
        p.manda();
    }

    fn vuole(&mut self, p: &Plugin, v: Vuole) {
        let cornice = |m: Muove, v: &dyn Fn(f32) -> f32| {
            if let Some(k) = p.voce.comandi.iter().position(|c| c.muove == m) {
                let (prima, dopo) = (p.valore(k), v(p.valore(k)));
                if prima != dopo {
                    p.muovi(k, Some(dopo), INIZIO | VALE | FINE);
                }
            }
        };
        match v {
            Vuole::Niente | Vuole::Chiudi => {}
            Vuole::Acceso => cornice(Muove::Spento, &|v| 1.0 - v),
            Vuole::Altra => cornice(Muove::Ascolta, &|v| 1.0 - v),
            Vuole::Ascolta => {
                cornice(Muove::Sente, &|_| if self.f.tenuta { 2.0 } else { self.f.prima as u8 as f32 });
                cornice(Muove::Pari, &|_| self.f.pari as u8 as f32);
            }
            Vuole::Cambia(v) => self.cambia(p, &v, INIZIO | VALE | FINE),
            Vuole::Comincia(v) => {
                self.tirati = self.f.tirati(&self.s).into_iter().filter_map(|k| self.comando(p, k)).collect();
                self.tirati.iter().for_each(|&k| p.muovi(k, None, INIZIO));
                self.cambia(p, &v, VALE);
            }
            Vuole::Scegli(k, r) => self.f.menu = Some((k, r)),
        }
    }

    /// Il comando che muove il valore `k` della finestra: l'ultimo è «Quanto».
    fn comando(&self, p: &Plugin, k: usize) -> Option<usize> {
        let m = if k + 1 == self.s.vals.len() { Muove::Quanto } else { Muove::Valore(k) };
        p.voce.comandi.iter().position(|c| c.muove == m)
    }

    fn cambia(&mut self, p: &Plugin, v: &[(usize, f32)], segni: u8) {
        for &(k, v) in v {
            let Some(c) = self.comando(p, k) else { continue };
            let v = v.clamp(p.voce.comandi[c].p.min, p.voce.comandi[c].p.max);
            if v != p.valore(c) {
                p.muovi(c, Some(v), segni);
            }
        }
    }
}
