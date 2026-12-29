//! La mano: che cosa succede premendo, trascinando e lasciando. Ogni passo di un gesto riparte dal film com'era
//! (`film.disfa`) e lo rifà col valore nuovo; quando si lascia, il gesto si scrive.
use crate::{aspetto::Che, banco::*, linea::Riga, visore::Spia, Moviola};
use alloc::{vec, vec::Vec};
use desk::geom::Rect;
use haiku_moviola::{
    film::{Id, Passaggio, Pezzo, Ripresa, Traccia},
    taglio::{Lato, Modo},
    tempo::Tempo,
};

/// I tasti tenuti giù mentre la mano lavora.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Modi {
    pub maiusc: bool,
    /// Ctrl, o Cmd sul Mac.
    pub ctrl: bool,
    pub alt: bool,
}

/// Che cosa tiene la mano.
pub(crate) enum Presa {
    No,
    /// Premuto: ancora non si sa se è un clic o un gesto.
    Attesa(Cosa),
    Testina,
    /// Pezzi che si spostano, quello che si tiene, e i loro bordi.
    Muove { ids: Vec<Id>, tengo: Id, bordi: Vec<Tempo> },
    Tira { bordi: Vec<(Id, Lato)>, b: (Id, Lato, bool), a: Tempo },
    Scivola(Vec<Id>),
    Passa(Id),
    Ripresa(Id),
    /// Chi era già scelto.
    Riquadro(Vec<Id>),
    Valore(Che),
    /// La corsa, coi suoi pixel.
    Corsa(Che, Rect),
    Zoom,
    Giunto(Giunto, Nodo),
}

