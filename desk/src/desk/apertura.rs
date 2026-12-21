//! Come si apre l'Indice aperto (docs/manuale-design.md): un tempo solo, da 0 (la scrivania) a `TUTTA`
//! (la pagina), che si può girare a metà. Le tre isole in basso crescono ognuna dal suo posto fino alla
//! sua colonna e si saldano, i fogli tornano nei loro nomi, l'inchiostro compare dove la carta è
//! arrivata. I tempi sono gli stessi di `APERTURA` in `design/banco/indice-aperto.js`.
use super::*;

pub(super) const TUTTA: i32 = 420;
const CHIUDE: i32 = 300;
/// Per ogni isola, quando parte.
const PARTE: [i32; 3] = [70, 40, 90];
const LARGA: i32 = 170;
const ALTA: i32 = 280;
const SALDA: i32 = 270;
const SALDATA: i32 = 130;
const FOGLIO: i32 = 220;
const PASSO: i32 = 22;
const INCHIOSTRO: i32 = 170;

/// La curva della scrivania dopo `t` ms su `dur`: 0..=1024.
pub(super) fn curva(t: i32, dur: i32) -> i32 {
    ease(t.clamp(0, dur) * 1024 / dur, false)
}

/// Quanto di `t` su `dur` è passato, dritto: 0..=255.
fn fra(t: i32, dur: i32) -> i32 {
    t.clamp(0, dur) * 255 / dur
}

/// L'istante (0..=1024) in cui la curva arriva a `y`.
fn arriva(y: i32) -> i32 {
    let (mut a, mut b) = (0, 1024);
    while a < b {
        let m = (a + b) / 2;
        if ease(m, false) < y { a = m + 1 } else { b = m }
    }
    a
}

#[derive(Default)]
pub(super) struct Moto {
    /// Da quando si muove, da che istante, e se si apre.
    t0: u32,
    da: i32,
    apre: bool,
    /// L'istante dell'ultimo fotogramma.
    visto: i32,
    /// I fogli fotografati per il viaggio.
    foto: Vec<(u32, Bitmap)>,
    /// I colori delle voci in basso senza la pagina, isola per isola: segni e, sotto, la pillola davanti.
    pub(super) tinte: [(Color, Color); 3],
}

/// L'apertura a un istante, con le isole da cui parte e le colonne dove arriva.
#[derive(Clone, Copy)]
pub(super) struct Apre {
    pub(super) t: i32,
    isole: [Rect; 3],
    celle: [Rect; 3],
}

impl Apre {
    /// Dov'è la carta `i` e la sua curva.
    fn carta(&self, i: usize) -> (Rect, i32) {
        let (a, b, s) = (self.isole[i], self.celle[i], curva(self.t - SALDA, SALDATA));
        let (bordo, tra) = (6 * (1024 - s) / 1024, (3 * (1024 - s) - 2 * s) / 1024);
        let (sx, dx) = (if i == 0 { bordo } else { tra }, if i == 2 { bordo } else { tra });
        let (ex, ey) = (curva(self.t - PARTE[i], LARGA), curva(self.t - PARTE[i], ALTA));
        let m = |a: i32, b: i32, e: i32| a + (b - a) * e / 1024;
        let (x0, x1) = (m(a.x, b.x + sx, ex), m(a.r(), b.r() - dx, ex));
        let (y0, y1) = (m(a.y, b.y + bordo, ey), m(a.b(), b.b() - bordo, ey));
        (Rect::new(x0, y0, x1 - x0, y1 - y0), 22 * (1024 - s) / 1024)
    }

    /// Quando la carta ha coperto la riga (x, y) larga `w`.
    fn coperta(&self, x: i32, y: i32, w: i32) -> i32 {
        let i = self.celle.iter().position(|c| x < c.r()).unwrap_or(2);
        let (a, b) = (self.isole[i], self.celle[i]);
        let parte = |n: i32, d: i32| arriva((n * 1024 / d.max(1)).clamp(0, 1024));
        let lato = parte(a.x - x, a.x - b.x).max(parte(x + w - a.r(), b.r() - a.r()));
        PARTE[i] + (ALTA * parte(a.y - y, a.y - b.y)).max(LARGA * lato) / 1024
    }

