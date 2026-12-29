//! La linea del tempo: righe, righello, pezzi, testina, e i gesti che si fanno lì.
use crate::{
    banco::*,
    sala::{Sala, ONDA, PUNTO},
    Moviola,
};
use alloc::{collections::BTreeMap, format, string::String, vec::Vec};
use desk::{
    geom::{fade, mix, rgb, rgba, Color, Rect},
    icons::Sym,
    raster::Seg,
};
use haiku_moviola::{
    film::{Film, Id, Passaggio, Pezzo, Ripresa, Segno, Traccia},
    piano::decibel,
    taglio::Lato,
    tempo::{Tempo, SECONDO},
    valori::Par,
};

/// Una veduta della linea: quanto sono alte le righe. `presa` = 0: il suono della ripresa si vede dentro l'immagine.
pub struct Veduta {
    pub nome: &'static str,
    pub teste: i32,
    sotto: i32,
    titoli: i32,
    sopra: i32,
    film: i32,
    presa: i32,
    suono: i32,
    musica: i32,
}
pub const VEDUTE: [Veduta; 4] = [
    Veduta { nome: "Nastro", teste: 0, sotto: 24, titoli: 26, sopra: 46, film: 92, presa: 0, suono: 36, musica: 40 },
    Veduta { nome: "Magnetica", teste: 0, sotto: 24, titoli: 26, sopra: 46, film: 88, presa: 0, suono: 36, musica: 44 },
    Veduta { nome: "A tracce", teste: 132, sotto: 24, titoli: 28, sopra: 44, film: 58, presa: 40, suono: 40, musica: 46 },
    Veduta { nome: "A segmenti", teste: 178, sotto: 24, titoli: 26, sopra: 38, film: 50, presa: 32, suono: 34, musica: 34 },
];
/// La riga degli attrezzi e il righello.
const ATTREZZI: i32 = 36;
const RIGHELLO: i32 = 26;
/// Il nome sopra un'immagine, e il suono sotto quando sta nello stesso pezzo.
const NOME: i32 = 15;
const ONDINA: i32 = 27;

/// Una riga: la sua traccia, dov'è, e la traccia del suono che le sta dentro (0 = nessuna).
#[derive(Clone, Copy, Debug)]
pub struct Riga {
    pub traccia: Id,
    pub y: i32,
    pub h: i32,
    dentro: Id,
    film: bool,
}

/// `m:ss`, o `h:mm:ss`; con i fotogrammi quando servono.
pub fn ora(t: Tempo, fot: Option<(Tempo, i64)>) -> String {
    let s = t.div_euclid(SECONDO);
    let mut o = if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) } else { format!("{}:{:02}", s / 60, s % 60) };
    if let Some((f, _)) = fot {
        o += &format!(":{:02}", (t.rem_euclid(SECONDO) + f / 2) / f);
    }
    o
}

