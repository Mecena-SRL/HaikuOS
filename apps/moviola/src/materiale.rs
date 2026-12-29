//! Il materiale: riprese, suoni, titoli e passaggi, e i file che arrivano da fuori.
use crate::{
    banco::*,
    linea::ora,
    pellicola::{File, Filmato},
    Moviola,
};
use alloc::{format, rc::Rc, string::String, vec, vec::Vec};
use desk::{
    geom::{mix, rgb, rgba, Rect},
    icons::Sym,
    text::{Face, Weight},
};
use haiku_moviola::{
    film::{Film, Id, Pezzo, Ripresa, PASSAGGI},
    tempo::{Cadenza, Tempo},
};

/// Come nascono i titoli: nome, e le righe dei loro dati.
pub const TITOLI: [(&str, &str); 4] =
    [("Titolo", "corpo=0.12"), ("Sottopancia", "corpo=0.055\ny=0.33\nsinistra=1"), ("Grande", "corpo=0.22"), ("Didascalia", "corpo=0.045\ny=0.4\nforte=0")];
pub const NOMI_PASSAGGI: [&str; 6] = ["Dissolvenza", "Dal nero", "Dal colore", "Tendina", "Scorre", "Cresce"];

/// Che cosa si è fatto di un file arrivato.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Arrivo {
    /// Una ripresa nuova, o una che c'era già.
    Ripresa(Id),
    /// Il file che una ripresa aspettava.
    Ritrovata(Id),
    /// Il progetto di un altro programma.
    Progetto,
    No,
}

fn base(nome: &str) -> &str {
    let n = nome.rsplit(['/', '\\']).next().unwrap_or(nome);
    n.rsplit_once('.').map_or(n, |x| x.0)
}
/// Il file `nome` è quello di questa ripresa? Avid ricorda i suoi, e tiene nel nome della clip quello d'origine, a volte coi punti in mezzo.
fn suo(r: &Ripresa, nome: &str) -> bool {
    let n = nome.rsplit(['/', '\\']).next().unwrap_or(nome).to_lowercase();
    [&r.file, &r.nome].into_iter().filter(|x| !x.is_empty()).any(|x| {
        let x = x.to_lowercase();
        base(&x) == base(&n) || x == base(&n) || base(&x) == n
    })
}
/// Dal nome, il progetto di un altro programma (o un film dei nostri).
pub fn e_progetto(nome: &str) -> bool {
    let est = nome.rsplit('.').next().unwrap_or("").to_lowercase();
    ["xml", "fcpxml", "otio", "edl", "ale", "aaf", "prproj", "avb", "drp", "drt", "moviola"].contains(&&est[..])
}
/// I progetti si leggono interi: se è più grande di così è un filmato.
const PROGETTO: u64 = 256 << 20;