    /// Una cosa scritta in `r`: quanto si vede (0..=255) e di quanto sta ancora sotto, salendo di `salto`.
    pub(super) fn inchiostro(&self, r: Rect, salto: i32) -> (i32, i32) {
        if self.t >= TUTTA {
            return (255, 0);
        }
        let a = self.isole[self.celle.iter().position(|c| r.x < c.r()).unwrap_or(2)];
        let q = curva(self.t - self.coperta(r.x, r.y, r.w.min(200)) - 8 - (r.cx() - a.cx()).abs() / 20, INCHIOSTRO);
        (q * 255 / 1024, (1024 - q) * salto / 1024)
    }

    /// La Cerca nasce lente sul posto: quanto è larga e quanto si vede.
    pub(super) fn cerca(&self, r: Rect) -> (Rect, i32) {
        let c = self.t - self.coperta(r.cx() - r.h / 2, r.y, r.h) - 10;
        let w = r.h + (r.w - r.h) * curva(c, 190) / 1024;
        (Rect::new(r.cx() - w / 2, r.y, w, r.h), if self.t >= TUTTA { 255 } else { fra(c, 50) })
    }

    /// Quanto la barra in alto è già della pagina: a sinistra, al centro, a destra (0..=255).
    pub(super) fn alte(&self) -> [i32; 3] {
        let w = self.celle[2].r();
        [48, w / 2, w - 82].map(|x| fra(self.t - self.coperta(x, 28, 0), 70))
    }

    /// Quanto i pallini dei tavoli sono già quelli delle pagine.
    pub(super) fn pallini(&self) -> i32 {
        let c = self.celle[1];
        fra(self.t - self.coperta(c.cx(), c.b() - 62, 0), 70)
    }

    /// Quanto le voci in basso stanno già sulla pagina, e quanto si è spento il foglio dov'eri.
    pub(super) fn basse(&self) -> (i32, i32) {
        (fra(self.t, 60), fra(self.t - 150, 80))
    }
}

impl Desk {
    /// A che punto è l'apertura, in ms.
    pub(super) fn ia_ms(&self) -> i32 {
        let m = &self.moto;
        if self.cfg.anim_ms == 0 {
            return if m.apre { TUTTA } else { 0 };
        }
        let dt = self.now.wrapping_sub(m.t0).min(1000) as i32;
        if m.apre {
            return (m.da + dt).min(TUTTA);
        }
        // Chiudendo va più svelta e si posa piano.
        let q = (isqrt((m.da * 1024 / TUTTA * 1024) as u32) as i32 - dt * 1024 / CHIUDE).max(0);
        TUTTA * q / 1024 * q / 1024
    }

    /// Aperta o chiusa: gira da dove si trova.
    pub(super) fn ia_gira(&mut self) {
        let apre = self.pagina();
        if apre != self.moto.apre {
            (self.moto.da, self.moto.t0, self.moto.apre) = (self.ia_ms(), self.now, apre);
        }
    }

    /// Un passo dell'apertura. Vero finché si muove.
    pub(super) fn ia_passo(&mut self) -> bool {
        self.ia_gira();
        let t = self.ia_ms();
        let muove = t != core::mem::replace(&mut self.moto.visto, t);
        self.scene_ok &= !muove;
        if t == 0 && !self.moto.apre {
            self.moto.da = 0;
        }
        if t == 0 || t == TUTTA {
            self.moto.foto = Vec::new();
        }
        muove || t != if self.moto.apre { TUTTA } else { 0 }
    }

    /// La pagina si vede, anche mentre si chiude.
    pub(super) fn ia_vista(&self) -> bool {
        self.pagina() || self.ia_ms() > 0
    }

    pub(super) fn ia_apre(&self) -> Apre {
        let (c, h) = (self.ia_col(1), self.h);
        let (a, b) = (c.x - 15, c.r() + 15);
        let celle = [Rect::new(0, 0, a, h), Rect::new(a, 0, b - a, h), Rect::new(b, 0, self.w - b, h)];
        // Con la barra unica le colonne crescono dalla striscia; senza fogli quella al centro dal niente.
        let isole = if self.cfg.dock == DockPos::Horizon && self.cfg.isole != 1 { self.horizon_isole().1 } else { celle.map(|c| Rect::new(c.x, h - 56, c.w, 56)) };
        Apre { t: self.ia_ms(), isole: isole.map(|r| if r.w > 0 { r } else { Rect::new(self.w / 2, h - 50, 0, 44) }), celle }
    }