impl Moviola {
    pub(crate) fn veduta(&self) -> &'static Veduta {
        &VEDUTE[self.v.veduta[self.v.modo]]
    }
    /// Le righe della linea, dall'alto, contando dal bordo sotto il righello.
    pub(crate) fn righe(&self) -> Vec<Riga> {
        let (v, s) = (self.veduta(), self.serie());
        let (tracce, prima) = (self.film.tracce(s), self.film.prima(s));
        let mut quanti = BTreeMap::<Id, (u32, u32)>::new();
        for (_, p) in self.film.tutti::<Pezzo>() {
            let q = quanti.entry(p.traccia).or_default();
            (q.0, q.1) = (q.0 + 1, q.1 + (p.genera == "titolo") as u32);
        }
        // Il suono che viene con le immagini: la prima traccia di suono che non sta ferma.
        let presa = tracce.iter().find(|(_, t)| t.specie == "a" && !t.ferma).map_or(0, |t| t.0);
        let dentro = if v.presa == 0 { presa } else { 0 };
        let mut o: Vec<Riga> = Vec::new();
        let ordine = tracce.iter().filter(|t| t.1.specie == "t").chain(tracce.iter().filter(|t| t.1.specie != "t"));
        for (id, t) in ordine {
            let (n, titoli) = quanti.get(id).copied().unwrap_or_default();
            let film = *id == prima;
            if *id == dentro || (n == 0 && !film && v.teste == 0) {
                continue;
            }
            let h = match t.specie.as_str() {
                "t" => v.sotto,
                "v" if film => v.film,
                "v" if (n > 0 && titoli == n) || (n == 0 && t.nome.starts_with("Titoli")) => v.titoli,
                "v" => v.sopra,
                _ if *id == presa => v.presa,
                _ if t.ferma => v.musica,
                _ => v.suono,
            };
            let y = o.last().map_or(2, |r| r.y + r.h + if v.teste > 0 { 1 } else { 4 });
            o.push(Riga { traccia: *id, y, h, dentro: if film { dentro } else { 0 }, film });
        }
        o
    }
    /// Dove stanno i pezzi: da qui i tempi diventano punti.
    pub(crate) fn tela(&self) -> Rect {
        let r = self.posto(Quale::Tempo).unwrap_or_default();
        let su = self.alto_attrezzi() + RIGHELLO;
        let sx = if self.veduta().teste > 0 { self.veduta().teste } else { 11 };
        Rect::new(r.x + sx, r.y + su, (r.w - sx - 6).max(1), (r.h - su).max(1))
    }
    fn alto_attrezzi(&self) -> i32 {
        if self.v.modo == 0 { 0 } else { ATTREZZI }
    }
    pub(crate) fn x_di(&self, t: Tempo) -> f64 {
        self.tela().x as f64 + (t - self.v.da) as f64 / SECONDO as f64 * self.v.scala
    }
    pub(crate) fn t_di(&self, x: f64) -> Tempo {
        self.v.da + ((x - self.tela().x as f64) / self.v.scala * SECONDO as f64) as Tempo
    }
    /// Quanto tempo sono `n` punti.
    pub(crate) fn punti(&self, n: f64) -> Tempo {
        (n / self.v.scala * SECONDO as f64) as Tempo
    }
    /// La scala che fa stare tutto il film, con un poco di posto dopo, e la più grande: un fotogramma quanto un dito.
    fn scale(&self) -> (f64, f64) {
        let lungo = (self.film.lunga(self.serie()) as f64 / SECONDO as f64).max(5.0);
        ((self.tela().w as f64 * 0.84).max(50.0) / lungo, 44.0 * SECONDO as f64 / self.fot().max(1) as f64)
    }
    pub(crate) fn tutto_in_vista(&mut self) {
        (self.v.scala, self.v.da) = (self.scale().0, 0);
    }
    /// Ingrandisce tenendo fermo il punto `x`, o la testina se si vede.
    pub(crate) fn ingrandisci(&mut self, per: f64, x: Option<f64>) {
        let tela = self.tela();
        let testina = self.x_di(self.v.t);
        let x = x.unwrap_or(if testina >= tela.x as f64 && testina <= tela.r() as f64 { testina } else { tela.cx() as f64 });
        let t = self.t_di(x);
        let (min, max) = self.scale();
        self.v.scala = (self.v.scala * per).clamp(min.min(30.0), max);
        self.v.da = 0;
        self.v.da = (t - self.t_di(x)).max(0);
    }
    /// Porta in vista la testina, se ne è uscita.
    pub(crate) fn segui_testina(&mut self) {
        let (tela, x) = (self.tela(), self.x_di(self.v.t));
        if x < tela.x as f64 || x > tela.r() as f64 - 12.0 {
            self.v.da = (self.v.t - self.punti(tela.w as f64 * if x < tela.x as f64 { 0.5 } else { 0.08 })).max(0);
            self.rifai |= 1 << Quale::Tempo as u32;
        }
    }

    /// Dove un gesto si ferma da solo: tagli, segni, testina, entrata e uscita. Senza i pezzi `mossi`.
    pub(crate) fn calamite(&self, mossi: &[Id]) -> Vec<Tempo> {
        let s = self.serie();
        let sue: Vec<Id> = self.film.tracce(s).iter().map(|t| t.0).collect();
        let fermi = self.film.tutti::<Pezzo>().filter(|(i, p)| sue.contains(&p.traccia) && !mossi.contains(i));
        let mut v: Vec<Tempo> = fermi.flat_map(|(_, p)| [p.a, p.fine()]).collect();
        v.extend(self.film.tutti::<Segno>().filter(|x| x.1.su == s).map(|x| x.1.a));
        v.extend([Some(0), Some(self.v.t), self.v.entrata, self.v.uscita].into_iter().flatten());
        v.sort();
        v.dedup();
        v
    }
    /// Aggiusta uno spostamento perché uno dei `punti` cada su una calamita, se ce n'è una a meno di 8 punti.
    pub(crate) fn attrai(&mut self, di: Tempo, punti: &[Tempo]) -> Tempo {
        self.guida = None;
        if !self.v.aggancio {
            return di;
        }
        let vicino = self.punti(8.0);
        let prova = |p: &Tempo| {
            let i = self.fermate.partition_point(|x| *x < p + di);
            let f = [i.checked_sub(1), Some(i)].into_iter().flatten().filter_map(|i| self.fermate.get(i));
            f.map(|c| (*c - (p + di), *c)).min_by_key(|x| x.0.abs())
        };
        match punti.iter().filter_map(prova).filter(|x| x.0.abs() < vicino).min_by_key(|x| x.0.abs()) {
            Some((d, c)) => {
                self.guida = Some(c);
                di + d
            }
            None => di,
        }
    }

    pub(crate) fn disegna_tempo(&mut self, d: &mut Penna, r: Rect) {
        d.p.fill(r, CARTA);
        self.sala.chiede(0);
        if self.v.modo > 0 {
            self.attrezzi(d, Rect::new(r.x, r.y, r.w, ATTREZZI));
        }
        let (tela, righe, v) = (self.tela(), self.righe(), self.veduta());
        let vecchio = d.p.clip_to(Rect::new(r.x, r.y + self.alto_attrezzi(), r.w, r.h - self.alto_attrezzi()));
        self.righello(d, Rect::new(tela.x, tela.y - RIGHELLO, tela.w, RIGHELLO));

        let corpo = Rect::new(r.x, tela.y, r.w, tela.h);
        let col_corpo = d.p.clip_to(corpo);
        let giu = self.v.giu;
        d.zona(Rect::new(tela.x, tela.y, r.r() - tela.x, tela.h), Cosa::Riga(0));
        if v.teste > 0 {
            d.p.fill(Rect::new(tela.x, tela.y, tela.w + 6, tela.h), FONDO);
        }
        let selezione = &self.v.scelti;
        let (film, sala) = (&self.film, &mut self.sala);
        // I pezzi che si vedono, per traccia.
        let (ta, tb) = (self.v.da - (20.0 / self.v.scala * SECONDO as f64) as Tempo, self.v.da + ((tela.w as f64 + 20.0) / self.v.scala * SECONDO as f64) as Tempo);
        let mut per = BTreeMap::<Id, Vec<(Id, &Pezzo)>>::new();
        for (i, p) in film.tutti::<Pezzo>().filter(|(_, p)| p.alternativa == 0 && p.a < tb && p.fine() > ta) {
            per.entry(p.traccia).or_default().push((i, p));
        }
        let x = |t: Tempo| tela.x as f64 + (t - self.v.da) as f64 / SECONDO as f64 * self.v.scala;
        for q in &righe {
            let y = tela.y + q.y - giu;
            let Some(t) = film.get::<Traccia>(q.traccia) else { continue };
            let banda = Rect::new(if v.teste > 0 { tela.x } else { r.x + 6 }, y, r.r() - 6 - if v.teste > 0 { tela.x - 6 } else { r.x + 6 }, q.h);
            if q.film && v.teste == 0 {
                d.p.fill(banda.inset_xy(0, -1), FONDO);
            }
            d.zona(banda, Cosa::Riga(q.traccia));
            if v.teste > 0 {
                d.p.fill(Rect::new(r.x, y + q.h, r.w, 1), CARTA);
            }
            let interno = d.p.clip_to(Rect::new(if v.teste > 0 { tela.x } else { r.x }, y - 1, r.w, q.h + 2));
            if q.dentro != 0 {
                // La banda del suono sotto le immagini: ogni pezzo dov'è, anche se comincia prima o dopo la sua immagine.
                for &(i, p) in per.get(&q.dentro).into_iter().flatten() {
                    let z = Rect::new(x(p.a) as i32, y + q.h - ONDINA, (x(p.fine()) - x(p.a)) as i32, ONDINA);
                    onda_del_film(d, film, sala, i, p, z, self.v.scala, tela);
                }
            }
            for &(i, p) in per.get(&q.traccia).into_iter().flatten() {
                let (a, b) = (x(p.a), x(p.fine()));
                let z = Rect::new(a as i32, y, (b as i32 - a as i32).max(2), q.h);
                let muto = p.spento || t.muta;
                let op = d.p.opacity;
                if muto {
                    d.p.opacity = 90;
                }
                let k = Come { film: q.film, onda: if q.dentro != 0 { ONDINA } else { 0 }, scelto: selezione.contains(&i), nome: crate::comandi::detto(film, i), scala: self.v.scala, tela };
                disegna_pezzo(d, film, sala, t, i, p, z, &k);
                d.p.opacity = op;
                if t.chiusa {
                    righe_storte(d, z);
                }
            }
            if q.film {
                for (i, w) in film.tutti::<Passaggio>() {
                    let Some(taglio) = film.get::<Pezzo>(w.entra).map(|e| (e.traccia, e.a)).or(film.get::<Pezzo>(w.esce).map(|e| (e.traccia, e.fine()))) else { continue };
                    if taglio.0 != q.traccia {
                        continue;
                    }
                    let (a, b) = (x(taglio.1 - w.avanti) as i32, x(taglio.1 + w.dopo) as i32);
                    passaggio(d, Rect::new(a, y + NOME + 1, (b - a).max(6), q.h - NOME - 3), i, self.v.passa == Some(i));
                }
            }
            d.p.restore(interno);
            if v.teste > 0 {
                testa(d, Rect::new(r.x, y, v.teste - 1, q.h), q.traccia, t);
            }
        }
        // Il filo dai pezzi di sopra al film.
        if let (0, Some(film_y)) = (v.teste, righe.iter().find(|q| q.film).map(|q| q.y)) {
            for q in righe.iter().filter(|q| q.y < film_y) {
                for (_, p) in per.get(&q.traccia).into_iter().flatten() {
                    d.p.fill(Rect::new(x(p.a) as i32, tela.y + q.y + q.h - giu, 1, film_y - q.y - q.h), FORTE);
                }
            }
        }
        // Il tratto fra entrata e uscita, e il segno di dove si aggancia.
        if self.v.entrata.is_some() || self.v.uscita.is_some() {
            let (a, b) = (self.v.entrata.map_or(tela.x as f64, x), self.v.uscita.map_or(tela.r() as f64, x));
            d.p.fill(Rect::new(a as i32, tela.y, (b - a) as i32, tela.h), rgba(0xFFFFFF, 14));
        }
        if let Some(g) = self.guida {
            d.p.fill(Rect::new(x(g) as i32, tela.y, 1, tela.h), ACCENTO);
        }
        if let Some((a, b)) = self.lazo {
            let q = Rect::new(a.0.min(b.0), a.1.min(b.1), (a.0 - b.0).abs(), (a.1 - b.1).abs());
            d.p.fill(q, rgba(0x33C8F5, 30));
            d.p.stroke(q, 0, 1, ACCENTO);
        }
        if righe.len() == 1 && per.is_empty() {
            let q = Rect::new(r.x, tela.y, r.w, 88);
            d.centro(q, 12, "Trascina qui una ripresa, o scegline una e premi Invio", INK3, false);
        }
        d.p.restore(col_corpo);
        d.p.restore(vecchio);
        self.disegna_avviso(d, r);
    }

    fn attrezzi(&mut self, d: &mut Penna, r: Rect) {
        let (y, h) = (r.y + 6, 24);
        let su = self.v.attrezzo as usize;
        let mut x = d.segmenti(Rect::new(r.x + 10, y, 0, h), &[(Some(Sym::Scegli), "", Cosa::Cmd("scegli", 0)), (Some(Sym::Cut), "", Cosa::Cmd("taglia", 0)), (Some(Sym::StepFwd), "", Cosa::Cmd("scivola", 0))], su, (FONDO, ALZATA)) + 12;
        if self.v.modo == 2 {
            for (s, c, su) in [(Sym::Entra, "aggancio", self.v.aggancio), (Sym::Legami, "unito", self.v.unito)] {
                d.tasto(Rect::new(x, y, 30, h), s, Cosa::Cmd(c, 0), su, true);
                x += 32;
            }
            x += 10;
        }
        d.segmenti(Rect::new(x, y, 0, h), &[(None, "Spinge", Cosa::Cmd("come-sposta", 0)), (None, "Libero", Cosa::Cmd("come-sposta", 1))], !self.v.spinge as usize, (FONDO, ALZATA));
        // Lo zoom, in fondo a destra: a passi uguali, ogni passo ingrandisce della stessa parte.
        let q = Rect::new(r.r() - 10 - 96, r.y, 96, r.h);
        d.corsa(q, self.zoom(), 0.0);
        d.zona(q.inset_xy(-8, 0), Cosa::Zoom);
        let q = Rect::new(r.x, y, q.x - 16 - r.x, h);
        if self.v.modo == 1 {
            let voci = [(None, VEDUTE[1].nome, Cosa::Cmd("veduta", 1)), (None, VEDUTE[2].nome, Cosa::Cmd("veduta", 2))];
            let l: i32 = voci.iter().map(|v| d.p.width_raw(12, v.1, desk::text::Face::Ui, desk::text::Weight::Bold) + 24).sum();
            d.segmenti(Rect::new(q.r() - l, y, 0, h), &voci, (self.v.veduta[1] == 2) as usize, (FONDO, ALZATA));
        } else {
            d.tendina(q, "", self.veduta().nome, Cosa::Cmd("menu", 1));
        }
    }
    fn zoom(&self) -> f32 {
        let (a, b) = self.scale();
        (libm::log(self.v.scala / a) / libm::log(b / a)).clamp(0.0, 1.0) as f32
    }
    pub(crate) fn metti_zoom(&mut self, x: f64) {
        let r = self.posto(Quale::Tempo).unwrap_or_default();
        let (a, b) = self.scale();
        let v = ((x - (r.r() - 106) as f64) / 96.0).clamp(0.0, 1.0);
        self.ingrandisci(a * libm::pow(b / a, v) / self.v.scala, None);
    }

    fn righello(&mut self, d: &mut Penna, r: Rect) {
        let fps = self.formato().fps;
        let (f, base) = (fps.fot(), fps.base());
        // Il passo più corto che lascia respirare i numeri.
        let passi = [1, 2, 5, 10].map(|n| n * f).into_iter().chain([1, 2, 5, 10, 15, 30, 60, 120, 300, 600, 1800, 3600].map(|n| n * SECONDO));
        let largo = |t: Tempo| t as f64 / SECONDO as f64 * self.v.scala;
        let passo = passi.clone().find(|t| largo(*t) >= if *t < SECONDO { 64.0 } else { 54.0 }).unwrap_or(7200 * SECONDO);
        let fot = (passo < SECONDO).then_some((f, base));
        let vecchio = d.p.clip_to(Rect::new(r.x - if self.veduta().teste > 0 { 0 } else { 5 }, r.y, r.w + 11, r.h));
        d.zona(r, Cosa::Righello);
        let mut t = self.v.da.div_euclid(passo) * passo;
        while self.x_di(t) < r.r() as f64 {
            let x = self.x_di(t) as i32;
            d.p.fill(Rect::new(x, r.y, 1, r.h), LINEA);
            d.p.fill(Rect::new((self.x_di(t + passo / 2)) as i32, r.b() - 4, 1, 4), FORTE);
            d.testo(Rect::new(x + 4, r.y + 2, 70, 16), 11, &ora(t, fot), INK3, false);
            t += passo;
        }
        let s = self.serie();
        for (_, m) in self.film.tutti::<Segno>().filter(|x| x.1.su == s) {
            let (x, c) = (self.x_di(m.a) as i32, colore(&m.colore));
            let l = if self.v.modo == 0 { 5 } else { d.p.width_raw(11, &m.nome, desk::text::Face::Ui, desk::text::Weight::Regular) + 9 };
            let q = Rect::new(x, r.y + 3, l, 15);
            d.p.rrect(q, 2, mix(rgb(0x181818), c, 110));
            d.p.fill(Rect::new(x, r.y + 3, 2, 15), c);
            if self.v.modo > 0 {
                d.testo(Rect::new(x + 5, q.y, l, 15), 11, &m.nome, INK, false);
            }
        }
        for (t, s) in [(self.v.entrata, true), (self.v.uscita, false)] {
            if let Some(t) = t {
                let x = self.x_di(t) as i32;
                d.p.fill(Rect::new(if s { x } else { x - 2 }, r.y + 12, 2, 14), INK);
                d.p.fill(Rect::new(if s { x } else { x - 6 }, r.b() - 2, 6, 2), INK);
            }
        }
        d.p.restore(vecchio);
    }

    /// Dove sta la testina; vuoto se non si vede.
    pub(crate) fn testina_a(&self) -> Rect {
        let (tela, x) = (self.tela(), self.x_di(self.v.t));
        if x < tela.x as f64 - 1.0 || x > tela.r() as f64 + 6.0 {
            return Rect::default();
        }
        Rect::new(x as i32 - 7, tela.y - RIGHELLO, 15, tela.h + RIGHELLO)
    }
    /// La testina: si disegna sopra tutto il resto, da sola, perché mentre il film va si muove solo lei.
    pub(crate) fn testina(&self, d: &mut Penna) {
        let tela = self.tela();
        let x = self.x_di(self.v.t) as i32;
        if self.testina_a().is_empty() {
            return;
        }
        d.p.fill(Rect::new(x, tela.y - 4, 1, tela.h + 4), ACCENTO);
        // Quadrata in alto, a punta sotto.
        let s = d.p.s as f32 / 256.0;
        let (cx, y) = (d.p.dx(x) as f32 + s / 2.0, d.p.dy(tela.y - 13) as f32);
        let (l, a) = (5.5 * s, 13.0 * s);
        let t = 2.0 * s;
        d.p.path_dev(&[Seg::M(cx - l + t, y), Seg::L(cx + l - t, y), Seg::Q(cx + l, y, cx + l, y + t), Seg::L(cx + l, y + a * 0.55), Seg::L(cx, y + a), Seg::L(cx - l, y + a * 0.55), Seg::L(cx - l, y + t), Seg::Q(cx - l, y, cx - l + t, y), Seg::Z], ACCENTO);
    }
}