impl Moviola {
    /// Un file dato da chi usa il programma. Se una ripresa lo aspettava è il suo; se no è una ripresa nuova.
    pub fn arriva_file(&mut self, nome: &str, f: Rc<dyn File>) -> Arrivo {
        self.rifai = TUTTE;
        if e_progetto(nome) && f.lungo() < PROGETTO {
            return self.apri_progetto(nome, &*f);
        }
        let Ok(x) = Filmato::apri(f).map(Rc::new) else {
            self.dice = format!("{nome}: non è un formato che so leggere");
            return Arrivo::No;
        };
        if x.immagini.is_none() && x.suono.is_none() {
            self.dice = format!("{nome}: le immagini sono in {}, che non so ancora leggere", x.ignoto.unwrap_or("un formato nuovo"));
            return Arrivo::No;
        }
        let (byte, impronta) = (x.byte(), x.impronta());
        if let Some(id) = self.aspettava(nome, &x) {
            return Arrivo::Ritrovata(id);
        }
        let gia = self.film.tutti::<Ripresa>().find(|(_, r)| r.impronta == impronta && r.byte == byte).map(|x| x.0);
        if let Some(id) = gia {
            self.fa_vedere(id, x.immagini.is_none());
            return Arrivo::Ripresa(id);
        }
        let (i, s) = (x.immagini.as_ref(), x.suono.as_ref());
        let r = Ripresa {
            nome: base(nome).into(),
            file: nome.into(),
            byte,
            impronta,
            lunga: x.lungo,
            fps: i.map_or(Cadenza::default(), |i| i.fps),
            larga: i.map_or(0, |i| i.larga),
            alta: i.map_or(0, |i| i.alta),
            canali: s.map_or(0, |s| s.canali as u32),
            hz: s.map_or(0, |s| s.hz),
            tc: x.tc,
            ..Default::default()
        };
        let id = self.film.metti(r);
        self.fa_vedere(id, i.is_none());
        self.sala.apri(id, x);
        self.segna("Aggiungi una ripresa");
        self.dice.clear();
        Arrivo::Ripresa(id)
    }
    fn fa_vedere(&mut self, id: Id, suono: bool) {
        (self.v.ripresa, self.v.scheda_m, self.mostra) = (Some(id), suono as u8, true);
    }
    /// Un file tenuto da parte dall'altra volta: torna alla ripresa che lo aspetta, se c'è ancora.
    pub fn ritrova_file(&mut self, nome: &str, f: Rc<dyn File>) -> bool {
        self.rifai = TUTTE;
        Filmato::apri(f).is_ok_and(|x| self.aspettava(nome, &Rc::new(x)).is_some())
    }
    fn aspettava(&mut self, nome: &str, x: &Rc<Filmato>) -> Option<Id> {
        let (byte, impronta) = (x.byte(), x.impronta());
        // Chi lo aspettava: lo stesso file, o uno con quel nome. Due macchine da presa danno nomi uguali: decidono timecode e durata.
        let aspetta = |r: &&(Id, Ripresa)| r.1.impronta == impronta && r.1.byte == byte || r.1.impronta == 0 && suo(&r.1, nome);
        let mie: Vec<(Id, Ripresa)> = self.senza_file().map(|(i, r)| (i, r.clone())).collect();
        if let Some((id, r)) = mie.iter().filter(aspetta).min_by_key(|(_, r)| (r.impronta == 0, r.tc != x.tc, (r.lunga - x.lungo).abs())) {
            self.sala.apri(*id, x.clone());
            self.fatta = None;
            if r.impronta == 0 {
                let r = self.film.cambia::<Ripresa>(*id).unwrap();
                (r.byte, r.impronta) = (byte, impronta);
                if r.lunga == 0 {
                    r.lunga = x.lungo;
                }
                if let Some(i) = &x.immagini {
                    (r.larga, r.alta) = (i.larga, i.alta);
                }
                if let Some(s) = &x.suono {
                    (r.canali, r.hz) = (s.canali as u32, s.hz);
                }
                self.segna("Ritrova la ripresa");
            }
            return Some(*id);
        }
        None
    }
    /// Quante riprese non hanno il loro file.
    pub fn mancano(&self) -> usize {
        self.senza_file().count()
    }
    /// Una di loro lo dice con questo nome?
    pub fn aspetta_file(&self, nome: &str) -> bool {
        self.senza_file().any(|(_, r)| suo(r, nome))
    }
    fn senza_file(&self) -> impl Iterator<Item = (Id, &Ripresa)> {
        self.film.tutti::<Ripresa>().filter(|(i, r)| r.madre == 0 && self.sala.filmato(*i).is_none())
    }
    /// In fondo si legge quali file servono ancora.
    pub fn chiede_i_file(&mut self) {
        self.dice = match self.mancano() {
            0 => String::new(),
            1 => "Manca il file di una ripresa: trascinalo qui".into(),
            n => format!("Mancano i file di {n} riprese: trascinali qui, o la cartella intera. Li riconosco dal nome"),
        };
    }
    fn apri_progetto(&mut self, nome: &str, f: &dyn File) -> Arrivo {
        let mut b = vec![0; f.lungo() as usize];
        let n = f.leggi(0, &mut b);
        b.truncate(n);
        let (film, resoconto) = if nome.ends_with(".moviola") {
            let Some((_, f)) = haiku_moviola::diario::Diario::apri(&mut b) else {
                self.dice = format!("{nome}: non si apre");
                return Arrivo::No;
            };
            (f, None)
        } else {
            match haiku_scambio::leggi(nome, &b, None) {
                Ok(x) => (x.film, Some(x.resoconto)),
                Err(e) => {
                    self.dice = match e {
                        haiku_scambio::Errore::Sconosciuto => format!("{nome}: non riconosco il programma da cui viene"),
                        haiku_scambio::Errore::Rotto(p) => format!("{nome}: {p}"),
                    };
                    return Arrivo::No;
                }
            }
        };
        // Le riprese già aperte che il progetto usa restano aperte, coi numeri nuovi.
        let aperte: Vec<(Ripresa, Rc<Filmato>)> = self.film.tutti::<Ripresa>().filter_map(|(i, r)| Some((r.clone(), self.sala.filmato(i)?.clone()))).collect();
        self.film.tutti::<Ripresa>().map(|x| x.0).collect::<Vec<_>>().into_iter().for_each(|i| self.sala.chiudi(i));
        self.film.diventa(film);
        for (i, r) in self.film.tutti::<Ripresa>() {
            if let Some((_, f)) = aperte.iter().find(|(v, _)| suo(r, &v.file)) {
                self.sala.apri(i, f.clone());
            }
        }
        self.segna(&format!("Apri {nome}"));
        self.v.t = 0;
        self.v.scelti.clear();
        self.v.segni.clear();
        self.tutto_in_vista();
        self.chiede_i_file();
        if self.dice.is_empty() {
            self.dice = format!("{nome}: aperto");
        }
        if let Some(r) = resoconto.filter(|r| !r.voci.is_empty()) {
            self.resoconto(&[(nome.into(), r)]);
        }
        Arrivo::Progetto
    }

