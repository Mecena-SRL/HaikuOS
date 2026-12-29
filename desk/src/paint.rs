//! Il pittore delle app. Tutte le coordinate sono in punti logici; `s` (1/256) li porta in pixel del dispositivo. Le
//! miniature di Mission Control sono lo stesso disegno con `s` più piccolo: nessun codice duplicato per scalare.
//! I pixel li fa `hdraw` (docs/disegno.md): qui ogni primitiva diventa una voce del suo elenco.
use crate::celle::{CH, CW};
use crate::geom::*;
use crate::raster::{Mask, Seg};
use crate::text::{Face, Fonts, Weight};
use alloc::{sync::Arc, vec::Vec};
pub use hdraw::Bitmap;
use hdraw::{Come, Cosa, Dove};

/// Il puntatore e, se è premuto, dove lo è stato.
pub type Mano = Option<((i32, i32), Option<(i32, i32)>)>;

pub struct Painter<'a> {
    su: Dove<'a>,
    /// Dimensioni del dispositivo in pixel.
    pub w: i32,
    pub h: i32,
    clip: Rect,
    /// Scala in 1/256: 256 = un punto per pixel, 512 = HiDPI.
    pub s: i32,
    pub ox: i32,
    pub oy: i32,
    /// Opacità globale 0..=255 (dissolvenze).
    pub opacity: u32,
    /// Il foglio che si disegna sta dietro: le righe scelte sono morbide (`ui::riga`).
    pub dietro: bool,
    /// Il puntatore in pixel, e dove è stato premuto: solo mentre si disegna ciò che gli sta sotto.
    pub mano: Mano,
    /// I controlli disegnati dentro il foglio `strato`: il sistema ridisegna quando il puntatore ci passa.
    pub caldi: Vec<(u32, Rect, bool)>,
    /// Il nome dei tasti a solo segno, per il cartellino.
    pub nomi: Vec<(u32, Rect, alloc::string::String)>,
    pub strato: u32,
    /// I bordi che si trascinano (`ui::bordo`): foglio, quale posto (0 barra laterale, 1 ispettore, 2 sotto,
    /// 3 la testa di quello sotto), dove, quanto è largo o alto.
    pub bordi: Vec<(u32, u8, Rect, i32)>,
    /// Le misure dei posti scelte dalla persona per l'app che disegna (0 = di partenza), e il bordo che tira ora.
    pub posti: [i32; 3],
    pub tira: Option<u8>,
    /// Inclinazione del testo (corsivo sintetico) in 1/1000: 0 = dritto, 200 = circa 11°.
    pub slant: i32,
    pub fonts: Option<&'a mut Fonts>,
}