/// Come si disegna un pezzo.
struct Come {
    film: bool,
    /// Quanto spazio lasciare sotto per il suono.
    onda: i32,
    scelto: bool,
    nome: String,
    scala: f64,
    tela: Rect,
}

fn testa(d: &mut Penna, r: Rect, id: Id, t: &Traccia) {
    d.p.fill(r, CARTA);
    d.p.fill(Rect::new(r.x, r.y, 3, r.h), colore(&t.colore));
    d.zona(r, Cosa::Cmd("traccia", id as i64));
    let sopra = d.p.tocco(r) > 0;
    // M e S si vedono solo passandoci sopra, o se sono accese.
    let mut x = r.r() - 6;
    let voci: &[(&str, &str, bool)] = if t.specie == "a" { &[("S", "sola", t.sola), ("M", "muta", t.muta)] } else { &[("V", "muta", t.muta)] };
    for (s, c, su) in voci {
        if sopra || *su {
            x -= 20;
            let q = Rect::new(x, r.cy() - 9, 18, 18);
            if *su {
                d.p.rrect(q, 4, if *c == "sola" { rgb(0xCBA35C) } else { rgb(0xC05A4A) });
            }
            d.centro(q, 11, s, if *su { rgb(0x141414) } else { INK2 }, true);
            d.zona(q, Cosa::Cmd(if *c == "sola" { "sola" } else { "muta" }, id as i64));
        }
    }
    d.testo(Rect::new(r.x + 15, r.y, x - r.x - 17, r.h), 12, &t.nome, if t.muta { INK3 } else { INK }, false);
}

