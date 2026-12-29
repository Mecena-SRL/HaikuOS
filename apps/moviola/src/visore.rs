//! Il visore: il film (o una ripresa) in un istante, e i comandi sotto l'immagine.
use crate::{
    banco::*,
    componi::{componi, genera, misura, Foto},
    linea::ora,
    sala::Sala,
    Moviola,
};
use alloc::{format, rc::Rc, string::String, vec, vec::Vec};
use desk::{
    geom::{rgb, rgba, Rect},
    icons::Sym,
    paint::{Bitmap, Painter},
    text::{Face, Fonts, Weight},
};
use haiku_moviola::{
    film::{self, Film, Id, Pezzo, Ripresa, Serie, FUSIONI},
    tempo::Tempo,
    valori::Par,
};
use prisma::Image;

/// Un valore scritto in `dati` (`nome=valore`, uno per riga).
pub fn dato<'a>(dati: &'a str, nome: &str) -> Option<&'a str> {
    dati.lines().find_map(|r| r.strip_prefix(nome)?.strip_prefix('='))
}
fn numero(dati: &str, nome: &str, se_no: f32) -> f32 {
    dato(dati, nome).and_then(|v| v.trim().parse().ok()).unwrap_or(se_no)
}
/// `rgb=0.9 0.9 0.9`.
pub fn colore_di(dati: &str) -> u32 {
    let v: Vec<f32> = dato(dati, "rgb").unwrap_or("1 1 1").split(' ').filter_map(|x| x.parse().ok()).collect();
    (0..3).fold(0xFF, |c, i| c << 8 | (v.get(i).copied().unwrap_or(1.0).clamp(0.0, 1.0) * 255.0 + 0.5) as u32)
}

/// Un titolo, su niente: `corpo` in parti dell'altezza, `y` dal centro, `sinistra=1` accostato, con un'ombra leggera.
fn scritta(fonts: &mut Fonts, p: &Pezzo, w: i32, h: i32) -> Image {
    let mut px = vec![0u32; (w * h) as usize];
    let mut dove = hdraw::Dove::pixel(&mut px, w, h, w as usize);
    if let hdraw::Dove::Pixel(t, ..) = &mut dove {
        t.alfa = true;
    }
    let mut d = Painter::su(dove, w, h, 256, Some(fonts));
    // In un quadro alto e stretto conta la larghezza; e una riga non esce mai dai bordi.
    let mut fs = ((h.min(w * 3 / 4) as f32 * numero(&p.dati, "corpo", 0.1)) as i32).max(6);
    let (c, wt) = (colore_di(&p.dati), if numero(&p.dati, "forte", 1.0) > 0.0 { Weight::Bold } else { Weight::Regular });
    let larga = p.testo.lines().map(|r| d.width_raw(fs, r, Face::Ui, wt)).max().unwrap_or(0);
    if larga > w * 9 / 10 {
        fs = (fs * (w * 9 / 10) / larga).max(6);
    }
    let (righe, passo) = (p.testo.lines().count() as i32, fs * 5 / 4);
    let mut y = h / 2 + (h as f32 * numero(&p.dati, "y", 0.0)) as i32 - righe * passo / 2;
    for r in p.testo.lines() {
        let l = d.width_raw(fs, r, Face::Ui, wt);
        let x = if numero(&p.dati, "sinistra", 0.0) > 0.0 { w / 14 } else { (w - l) / 2 };
        let o = (fs / 24).max(1);
        d.text_raw(x + o, y + o, fs, r, rgba(0, 110), Face::Ui, wt);
        d.text_raw(x, y, fs, r, c, Face::Ui, wt);
        y += passo;
    }
    drop(d);
    Image { w: w as u32, h: h as u32, px }
}

/// L'immagine di una sequenza all'istante `t`. Falso se qualche fotogramma deve ancora arrivare.
#[allow(clippy::too_many_arguments)]
pub fn quadro(film: &Film, sala: &mut Sala, fonts: &mut Fonts, serie: Id, camera: Id, t: Tempo, px: &mut [u32], (w, h): (i32, i32), dentro: u8) -> bool {
    let mut tutto = true;
    componi(px, w, h, &film.strati(serie, camera, t), &mut |s, m| {
        let p = film.get::<Pezzo>(s.pezzo)?;
        let img = match film.cosa(p.fonte) {
            Some(film::Cosa::Ripresa(r)) => {
                let (id, t) = if r.madre != 0 { (r.madre, s.quando + r.da) } else { (p.fonte, s.quando) };
                let (i, giusta) = sala.foto(id, t, m);
                tutto &= giusta;
                i?
            }
            Some(film::Cosa::Serie(_)) if dentro < 6 => {
                let mut q = vec![0; (m.0 * m.1) as usize];
                tutto &= quadro(film, sala, fonts, p.fonte, p.camera, s.quando, &mut q, (m.0 as i32, m.1 as i32), dentro + 1);
                Rc::new(Image { w: m.0, h: m.1, px: q })
            }
            _ if p.genera == "titolo" => Rc::new(scritta(fonts, p, m.0 as i32, m.1 as i32)),
            _ => Rc::new(genera(&p.genera, colore_di(&p.dati), m.0, m.1)?),
        };
        let mossa = [Par::X, Par::Y, Par::ScalaX, Par::ScalaY].iter().any(|k| p.valori.di(*k).is_some_and(|v| !v.punti.is_empty()));
        Some(Foto { img, mossa, fonde: FUSIONI.iter().position(|f| *f == p.fonde).map_or(0, |i| i as u8 + 1) })
    });
    tutto
}

