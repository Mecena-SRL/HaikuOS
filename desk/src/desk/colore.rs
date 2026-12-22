//! La scelta del colore (bibbia, «Scrivere e disegnare»; `Chiede::Colore`): una sola, ovunque si scelga un colore.
//! In fila i colori che il documento usa già e i pigmenti, sotto il campo libero, la tinta col contagocce e il numero.
use super::*;
use crate::app::Colore;

/// I pigmenti del manuale, che ci sono sempre.
const PIGMENTI: [(u32, &str); 7] = [(0x0D1B2E, "Inchiostro"), (0x2B6FD8, "Lago"), (0x208F5A, "Salvia"), (0xC97C14, "Sabbia"), (0xC03A20, "Sigillo"), (0x7653D6, "Glicine"), (0x5A6A80, "Ardesia")];

/// I pezzi del foglietto, nell'ordine di Tab.
const CASELLE: u8 = 0;
const CAMPO: u8 = 1;
const GOCCIA: u8 = 2;
const TINTA: u8 = 3;
const NUMERO: u8 = 4;

pub(super) struct Scelta {
    /// Il foglio che la chiede.
    id: u32,
    c: Colore,
    /// Le caselle in fila: `None` è «senza colore».
    v: Vec<Option<u32>>,
    /// Tinta 0..1536, forza e luce 0..=255.
    hsv: [i32; 3],
    numero: ui::TextField,
    /// Il pezzo col fuoco, e la casella dove sono le frecce.
    qui: u8,
    casella: usize,
    /// Il contagocce in mano; vero dopo il clic, che prende il colore al prossimo disegno.
    goccia: Option<bool>,
    /// I 9×9 punti sotto il puntatore, presi dall'ultimo disegno.
    pub(super) punti: Vec<u32>,
}

/// Dove stanno i pezzi.
struct Posti {
    r: Rect,
    caselle: Vec<Rect>,
    campo: Rect,
    goccia: Rect,
    tinta: Rect,
    numero: Rect,
}

/// Il colore pieno di una tinta (0..1536).
fn piena(h: i32) -> [i32; 3] {
    let (s, f) = (h.rem_euclid(1536) / 256, h.rem_euclid(256));
    [[255, f, 0], [255 - f, 255, 0], [0, 255, f], [0, 255 - f, 255], [f, 0, 255], [255, 0, 255 - f]][s as usize]
}

pub fn da_hsv([h, s, v]: [i32; 3]) -> u32 {
    piena(h).iter().fold(0, |a, c| a << 8 | ((255 * 255 - (255 - c) * s) * v / (255 * 255)) as u32)
}

pub fn a_hsv(c: u32) -> [i32; 3] {
    let [r, g, b] = [c >> 16 & 255, c >> 8 & 255, c & 255].map(|x| x as i32);
    let (v, d) = (r.max(g).max(b), r.max(g).max(b) - r.min(g).min(b));
    let h = match v {
        _ if d == 0 => 0,
        _ if v == r => 256 * (g - b) / d,
        _ if v == g => 512 + 256 * (b - r) / d,
        _ => 1024 + 256 * (r - g) / d,
    };
    [h.rem_euclid(1536), if v == 0 { 0 } else { d * 255 / v }, v]
}

/// «2B6FD8», «#2b6fd8» o «#26d».
fn leggi(t: &str) -> Option<u32> {
    let t = t.trim().trim_start_matches('#');
    let n = u32::from_str_radix(t, 16).ok()?;
    match t.len() {
        6 => Some(n),
        3 => Some([n >> 8, n >> 4 & 15, n & 15].iter().fold(0, |a, c| a << 8 | c * 17)),
        _ => None,
    }
}

fn scrivi(c: u32) -> String {
    format!("#{c:06X}")
}

impl Scelta {
    fn segna(&mut self, c: u32) {
        let v = a_hsv(c);
        // Un grigio non ha tinta: resta quella di prima, così il campo non salta.
        self.hsv = [if v[1] == 0 { self.hsv[0] } else { v[0] }, v[1], v[2]];
        self.numero.set(&scrivi(c));
    }
}

