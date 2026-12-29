//! La sala: i filmati aperti, chi li proietta e chi li legge, le figurine e le onde. Chi disegna chiede e prende ciò che c'è;
//! il lavoro si fa un poco alla volta in `lavora`, prima quello che si sta guardando.
use crate::pellicola::{Filmato, Lettore, Passo, Proiettore, Schede};
use alloc::{collections::BTreeMap, rc::Rc, vec::Vec};
use desk::paint::Bitmap;
use haiku_moviola::{
    film::{Film, Id, Ripresa},
    tempo::{Tempo, SECONDO},
};
use prisma::Image;

/// Proiettori accesi insieme: ognuno si tiene in memoria i suoi fotogrammi.
const PROIETTORI: usize = 6;
/// Figurine in memoria.
const FIGURE: usize = 400;
/// Punti di un'onda in un secondo.
pub const ONDA: usize = 100;

struct Acceso {
    ripresa: Id,
    p: Proiettore,
    usato: u32,
    /// Serve già a un'immagine di questo giro.
    preso: bool,
}

#[derive(Default)]
pub struct Sala {
    /// Chi può decodificare al posto nostro.
    pub schede: Option<Schede>,
    /// Cresce quando arrivano fotogrammi.
    pub usciti: u32,
    aperti: BTreeMap<Id, Rc<Filmato>>,
    accesi: Vec<Acceso>,
    /// I fotogrammi che servono, dal più urgente: quale proiettore e quale numero.
    mete: Vec<(usize, usize)>,
    /// Le ultime immagini già della misura giusta: ripresa, fotogramma, misura.
    pronte: Vec<(Id, usize, (u32, u32), Rc<Image>)>,
    /// Chi legge il suono: pezzo, ripresa, quando è servito.
    lettori: Vec<(Id, Id, Lettore, u32)>,
    giro: u32,

    figure: BTreeMap<(Id, usize, u32), (Option<Bitmap>, u32)>,
    /// Quelle che servono alla linea del tempo e al materiale.
    figure_chieste: [Vec<(Id, usize, u32)>; 2],
    chiede: usize,
    figurinaio: Option<(Id, Proiettore)>,
    onde: BTreeMap<(Id, u32), Rc<Vec<u8>>>,
    onde_chieste: Vec<(Id, u32)>,
    ondaio: Option<(Id, Lettore)>,
}

impl Sala {
    pub fn apri(&mut self, ripresa: Id, f: Rc<Filmato>) {
        self.chiudi(ripresa);
        f.schede.replace(self.schede.clone());
        self.aperti.insert(ripresa, f);
    }
    pub fn chiudi(&mut self, ripresa: Id) {
        self.aperti.remove(&ripresa);
        self.mete.clear();
        self.accesi.retain(|a| a.ripresa != ripresa);
        self.pronte.retain(|p| p.0 != ripresa);
        self.lettori.retain(|l| l.1 != ripresa);
        self.figure.retain(|k, _| k.0 != ripresa);
        self.onde.retain(|k, _| k.0 != ripresa);
        self.figurinaio.take_if(|f| f.0 == ripresa);
        self.ondaio.take_if(|f| f.0 == ripresa);
    }
    pub fn filmato(&self, ripresa: Id) -> Option<&Rc<Filmato>> {
        self.aperti.get(&ripresa)
    }