/// Mentre va, i fotogrammi che stanno per servire in un quadro alto `h`: i prossimi di adesso, al passo `velo` a cui va, e il
/// primo dopo il prossimo taglio.
pub(crate) fn prepara(film: &Film, sala: &mut Sala, serie: Id, t: Tempo, velo: i64, h: i32) {
    let f = film.get::<Serie>(serie).map_or(1, |s| s.fps.fot()) * velo;
    let mut visti = Vec::new();
    for k in [1, 2, 3, 4, 6, 25] {
        for s in film.strati(serie, 0, t + f * k) {
            let Some(p) = film.get::<Pezzo>(s.pezzo) else { continue };
            // Di un pezzo lontano conta solo dove comincia.
            if k > 6 && visti.contains(&s.pezzo) {
                continue;
            }
            visti.push(s.pezzo);
            if let Some(r) = film.get::<Ripresa>(p.fonte) {
                let q = if k <= 6 { s.quando } else { p.quando(if velo < 0 { p.a + p.lungo + f } else { p.a }) };
                let (id, q) = if r.madre != 0 { (r.madre, q + r.da) } else { (p.fonte, q) };
                sala.prepara(id, q, misura(&s, h), k <= 6);
            }
        }
    }
}

/// Che cosa si guarda: il film, o una ripresa da sola, come un film di un pezzo.
pub struct Spia {
    pub ripresa: Id,
    pub film: Film,
    pub t: Tempo,
}

impl Spia {
    pub fn nuova(film: &Film, ripresa: Id, t: Tempo) -> Option<Spia> {
        let r = film.get::<Ripresa>(ripresa)?.clone();
        let mut f = Film::nuovo("", Serie { fps: r.fps, larga: r.larga.max(16), alta: r.alta.max(9), ..Default::default() });
        // La ripresa tiene il suo numero, così la sala la riconosce.
        f.applica(&format!("+{}", film.cosa(ripresa)?.riga(ripresa)));
        if r.madre != 0 {
            f.applica(&format!("+{}", film.cosa(r.madre)?.riga(r.madre)));
        }
        let s = f.titolo().serie;
        let lungo = if r.lunga > 0 { r.lunga } else { 4 * haiku_moviola::SECONDO };
        for (_, traccia) in [(r.larga, f.prima(s)), (r.canali, f.tracce(s)[1].0)].into_iter().filter(|x| x.0 > 0) {
            f.metti(Pezzo { traccia, lungo, fonte: ripresa, ..Default::default() });
        }
        Some(Spia { ripresa, film: f, t })
    }
}