/// Il fondo di un pezzo del colore `c`.
fn velo(c: Color, k: u32) -> Color {
    mix(rgb(0x181818), c, k)
}

#[allow(clippy::too_many_arguments)]
fn disegna_pezzo(d: &mut Penna, film: &Film, sala: &mut Sala, t: &Traccia, id: Id, p: &Pezzo, r: Rect, k: &Come) {
    let c = colore(if p.colore.is_empty() { &t.colore } else { &p.colore });
    let sopra = d.p.tocco(r) > 0;
    let immagini = t.specie == "v" && p.genera != "titolo";
    // Solo ciò che si vede: un pezzo ingrandito può essere lungo milioni di punti.
    let v = Rect::new(r.x.max(k.tela.x - 12), r.y, 0, r.h);
    let v = Rect::new(v.x, v.y, r.r().min(k.tela.r() + 12) - v.x, r.h);
    let stretto = r.w < 4;
    let fondo = velo(c, if sopra { 82 } else { 64 });
    if immagini {
        let alto = r.h - k.onda;
        d.p.rrect(Rect::new(v.x, v.y, v.w - 1, NOME + 4), 3, velo(c, 118));
        if alto > NOME {
            pellicola(d, film, sala, p, Rect::new(v.x, r.y + NOME, v.w - 1, alto - NOME), r, k.scala);
        }
    } else if t.specie == "v" || t.specie == "t" {
        titolo(d, p, v, r, c, fondo, k.scala);
    } else {
        d.p.rrect(v, 3, fondo);
        onda(d, film, sala, id, p, r, Rect::new(v.x, r.y + 11, v.w, r.h - 12), k.scala, c);
        sfuma(d, p, r, v, k.scala);
        d.p.rrect(Rect::new(r.x, r.y, 3, r.h), 1, c);
    }
    if !stretto {
        let x = v.x.max(k.tela.x) + if immagini { 6 } else { 9 };
        let mut q = Rect::new(x, r.y + if immagini { 0 } else { 2 }, r.r().min(k.tela.r()) - x - 4, if t.specie == "v" && !immagini { (r.h - 4).min(16) } else { NOME });
        if q.w > 14 {
            if p.genera == "titolo" || t.ferma {
                d.segno(Rect::new(q.x, q.y, 11, q.h), 11, if t.ferma { Sym::Music } else { Sym::Testo }, INK2);
                (q.x, q.w) = (q.x + 15, q.w - 15);
            }
            if p.velocita.0.len() > 1 {
                q.w -= 14;
            }
            let fine = d.testo(q, 11, &k.nome, if k.scelto { rgb(0xFFFFFF) } else { INK }, k.scelto);
            if p.velocita.0.len() > 1 {
                d.segno(Rect::new(fine + 4, q.y, 11, q.h), 10, Sym::Clock, INK2);
            }
        }
    }
    let _ = k.film;
    let intero = Rect::new(r.x, r.y, r.w - 1, r.h);
    if k.scelto {
        let q = Rect::new(v.x, v.y, v.w - 1, v.h);
        d.p.stroke(q, 3, 2, ACCENTO);
    }
    d.zona(Rect::new(v.x, r.y, v.w, r.h), Cosa::Pezzo(id));
    // I bordi: verso il mezzo solo questo pezzo, sul taglio tutti e due.
    if r.w > 14 {
        let m = if d.p.s > 256 { 5 } else { 6 };
        for (x, lato) in [(r.x, Lato::Testa), (r.r() - m, Lato::Coda)] {
            let q = Rect::new(x, r.y, m, r.h);
            if k.scelto || d.p.tocco(q) > 0 {
                d.p.rrect(Rect::new(if lato == Lato::Testa { x } else { x + m - 4 }, r.y, 4, r.h), 2, if k.scelto { ACCENTO } else { rgba(0xFFFFFF, 120) });
            }
            d.zona(q, Cosa::Bordo(id, lato, false));
        }
        d.zona(Rect::new(intero.x - 2, r.y, 4, r.h), Cosa::Bordo(id, Lato::Testa, true));
    }
}