impl Moviola {
    fn punto(&self, (x, y): (i32, i32)) -> (i32, i32) {
        (x * 256 / self.s, y * 256 / self.s)
    }
    fn mano_x(&self) -> f64 {
        self.dove.map_or(0.0, |d| d.0 as f64 * 256.0 / self.s as f64)
    }
    pub(crate) fn in_mano(&self) -> bool {
        !matches!(self.presa, Presa::No | Presa::Attesa(_))
    }
    /// Quello che si porta dal Materiale, finché non arriva sulla linea del tempo.
    pub(crate) fn portata(&self) -> Option<(Id, (i32, i32))> {
        let (Presa::Ripresa(id), Some(d)) = (&self.presa, self.dove) else { return None };
        let p = self.punto(d);
        (!self.posto(Quale::Tempo).is_some_and(|r| r.contains(p.0, p.1))).then_some((*id, p))
    }
    fn trova(&self, d: (i32, i32)) -> Option<(Quale, Rect, Cosa)> {
        let p = self.punto(d);
        let giunto = || self.giunti.iter().position(|g| g.r.contains(p.0, p.1)).map(|i| (Quale::Stato, Rect::default(), Cosa::Giunto(i)));
        self.zone.iter().rev().find(|z| z.1.contains(d.0, d.1)).copied().or_else(giunto)
    }
    /// Che forma ha il puntatore: `freccia`, `mano`, `lati`, `alto`, `taglia`, `testo`.
    pub fn puntatore(&self) -> &'static str {
        let di = |c: Cosa| match c {
            Cosa::Bordo(..) | Cosa::Passa(_) => "lati",
            Cosa::Giunto(i) => if self.giunti.get(i).is_some_and(|g| g.affiancate) { "lati" } else { "alto" },
            Cosa::Numero(Che::Testo | Che::Nome | Che::Film) => "testo",
            Cosa::Numero(_) => "lati",
            Cosa::Pezzo(_) if self.v.attrezzo == 1 => "taglia",
            Cosa::Pezzo(_) if self.v.attrezzo == 2 => "lati",
            _ => "freccia",
        };
        match &self.presa {
            Presa::Muove { .. } | Presa::Ripresa(_) => "mano",
            Presa::Tira { .. } | Presa::Valore(_) | Presa::Scivola(_) | Presa::Passa(_) => "lati",
            Presa::Giunto(g, _) => if g.affiancate { "lati" } else { "alto" },
            _ => self.sotto.map_or("freccia", |z| di(z.2)),
        }
    }

    pub fn mosso(&mut self, x: i32, y: i32, m: Modi) {
        (self.dove, self.modi) = (Some((x, y)), m);
        if self.menu.is_some() {
            self.rifai |= 1 << Quale::Sopra as u32;
            return;
        }
        match &self.presa {
            Presa::No => {
                let ora = self.trova((x, y));
                if ora != self.sotto {
                    [ora, self.sotto].into_iter().flatten().for_each(|z| self.rifai |= 1 << z.0 as u32);
                    self.sotto = ora;
                } else if matches!(ora, Some((_, _, Cosa::Ripresa(_) | Cosa::Cmd("passaggio", _)))) {
                    self.rifai |= 1 << Quale::Materiale as u32;
                }
            }
            Presa::Attesa(c) => {
                let (c, a, b) = (*c, self.punto(self.premuto.unwrap_or((x, y))), self.punto((x, y)));
                if (a.0 - b.0).abs().max((a.1 - b.1).abs()) >= 4 {
                    self.comincia(c);
                    self.trascina();
                }
            }
            _ => self.trascina(),
        }
    }
    pub fn fuori(&mut self) {
        if !self.in_mano() {
            self.dove = None;
            if let Some(z) = self.sotto.take() {
                self.rifai |= 1 << z.0 as u32;
            }
        }
    }
    /// Premuto. `clic` = quante volte di fila; `destro` = il tasto che apre i menu.
    pub fn giu(&mut self, x: i32, y: i32, clic: u32, destro: bool, m: Modi) {
        self.mosso(x, y, m);
        let z = self.trova((x, y));
        if self.menu.is_some() {
            match z {
                // Un punto del foglio dove non c'è niente da toccare.
                Some((_, _, Cosa::Niente)) if self.menu.as_ref().is_some_and(|m| m.foglio > 0) => return,
                Some((_, _, c)) => {
                    self.menu = None;
                    self.clic(c);
                }
                None => self.menu = None,
            }
            self.rifai = TUTTE;
            return;
        }
        if self.campo.is_some() {
            if z.is_some_and(|z| z.2 == Cosa::Campo) {
                return;
            }
            self.chiudi_campo(true);
        }
        let Some((q, r, c)) = z else { return };
        self.premuto = Some((x, y));
        self.rifai |= 1 << q as u32;
        let s = self.s;
        let punti = |r: Rect| Rect::new(r.x * 256 / s, r.y * 256 / s, r.w * 256 / s, r.h * 256 / s);
        if destro {
            return self.menu_di(c);
        }
        match c {
            Cosa::Cmd("menu", n) => {
                self.premuto = None;
                self.apri_menu(n, punti(r));
            }
            Cosa::Righello | Cosa::Zoom | Cosa::Corsa(_) => {
                self.presa = match c {
                    Cosa::Righello => {
                        self.spia = None;
                        Presa::Testina
                    }
                    Cosa::Corsa(che) => Presa::Corsa(che, r),
                    _ => Presa::Zoom,
                };
                self.trascina();
            }
            Cosa::Giunto(i) => self.presa = Presa::Giunto(self.giunti[i].clone(), self.banchi[self.v.modo].clone()),
            Cosa::Pezzo(id) if self.v.attrezzo == 1 => {
                self.fermate = self.calamite(&[]);
                let t = self.t_di(self.mano_x());
                let t = self.formato().fps.posa(t + self.attrai(0, &[t]));
                let v = if m.alt { vec![id] } else { self.film.insieme(&[id]) };
                self.guida = None;
                self.gesto("Taglia", |x| drop(x.film.taglia(&v, t)));
            }
            Cosa::Pezzo(id) if clic == 2 && self.film.get::<Pezzo>(id).is_some_and(|p| p.genera == "titolo") => {
                self.v.scelti = vec![id];
                self.fai("scrivi", 0);
            }
            // Due clic su una ripresa la mettono in coda.
            Cosa::Ripresa(id) if clic == 2 => {
                self.v.ripresa = Some(id);
                self.spia = None;
                self.fai("arr3", 0);
            }
            _ => self.presa = Presa::Attesa(c),
        }
    }
    pub fn su(&mut self) {
        let presa = core::mem::replace(&mut self.presa, Presa::No);
        (self.guida, self.lazo, self.sbircia) = (None, None, None);
        self.fermate.clear();
        let premuto = self.premuto.take();
        self.rifai = TUTTE;
        match presa {
            Presa::Attesa(c) => {
                if self.dove.and_then(|d| self.trova(d)).is_some_and(|z| z.2 == c) {
                    self.clic(c);
                }
            }
            Presa::Muove { .. } => self.segna("Sposta"),
            Presa::Tira { b, .. } => {
                self.v.taglio = Some(b);
                self.segna("Accorcia o allunga");
            }
            Presa::Scivola(_) => self.segna("Scivola"),
            Presa::Passa(_) => self.segna("Passaggio"),
            Presa::Ripresa(_) => {
                let v = self.v.scelti.clone();
                self.segna("Porta nel film");
                self.spia = if v.is_empty() { self.spia.take() } else { None };
            }
            Presa::Valore(c) | Presa::Corsa(c, _) => self.segna(self.nome_del(c)),
            Presa::No | Presa::Testina | Presa::Riquadro(_) | Presa::Zoom | Presa::Giunto(..) => {}
        }
        let _ = premuto;
        self.sotto = self.dove.and_then(|d| self.trova(d));
    }
    /// Riprese venute da fuori e lasciate cadere in (x, y): se lì c'è la linea del tempo entrano nel film, una dopo l'altra.
    pub fn cadono(&mut self, riprese: &[Id], x: i32, y: i32) {
        let p = self.punto((x, y));
        if !self.posto(Quale::Tempo).is_some_and(|r| r.contains(p.0, p.1)) {
            return;
        }
        let mut t = self.t_di(x as f64 * 256.0 / self.s as f64).max(0);
        self.fermate = self.calamite(&[]);
        for id in riprese {
            self.posa_ripresa(*id, t, p.1);
            t = self.v.scelti.first().and_then(|i| self.film.get::<Pezzo>(*i)).map_or(t, |p| p.fine());
        }
        self.fermate.clear();
        self.segna("Porta nel film");
    }
    /// Lascia perdere ciò che si sta facendo: tutto torna com'era. Vero se c'era qualcosa.
    pub(crate) fn molla(&mut self) -> bool {
        if matches!(self.presa, Presa::No) {
            return false;
        }
        if let Presa::Giunto(_, n) = core::mem::replace(&mut self.presa, Presa::No) {
            self.banchi[self.v.modo] = n;
            self.ricalcola();
        }
        self.film.disfa();
        (self.guida, self.lazo, self.sbircia, self.premuto) = (None, None, None, None);
        self.dopo_un_gesto();
        true
    }
    pub fn rotella(&mut self, dx: f32, dy: f32, m: Modi) {
        let Some(p) = self.dove.map(|d| self.punto(d)) else { return };
        let Some((q, r)) = self.posti.iter().find(|x| x.1.contains(p.0, p.1)).copied() else { return };
        if self.menu.is_some() {
            return;
        }
        let scende = |giu: i32, lungo: i32, alto: i32| (giu + dy as i32).clamp(0, (lungo - alto).max(0));
        match q {
            Quale::Tempo => {
                let righe = self.righe().last().map_or(0, |r| r.y + r.h + 8);
                let alto = self.tela().h;
                if m.ctrl || m.alt {
                    self.ingrandisci(libm::pow(2.0, -dy as f64 / 240.0), Some(self.mano_x()));
                } else if dx.abs() > dy.abs() || m.maiusc || righe <= alto {
                    let d = if dx.abs() > dy.abs() { dx } else { dy };
                    self.v.da = (self.v.da + self.punti(d as f64)).clamp(0, self.film.lunga(self.serie()));
                } else {
                    self.v.giu = scende(self.v.giu, righe, alto);
                }
            }
            Quale::Materiale => self.v.mat_giu = scende(self.v.mat_giu, self.mat_lungo, r.h - 44),
            Quale::Aspetto => self.v.asp_giu = scende(self.v.asp_giu, self.asp_lungo, r.h - if self.v.pagina == 1 { 44 } else { 79 }),
            _ => return,
        }
        self.rifai |= 1 << q as u32;
    }

    fn clic(&mut self, c: Cosa) {
        match c {
            Cosa::Cmd(c, n) => self.fai(c, n),
            Cosa::Pezzo(id) => {
                self.spia = None;
                (self.v.passa, self.v.taglio) = (None, None);
                if self.modi.maiusc || self.modi.ctrl {
                    match self.v.scelti.iter().position(|i| *i == id) {
                        Some(i) => drop(self.v.scelti.remove(i)),
                        None => self.v.scelti.push(id),
                    }
                    return;
                }
                self.v.scelti = vec![id];
                self.vai(self.t_di(self.mano_x()));
            }
            Cosa::Riga(_) => {
                self.spia = None;
                self.v.scelti.clear();
                (self.v.passa, self.v.taglio) = (None, None);
                self.vai(self.t_di(self.mano_x()));
            }
            Cosa::Bordo(id, lato, due) => {
                self.spia = None;
                self.v.scelti.clear();
                (self.v.taglio, self.v.passa) = (Some((id, lato, due)), None);
                self.vai(self.dove_sta((id, lato, due)));
            }
            Cosa::Passa(id) => {
                self.v.scelti.clear();
                (self.v.passa, self.v.scheda_m, self.v.mat_giu) = (Some(id), 3, 0);
            }
            Cosa::Ripresa(id) => {
                self.v.ripresa = Some(id);
                self.ferma();
                // Dove si tocca la figurina, lì comincia.
                let u = self.sotto.map_or(0.0, |z| (self.dove.map_or(0, |d| d.0) - z.1.x) as f64 / z.1.w.max(1) as f64);
                let lunga = self.film.get::<Ripresa>(id).map_or(0, |r| r.lunga);
                self.spia = Spia::nuova(&self.film, id, 0);
                self.vai((lunga as f64 * u) as Tempo);
            }
            Cosa::Numero(che) => self.apri_campo(che),
            _ => {}
        }
        self.rifai = TUTTE;
    }

    /// La mano si è mossa abbastanza: è un gesto.
    fn comincia(&mut self, c: Cosa) {
        self.presa = Presa::No;
        self.film.disfa();
        let alt = self.modi.alt;
        self.presa = match c {
            Cosa::Pezzo(id) => {
                if !self.v.scelti.contains(&id) {
                    self.v.scelti = vec![id];
                }
                let ids = if alt { self.v.scelti.clone() } else { self.film.insieme(&self.v.scelti) };
                if self.v.attrezzo == 2 {
                    Presa::Scivola(ids)
                } else {
                    let v: Vec<(Tempo, Tempo)> = ids.iter().filter_map(|i| self.film.get::<Pezzo>(*i)).map(|p| (p.a, p.fine())).collect();
                    let mut bordi: Vec<Tempo> = self.film.get::<Pezzo>(id).map(|p| vec![p.a, p.fine()]).unwrap_or_default();
                    bordi.extend(v.iter().map(|x| x.0).min());
                    bordi.extend(v.iter().map(|x| x.1).max());
                    self.fermate = self.calamite(&ids);
                    Presa::Muove { ids, tengo: id, bordi }
                }
            }
            Cosa::Bordo(id, lato, due) => {
                self.v.scelti = vec![id];
                let bordi = self.film.bordi(id, lato, !alt, due);
                self.fermate = self.calamite(&bordi.iter().map(|b| b.0).collect::<Vec<_>>());
                Presa::Tira { bordi, b: (id, lato, due), a: self.dove_sta((id, lato, due)) }
            }
            Cosa::Passa(id) => {
                self.v.passa = Some(id);
                Presa::Passa(id)
            }
            Cosa::Riga(_) => Presa::Riquadro(if self.modi.maiusc || self.modi.ctrl { self.v.scelti.clone() } else { vec![] }),
            Cosa::Ripresa(id) => {
                self.v.ripresa = Some(id);
                self.v.scelti.clear();
                self.fermate = self.calamite(&[]);
                Presa::Ripresa(id)
            }
            Cosa::Numero(che) if !matches!(che, Che::Testo | Che::Nome | Che::Film | Che::Qui) => Presa::Valore(che),
            _ => Presa::No,
        };
    }

    /// Un passo del gesto, con la mano dov'è adesso.
    pub(crate) fn trascina(&mut self) {
        let (Some(a), Some(b)) = (self.premuto, self.dove) else { return };
        let presa = core::mem::replace(&mut self.presa, Presa::Attesa(Cosa::Niente));
        let k = 256.0 / self.s as f64;
        let (dx, x) = ((b.0 - a.0) as f64 * k, b.0 as f64 * k);
        let (pa, pb) = (self.punto(a), self.punto(b));
        let (di, fps, modo) = (self.punti(dx), self.formato().fps, self.modo_taglio());
        match &presa {
            Presa::No | Presa::Attesa(_) => {}
            Presa::Testina => {
                let t = self.t_di(x).max(0);
                if self.modi.maiusc {
                    self.fermate = self.calamite(&[]);
                    self.fermate.retain(|x| *x != self.v.t);
                    let d = self.attrai(0, &[t]);
                    self.vai(t + d);
                    self.guida = None;
                } else {
                    self.vai(t);
                }
            }
            Presa::Muove { ids, tengo, bordi } => {
                self.film.disfa();
                let Some((da, lungo)) = self.film.get::<Pezzo>(*tengo).map(|p| (p.a, p.lungo)) else {
                    self.molla();
                    return;
                };
                let primo = ids.iter().filter_map(|i| self.film.get::<Pezzo>(*i)).map(|p| p.a).min().unwrap_or(0);
                let di = self.attrai(di, bordi).max(-primo);
                // Un suono da solo si mette anche fra un fotogramma e l'altro, con Alt.
                let di = if self.modi.alt && self.suona_da_se(*tengo) { di } else { fps.posa(da + di) - da };
                let righe = self.di_righe(*tengo, pb.1, da + di, da + di + lungo, ids);
                self.film.sposta(ids, di, righe, modo);
            }
            Presa::Tira { bordi, b, a } => {
                self.film.disfa();
                let di = self.attrai(di, &[*a]);
                let solo_suono = bordi.iter().all(|x| self.suona_da_se(x.0));
                self.film.tira(bordi, if solo_suono { di } else { fps.posa(*a + di) - *a }, modo);
                let t = self.dove_sta(*b);
                self.sbircia = Some(if b.1 == Lato::Coda { t - fps.fot() } else { t }.max(0));
            }
            Presa::Scivola(ids) => {
                self.film.disfa();
                self.film.scivola(ids, -fps.posa(di));
            }
            Presa::Passa(id) => {
                self.film.disfa();
                // Si allarga e si stringe dai due lati, da dove lo si prende.
                if let Some(p) = self.film.get::<Passaggio>(*id).cloned() {
                    let taglio = self.film.get::<Pezzo>(p.entra).map(|x| x.a).or(self.film.get::<Pezzo>(p.esce).map(|x| x.fine())).unwrap_or(0);
                    let d = if (pa.0 as f64) < self.x_di(taglio) { -di } else { di };
                    let lungo = |i: Id| self.film.get::<Pezzo>(i).map_or(Tempo::MAX, |p| p.lungo);
                    let max = lungo(p.esce).min(lungo(p.entra));
                    let q = |t: Tempo| if t > 0 { fps.posa((t + d).clamp(fps.fot(), max)) } else { 0 };
                    let (avanti, dopo) = (q(p.avanti), q(p.dopo));
                    let p = self.film.cambia::<Passaggio>(*id).unwrap();
                    (p.avanti, p.dopo) = (avanti, dopo);
                }
            }
            Presa::Ripresa(id) => {
                self.film.disfa();
                self.v.scelti.clear();
                self.guida = None;
                let r = self.posto(Quale::Tempo).unwrap_or_default();
                if r.contains(pb.0, pb.1) {
                    self.posa_ripresa(*id, self.t_di(x).max(0), pb.1);
                }
                self.rifai |= 1 << Quale::Sopra as u32;
            }
            Presa::Riquadro(prima) => {
                self.lazo = Some((pa, pb));
                let (t0, t1) = (self.t_di(pa.0.min(pb.0) as f64), self.t_di(pa.0.max(pb.0) as f64));
                let y = self.tela().y - self.v.giu;
                let (y0, y1) = (pa.1.min(pb.1) - y, pa.1.max(pb.1) - y);
                let righe: Vec<Id> = self.righe().iter().filter(|r| r.y < y1 && r.y + r.h > y0).map(|r| r.traccia).collect();
                let presi = self.film.tutti::<Pezzo>().filter(|(i, p)| p.alternativa == 0 && righe.contains(&p.traccia) && p.a < t1 && p.fine() > t0 && !prima.contains(i)).map(|x| x.0);
                self.v.scelti = prima.iter().copied().chain(presi).collect();
            }
            Presa::Valore(che) => {
                self.film.disfa();
                self.numero_di(*che, dx * if self.modi.maiusc { 0.1 } else { 1.0 });
            }
            Presa::Corsa(che, r) => {
                self.film.disfa();
                let m = 7 * self.s / 256;
                self.corsa_a(*che, (b.0 - r.x - m) as f64 / (r.w - 2 * m).max(1) as f64);
            }
            Presa::Zoom => self.metti_zoom(x),
            Presa::Giunto(g, n) => {
                let m = self.v.modo;
                self.banchi[m] = n.clone();
                g.sposta(&mut self.banchi[m], if g.affiancate { pb.0 - pa.0 } else { pb.1 - pa.1 });
                self.ricalcola();
            }
        }
        self.presa = presa;
        self.rifai |= match self.presa {
            Presa::Testina => 1 << Quale::Visore as u32,
            Presa::Zoom | Presa::Riquadro(_) => 1 << Quale::Tempo as u32 | 1 << Quale::Aspetto as u32,
            Presa::Giunto(..) | Presa::Ripresa(_) | Presa::Attesa(_) => TUTTE,
            // Dove si vede il film che cambia: il resto si rifà quando si lascia.
            _ => [Quale::Tempo, Quale::Visore, Quale::Aspetto, Quale::Verbi, Quale::Stato].iter().fold(0, |b, q| b | 1 << *q as u32),
        };
    }

    /// Di quante tracce sale ciò che si tiene, con la mano a `y`. Sopra e sotto tutte se ne fa una nuova.
    fn di_righe(&mut self, tengo: Id, y: i32, da: Tempo, a: Tempo, ids: &[Id]) -> i32 {
        let Some((mia, titolo)) = self.film.get::<Pezzo>(tengo).map(|p| (p.traccia, p.genera == "titolo")) else { return 0 };
        let Some(specie) = self.film.get::<Traccia>(mia).map(|t| t.specie.clone()) else { return 0 };
        let (s, y) = (self.serie(), y - self.tela().y + self.v.giu);
        let sue: Vec<Riga> = self.righe().into_iter().filter(|r| self.film.get::<Traccia>(r.traccia).is_some_and(|t| t.specie == specie)).collect();
        let arriva = match sue.iter().find(|r| y >= r.y - 2 && y < r.y + r.h + 2) {
            Some(r) => r.traccia,
            None if specie == "v" && sue.first().is_some_and(|r| y < r.y) => self.film.libera(s, if titolo { "Titoli" } else { "Sopra" }, da, a, ids),
            None if specie == "a" && sue.last().is_none_or(|r| y > r.y + r.h + 6) && !self.sta_dentro(mia) => self.film.libera(s, "Suono", da, a, ids),
            None => return 0,
        };
        let file: Vec<Id> = self.film.tracce(s).iter().filter(|t| t.1.specie == specie).map(|t| t.0).collect();
        let posto = |t: Id| file.iter().position(|x| *x == t).unwrap_or(0) as i32;
        posto(mia) - posto(arriva)
    }
    /// Il suono di questa traccia si vede dentro la riga del film.
    fn sta_dentro(&self, traccia: Id) -> bool {
        !self.righe().iter().any(|r| r.traccia == traccia)
    }
    /// Una ripresa sulla linea, mentre la si porta: sul film si infila nel taglio più vicino (o copre, in «Libero»), sopra e
    /// sotto va su una traccia sua.
    fn posa_ripresa(&mut self, id: Id, t: Tempo, y: i32) {
        self.adatta_serie(id);
        let (s, spinge) = (self.serie(), self.v.spinge);
        let prima = self.film.prima(s);
        let y = y - self.tela().y + self.v.giu;
        let film = self.righe().into_iter().find(|r| r.traccia == prima);
        let (alto, basso) = film.map_or((0, 0), |r| (r.y, r.y + r.h));
        let lunga = self.film.get::<Ripresa>(id).map_or(0, |r| r.lunga);
        let segni = self.v.segni.get(&id).copied().unwrap_or_default();
        let mut v = self.pezzi_di(id, (segni != (None, None)).then(|| (segni.0.unwrap_or(0), segni.1.unwrap_or(lunga))));
        let lungo = v.iter().map(|p| p.lungo).max().unwrap_or(0);
        let vuoto = self.film.fila(prima).is_empty();
        let fps = self.formato().fps;
        let immagini = v.iter().any(|p| p.traccia == prima);
        let dove = |m: &mut Self| {
            let d = m.attrai(0, &[t, t + lungo]);
            fps.posa((t + d).max(0))
        };
        let (t, modo) = if immagini && (y >= alto && y < basso || vuoto) {
            if spinge {
                let tagli = self.film.fila(prima).iter().flat_map(|(_, p)| [p.a, p.fine()]).min_by_key(|x| (x - t).abs()).unwrap_or(0);
                (tagli, Modo { spinge: true, ..self.modo_taglio() })
            } else {
                (dove(self), Modo { spinge: false, unito: false })
            }
        } else {
            let t = dove(self);
            if immagini && y >= basso {
                // Sotto il film: solo il suono.
                v.retain(|p| p.traccia != prima);
                v.iter_mut().for_each(|p| p.lega = 0);
            }
            let riga = self.righe().into_iter().find(|r| y >= r.y && y < r.y + r.h).map(|r| r.traccia).filter(|r| *r != prima);
            for p in &mut v {
                let immagine = p.traccia == prima;
                let specie = if immagine { "v" } else { "a" };
                let libera = |f: &haiku_moviola::Film, r: Id| f.get::<Traccia>(r).is_some_and(|x| x.specie == specie && !x.chiusa) && f.fila(r).iter().all(|(_, q)| q.a >= t + lungo || q.fine() <= t);
                p.traccia = match riga.filter(|r| libera(&self.film, *r)) {
                    Some(r) => r,
                    None if !immagine && libera(&self.film, p.traccia) && self.film.get::<Traccia>(p.traccia).is_some_and(|x| x.ferma) => p.traccia,
                    None => self.film.libera(s, if immagine { "Sopra" } else { "Suono" }, t, t + lungo, &[]),
                };
            }
            (t, Modo { spinge: false, unito: false })
        };
        let nati = self.film.inserisci(s, v, t, modo);
        self.v.scelti = nati.first().copied().into_iter().collect();
    }

    /// Portando qualcosa oltre il bordo la linea scorre da sé.
    pub(crate) fn scorri_da_se(&mut self, ms: f32) {
        if !matches!(self.presa, Presa::Muove { .. } | Presa::Tira { .. } | Presa::Testina | Presa::Ripresa(_) | Presa::Riquadro(_)) || self.portata().is_some() {
            return;
        }
        let (tela, x) = (self.tela(), self.mano_x() as i32);
        let k = if x > tela.r() - 12 { x - tela.r() + 12 } else if x < tela.x + 2 && self.v.da > 0 { x - tela.x - 2 } else { return };
        let d = (k.clamp(-60, 60) as f64) * ms as f64 / 50.0;
        let prima = self.v.da;
        self.v.da = (prima + self.punti(d)).max(0);
        // La mano è ferma sullo schermo, ma ciò che si tiene viene da più lontano.
        let punti = (self.v.da - prima) as f64 / haiku_moviola::SECONDO as f64 * self.v.scala;
        if let Some(p) = &mut self.premuto {
            p.0 -= (punti * self.s as f64 / 256.0) as i32;
        }
        self.trascina();
        self.rifai |= 1 << Quale::Tempo as u32;
    }
}