impl Moviola {
    /// Il film che si guarda e si sente adesso, e a che punto.
    pub(crate) fn in_vista(&self) -> (&Film, Id, Tempo) {
        match &self.spia {
            Some(s) => (&s.film, s.film.titolo().serie, s.t),
            None => (&self.film, self.serie(), self.sbircia.unwrap_or(self.v.t)),
        }
    }
    /// Di quando è l'immagine, al fotogramma: in fondo al film resta l'ultimo.
    pub(crate) fn istante(&self) -> Tempo {
        let (f, s, t) = self.in_vista();
        let t = t.min(f.lunga(s) - 1).max(0);
        f.get::<Serie>(s).map_or(t, |s| s.fps.da(s.fps.a(t)))
    }
    fn barra(&self) -> i32 {
        if self.v.modo == 0 { 48 } else { 32 }
    }
    /// Dove sta l'immagine, in punti.
    pub(crate) fn cornice(&self) -> Rect {
        let r = self.posto(Quale::Visore).unwrap_or_default();
        let (f, s, _) = self.in_vista();
        let (l, a) = f.get::<Serie>(s).map_or((16, 9), |s| (s.larga.max(1) as i64, s.alta.max(1) as i64));
        let area = Rect::new(r.x + 6, r.y + 6, (r.w - 12).max(16), (r.h - self.barra() - 12).max(9));
        let h = (area.w as i64 * a / l).min(area.h as i64) as i32;
        area.centered((h as i64 * l / a) as i32, h)
    }
    /// Rifà l'immagine, se è cambiato qualcosa. Vero se è nuova.
    pub(crate) fn componi_ora(&mut self) -> bool {
        let c = self.cornice();
        let (w, h) = ((c.w * self.s) >> 8, (c.h * self.s) >> 8);
        let ((film, serie, _), t) = (self.in_vista(), self.istante());
        let chiave = (film.versione, self.spia.as_ref().map_or(0, |s| s.ripresa), t, w, h);
        if w < 2 || h < 2 || self.fatta.is_some_and(|(c, p)| c == chiave && p.is_none_or(|p| p == self.sala.usciti)) {
            return false;
        }
        let mut px = vec![0; (w * h) as usize];
        self.sala.comincia();
        let film = self.spia.as_ref().map_or(&self.film, |s| &s.film);
        let tutto = quadro(film, &mut self.sala, self.fonts.as_mut().unwrap(), serie, 0, t, &mut px, (w, h), 0);
        self.quadro = Bitmap { w, h, px: px.into() };
        self.fatta = Some((chiave, (!tutto).then_some(self.sala.usciti)));
        true
    }
    pub(crate) fn prepara(&mut self) {
        let film = self.spia.as_ref().map_or(&self.film, |s| &s.film);
        let (serie, t) = self.spia.as_ref().map_or((self.film.titolo().serie, self.v.t), |s| (s.film.titolo().serie, s.t));
        prepara(film, &mut self.sala, serie, t, self.suona.as_ref().map_or(1, |s| s.velo), self.quadro.h);
    }

    pub(crate) fn disegna_visore(&mut self, d: &mut Penna, r: Rect) {
        d.p.fill(r, FONDO);
        let b = self.barra();
        let (c, vuoto) = (self.cornice(), self.film.tutti::<Ripresa>().next().is_none());
        if vuoto {
            self.benvenuto(d, Rect::new(r.x, r.y, r.w, r.h - b));
        } else {
            d.p.image(&self.quadro, c, if self.v.modo == 0 { 6 } else { 0 });
            d.zona(c, Cosa::Visore);
            if let Some(perche) = self.manca() {
                d.centro(c, 13, &perche, rgb(0xD8B27A), false);
            }
            if let Some(s) = &self.spia {
                let nome = self.film.get::<Ripresa>(s.ripresa).map_or("", |r| &r.nome);
                let l = (d.p.width_raw(11, nome, Face::Ui, Weight::Regular) + 40).min(c.w - 16);
                let q = Rect::new(c.x + 8, c.y + 8, l, 24);
                d.p.rrect(q, 6, rgba(0x0A0A0A, 170));
                d.testo(Rect::new(q.x + 9, q.y, q.w - 32, q.h), 11, nome, INK, false);
                d.tasto(Rect::new(q.r() - 24, q.y, 24, 24), Sym::Close, Cosa::Cmd("torna-film", 0), false, true);
            }
        }
        self.disegna_barra(d);
    }
    /// Il pezzo sotto la testina viene da un file che non si è ancora ritrovato.
    /// Perché sullo schermo non c'è niente, quando dovrebbe esserci una ripresa.
    fn manca(&self) -> Option<String> {
        let (f, s, _) = self.in_vista();
        let p = f.get::<Pezzo>(f.strati(s, 0, self.istante()).last()?.pezzo)?;
        let r = f.get::<Ripresa>(p.fonte)?;
        let Some(x) = self.sala.filmato(if r.madre != 0 { r.madre } else { p.fonte }) else { return Some("Manca il file di questa ripresa: trascinalo qui".into()) };
        let di = prisma::codec::name(x.immagini.as_ref()?.traccia.codec);
        x.muto.get().then(|| format!("Le immagini sono in {di}, di un tipo che qui non si riesce a leggere"))
    }
    fn benvenuto(&mut self, d: &mut Penna, r: Rect) {
        let c = Rect::new(r.x, r.cy() - 70, r.w, 140);
        d.segno(Rect::new(c.x, c.y, c.w, 34), 30, Sym::Film, INK3);
        d.centro(Rect::new(c.x, c.y + 44, c.w, 24), 17, "Trascina qui i tuoi filmati", INK, true);
        d.centro(Rect::new(c.x, c.y + 68, c.w, 20), 12, "o il progetto di un altro programma: XML, FCPXML, AAF, EDL, OTIO, Premiere, Avid", INK3, false);
        d.bottone(Rect::new(c.cx() - 80, c.y + 102, 160, 32), "Aggiungi filmati…", Cosa::Cmd("importa", 0), true);
    }