/// I fotogrammi in fila dentro un pezzo.
fn pellicola(d: &mut Penna, film: &Film, sala: &mut Sala, p: &Pezzo, v: Rect, r: Rect, scala: f64) {
    d.p.fill(v, rgb(0x101010));
    let (id, da) = match film.get::<Ripresa>(p.fonte) {
        Some(r) if r.madre != 0 => (r.madre, r.da),
        Some(_) => (p.fonte, 0),
        None => {
            // Una sequenza, il nero, un colore: una tinta.
            let c = if p.genera == "colore" { crate::visore::colore_di(&p.dati) } else { rgb(if p.fonte != 0 { 0x33404B } else { 0x0C0C0C }) };
            return d.p.fill(v, c);
        }
    };
    let Some(x) = film.get::<Ripresa>(id) else { return };
    let (h, forma) = (v.h, if x.alta > 0 { x.larga as f64 / x.alta as f64 } else { 1.78 });
    let l = ((h as f64 * forma) as i32).max(8);
    let px = d.p.d(h) as u32;
    let vecchio = d.p.clip_to(v);
    let mut i = (v.x - r.x).max(0) / l;
    while r.x + i * l < v.r() {
        let q = Rect::new(r.x + i * l, v.y, l, h);
        let t = p.a + ((i * l + l / 2).min(r.w) as f64 / scala * SECONDO as f64) as Tempo;
        match sala.figura(id, p.quando(t.min(p.fine() - 1)) + da, px) {
            Some(b) => d.p.image(&b, q, 0),
            None => d.p.fill(Rect::new(q.r() - 1, q.y, 1, q.h), rgb(0x181818)),
        }
        i += 1;
    }
    d.p.restore(vecchio);
}