impl Desk {
    pub(super) fn colore_apri(&mut self, id: u32, c: Colore) {
        let mut v: Vec<Option<u32>> = c.niente.map(|_| None).into_iter().collect();
        for x in c.usati.iter().copied().chain(PIGMENTI.iter().map(|p| p.0)) {
            if !v.contains(&Some(x)) && v.len() < if c.usati.len() > 6 { 16 } else { 8 } {
                v.push(Some(x));
            }
        }
        let casella = v.iter().position(|x| *x == c.ora).unwrap_or(0);
        let mut s = Scelta { id, v, hsv: [900, 0, 0], numero: ui::TextField::new(""), qui: CASELLE, casella, goccia: None, punti: Vec::new(), c };
        s.segna(s.c.ora.unwrap_or(PIGMENTI[1].0));
        self.show_overlay(Overlay::Colore);
        self.colore = Some(s);
    }

    fn colore_posti(&self, s: &Scelta) -> Posti {
        let (dito, m) = (self.pollice(), 12);
        let w = (if dito { 316 } else { 276 }).min(self.w - 12);
        let d = (w - 2 * m) / 8;
        let righe = s.v.len().div_ceil(8) as i32;
        let (alto, basso) = (if self.h < 400 { 64 } else if dito { 156 } else { 116 }, if dito { 40 } else { 28 });
        let h = m + righe * d + 8 + alto + 10 + basso + m;
        let a = self.work().inset(6);
        let q = s.c.sotto;
        let x = (q.x - m).min(a.r() - w).max(a.x);
        let y = if q.b() + 6 + h <= a.b() { q.b() + 6 } else if q.y - 6 - h >= a.y { q.y - 6 - h } else { (a.b() - h).max(a.y) };
        let x0 = x + m;
        let (y1, nw) = (y + m + righe * d + 8, self.th.fs * 6 + 22);
        let y2 = y1 + alto + 10;
        Posti {
            r: Rect::new(x, y, w, h),
            caselle: (0..s.v.len() as i32).map(|k| Rect::new(x0 + k % 8 * d + (d - 22) / 2, y + m + k / 8 * d + (d - 22) / 2, 22, 22)).collect(),
            campo: Rect::new(x0, y1, w - 2 * m, alto),
            goccia: Rect::new(x0, y2, basso, basso),
            tinta: Rect::new(x0 + basso + 12, y2 + basso / 2 - 6, w - 2 * m - basso - nw - 26, 12),
            numero: Rect::new(x + w - m - nw, y2, nw, basso),
        }
    }

    /// Dà il colore all'app; il foglietto resta per provarne un altro.
    fn colore_dai(&mut self, c: Option<u32>) {
        let Some(s) = &mut self.colore else { return };
        if let Some(c) = c {
            s.segna(c);
        }
        s.c.ora = c;
        let (id, voce) = (s.id, s.c.id);
        if let Some(i) = self.index(id) {
            let mut cx = ctx!(self);
            self.wins[i].app.colore(&mut cx, voce, c);
            self.process_reqs();
        }
        self.scene_ok = false;
    }

    /// Un clic col foglietto aperto. Falso: era fuori.
    pub(super) fn colore_press(&mut self, x: i32, y: i32, clicks: u8) -> bool {
        self.scene_ok = false;
        if let Some(s) = self.colore.as_mut().filter(|s| s.goccia.is_some()) {
            s.goccia = Some(true);
            return true;
        }
        let Some(s) = &self.colore else { return false };
        let q = self.colore_posti(s);
        let largo = q.tinta.inset(-10);
        if let Some(k) = q.caselle.iter().position(|r| r.inset(-3).contains(x, y)) {
            let c = s.v[k];
            let s = self.colore.as_mut().unwrap();
            (s.qui, s.casella) = (CASELLE, k);
            self.colore_dai(c);
        } else if q.campo.contains(x, y) || largo.contains(x, y) {
            let k = if q.campo.contains(x, y) { CAMPO } else { TINTA };
            self.colore.as_mut().unwrap().qui = k;
            self.drag = Drag::Colore(k);
            self.colore_muovi(k, x, y);
        } else if q.goccia.contains(x, y) {
            self.colore_goccia();
        } else if q.numero.contains(x, y) {
            let s = self.colore.as_mut().unwrap();
            s.qui = NUMERO;
            s.numero.premi(x, y, false, clicks);
            self.drag = Drag::Campo { id: 0, x, y };
        }
        q.r.contains(x, y)
    }

    fn colore_goccia(&mut self) {
        if let Some(s) = &mut self.colore {
            (s.goccia, s.qui) = (Some(false), GOCCIA);
            self.scene_ok = false;
        }
    }