    /// Comincia un'immagine nuova: i proiettori sono tutti liberi.
    pub fn comincia(&mut self) {
        self.giro += 1;
        self.mete.clear();
        self.accesi.iter_mut().for_each(|a| a.preso = false);
    }
    /// Il proiettore più vicino al fotogramma `n`, o uno nuovo.
    fn accendi(&mut self, ripresa: Id, n: usize) -> Option<usize> {
        let liberi = self.accesi.iter().enumerate().filter(|(_, a)| a.ripresa == ripresa && !a.preso);
        let i = match liberi.min_by_key(|(_, a)| a.p.manca(n)).map(|x| x.0) {
            Some(i) => i,
            None => {
                let p = Proiettore::nuovo(self.aperti.get(&ripresa)?.clone())?;
                let nuovo = Acceso { ripresa, p, usato: 0, preso: false };
                if self.accesi.len() < PROIETTORI {
                    self.accesi.push(nuovo);
                    self.accesi.len() - 1
                } else {
                    let i = (0..self.accesi.len()).filter(|&i| !self.accesi[i].preso).min_by_key(|&i| self.accesi[i].usato)?;
                    self.accesi[i] = nuovo;
                    i
                }
            }
        };
        (self.accesi[i].preso, self.accesi[i].usato) = (true, self.giro);
        Some(i)
    }
    /// L'immagine di una ripresa all'istante `t`, della misura `m`. Falso: è la più vicina che si ha, quella giusta arriva.
    pub fn foto(&mut self, ripresa: Id, t: Tempo, m: (u32, u32)) -> (Option<Rc<Image>>, bool) {
        let Some(f) = self.aperti.get(&ripresa).cloned() else { return (None, true) };
        let Some(i) = &f.immagini else { return (None, true) };
        let n = i.numero(t);
        let Some(a) = self.accendi(ripresa, n) else { return (None, true) };
        let p = &mut self.accesi[a].p;
        p.guarda(n);
        p.grandi(m);
        let giusta = p.manca(n) == 0;
        if !giusta {
            self.mete.push((a, n));
        }
        let Some(k) = p.vicino(n) else { return (None, giusta) };
        if let Some(p) = self.pronte.iter().find(|p| p.0 == ripresa && p.1 == k && p.2 == m) {
            return (Some(p.3.clone()), giusta);
        }
        let img = Rc::new(p.immagine(k, m));
        if self.pronte.len() > 5 {
            self.pronte.remove(0);
        }
        self.pronte.push((ripresa, k, m, img.clone()));
        (Some(img), giusta)
    }
    /// Fra poco servirà il fotogramma di `t`, grande `m`: si comincia a prepararlo quando non c'è altro di più urgente. `subito`: è uno
    /// dei prossimi, non il primo di un pezzo che verrà.
    pub fn prepara(&mut self, ripresa: Id, t: Tempo, m: (u32, u32), subito: bool) {
        let Some(n) = self.aperti.get(&ripresa).and_then(|f| f.immagini.as_ref()).map(|i| i.numero(t)) else { return };
        // Se chi lavora adesso ci sta per arrivare da sé, non ne serve un altro.
        let vicino = self.accesi.iter().position(|a| a.ripresa == ripresa && a.preso && (a.p.manca(n) < 40 || subito && a.p.stesso_gruppo(n)));
        let altro = vicino.is_none();
        if let Some(a) = vicino.or_else(|| self.accendi(ripresa, n)) {
            let p = &mut self.accesi[a].p;
            p.grandi(m);
            if altro {
                p.guarda(n);
            }
            if p.manca(n) > 0 && !self.mete.contains(&(a, n)) {
                self.mete.push((a, n));
            }
        }
    }

    /// Il suono di una ripresa per un pezzo.
    pub fn lettore(&mut self, pezzo: Id, ripresa: Id) -> Option<&mut Lettore> {
        self.giro += 1;
        let i = match self.lettori.iter().position(|l| l.0 == pezzo && l.1 == ripresa) {
            Some(i) => i,
            None => {
                let l = Lettore::nuovo(self.aperti.get(&ripresa)?.clone())?;
                if self.lettori.len() > 24 {
                    let i = (0..self.lettori.len()).min_by_key(|&i| self.lettori[i].3)?;
                    self.lettori.swap_remove(i);
                }
                self.lettori.push((pezzo, ripresa, l, 0));
                self.lettori.len() - 1
            }
        };
        self.lettori[i].3 = self.giro;
        Some(&mut self.lettori[i].2)
    }

    /// Il suono di un pezzo, per chi mescola: `quali` dice che campioni servono, da quanti ne ha al secondo.
    pub fn suono_di(&mut self, film: &Film, ripresa: Id, pezzo: Id, quali: &mut dyn FnMut(u32, usize) -> (i64, usize), v: &mut Vec<f32>) -> Option<(u32, usize)> {
        let r = film.get::<Ripresa>(ripresa)?;
        let (id, piu) = if r.madre != 0 { (r.madre, r.da) } else { (ripresa, 0) };
        let (hz, canali) = self.filmato(id)?.suono.as_ref().map(|s| (s.hz, s.canali))?;
        let (da, n) = quali(hz, canali);
        self.lettore(pezzo, id)?.leggi(da + piu / (SECONDO / hz as Tempo), n, v);
        Some((hz, canali))
    }

    /// La linea del tempo (0) o il materiale (1) stanno per dire che cosa gli serve: ciò che avevano chiesto prima non conta più.
    pub fn chiede(&mut self, chi: usize) {
        self.chiede = chi;
        self.figure_chieste[chi].clear();
        if chi == 0 {
            self.onde_chieste.clear();
        }
    }
    /// Una figurina alta `h` della ripresa attorno a `t`: il fotogramma che sta da sé più vicino. Finché non c'è, la più vicina pronta.
    pub fn figura(&mut self, ripresa: Id, t: Tempo, h: u32) -> Option<Bitmap> {
        let i = self.aperti.get(&ripresa)?.immagini.as_ref()?;
        let k = i.chiave(i.numero(t));
        self.giro += 1;
        if let Some(f) = self.figure.get_mut(&(ripresa, k, h)) {
            f.1 = self.giro;
            return f.0.clone();
        }
        let v = &mut self.figure_chieste[self.chiede];
        if !v.contains(&(ripresa, k, h)) {
            v.push((ripresa, k, h));
        }
        let vicine = self.figure.range((ripresa, 0, 0)..(ripresa + 1, 0, 0)).filter(|(x, f)| x.2 == h && f.0.is_some());
        vicine.min_by_key(|(x, _)| x.1.abs_diff(k)).and_then(|(_, f)| f.0.clone())
    }
    /// Quanto è forte il suono di una ripresa nel secondo `s`: un punto ogni centesimo, da 0 a 255.
    pub fn onda(&mut self, ripresa: Id, s: u32) -> Option<Rc<Vec<u8>>> {
        if let Some(o) = self.onde.get(&(ripresa, s)) {
            return Some(o.clone());
        }
        self.onde_chieste.push((ripresa, s));
        None
    }