/// Un titolo ha la forma di come appare e sparisce.
fn titolo(d: &mut Penna, p: &Pezzo, v: Rect, r: Rect, c: Color, fondo: Color, scala: f64) {
    let l = |t: Tempo| (t as f64 / SECONDO as f64 * scala) as f32 * d.p.s as f32 / 256.0;
    let (a, b) = (l(p.entra), l(p.esce));
    let q = d.p.dev(r);
    let (x0, x1, y0, y1) = (q.x as f32, q.r() as f32 - 1.0, q.y as f32, q.b() as f32);
    let _ = v;
    d.p.path_dev(&[Seg::M(x0, y1), Seg::L((x0 + a).min(x1), y0), Seg::L((x1 - b).max(x0), y0), Seg::L(x1, y1), Seg::Z], fondo);
    d.p.rrect(Rect::new(r.x, r.y, 3, r.h), 1, c);
}

/// Il suono sotto le immagini del film, dal suo pezzo.
#[allow(clippy::too_many_arguments)]
fn onda_del_film(d: &mut Penna, film: &Film, sala: &mut Sala, id: Id, p: &Pezzo, r: Rect, scala: f64, tela: Rect) {
    let v = r.intersect(&Rect::new(tela.x - 12, r.y, tela.w + 24, r.h));
    if v.is_empty() {
        return;
    }
    let c = colore("lago");
    d.p.rrect(Rect::new(v.x, v.y, v.w - 1, v.h), 3, velo(c, 64));
    onda(d, film, sala, id, p, r, Rect::new(v.x, v.y + 2, v.w, v.h - 4), scala, mix(rgb(0xFFFFFF), c, 199));
    sfuma(d, p, r, v, scala);
}