    /// La carta della pagina (o il vetro): una sola quando le isole sono saldate.
    pub(super) fn paint_carte(&mut self, p: &mut Painter, a: &Apre) {
        let vetro = self.vetro.take();
        if a.t >= SALDA + SALDATA {
            // Il vetro intero è già lo sfondo (`draw_scene_in`).
            match &vetro {
                Some(_) if self.pagina_piena() => {}
                Some(v) => p.finestra(&v.1, Rect::new(0, 0, self.w + 1, self.h + 1), 0),
                None => p.fill(Rect::new(0, 0, self.w, self.h), self.th.window),
            }
        } else {
            let (th, luce) = (self.th, a.basse().0);
            let filo = if vetro.is_some() { rgb(0xFFFCF7) } else { th.accent };
            for i in 0..3 {
                let (r, rad) = a.carta(i);
                // Il filo di luce del foglio davanti, finché l'isola è un'isola.
                let k = luce * rad / 22;
                p.stroke(r.inset(-4), rad + 4, 4, fade(filo, (33 * k / 255) as u32));
                p.stroke(r.inset(-1), rad + 1, 1, fade(filo, (128 * k / 255) as u32));
                match &vetro {
                    Some(v) => {
                        let o = core::mem::replace(&mut p.opacity, luce as u32);
                        p.finestra(&v.1, r, rad);
                        p.opacity = o;
                    }
                    None => p.rrect(r, rad, th.window),
                }
                if vetro.is_none() && self.cfg.isole == 0 {
                    p.stroke(r, rad, 1, fade(th.sep, (alpha(th.sep) as i32 * (255 - luce) / 255) as u32));
                }
            }
        }
        self.vetro = vetro;
    }

    /// Il foglio `i` in viaggio tra il suo posto e il suo nome in basso; `prima` ne ha davanti altri.
    pub(super) fn paint_rientro(&mut self, p: &mut Painter, i: usize, focus: bool, prima: i32) {
        let e = curva(self.ia_ms() - prima.min(8) * PASSO, FOGLIO);
        if e == 0 {
            return self.paint_window(p, i, focus);
        }
        if e >= 1020 {
            return;
        }
        let (id, f, th) = (self.wins[i].id, self.wins[i].frame, self.th);
        if !self.moto.foto.iter().any(|x| x.0 == id) {
            // Una foto sola: rimpicciolire le parole a ogni passo costerebbe troppo.
            let (w, h) = (p.d(f.w), p.d(f.h));
            let mut b = Bitmap::new(w, h, th.window);
            let mut q = Painter::new(&mut b.px, w, h, w as usize, p.s, p.fonts.as_deref_mut());
            (q.ox, q.oy) = (-q.d(f.x), -q.d(f.y));
            self.paint_window(&mut q, i, focus);
            self.moto.foto.push((id, b));
        }
        let (r, rad) = (f.lerp(&self.dock_rect_of_window(id), e), 20 - 2 * e / 1024);
        let o = core::mem::replace(&mut p.opacity, ((1024 - e) * 3).min(255) as u32);
        p.shadow(r, rad, 16, 6, rgba(th.shadow, (90 * (1024 - e) / 1024) as u8));
        let velo = ((e - 635) * 255 / 338).clamp(0, 255);
        if let Some((_, b)) = self.moto.foto.iter().find(|x| x.0 == id) {
            p.foto(b, r, rad, fade(th.window, velo as u32));
        }
        p.stroke(r, rad, 1, th.sep);
        p.opacity = o;
    }

    /// La pagina è un vetro? Con le isole trasparenti sì, tranne col contrasto alto.
    pub(super) fn ia_vetro(&self) -> bool {
        self.cfg.isole == 2 && !self.cfg.contrasto && self.indice_ci_sta()
    }