    /// Il contagocce è in mano.
    pub(super) fn goccia(&self) -> bool {
        self.overlay == Overlay::Colore && self.colore.as_ref().is_some_and(|s| s.goccia.is_some())
    }

    /// Trascinando nel campo o sulla tinta: l'app lo riceve quando si lascia (`colore_lascia`).
    pub(super) fn colore_muovi(&mut self, k: u8, x: i32, y: i32) {
        let Some(s) = &self.colore else { return };
        let q = self.colore_posti(s);
        let fra = |v: i32, a: i32, w: i32, n: i32| ((v - a).clamp(0, w - 1) * n / (w - 1).max(1)).min(n);
        let mut hsv = s.hsv;
        if k == CAMPO {
            (hsv[1], hsv[2]) = (fra(x, q.campo.x, q.campo.w, 255), 255 - fra(y, q.campo.y, q.campo.h, 255));
        } else {
            hsv[0] = fra(x, q.tinta.x, q.tinta.w, 1535);
        }
        let s = self.colore.as_mut().unwrap();
        s.hsv = hsv;
        s.numero.set(&scrivi(da_hsv(hsv)));
        self.scene_ok = false;
    }

    pub(super) fn colore_lascia(&mut self) {
        let Some(hsv) = self.colore.as_ref().map(|s| s.hsv) else { return };
        self.colore_dai(Some(da_hsv(hsv)));
        // La tinta e la forza restano quelle messe anche dove il colore non le dice (nero, grigi).
        self.colore.as_mut().unwrap().hsv = hsv;
    }

    pub(super) fn colore_numero(&mut self) -> Option<&mut ui::TextField> {
        self.colore.as_mut().map(|s| &mut s.numero)
    }

    /// Tab passa fra i pezzi, le frecce dentro; Invio dà il colore e chiude, le cifre scrivono il numero.
    pub(super) fn colore_key(&mut self, k: Key, m: Mods) {
        self.scene_ok = false;
        let Some(s) = &mut self.colore else { return self.overlay = Overlay::None };
        // Con le frecce non si mira: Esc rimette giù il contagocce.
        if s.goccia.take().is_some() {
            return;
        }
        let n = s.v.len();
        let passo = if m.shift { 32 } else { 8 };
        match (k, s.qui) {
            (Key::Esc, _) => return self.overlay = Overlay::None,
            (Key::Tab, q) => s.qui = (q + if m.shift { 4 } else { 1 }) % 5,
            (Key::Enter | Key::Char(' '), GOCCIA) => return self.colore_goccia(),
            (Key::Enter, q) => {
                let c = if q == CASELLE { s.v[s.casella] } else if q == NUMERO { leggi(&s.numero.text) } else { Some(da_hsv(s.hsv)) };
                self.colore_dai(c);
                return self.overlay = Overlay::None;
            }
            (Key::Left, CASELLE) => s.casella = (s.casella + n - 1) % n,
            (Key::Right, CASELLE) => s.casella = (s.casella + 1) % n,
            (Key::Down, CASELLE) => s.qui = CAMPO,
            (Key::Left | Key::Right | Key::Up | Key::Down, CAMPO) => {
                let (i, d) = match k { Key::Left => (1, -passo), Key::Right => (1, passo), Key::Up => (2, passo), _ => (2, -passo) };
                s.hsv[i] = (s.hsv[i] + d).clamp(0, 255);
                s.numero.set(&scrivi(da_hsv(s.hsv)));
            }
            (Key::Left | Key::Right, TINTA) => {
                s.hsv[0] = (s.hsv[0] + if k == Key::Left { -2 * passo } else { 2 * passo }).rem_euclid(1536);
                s.numero.set(&scrivi(da_hsv(s.hsv)));
            }
            _ => {
                // Una cifra da qualunque pezzo comincia il numero da capo.
                if s.qui != NUMERO && matches!(k, Key::Char(c) if c == '#' || c.is_ascii_hexdigit()) && !m.cmd() {
                    s.qui = NUMERO;
                    s.numero.tutto();
                }
                if s.qui == NUMERO && s.numero.key(k, m) {
                    if let Some(c) = leggi(&s.numero.text) {
                        s.hsv = a_hsv(c);
                    }
                }
            }
        }
    }