    pub(crate) fn disegna_materiale(&mut self, d: &mut Penna, r: Rect) {
        d.p.fill(r, CARTA);
        self.sala.chiede(1);
        let semplice = self.v.modo == 0;
        let (m, nomi) = (if semplice { 12 } else { 10 }, ["Riprese", "Suoni", "Titoli", "Passaggi"]);
        let voci: Vec<_> = [Sym::Film, Sym::Music, Sym::Testo, Sym::Passaggio].into_iter().enumerate().map(|(i, s)| (Some(s), if semplice { nomi[i] } else { "" }, Cosa::Cmd("scheda-m", i as i64))).collect();
        let su = self.v.scheda_m as usize;
        let largo = if semplice { r.w - 2 * m - 38 } else { 160.min(r.w - 2 * m - 34) };
        d.segmenti(Rect::new(r.x + m - 2, r.y + 7, largo, 26), &voci, su, (FONDO, ALZATA));
        d.tasto(Rect::new(r.r() - m - 28, r.y + 6, 28, 28), Sym::Plus, Cosa::Cmd("importa", 0), false, true);

        let corpo = Rect::new(r.x, r.y + 44, r.w, r.h - 44);
        let vecchio = d.p.clip_to(corpo);
        if core::mem::take(&mut self.mostra) {
            let k = self.film.tutti::<Ripresa>().filter(|x| (x.1.larga == 0 && x.1.canali > 0) == (su == 1)).position(|x| Some(x.0) == self.v.ripresa).unwrap_or(0) as i32;
            let (n, _, h) = self.griglia(r.w - 2 * m);
            let (a, b) = if su == 1 { (32 * k, 32 * k + 42) } else { (24 + k / n * (h + 28), 34 + (k / n + 1) * (h + 28)) };
            self.v.mat_giu = self.v.mat_giu.min(a).max(b - corpo.h).max(0);
        }
        let y = corpo.y - self.v.mat_giu;
        let area = Rect::new(r.x + m, y, r.w - 2 * m, 0);
        self.mat_lungo = match su {
            0 => self.riprese(d, area),
            1 => self.suoni(d, area),
            2 => self.titoli(d, area),
            _ => self.passaggi(d, area),
        } - y;
        d.p.restore(vecchio);
    }
    /// Ciò che si porta verso il film, sotto la mano.
    pub(crate) fn disegna_portata(&mut self, d: &mut Penna, id: Id, (x, y): (i32, i32)) {
        let Some(r) = self.film.get::<Ripresa>(id) else { return };
        let q = Rect::new(x - 56, y - 32, 112, if r.larga > 0 { 63 } else { 26 });
        d.p.shadow(q, 5, 16, 6, rgba(0, 150));
        d.p.rrect(q, 5, if r.larga > 0 { rgb(0x101010) } else { mix(CARTA, colore("salvia"), 90) });
        let (fonte, da) = if r.madre != 0 { (r.madre, r.da) } else { (id, 0) };
        if let Some(b) = self.sala.figura(fonte, da, d.p.d(q.h) as u32).filter(|_| r.larga > 0) {
            d.p.image(&b, q, 5);
        }
        if r.larga == 0 {
            d.testo(q.inset_xy(10, 0), 11, &r.nome, INK, false);
        }
        d.p.stroke(q, 5, 1, ACCENTO);
    }
    /// I posti delle schede: quante per riga, e quanto è ognuna.
    fn griglia(&self, l: i32) -> (i32, i32, i32) {
        let (minima, spazio) = if self.v.modo == 0 { (170, 10) } else { (96, 8) };
        let n = ((l + spazio) / (minima + spazio)).max(1);
        let w = (l - spazio * (n - 1)) / n;
        (n, w, w * 9 / 16)
    }
    fn riprese(&mut self, d: &mut Penna, r: Rect) -> i32 {
        let v: Vec<(Id, Ripresa)> = self.film.tutti::<Ripresa>().filter(|x| x.1.larga > 0 || x.1.canali == 0).map(|(i, r)| (i, r.clone())).collect();
        if v.is_empty() {
            d.centro(Rect::new(r.x, r.y + 30, r.w, 20), 13, "Ancora nessuna ripresa", INK2, false);
            d.centro(Rect::new(r.x, r.y + 50, r.w, 18), 11, "Trascinale qui, o premi +", INK3, false);
            return r.y + 80;
        }
        let quante = if v.len() == 1 { "1 ripresa".into() } else { format!("{} riprese", v.len()) };
        d.testo(Rect::new(r.x + 2, r.y, 100, 20), 13, "Tutto", INK, true);
        d.destra(Rect::new(r.x, r.y, r.w - 2, 20), 11, &quante, INK3);
        let (n, w, h) = self.griglia(r.w);
        let semplice = self.v.modo == 0;
        let (spazio, raggio) = if semplice { (10, 6) } else { (8, 3) };
        let mano = d.p.mano;
        for (k, (id, x)) in v.iter().enumerate() {
            let k = k as i32;
            let q = Rect::new(r.x + k % n * (w + spazio), r.y + 24 + k / n * (h + 28), w, h);
            if q.y > d.p.logical(d.p.clip_dev().b()) || q.b() + 20 < d.p.logical(d.p.clip_dev().y) {
                continue;
            }
            d.p.rrect(q, raggio, rgb(0x101010));
            let (fonte, da) = if x.madre != 0 { (x.madre, x.da) } else { (*id, 0) };
            // Passandoci sopra si scorre.
            let sopra = d.p.tocco(q) > 0;
            let u = match mano {
                Some((m, _)) if sopra => (m.0 - d.p.dev(q).x) as f64 / d.p.dev(q).w.max(1) as f64,
                _ => 0.0,
            };
            let t = (x.lunga as f64 * u) as Tempo;
            let alta = x.alta.max(1) as i64;
            // Una ripresa della forma della scheda la riempie, un'altra ci sta dentro.
            let (largo, alto) = ((h as i64 * x.larga as i64 / alta) as i32, (w as i64 * alta / x.larga.max(1) as i64) as i32);
            let img = if (largo - w).abs() < 3 { q } else { q.centered(largo.min(w), alto.min(h)) };
            match self.sala.figura(fonte, da + t, d.p.d(img.h) as u32) {
                Some(b) => d.p.image(&b, img, raggio),
                None if self.sala.filmato(fonte).is_none() => {
                    d.segno(Rect::new(q.x, q.y - 6, q.w, q.h), 18, Sym::Film, SPENTO);
                    if semplice {
                        d.centro(Rect::new(q.x, q.cy() + 6, q.w, 16), 11, "manca il file", INK3, false);
                    }
                }
                None => {}
            }
            if sopra && x.lunga > 0 {
                d.p.fill(Rect::new(q.x + (q.w as f64 * u) as i32, q.y, 1, q.h), ACCENTO);
            }
            if x.lunga > 0 {
                let s = ora(x.lunga, None);
                let l = d.p.width_raw(11, &s, Face::Ui, Weight::Regular) + 10;
                let b = Rect::new(q.r() - l - 3, q.b() - 20, l, 16);
                d.p.rrect(b, 4, rgba(0, 153));
                d.centro(b, 11, &s, rgb(0xFFFFFF), false);
                // Quanto se ne usa nel film.
                for (_, p) in self.film.tutti::<Pezzo>().filter(|(_, p)| p.fonte == *id && self.film.get::<haiku_moviola::film::Traccia>(p.traccia).is_some_and(|t| t.specie == "v")) {
                    let (a, b) = (p.quando(p.a), p.quando(p.fine()));
                    let k = |t: Tempo| (q.w as f64 * (t as f64 / x.lunga as f64).clamp(0.0, 1.0)) as i32;
                    let (a, b) = (k(a.min(b)), k(a.max(b)));
                    d.p.fill(Rect::new(q.x + a, q.b() - 3, (b - a).max(2), 3), rgba(0xFFFFFF, 200));
                }
                if let Some((a, b)) = self.v.segni.get(id) {
                    let k = |t: Tempo| q.x + (q.w as f64 * t as f64 / x.lunga as f64) as i32;
                    let (a, b) = (k(a.unwrap_or(0)), k(b.unwrap_or(x.lunga)));
                    d.p.stroke(Rect::new(a, q.y, b - a, q.h), 2, 2, rgb(0xE8C15A));
                }
            }
            if self.v.ripresa == Some(*id) {
                d.p.stroke(q, raggio, 2, ACCENTO);
            }
            d.testo(Rect::new(q.x, q.b() + 3, q.w, 16), if semplice { 12 } else { 11 }, &x.nome, INK2, false);
            d.zona(q, Cosa::Ripresa(*id));
        }
        r.y + 24 + (v.len() as i32 + n - 1) / n * (h + 28) + 10
    }
    fn suoni(&mut self, d: &mut Penna, r: Rect) -> i32 {
        let v: Vec<(Id, Ripresa)> = self.film.tutti::<Ripresa>().filter(|x| x.1.larga == 0 && x.1.canali > 0).map(|(i, r)| (i, r.clone())).collect();
        if v.is_empty() {
            d.centro(Rect::new(r.x, r.y + 30, r.w, 20), 13, "Nessun suono", INK2, false);
            d.centro(Rect::new(r.x, r.y + 50, r.w, 18), 11, "Musica, voci e rumori vanno qui", INK3, false);
            return r.y + 80;
        }
        let mut y = r.y;
        for (id, x) in &v {
            let q = Rect::new(r.x - 4, y, r.w + 8, 30);
            if self.v.ripresa == Some(*id) || d.p.tocco(q) > 0 {
                d.p.rrect(q, 6, if self.v.ripresa == Some(*id) { ALZATA } else { VIVA });
            }
            d.segno(Rect::new(q.x + 6, q.y, 16, q.h), 14, Sym::Music, colore("salvia"));
            let l = d.destra(Rect::new(q.x, q.y, q.w - 8, q.h), 11, &ora(x.lunga, None), INK3);
            d.testo(Rect::new(q.x + 28, q.y, l - q.x - 34, q.h), 12, &x.nome, INK, false);
            d.zona(q, Cosa::Ripresa(*id));
            y += 32;
        }
        y + 10
    }
    fn titoli(&mut self, d: &mut Penna, r: Rect) -> i32 {
        let (n, w, h) = self.griglia(r.w);
        for (k, (nome, dati)) in TITOLI.iter().enumerate() {
            let q = Rect::new(r.x + k as i32 % n * (w + 10), r.y + k as i32 / n * (h + 28), w, h);
            let sopra = d.p.tocco(q) > 0;
            d.p.rrect(q, 6, if sopra { VIVA } else { FONDO });
            let num = |n: &str| crate::visore::dato(dati, n).and_then(|v| v.parse::<f32>().ok()).unwrap_or(0.0);
            let fs = ((h as f32 * num("corpo") * 1.3) as i32).max(7);
            let q2 = Rect::new(q.x + 8, q.cy() + (h as f32 * num("y") * 0.9) as i32 - fs, q.w - 16, 2 * fs);
            if num("sinistra") > 0.0 {
                d.testo(q2, fs, nome, INK, true);
            } else {
                d.centro(q2, fs, nome, INK, !dati.contains("forte=0"));
            }
            d.testo(Rect::new(q.x, q.b() + 3, q.w, 16), 11, nome, INK2, false);
            d.zona(q, Cosa::Cmd("titolo", k as i64));
        }
        r.y + (TITOLI.len() as i32 + n - 1) / n * (h + 28) + 10
    }
    fn passaggi(&mut self, d: &mut Penna, r: Rect) -> i32 {
        let (n, w, h) = self.griglia(r.w);
        let su = self.v.passa.and_then(|p| self.film.get::<haiku_moviola::film::Passaggio>(p)).map(|p| p.tipo.clone());
        for (k, nome) in NOMI_PASSAGGI.iter().enumerate() {
            let q = Rect::new(r.x + k as i32 % n * (w + 10), r.y + k as i32 / n * (h + 28), w, h);
            d.p.rrect(q, 6, FONDO);
            let vecchio = d.p.clip_to(q);
            let (a, b) = (rgb(0x4C6E8C), rgb(0xB98A4C));
            // Passandoci sopra si vede farlo; fermo, è a metà.
            let (sopra, mano) = (d.p.tocco(q) > 0, d.p.mano);
            let u = match mano {
                Some((m, _)) if sopra => ((m.0 - d.p.dev(q).x) as f32 / d.p.dev(q).w.max(1) as f32).clamp(0.0, 1.0),
                _ => 0.5,
            };
            let l = (w as f32 * u) as i32;
            let velo = |c: u32, k: f32| desk::geom::fade(c, (k * 255.0) as u32);
            d.p.fill(q, a);
            match k {
                0 => d.p.fill(q, velo(b, u)),
                1 | 2 => {
                    d.p.fill(q, if u < 0.5 { a } else { b });
                    d.p.fill(q, velo(if k == 1 { rgb(0) } else { rgb(0xFFFFFF) }, 1.0 - (2.0 * u - 1.0).abs()));
                }
                3 => d.p.fill(Rect::new(q.x, q.y, l, q.h), b),
                4 => {
                    d.p.fill(Rect::new(q.r() - l, q.y, l, q.h), b);
                }
                _ => d.p.fill(q.centered(l, (h as f32 * u) as i32), b),
            }
            d.p.restore(vecchio);
            if su.as_deref() == Some(PASSAGGI[k]) {
                d.p.stroke(q, 6, 2, ACCENTO);
            }
            d.testo(Rect::new(q.x, q.b() + 3, q.w, 16), 11, nome, INK2, false);
            d.zona(q, Cosa::Cmd("passaggio", k as i64));
        }
        r.y + (NOMI_PASSAGGI.len() as i32 + n - 1) / n * (h + 28) + 10
    }
}

/// Un film ha già qualcosa dentro.
pub fn vuoto(f: &Film) -> bool {
    f.tutti::<Ripresa>().next().is_none() && f.tutti::<Pezzo>().next().is_none()
}