    /// La riga sotto l'immagine. Mentre il film va si ridisegna solo lei.
    pub(crate) fn disegna_barra(&mut self, d: &mut Penna) {
        let r = self.posto(Quale::Visore).unwrap_or_default();
        let r = Rect::new(r.x, r.b() - self.barra(), r.w, self.barra());
        d.p.fill(r, CARTA);
        let (f, serie, t) = self.in_vista();
        let (s, lungo) = (f.get::<Serie>(serie).cloned().unwrap_or_default(), f.lunga(serie));
        let va = self.suona.is_some();
        if self.v.modo == 0 {
            let x = d.cifre(Rect::new(r.x + 14, r.y, 0, r.h), 13, &ora(t, None), INK);
            d.cifre(Rect::new(x + 12, r.y, 0, r.h), 12, &format!("/ {}", ora(lungo, None)), INK3);
            let q = Rect::new(r.cx() - 19, r.cy() - 19, 38, 38);
            d.p.circle(q.cx(), q.cy(), 19, INK);
            d.segno(q, 15, if va { Sym::Pause } else { Sym::Play }, FONDO);
            d.zona(q, Cosa::Cmd("suona", 0));
            d.tasto(Rect::new(q.x - 38, r.cy() - 14, 28, 28), Sym::Prev, Cosa::Cmd("inizio", 0), false, true);
            d.tasto(Rect::new(q.r() + 10, r.cy() - 14, 28, 28), Sym::Next, Cosa::Cmd("prossimo", 0), false, true);
            self.livello(d, Rect::new(r.r() - 60, r.y + 14, 7, 20));
            return;
        }
        let tc = if self.v.scheda_tempo { ora(t, Some((s.fps.fot(), 0))) } else { s.fps.timecode(s.tc + t, s.df) };
        let q = Rect::new(r.x + 8, r.y + 4, 100, 24);
        if !self.nel_campo(d, q, crate::aspetto::Che::Qui) {
            d.cifre(Rect::new(r.x + 14, r.y, 0, r.h), 13, &tc, INK);
            d.zona(q, Cosa::Cmd("vai-a", 0));
        }
        let voci = [(Sym::MarkIn, "entrata"), (Sym::Prev, "inizio"), (Sym::StepBack, "meno1"), (if va { Sym::Pause } else { Sym::Play }, "suona"), (Sym::StepFwd, "piu1"), (Sym::Next, "prossimo"), (Sym::MarkOut, "uscita")];
        for (i, (s, c)) in voci.into_iter().enumerate() {
            d.tasto(Rect::new(r.cx() - 105 + 30 * i as i32, r.y + 3, 30, 26), s, Cosa::Cmd(c, 0), false, true);
        }
        let x = d.p.width_raw(12, "00:00:00", Face::Mono, Weight::Regular) + 14;
        d.cifre(Rect::new(r.r() - x, r.y, 0, r.h), 12, &ora(lungo, Some((s.fps.fot(), 0))), INK3);
        self.livello(d, Rect::new(r.r() - x - 20, r.y + 9, 7, 14));
    }
    /// Quanto forte esce il suono: due colonnine.
    fn livello(&self, d: &mut Penna, r: Rect) {
        for (i, l) in self.livelli.into_iter().enumerate() {
            let q = Rect::new(r.x + 4 * i as i32, r.y, 3, r.h);
            d.p.fill(q, ALZATA);
            let db = if l > 0.0 { 20.0 * libm::log10f(l) } else { -99.0 };
            let h = (r.h as f32 * desk::banco::posto(db)) as i32;
            let c = if db > 0.0 { rgb(0xD0533F) } else if db > -6.0 { rgb(0xD9A441) } else { INK2 };
            d.p.fill(Rect::new(q.x, q.b() - h, 3, h), c);
        }
    }

    /// Il testo scritto in una casella del tempo: `1215` = 12 secondi e 15; `+10` e `-10` da dove si è.
    pub(crate) fn leggi_tempo(&self, s: &str, da: Tempo) -> Option<Tempo> {
        let fps = self.formato().fps;
        let (segno, resto) = match s.trim().chars().next()? {
            '+' => (1, &s.trim()[1..]),
            '-' | '−' => (-1, s.trim().trim_start_matches(['-', '−'])),
            _ => (0, s.trim()),
        };
        let cifre: String = resto.replace('.', "00").chars().filter(char::is_ascii_digit).collect();
        let n: i64 = cifre.parse().ok()?;
        let base = fps.base();
        // Da solo dopo un segno è un numero di fotogrammi.
        let f = if segno != 0 && n < 100 { n } else { ((n / 1_000_000 * 60 + n / 10_000 % 100) * 60 + n / 100 % 100) * base + n % 100 };
        let t = fps.da(f);
        Some(match segno { 0 => t, k => da + k * t }.max(0))
    }
}