    /// Le parole del foglietto per il lettore di schermo.
    pub(super) fn colore_parla(&self) -> String {
        let Some(s) = &self.colore else { return String::new() };
        let tr = crate::lang::tr;
        match s.qui {
            CASELLE => s.v[s.casella].map_or_else(|| tr(s.c.niente.unwrap_or("")).into(), nome),
            GOCCIA => tr("Contagocce").into(),
            _ => format!("{} {}", tr("Colore"), scrivi(da_hsv(s.hsv))),
        }
    }

    /// Dopo il disegno in `px`, prima del puntatore: i punti che ha sotto, per la lente del contagocce che si disegna al giro
    /// dopo; se si è fatto clic, quello giusto va all'app.
    pub(super) fn goccia_guarda(&mut self, px: &[u32], passo: usize) {
        if !self.goccia() {
            return;
        }
        let (k, w, h) = (self.scale, self.dw, self.dh);
        let (x, y) = (self.mx * k / 256, self.my * k / 256);
        let v: Vec<u32> = (0..81).map(|i| px[(y + i / 9 - 4).clamp(0, h - 1) as usize * passo + (x + i % 9 - 4).clamp(0, w - 1) as usize]).collect();
        let s = self.colore.as_mut().unwrap();
        if s.goccia == Some(true) {
            s.goccia = None;
            self.colore_dai(Some(v[40] & 0xFF_FFFF));
        } else if s.punti != v {
            s.punti = v;
            self.scene_ok = false;
        }
    }

    /// La lente: nove punti per lato ingranditi, quello giusto nel mezzo, e il suo numero.
    fn paint_goccia(&mut self, p: &mut Painter) {
        let (th, lato) = (self.th, 99);
        if self.pollice() {
            // Col dito non si mira: si tocca e basta.
            let t = crate::lang::tr("Tocca il colore da prendere");
            let w = p.text_w(th.fs, t) + 32;
            let r = Rect::new((self.w - w) / 2, self.h - 90, w, 40);
            ui::foglietto(p, r, 20, &th);
            return p.text_center(r, th.fs, t, th.text, Weight::Regular);
        }
        let Some(s) = self.colore.as_ref().filter(|s| s.punti.len() == 81) else { return };
        let px: Vec<u32> = (0..lato * lato).map(|i| s.punti[(i / lato / 11 * 9 + i % lato / 11) as usize]).collect();
        let c = s.punti[40];
        // Mai sopra il punto che guarda.
        let x = if self.mx + 24 + lato <= self.w { self.mx + 24 } else { self.mx - 24 - lato };
        let y = if self.my + 24 + lato + 34 <= self.h { self.my + 24 } else { self.my - 58 - lato };
        let r = Rect::new(x, y, lato, lato);
        p.shadow(r, lato / 2, 14, 4, th.shadow);
        p.image(&Bitmap { w: lato, h: lato, px: px.into() }, r, lato / 2);
        p.stroke(r, lato / 2, 4, c | 0xFF00_0000);
        p.stroke(r.inset(-1), lato / 2 + 1, 1, th.sep);
        let m = Rect::new(r.x + 44, r.y + 44, 11, 11);
        p.stroke(m.inset(-1), 0, 1, 0xFF00_0000);
        p.stroke(m, 0, 1, 0xFFFF_FFFF);
        let t = Rect::new(r.cx() - 40, r.b() + 6, 80, 24);
        ui::foglietto(p, t, 12, &th);
        p.center_ex(t, th.fs_small, &scrivi(c & 0xFF_FFFF), th.text, crate::text::Face::Mono, Weight::Regular);
    }