    /// Porta i proiettori sui fotogrammi chiesti. Falso se il tempo è finito prima.
    pub fn raggiungi(&mut self, ora: &dyn Fn() -> bool) -> bool {
        let (mut i, mut pieni) = (0, 0);
        while let Some(&(a, n)) = self.mete.get(i) {
            let p = if pieni >> a & 1 == 1 { Passo::Pieno } else { self.accesi[a].p.verso(n) };
            match p {
                Passo::Aspetta | Passo::Pieno => {
                    pieni |= ((p == Passo::Pieno) as u32) << a;
                    i += 1;
                    continue;
                }
                Passo::Fatto => drop(self.mete.remove(i)),
                Passo::Ancora if ora() => return false,
                Passo::Ancora => {}
            }
            self.usciti += 1;
        }
        self.mete.is_empty()
    }
    /// Figurine e onde, finché non è `ora`. Vero se ne è arrivata una.
    pub fn lavora(&mut self, ora: &dyn Fn() -> bool) -> bool {
        let (mut nuove, mut ferma) = (false, false);
        while !ora() {
            // Le figurine dall'ultima chiesta, le onde dalla prima.
            let c = self.figure_chieste.iter().rposition(|v| !v.is_empty()).filter(|_| !ferma);
            if let Some((c, &(r, k, h))) = c.and_then(|c| Some((c, self.figure_chieste[c].last()?))) {
                ferma = !self.figurina(r, k, h);
                if !ferma {
                    self.figure_chieste[c].pop();
                    nuove = true;
                }
            } else if !self.onde_chieste.is_empty() {
                let (r, s) = self.onde_chieste.remove(0);
                self.ondina(r, s);
                nuove = true;
            } else {
                break;
            }
        }
        nuove
    }
    /// C'è altro da fare?
    pub fn aspetta(&self) -> bool {
        !self.mete.is_empty() || self.figure_chieste.iter().any(|v| !v.is_empty()) || !self.onde_chieste.is_empty()
    }

    /// Falso se la scheda video ci sta ancora lavorando.
    fn figurina(&mut self, r: Id, k: usize, h: u32) -> bool {
        let Some(f) = self.aperti.get(&r).cloned() else { return true };
        let Some(i) = &f.immagini else { return true };
        if self.figurinaio.as_ref().is_none_or(|x| x.0 != r) {
            self.figurinaio = Proiettore::nuovo(f.clone()).map(|mut p| {
                p.avanti = 0;
                (r, p)
            });
        }
        let mut b = None;
        if let Some((_, p)) = &mut self.figurinaio {
            let m = ((h * i.larga / i.alta).max(1), h);
            p.guarda(k);
            p.grandi(m);
            for _ in 0..64 {
                match p.verso(k) {
                    Passo::Fatto => break,
                    Passo::Aspetta | Passo::Pieno => return false,
                    Passo::Ancora => {}
                }
            }
            b = p.vicino(k).map(|k| p.immagine(k, m));
        }
        self.giro += 1;
        self.figure.insert((r, k, h), (b.map(|b| Bitmap { w: b.w as i32, h: b.h as i32, px: b.px.into() }), self.giro));
        if self.figure.len() > FIGURE {
            let mut v: Vec<_> = self.figure.iter().map(|(k, f)| (f.1, *k)).collect();
            v.sort();
            v.iter().take(FIGURE / 4).for_each(|x| drop(self.figure.remove(&x.1)));
        }
        true
    }
    fn ondina(&mut self, r: Id, s: u32) {
        if self.ondaio.as_ref().is_none_or(|x| x.0 != r) {
            self.ondaio = self.aperti.get(&r).and_then(|f| Lettore::nuovo(f.clone())).map(|l| (r, l));
        }
        let mut o = Vec::new();
        if let (Some((_, l)), Some(f)) = (&mut self.ondaio, self.aperti.get(&r).and_then(|f| f.suono.as_ref())) {
            let mut v = Vec::new();
            let n = f.hz as usize;
            l.leggi(s as i64 * n as i64, n, &mut v);
            let uno = |i: usize| {
                let (a, b) = (i * n / ONDA * f.canali, (i + 1) * n / ONDA * f.canali);
                (v[a..b].iter().fold(0.0f32, |m, x| m.max(x.abs())).min(1.0) * 255.0) as u8
            };
            o.extend((0..ONDA).map(uno));
        }
        self.onde.insert((r, s), Rc::new(o));
    }
}

/// Quanto dura un punto di un'onda.
pub const PUNTO: Tempo = SECONDO / ONDA as Tempo;