/// L'onda di un pezzo nella parte `v` che si vede; `r` è il pezzo intero. Alta quanto suona davvero, col suo volume.
#[allow(clippy::too_many_arguments)]
fn onda(d: &mut Penna, film: &Film, sala: &mut Sala, id: Id, p: &Pezzo, r: Rect, v: Rect, scala: f64, c: Color) {
    let Some(x) = film.get::<Ripresa>(p.fonte) else { return };
    let (fonte, piu) = if x.madre != 0 { (x.madre, x.da) } else { (p.fonte, 0) };
    let q = d.p.dev(v).intersect(&d.p.clip_dev());
    if q.w < 2 || sala.filmato(fonte).is_none_or(|f| f.suono.is_none()) {
        return;
    }
    let s = d.p.s as f64 / 256.0;
    let x0 = d.p.dev(r).x as f64;
    let _ = id;
    let (cy, mezzo) = (d.p.dev(v).cy() as f32, d.p.dev(v).h as f32 / 2.0);
    let t_di = |x: i32| p.a + ((x as f64 - x0) / (scala * s) * SECONDO as f64) as Tempo;
    let (mut su, mut giu, mut blocco) = (Vec::with_capacity(q.w as usize + 3), Vec::with_capacity(q.w as usize), (u32::MAX, None));
    let fissa = p.valori.di(Par::Volume).is_none_or(|x| x.punti.is_empty());
    let mut forza = decibel(p.valori.a(Par::Volume, p.da));
    let mut prima = p.quando(t_di(q.x));
    for x in q.x..q.r() {
        let t = t_di(x + 1);
        let dopo = p.quando(t);
        let (a, b) = ((prima.min(dopo) + piu).max(0) / PUNTO, (prima.max(dopo) + piu).max(0) / PUNTO);
        prima = dopo;
        let mut m = 0;
        for k in a..=b.min(a + 400) {
            let (sec, i) = ((k / ONDA as Tempo) as u32, (k % ONDA as Tempo) as usize);
            if blocco.0 != sec {
                blocco = (sec, sala.onda(fonte, sec));
            }
            m = m.max(blocco.1.as_ref().and_then(|o| o.get(i).copied()).unwrap_or(0));
        }
        if !fissa {
            forza = decibel(p.valori.a(Par::Volume, p.dentro(t)));
        }
        let h = (libm::sqrtf(m as f32 / 255.0 * forza) * mezzo).clamp(0.5, mezzo);
        su.push(Seg::L(x as f32 + 0.5, cy - h));
        giu.push(Seg::L(x as f32 + 0.5, cy + h));
    }
    let Seg::L(a, b) = su[0] else { return };
    su[0] = Seg::M(a, b);
    su.extend(giu.into_iter().rev());
    su.push(Seg::Z);
    d.p.path_dev(&su, c);
}