    pub(super) fn paint_colore(&mut self, p: &mut Painter) {
        if self.goccia() {
            return self.paint_goccia(p);
        }
        let Some(s) = self.colore.take() else { return };
        let (th, q) = (self.th, self.colore_posti(&s));
        self.paper(p, q.r, th.radius.min(18));
        let mut tip = None;
        for (k, (r, c)) in q.caselle.iter().zip(&s.v).enumerate() {
            match c {
                Some(c) => p.circle(r.cx(), r.cy(), 11, c | 0xFF00_0000),
                None => p.line(r.x + 5, r.b() - 5, r.r() - 5, r.y + 5, 24, th.red),
            }
            p.stroke(*r, 11, 1, th.sep);
            if s.c.ora == *c {
                p.stroke(r.inset(-4), 15, 2, th.accent);
            } else if s.qui == CASELLE && s.casella == k || r.contains(self.mx, self.my) {
                p.stroke(r.inset(-3), 14, 1, th.text3);
            }
            if r.contains(self.mx, self.my) {
                tip = Some((*r, c.map_or_else(|| crate::lang::tr(s.c.niente.unwrap_or("")).into(), nome)));
            }
        }
        // Il campo: a destra più forza, in alto più luce. Si calcola a un quarto dei punti.
        let (w, h) = (q.campo.w / 2, q.campo.h / 2);
        let px: Vec<u32> = (0..w * h).map(|i| da_hsv([s.hsv[0], i % w * 255 / (w - 1), 255 - i / w * 255 / (h - 1)]) | 0xFF00_0000).collect();
        p.image(&Bitmap { w, h, px: px.into() }, q.campo, 8);
        p.stroke(q.campo, 8, 1, th.sep);
        let px: Vec<u32> = (0..q.tinta.w).map(|x| da_hsv([x * 1535 / (q.tinta.w - 1), 255, 255]) | 0xFF00_0000).collect();
        p.image(&Bitmap { w: q.tinta.w, h: 1, px: px.into() }, q.tinta, 6);
        let mut pallino = |x: i32, y: i32, c: u32, fuoco: bool| {
            p.circle(x, y, 10, if fuoco { th.accent } else { 0x5000_0000 });
            p.circle(x, y, if fuoco { 8 } else { 9 }, 0xFFFF_FFFF);
            p.circle(x, y, 6, c | 0xFF00_0000);
        };
        let (a, b) = (q.campo.x + s.hsv[1] * (q.campo.w - 1) / 255, q.campo.y + (255 - s.hsv[2]) * (q.campo.h - 1) / 255);
        pallino(a.clamp(q.campo.x + 6, q.campo.r() - 6), b.clamp(q.campo.y + 6, q.campo.b() - 6), da_hsv(s.hsv), s.qui == CAMPO);
        pallino(q.tinta.x + s.hsv[0] * (q.tinta.w - 1) / 1535, q.tinta.cy(), da_hsv([s.hsv[0], 255, 255]), s.qui == TINTA);
        let su = q.goccia.contains(self.mx, self.my);
        if su || s.qui == GOCCIA {
            p.circle(q.goccia.cx(), q.goccia.cy(), q.goccia.w / 2, th.hover);
        }
        if s.qui == GOCCIA {
            p.stroke(q.goccia, q.goccia.w / 2, 1, th.accent);
        }
        if su {
            tip = Some((q.goccia, crate::lang::tr("Contagocce").into()));
        }
        draw_sym(p, &mut self.icons, Sym::Contagocce, Rect::new(q.goccia.cx() - 8, q.goccia.cy() - 8, 16, 16), th.text);
        s.numero.campo(p, q.numero, "", false, s.qui == NUMERO, &th);
        self.colore = Some(s);
        if let Some(t) = tip {
            self.paint_tip(p, t);
        }
    }

    /// Dove si preme, per le prove: caselle, campo, contagocce, tinta, numero.
    pub fn colore_di(&self) -> Option<(Vec<Rect>, [Rect; 4])> {
        let q = self.colore.as_ref().filter(|_| self.overlay == Overlay::Colore).map(|s| self.colore_posti(s))?;
        Some((q.caselle, [q.campo, q.goccia, q.tinta, q.numero]))
    }
}

/// Il nome di un colore: quello del pigmento, se no il numero.
fn nome(c: u32) -> String {
    PIGMENTI.iter().find(|p| p.0 == c).map_or_else(|| scrivi(c), |p| crate::lang::tr(p.1).into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn andata_e_ritorno() {
        for c in [0, 0xFFFFFF, 0xFF0000, 0x00FF00, 0x0000FF, 0x2B6FD8, 0xC97C14, 0x808080, 0x7653D6] {
            let d = da_hsv(a_hsv(c));
            assert!((0..3).all(|k| ((c >> (k * 8) & 255) as i32 - (d >> (k * 8) & 255) as i32).abs() <= 2), "{c:06X} {d:06X}");
        }
        assert_eq!((leggi("#26d"), leggi(" 2b6fd8"), leggi("2b6f"), leggi("ciao")), (Some(0x2266DD), Some(0x2B6FD8), None, None));
    }
}