    /// Lo sfondo sfocato col `velo-vetro` (carta al 55% di giorno, 65% di sera): si fa quando cambia lo
    /// sfondo o la luce, così aprendo si copia e basta.
    pub(super) fn vetro_pronto(&mut self) {
        if !self.ia_vetro() {
            self.vetro = None;
            return;
        }
        let (th, s, w, h) = (self.th, self.scale, self.w, self.h);
        self.wallpaper();
        let Some((dw, dh, k, b)) = &self.wall else { return };
        let chiave = (*dw, *dh, *k, th.window);
        if self.vetro.as_ref().is_some_and(|v| v.0 == chiave) {
            return;
        }
        let mut b = b.clone();
        Painter::new(&mut b.px, *dw, *dh, *dw as usize, s, None).sfoca(Rect::new(0, 0, w + 1, h + 1), 0, fade(th.window, if th.dark { 166 } else { 140 }), 9);
        self.vetro = Some((chiave, b));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn si_apre_si_chiude_e_si_gira_a_meta() {
        let mut d = Desk::new(1280, 800, 256);
        d.tick(1000);
        d.open(AppKind::Files, None);
        d.settle();
        d.cfg.anim_ms = 260;
        d.show(Overlay::Indice);
        // Le carte partono dalle isole e arrivano a coprire tutto, senza fessure.
        let mut a = d.ia_apre();
        assert_eq!((a.t, [0, 1, 2].map(|i| a.carta(i).0)), (0, d.horizon_isole().1));
        a.t = SALDA + SALDATA;
        let [x, y, z] = [0, 1, 2].map(|i| a.carta(i).0);
        assert!(x.x == 0 && x.r() >= y.x && y.r() >= z.x && z.r() == 1280 && [x, y, z].iter().all(|r| r.y == 0 && r.h == 800));
        // Una riga compare solo dove la carta è già arrivata.
        for (t, r) in (0..TUTTA).flat_map(|t| [Rect::new(48, 160, 200, 40), Rect::new(304, 120, 96, 92), Rect::new(1050, 700, 180, 32)].map(|r| (t, r))) {
            a.t = t;
            let c = a.carta(a.celle.iter().position(|c| r.x < c.r()).unwrap()).0;
            assert!(a.inchiostro(r, 8).0 == 0 || c.y <= r.y + 2 && c.x <= r.x + 2, "{t} {r:?} {c:?}");
        }
        assert!(d.tick(d.now + 200) && d.ia_ms() == 200 && !d.pagina_piena());
        // A metà si torna indietro da lì, e poi di nuovo avanti.
        d.show(Overlay::None);
        assert!(d.tick(d.now + 1) && (195..=200).contains(&d.ia_ms()), "{}", d.ia_ms());
        d.tick(d.now + 80);
        let t = d.ia_ms();
        assert!((1..150).contains(&t));
        d.show(Overlay::Indice);
        d.tick(d.now + 10);
        assert!((t + 5..=t + 12).contains(&d.ia_ms()));
        d.tick(d.now + 500);
        assert!(d.pagina_piena() && !d.ia_passo(), "aperta: ferma");
        d.show(Overlay::None);
        d.tick(d.now + 1);
        d.tick(d.now + 400);
        assert!(!d.ia_vista() && !d.ia_passo(), "chiusa: ferma");
        // Riduci il movimento: compare e basta.
        d.cfg.anim_ms = 0;
        d.show(Overlay::Indice);
        assert!(d.pagina_piena());
    }

    #[test]
    fn il_vetro_e_pronto_prima_di_aprire() {
        let mut d = Desk::new(1280, 800, 256);
        d.tick(1000);
        let mut b = vec![0u32; 1280 * 800];
        d.frame(&mut b, 1280);
        assert!(d.vetro.is_none(), "isole di carta: niente vetro");
        d.cfg.isole = 2;
        d.scene_ok = false;
        d.frame(&mut b, 1280);
        let v = d.vetro.as_ref().expect("pronto a pagina chiusa").1.px.as_ptr();
        d.show(Overlay::Indice);
        d.settle();
        d.frame(&mut b, 1280);
        let g = d.vetro.as_ref().unwrap();
        assert_eq!((v, b[400 * 1280 + 300]), (g.1.px.as_ptr(), g.1.px[400 * 1280 + 300]), "aprendo si copia");
        // Contrasto alto: carta piena.
        d.cfg.contrasto = true;
        d.scene_ok = false;
        d.frame(&mut b, 1280);
        assert!(d.vetro.is_none());
    }
}