/// Dove un suono entra e esce piano il pezzo si scurisce, con la forma vera.
fn sfuma(d: &mut Penna, p: &Pezzo, r: Rect, v: Rect, scala: f64) {
    let l = |t: Tempo| (t as f64 / SECONDO as f64 * scala) as f32;
    let q = d.p.dev(r);
    let s = d.p.s as f32 / 256.0;
    let scuro = fade(CARTA, 150);
    let vecchio = d.p.clip_to(v);
    for (lungo, come, da, verso) in [(l(p.entra), p.entra_come, q.x as f32, 1.0), (l(p.esce), p.esce_come, q.r() as f32, -1.0)] {
        if lungo * s < 2.0 {
            continue;
        }
        let y = |u: f32| q.y as f32 + q.h as f32 * (1.0 - (u + come * u * (1.0 - u)));
        let mut segs = alloc::vec![Seg::M(da, q.y as f32), Seg::L(da, y(0.0))];
        segs.extend((1..=12).map(|i| { let u = i as f32 / 12.0; Seg::L(da + verso * u * lungo * s, y(u)) }));
        segs.push(Seg::Z);
        d.p.path_dev(&segs, scuro);
    }
    d.p.restore(vecchio);
}

fn passaggio(d: &mut Penna, r: Rect, id: Id, scelto: bool) {
    let (fondo, segno) = if scelto { (rgba(0x33C8F5, 102), ACCENTO) } else { (rgba(0xFFFFFF, 41), rgba(0xFFFFFF, 158)) };
    d.p.fill(r, fondo);
    d.p.stroke(r, 0, 1, segno);
    let q = d.p.dev(r);
    let (a, b, c, e) = (q.x as f32 + 0.5, q.y as f32 + 0.5, q.r() as f32 - 0.5, q.b() as f32 - 0.5);
    let w = d.p.s as f32 / 256.0;
    d.p.line_dev(a, b, c, e, w, segno);
    d.p.line_dev(a, e, c, b, w, segno);
    d.zona(r, Cosa::Passa(id));
}

/// Una traccia chiusa: righe storte sopra i suoi pezzi.
fn righe_storte(d: &mut Penna, r: Rect) {
    let vecchio = d.p.clip_to(r);
    let c = d.p.clip_dev();
    let passo = d.p.d(7).max(4);
    let mut x = c.x - c.h - (c.x - c.h).rem_euclid(passo);
    while x < c.r() {
        d.p.line_dev(x as f32, c.b() as f32, (x + c.h) as f32, c.y as f32, 1.0, rgba(0xFFFFFF, 26));
        x += passo;
    }
    d.p.restore(vecchio);
}