impl<'a> Painter<'a> {
    /// Disegna subito nei pixel di `buf`.
    pub fn new(buf: &'a mut [u32], w: i32, h: i32, stride: usize, s: i32, fonts: Option<&'a mut Fonts>) -> Painter<'a> {
        Painter::su(Dove::pixel(buf, w, h, stride), w, h, s, fonts)
    }

    /// Lo stesso con una destinazione che ha la sua alfa (cache di icone): composizione completa.
    pub fn con_alfa(buf: &'a mut [u32], w: i32, h: i32) -> Painter<'a> {
        let mut p = Painter::new(buf, w, h, w as usize, 256, None);
        if let Dove::Pixel(t, ..) = &mut p.su {
            t.alfa = true;
        }
        p
    }

    pub fn su(su: Dove<'a>, w: i32, h: i32, s: i32, fonts: Option<&'a mut Fonts>) -> Painter<'a> {
        Painter { su, w, h, clip: Rect::new(0, 0, w, h), s, ox: 0, oy: 0, opacity: 255, dietro: false, mano: None, caldi: Vec::new(), nomi: Vec::new(), strato: 0, bordi: Vec::new(), posti: [0; 3], tira: None, slant: 0, fonts }
    }

    #[inline]
    fn metti(&mut self, cosa: Cosa) {
        self.su.metti(self.clip, self.opacity, cosa);
    }

    /// Un controllo in `r`: 0 a riposo, 1 sotto il puntatore, 2 premuto. L'app non sa e non dice nulla.
    pub fn tocco(&mut self, r: Rect) -> u8 {
        let d = self.dev(r);
        if self.strato != 0 {
            self.caldi.push((self.strato, d, false));
        }
        match self.mano {
            Some((m, giu)) if d.contains(m.0, m.1) => giu.map_or(1, |g| if d.contains(g.0, g.1) { 2 } else { 0 }),
            _ => 0,
        }
    }

    /// In `r` c'è un tasto a solo segno: come si chiama, per il cartellino.
    pub fn nome(&mut self, r: Rect, s: &str) {
        if self.strato != 0 {
            self.nomi.push((self.strato, self.dev(r), s.into()));
        }
    }

    /// In `r` si scrive: il puntatore diventa la barra a I.
    pub fn scrivibile(&mut self, r: Rect) {
        if self.strato != 0 {
            self.caldi.push((self.strato, self.dev(r), true));
        }
    }

    // ---- trasformazione ----
    #[inline]
    pub fn d(&self, v: i32) -> i32 {
        (v * self.s) >> 8
    }
    #[inline]
    pub fn dx(&self, x: i32) -> i32 {
        self.ox + ((x * self.s) >> 8)
    }
    #[inline]
    pub fn dy(&self, y: i32) -> i32 {
        self.oy + ((y * self.s) >> 8)
    }
    pub fn dev(&self, r: Rect) -> Rect {
        let x0 = self.dx(r.x);
        let y0 = self.dy(r.y);
        Rect::new(x0, y0, self.dx(r.r()) - x0, self.dy(r.b()) - y0)
    }
    /// Da pixel del dispositivo a punti logici.
    pub fn logical(&self, px: i32) -> i32 {
        px * 256 / self.s.max(1)
    }

    /// Imposta il ritaglio (logico, intersecato con quello corrente). Ritorna il precedente.
    pub fn clip_to(&mut self, r: Rect) -> Rect {
        let old = self.clip;
        self.clip = self.clip.intersect(&self.dev(r));
        old
    }
    pub fn restore(&mut self, old: Rect) {
        self.clip = old;
    }
    pub fn clip_dev(&self) -> Rect {
        self.clip
    }
    pub fn set_clip_dev(&mut self, r: Rect) {
        self.clip = r.intersect(&Rect::new(0, 0, self.w, self.h));
    }

    /// `r` in pixel, e il raggio `rad` che ci sta.
    fn tondo(&self, r: Rect, rad: i32) -> (Rect, i32) {
        let d = self.dev(r);
        (d, self.d(rad).min(d.w / 2).min(d.h / 2).max(0))
    }

    // ---- primitive ----
    pub fn fill(&mut self, r: Rect, c: Color) {
        self.metti(Cosa::Piena { r: self.dev(r), rad: 0, c: [c; 2] });
    }

    /// Riempie tutto il ritaglio corrente.
    pub fn clear(&mut self, c: Color) {
        self.metti(Cosa::Piena { r: self.clip, rad: 0, c: [c; 2] });
    }

    pub fn rrect(&mut self, r: Rect, rad: i32, c: Color) {
        self.rrect_grad(r, rad, c, c);
    }

    /// Rettangolo arrotondato con gradiente verticale da `c0` (alto) a `c1` (basso).
    pub fn rrect_grad(&mut self, r: Rect, rad: i32, c0: Color, c1: Color) {
        let (r, rad) = self.tondo(r, rad);
        self.metti(Cosa::Piena { r, rad, c: [c0, c1] });
    }

    /// Bordo di spessore `w` (logico, minimo un pixel) di un rettangolo arrotondato.
    pub fn stroke(&mut self, r: Rect, rad: i32, w: i32, c: Color) {
        let (r, rad) = self.tondo(r, rad);
        self.metti(Cosa::Filo { r, rad, w: self.d(w).max(1), c });
    }

    pub fn circle(&mut self, cx: i32, cy: i32, rad: i32, c: Color) {
        self.rrect(Rect::new(cx - rad, cy - rad, rad * 2, rad * 2), rad, c);
    }

    pub fn ring(&mut self, cx: i32, cy: i32, rad: i32, w: i32, c: Color) {
        self.stroke(Rect::new(cx - rad, cy - rad, rad * 2, rad * 2), rad, w, c);
    }

    /// Ombra morbida di un rettangolo arrotondato: sfocatura `blur`, spostata di `dy` in basso.
    /// L'interno del rettangolo (coperto dalla finestra) è saltato.
    pub fn shadow(&mut self, r: Rect, rad: i32, blur: i32, dy: i32, c: Color) {
        let buco = self.dev(r).inset(self.d(rad) + 1);
        let (r, rad) = self.tondo(r.offset(0, dy), rad);
        self.metti(Cosa::Ombra { r, rad, b: self.d(blur).max(1), buco, c });
    }

    /// Materiale sfocato: sfoca ciò che c'è sotto `r` e lo tinge con `tint` (alfa = forza).
    pub fn frost(&mut self, r: Rect, rad: i32, tint: Color) {
        self.sfoca(r, rad, tint, 2);
    }

    /// Come `frost`, con quante passate di sfocatura servono.
    pub fn sfoca(&mut self, r: Rect, rad: i32, tinta: Color, passate: u32) {
        let (r, rad) = self.tondo(r, rad);
        self.metti(Cosa::Vetro { r, rad, tinta, f: (8 * self.s / 256).clamp(3, 16), passate, n: 0 });
    }

    /// Mette via ciò che c'è sotto gli angoli di `r`: quel che si disegna poi può essere rettangolare, e
    /// [`Painter::rendi`] gli rifà gli angoli, esatti anche sopra altri fogli.
    pub fn prendi(&mut self, r: Rect, rad: i32) {
        let (r, rad) = self.tondo(r, rad);
        self.su.prendi(self.clip, r, rad);
    }

    pub fn rendi(&mut self) {
        self.su.rendi(self.clip);
    }

    /// La luce media (0..=255) sotto `r`, se è tutto nel ritaglio.
    pub fn luce(&mut self, r: Rect) -> Option<u32> {
        let d = self.dev(r).intersect(&Rect::new(0, 0, self.w, self.h));
        if d.intersect(&self.clip) == d { self.su.luce(d) } else { None }
    }

    /// Maschera alfa in pixel del dispositivo, colore `c`.
    pub fn mask_dev(&mut self, m: &Arc<Mask>, x: i32, y: i32, c: Color) {
        self.metti(Cosa::Maschera { m: m.clone(), x, y, c });
    }

    /// Tracciato in un riquadro unitario `unit`×`unit`, disegnato dentro `r` (logico).
    pub fn path(&mut self, r: Rect, unit: f32, segs: &[Seg], c: Color) {
        let d = self.dev(r);
        self.su.tracciato(self.clip, self.opacity, segs, [d.w as f32 / unit, d.h as f32 / unit, d.x as f32, d.y as f32], c);
    }

    /// Tracciato in pixel.
    pub fn path_dev(&mut self, segs: &[Seg], c: Color) {
        self.su.tracciato(self.clip, self.opacity, segs, [1.0, 1.0, 0.0, 0.0], c);
    }

    /// Segmento con estremi arrotondati, spessore `w` (logico, frazioni con `w16` in 1/16).
    pub fn line(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, w16: i32, c: Color) {
        let s = self.s as f32 / 256.0;
        let (ax, ay) = (self.ox as f32 + x0 as f32 * s, self.oy as f32 + y0 as f32 * s);
        let (bx, by) = (self.ox as f32 + x1 as f32 * s, self.oy as f32 + y1 as f32 * s);
        self.line_dev(ax, ay, bx, by, (w16 as f32 / 16.0 * s).max(1.0), c);
    }

    /// Segmento con estremi tondi, solo interi (`line` usa la virgola mobile):
    /// estremi e spessore in 1/16 di punto logico; copertura dalla distanza col pixel in 16.
    pub fn seg(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, w16: i32, c: Color) {
        let s = self.s;
        let a = (self.ox * 16 + x0 * s / 256, self.oy * 16 + y0 * s / 256);
        self.metti(Cosa::Segmento { a, d: ((x1 - x0) * s / 256, (y1 - y0) * s / 256), rag: (w16 * s / 256).max(16) / 2, c });
    }

    pub fn line_dev(&mut self, ax: f32, ay: f32, bx: f32, by: f32, w: f32, c: Color) {
        let (dx, dy) = (bx - ax, by - ay);
        let len = sqrtf(dx * dx + dy * dy).max(0.001);
        let (nx, ny) = (-dy / len * w / 2.0, dx / len * w / 2.0);
        let (ex, ey) = (dx / len * w / 2.0, dy / len * w / 2.0);
        let segs = [
            Seg::M(ax + nx - ex, ay + ny - ey),
            Seg::L(bx + nx + ex, by + ny + ey),
            Seg::L(bx - nx + ex, by - ny + ey),
            Seg::L(ax - nx - ex, ay - ny - ey),
            Seg::Z,
        ];
        self.path_dev(&segs, c);
    }

    fn immagine(&mut self, b: &Bitmap, r: Rect, rad: i32, come: Come) {
        let (r, rad) = self.tondo(r, rad);
        self.metti(Cosa::Immagine { b: b.clone(), r, rad, come, opaca: false });
    }

    /// Immagine scalata nel rettangolo `r` (bilineare), con raggio degli angoli `rad`.
    pub fn image(&mut self, b: &Bitmap, r: Rect, rad: i32) {
        self.immagine(b, r, rad, Come::Stira);
    }

    /// La parte di `b` che cade in `r`, col primo pixel in quel punto dello schermo: un vetro si apre senza spostarsi.
    pub fn finestra(&mut self, b: &Bitmap, (x, y): (i32, i32), r: Rect, rad: i32) {
        self.immagine(b, r, rad, Come::Da(x, y));
    }

    // ---- testo ----
    /// Dimensione del testo in pixel del dispositivo.
    fn tpx(&self, size: i32) -> i32 {
        ((size * self.s) >> 8).max(4)
    }

    pub fn text(&mut self, x: i32, y: i32, size: i32, s: &str, c: Color) -> i32 {
        self.text_ex(x, y, size, s, c, Face::Ui, Weight::Regular)
    }
    pub fn text_b(&mut self, x: i32, y: i32, size: i32, s: &str, c: Color) -> i32 {
        self.text_ex(x, y, size, s, c, Face::Ui, Weight::Bold)
    }

    /// Testo con il bordo alto della riga in `y`. Ritorna la larghezza in punti logici.
    /// Il testo dell'interfaccia (`Face::Ui`) passa da `lang::tr`: basta la voce nella tabella.
    pub fn text_ex(&mut self, x: i32, y: i32, size: i32, s: &str, c: Color, face: Face, wt: Weight) -> i32 {
        let s = if matches!(face, Face::Ui | Face::Title) { crate::lang::tr(s) } else { s };
        self.text_raw(x, y, size, s, c, face, wt)
    }

    /// Il fotogramma di un filmato, steso su `r`.
    pub fn film(&mut self, f: &hdraw::Film, r: Rect) {
        let r = self.dev(r);
        self.metti(Cosa::Film { f: f.clone(), r, rad: 0 });
    }
    /// Come `text_ex`, senza traduzione: testo scritto dall'utente.
    pub fn text_raw(&mut self, x: i32, y: i32, size: i32, s: &str, c: Color, face: Face, wt: Weight) -> i32 {
        let px = self.tpx(size);
        let x0 = self.dx(x);
        let y0 = self.dy(y) + px / 10;
        // Terminale: una lettera per cella, niente pixel (`celle.rs`).
        if self.fonts.as_ref().is_some_and(|f| f.celle.is_some()) {
            let n = self.lettere(x0, self.dy(y) + px * 5 / 8, s, c);
            return self.logical(n * CW);
        }
        let Some(fonts) = self.fonts.as_deref_mut() else { return 0 };
        let (mut pen, fine) = (x0 * 64, self.clip.r());
        // Oltre il ritaglio conta solo l'avanzo.
        let (mut lettere, mut strati) = (Vec::new(), Vec::new());
        fonts.fila(face, s, px, wt, |g| {
            let Some(g) = g else { return };
            let qui = pen;
            pen += g.adv64;
            if qui / 64 <= fine {
                if !g.mask.a.is_empty() {
                    lettere.push((g.mask.clone(), (qui + 32) / 64));
                }
                strati.extend(g.strati.iter().map(|(m, c)| (m.clone(), (qui + 32) / 64, *c)));
            }
        });
        self.su.scritta(self.clip, self.opacity, lettere.into_iter(), y0, y0 + px, self.slant, c);
        // Emoji a colori: uno strato alla volta, col suo colore e la trasparenza del testo.
        for (m, x, ink) in strati {
            let ink = ink.map_or(c, |i| fade(i, alpha(c)));
            self.su.scritta(self.clip, self.opacity, core::iter::once((m, x)), y0, y0 + px, self.slant, ink);
        }
        self.logical((pen - x0 * 64 + 32) / 64)
    }

    /// Terminale: `ch` nella cella al centro di `r` (logico) al posto di un segno disegnato.
    /// Falso fuori dal terminale.
    pub fn cell(&mut self, r: Rect, ch: char, c: Color) -> bool {
        let d = self.dev(r);
        self.fonts.as_ref().is_some_and(|f| f.celle.is_some()) && self.lettere(d.cx() - d.cx().rem_euclid(CW), d.cy(), ch.encode_utf8(&mut [0; 4]), c) > 0
    }

    /// `s` nelle celle del terminale da `x`, sulla riga che contiene `cy`: quante ne occupa.
    fn lettere(&mut self, x: i32, cy: i32, s: &str, c: Color) -> i32 {
        match &mut self.su {
            Dove::Elenco(l) => {
                let n = s.chars().count() as i32;
                let r = Rect::new((x + CW / 2).div_euclid(CW) * CW, cy.div_euclid(CH) * CH, n * CW, CH);
                l.segna(r.intersect(&self.clip), s.chars().fold(trita(c as u64, &[r.x]), |h, ch| trita(h, &[ch as i32])));
                n
            }
            Dove::Pixel(t, ..) => self.fonts.as_mut().and_then(|f| f.celle.as_mut()).map_or(0, |g| g.text(x, cy, s, c, self.clip, t.buf, t.passo)),
        }
    }

    /// Larghezza del testo in punti logici.
    pub fn text_w(&mut self, size: i32, s: &str) -> i32 {
        self.text_w_ex(size, s, Face::Ui, Weight::Regular)
    }
    pub fn text_w_ex(&mut self, size: i32, s: &str, face: Face, wt: Weight) -> i32 {
        let s = if matches!(face, Face::Ui | Face::Title) { crate::lang::tr(s) } else { s };
        self.width_raw(size, s, face, wt)
    }
    /// Come `text_w_ex`, senza traduzione: testo scritto dall'utente.
    pub fn width_raw(&mut self, size: i32, s: &str, face: Face, wt: Weight) -> i32 {
        let px = self.tpx(size);
        let w = match self.fonts.as_mut() {
            Some(f) => f.width(face, px, wt, s),
            None => 0,
        };
        self.logical(w)
    }

    /// Bordi delle lettere di `s` in punti logici dall'inizio (uno in più delle lettere), come li
    /// mette `text_raw`: cursore, selezione e clic nel testo scritto dall'utente.
    pub fn stops(&mut self, size: i32, s: &str, face: Face, wt: Weight) -> Vec<i32> {
        let (px, sc) = (self.tpx(size), self.s.max(1));
        let mut v = alloc::vec![0];
        let mut pen = 0;
        let mut avanti = |d: i32| {
            pen += d;
            v.push((pen + 32) / 64 * 256 / sc);
        };
        match self.fonts.as_mut() {
            Some(f) if f.celle.is_none() => f.fila(face, s, px, wt, |g| avanti(g.map_or(0, |g| g.adv64))),
            f => s.chars().for_each(|_| avanti(if f.is_some() { CW * 64 } else { 0 })),
        }
        v
    }

    /// Testo troncato con "…" se più largo di `maxw`.
    pub fn text_fit(&mut self, x: i32, y: i32, size: i32, s: &str, c: Color, maxw: i32, wt: Weight) -> i32 {
        self.fit_ex(x, y, size, s, c, maxw, Face::Ui, wt)
    }

    /// Titolo (Carta e luce, 2ª ed.: Inter semigrassetto), troncato a `maxw`.
    pub fn title_fit(&mut self, x: i32, y: i32, size: i32, s: &str, c: Color, maxw: i32) -> i32 {
        self.fit_ex(x, y, size, s, c, maxw, Face::Ui, Weight::Bold)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn fit_ex(&mut self, x: i32, y: i32, size: i32, s: &str, c: Color, maxw: i32, face: Face, wt: Weight) -> i32 {
        self.fit_raw(x, y, size, crate::lang::tr(s), c, maxw, face, wt)
    }

    /// Come `fit_ex`, senza traduzione: testo scritto dall'utente.
    #[allow(clippy::too_many_arguments)]
    pub fn fit_raw(&mut self, x: i32, y: i32, size: i32, s: &str, c: Color, maxw: i32, face: Face, wt: Weight) -> i32 {
        if self.width_raw(size, s, face, wt) <= maxw {
            return self.text_raw(x, y, size, s, c, face, wt);
        }
        let mut buf = alloc::string::String::new();
        for ch in s.chars() {
            buf.push(ch);
            buf.push('…');
            if self.width_raw(size, &buf, face, wt) > maxw {
                buf.pop();
                buf.pop();
                break;
            }
            buf.pop();
        }
        buf.push('…');
        self.text_raw(x, y, size, &buf, c, face, wt)
    }

    /// Testo centrato orizzontalmente nel rettangolo `r` (verticalmente sulla riga).
    pub fn text_center(&mut self, r: Rect, size: i32, s: &str, c: Color, wt: Weight) {
        self.center_ex(r, size, s, c, Face::Ui, wt);
    }

    pub fn center_ex(&mut self, r: Rect, size: i32, s: &str, c: Color, face: Face, wt: Weight) {
        let w = self.text_w_ex(size, s, face, wt).min(r.w);
        let y = r.y + (r.h - size * 5 / 4) / 2;
        self.fit_ex(r.x + (r.w - w) / 2, y, size, s, c, r.w, face, wt);
    }
}

