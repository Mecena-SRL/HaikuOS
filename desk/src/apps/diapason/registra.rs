//! Registrare: ciò che si suona dal vivo resta nel brano. Il pezzo nasce sotto la testina, corallo; a ogni giro del
//! ciclo, o suonando di nuovo nello stesso punto, diventa una prova in più (`suite::diapason::prove`), e nella cartella
//! della traccia si sceglie quale si sente, blocco per blocco. Ciò che si suona si tiene a mente anche senza registrare.
use super::*;
use crate::banco::Banco;
use crate::geom::mix;
use suite::diapason::{prove, Colpo};

/// Quanto è alta la riga di una prova nella cartella aperta.
pub(super) const FILA: i32 = 44;
/// Da fermi, dopo una pausa così lunga comincia un'altra frase (in fotogrammi: quattro secondi).
const PAUSA: i64 = 4 * 48000;

/// Ciò che si sta suonando, o si è suonato per ultimo.
#[derive(Default)]
pub(super) struct Presa {
    /// Si sta registrando, su questa traccia.
    pub su: bool,
    pub t: usize,
    /// Da dove si è partiti nel brano, e a che fotogramma di ciò che si è sentito.
    da: u32,
    zero: i64,
    colpi: Vec<(i64, [u8; 3])>,
    fine: i64,
    /// Suonato a brano fermo.
    libera: bool,
    /// Il brano com'è per chi suona mentre si registra: la traccia tace dove sta nascendo la prova nuova.
    pub sotto: Option<Song>,
}

impl Presa {
    /// I colpi in tick, contati da `da`.
    fn tick(&self, s: &Song) -> Vec<Colpo> {
        self.colpi.iter().map(|&(f, m)| (self.da as i64 + suona::tick(s, f - self.zero), m)).collect()
    }
    fn fino(&self, s: &Song) -> i64 {
        self.da as i64 + suona::tick(s, self.fine - self.zero)
    }
}

impl Diapason {
    /// La traccia che risponde alle mani: mentre si registra è quella che si registra, anche scegliendone un'altra.
    pub(super) fn viva(&self) -> usize {
        if self.presa.su { self.presa.t } else { self.traccia }
    }
    /// La traccia scelta si può registrare: uno strumento che si suona.
    pub(super) fn si_registra(&self) -> bool {
        self.traccia < self.song.tracks.len() && !suona::canta(&self.song, self.traccia)
    }
    /// C'è qualcosa di suonato senza registrare, da tenere.
    pub(super) fn da_tenere(&self) -> bool {
        !self.presa.su && self.presa.t < self.song.tracks.len() && self.presa.colpi.iter().any(|c| c.1[0] >> 4 == 9 && c.1[2] > 0)
    }

    /// Il tasto rosso: da fermi conta una battuta e parte, mentre il brano suona comincia lì; un'altra volta smette di
    /// registrare e il brano va avanti.
    pub(super) fn registra(&mut self, cx: &mut Ctx) {
        if self.presa.su {
            return self.smetti();
        }
        if !self.si_registra() {
            return;
        }
        if !self.dita.su {
            self.dal_vivo(true);
            if !self.dita.su {
                return;
            }
        }
        self.ricorda();
        let colpi = core::mem::take(&mut self.presa.colpi);
        self.presa = Presa { su: true, t: self.traccia, da: self.testina, ..Presa::default() };
        if self.motore.suona() {
            // Comincia dal movimento in corso, coi tasti già scesi.
            let mov = self.song.beat();
            self.presa.da = self.testina / mov * mov;
            self.presa.zero = self.motore.sentito() - suona::fotogrammi(&self.song, (self.testina - self.presa.da) as i64);
            self.presa.colpi = colpi;
        } else {
            cx.media.playing = false;
            // Se il brano gira, si comincia da dove gira.
            let da = self.song.giro_da(0).map_or(self.testina, |g| g.0);
            (self.da, self.presa.da, self.testina) = (da, da, da);
            if self.song.count_in { self.motore.conta(&self.song, self.da) } else { self.motore.parti(self.da) }
        }
        self.motore.vecchio = true;
    }

    /// Smette di registrare: ciò che si è suonato entra nel brano.
    pub(super) fn smetti(&mut self) {
        if !core::mem::take(&mut self.presa.su) {
            return;
        }
        let s = self.presa.sotto.take().unwrap_or_else(|| self.song.clone());
        let v = s.suonato(self.presa.da, self.presa.fino(&s), &self.presa.tick(&s));
        self.entra(v);
        self.presa.colpi.clear();
        self.motore.vecchio = true;
        if self.fatte.last() == Some(&self.song) {
            self.fatte.pop();
        }
        if self.song.tracks.get(self.presa.t).is_some_and(|k| !k.prove.is_empty()) {
            self.aperta = Some(self.presa.t);
            self.mostra_traccia();
        }
    }
    fn entra(&mut self, v: Vec<Region>) {
        let t = self.presa.t;
        if v.is_empty() || t >= self.song.tracks.len() {
            return;
        }
        self.scelti = v.into_iter().map(|r| self.song.prova(t, r)).last().into_iter().collect();
        self.toccato();
    }

    /// Mette nel brano ciò che si è suonato senza registrare: dov'era se il brano suonava, se no alla testina.
    pub(super) fn tieni(&mut self) {
        if !self.da_tenere() {
            return;
        }
        if self.presa.libera {
            self.presa.da = self.testina;
        }
        let ferma = Song { cycle_on: false, ..Song::default() };
        let s = if self.presa.libera { Song { bpm: self.song.bpm, sig: self.song.sig, ..ferma } } else { self.song.clone() };
        let v = s.suonato(self.presa.da, self.presa.fino(&s), &self.presa.tick(&s));
        self.ricorda();
        self.entra(v);
        self.presa.colpi.clear();
    }

    /// Il brano per chi suona mentre si registra.
    fn silenzio(&self) -> Song {
        let (mut s, p) = (self.song.clone(), &self.presa);
        let (a, b) = s.giro_da(p.da).unwrap_or((p.da, u32::MAX));
        if let Some(k) = s.tracks.get_mut(p.t) {
            k.regions.retain_mut(|r| {
                if r.at < a {
                    r.len = r.len.min(a - r.at);
                }
                r.at < a || r.at >= b
            });
        }
        // Se non c'è altro a tenere il tempo, lo tiene il metronomo.
        let solo = !s.tracks.iter().enumerate().any(|(t, k)| t != p.t && !k.mute && k.regions.iter().any(|r| r.at < b && a < r.end()));
        s.click |= solo;
        s
    }

    /// Prima di ogni passo del brano: ciò che non si può cambiare mentre si registra ferma la presa, il resto si sente.
    pub(super) fn prima_del_passo(&mut self) {
        if !self.presa.su {
            return;
        }
        if let Some(s) = &self.presa.sotto {
            let q = |s: &Song| (s.bpm, s.sig, s.cycle, s.cycle_on, s.tracks.len());
            if q(s) != q(&self.song) {
                return self.smetti();
            }
        }
        if self.motore.vecchio || self.presa.sotto.is_none() {
            self.presa.sotto = Some(self.silenzio());
        }
    }

    /// Dopo ogni passo: raccoglie i colpi, e finito un giro ne fa una prova.
    pub(super) fn passo_presa(&mut self) {
        let nuovi = self.motore.colpi();
        let Some(t) = self.dita.aperta.filter(|_| self.dita.su) else { return };
        let suona = self.motore.suona();
        if suona {
            self.presa.fine = self.motore.sentito();
        }
        if !self.presa.su && !nuovi.is_empty() {
            let p = &mut self.presa;
            let ultimo = p.colpi.last().map_or(i64::MIN / 2, |c| c.0);
            if p.t != t || p.libera == suona || !suona && nuovi[0].0 - ultimo > PAUSA {
                *p = Presa { t, da: self.da, fine: p.fine, libera: !suona, zero: if suona { 0 } else { nuovi[0].0 }, ..Presa::default() };
            }
        }
        self.presa.colpi.extend(nuovi);
        if !suona {
            // La frase finisce poco dopo l'ultimo tasto.
            self.presa.fine = self.presa.colpi.last().map_or(0, |c| c.0 + suona::FREQ as i64 / 4);
        }
        let Some((s, (a, b))) = self.presa.sotto.as_ref().filter(|_| self.presa.su).and_then(|s| Some((s, s.giro_da(self.presa.da)?))) else { return };
        if self.presa.fino(s) < b as i64 {
            return;
        }
        let v = s.suonato(self.presa.da, b as i64, &self.presa.tick(s));
        let (dura, prima) = (suona::fotogrammi(s, (b - self.presa.da) as i64), suona::fotogrammi(s, prove::PRIMA));
        // Chi ha anticipato la prima nota del giro nuovo la ritrova lì.
        let p = &mut self.presa;
        (p.da, p.zero) = (a, p.zero + dura);
        let da = p.zero - prima;
        p.colpi.retain(|c| c.0 >= da);
        self.entra(v);
    }

    /// Il pezzo che sta nascendo, dalla partenza alla testina.
    pub(super) fn nasce(&self) -> Option<Region> {
        let s = self.presa.sotto.as_ref().filter(|_| self.presa.su && self.motore.contando(&self.song).is_none())?;
        let fino = self.presa.fino(s);
        let mut r = Region::new(self.presa.da, (fino - self.presa.da as i64).max(1) as u32, "", Body::Midi(Vec::new()));
        // Fino a qui e non alla battuta: `suonato` arrotonda, la mano no.
        if let (Some(q), Body::Midi(n)) = (s.suonato(self.presa.da, fino, &self.presa.tick(s)).first(), &mut r.body) {
            n.extend_from_slice(q.notes());
        }
        Some(r)
    }

    // ------------------------------------------------------------ la cartella

    /// Le righe della cartella aperta della traccia `t`, dall'alto: 0 è la prova che nasce adesso.
    pub(super) fn file(&self, t: usize) -> Vec<u8> {
        let Some(k) = self.song.tracks.get(t).filter(|_| self.aperta == Some(t)) else { return Vec::new() };
        let adesso = (self.presa.su && self.presa.t == t).then_some(0);
        adesso.into_iter().chain((0..k.prove.len()).rev().filter(|&i| !k.prove[i].is_empty()).map(|i| i as u8 + 1)).collect()
    }
    /// Quante prove ci sono nella cartella.
    pub(super) fn quante(&self, t: usize) -> usize {
        self.song.tracks[t].prove.iter().filter(|v| !v.is_empty()).count()
    }
    pub(super) fn alta(&self, t: usize) -> i32 {
        vista::ALTA + self.file(t).len() as i32 * FILA
    }
    /// Quanto è in basso la traccia `t`, dalla cima della prima.
    pub(super) fn giu_di(&self, t: usize) -> i32 {
        t as i32 * vista::ALTA + self.aperta.filter(|&a| a < t).map_or(0, |a| self.file(a).len() as i32 * FILA)
    }
    /// La traccia all'altezza `y` della finestra.
    pub(super) fn traccia_a(&self, y: i32) -> i32 {
        let y = y - self.corsie.y + self.y0;
        let n = self.song.tracks.len();
        (0..n).find(|&t| y < self.giu_di(t) + self.alta(t)).unwrap_or(n) as i32
    }

    /// Si sente la prova `n` nel blocco `j` della traccia `t`.
    pub(super) fn blocco(&mut self, t: usize, n: u8, j: usize) {
        let Some(&(a, b)) = self.song.blocchi(t).get(j) else { return };
        if self.song.si_sente(t, a, b) != n {
            let mut p = None;
            self.cambia(|s| p = s.scegli(t, n, a, b));
            self.scelti = p.into_iter().collect();
        }
    }
    /// Le prove che si possono sentire al posto del pezzo `p`: il numero, e se è quella che si sente.
    pub(super) fn scelte_prova(&self, p: Pezzo) -> Vec<(u8, bool)> {
        let Some(r) = self.song.pezzo(p).filter(|r| r.prova > 0) else { return Vec::new() };
        let prove = self.song.tracks[p.0].prove.iter().enumerate();
        prove.filter(|(_, v)| v.iter().any(|q| q.at < r.end() && r.at < q.end())).map(|(i, _)| (i as u8 + 1, i as u8 + 1 == r.prova)).collect()
    }
    /// Al posto del pezzo `p` si sente la prova `n`.
    pub(super) fn cambia_prova(&mut self, p: Pezzo, n: u8) {
        let Some((a, b)) = self.song.pezzo(p).map(|r| (r.at, r.end())) else { return };
        let mut q = None;
        self.cambia(|s| q = s.scegli(p.0, n, a, b));
        self.scelti = q.into_iter().collect();
    }
    /// La prova dopo o quella prima, per il pezzo scelto.
    pub(super) fn altra_prova(&mut self, su: bool) -> bool {
        let Some(&p) = self.scelti.first() else { return false };
        let v = self.scelte_prova(p);
        let Some(i) = v.iter().position(|x| x.1) else { return false };
        if let Some(x) = if su { v.get(i + 1) } else { i.checked_sub(1).map(|i| &v[i]) } {
            self.cambia_prova(p, x.0);
        }
        true
    }
    pub(super) fn menu_prove(&self, p: Pezzo) -> Vec<MenuItem> {
        let v = self.scelte_prova(p);
        // Le ultime, se sono più di quante ne tiene il menu.
        let da = v.len().saturating_sub(PROVE_MENU);
        v[da..].iter().rev().map(|&(n, su)| MenuItem::vera(format!("{} {n}", crate::lang::tr("Prova")), PROVA + n as u16).on(su)).collect()
    }

    /// Le righe delle prove sotto la traccia `t`: `q` è la prima, dalla testa alla fine della corsia.
    pub(super) fn cartella(&self, p: &mut Painter, b: &Banco, t: usize, teste: i32, q: Rect, zone: &mut Vec<(Rect, Zona)>) {
        let (c, col) = (self.corsie, vista::aspetto(&self.song.tracks[t]).1);
        let blocchi = self.song.blocchi(t);
        for (i, n) in self.file(t).into_iter().enumerate() {
            let r = Rect::new(q.x, q.y + i as i32 * FILA, q.w, FILA - 1);
            if r.b() < c.y || r.y > c.b() {
                continue;
            }
            p.fill(Rect::new(r.x, r.b(), r.w, 1), b.giunto);
            let testa = Rect::new(r.x, r.y, teste, r.h);
            p.fill(testa, mix(b.incavo, b.carta, 150));
            let nome = Rect::new(testa.x + 37, testa.y, teste - 90, testa.h);
            let corsia = p.clip_to(c);
            if n == 0 {
                if let Some(g) = self.nasce() {
                    let z = Rect::new(self.x_di(g.at), r.y + 2, (self.x_di(g.end()) - self.x_di(g.at)).max(2), r.h - 4);
                    self.nato(p, b, z, &g);
                }
            } else {
                for (j, &(a, z)) in blocchi.iter().enumerate() {
                    let Some(g) = self.song.tracks[t].prove[n as usize - 1].iter().find(|g| g.at < z && a < g.end()) else { continue };
                    let f = self.song.fetta(g, a, z);
                    let z = Rect::new(self.x_di(f.at), r.y + 2, self.x_di(f.end()) - self.x_di(f.at) - 1, r.h - 4);
                    if z.r() < c.x || z.x > c.r() {
                        continue;
                    }
                    let acceso = self.song.si_sente(t, f.at, f.end()) == n;
                    let (fondo, segno) = if acceso { b.pezzo(col) } else { (if p.tocco(z) > 0 { b.linea } else { b.riga }, b.ink3) };
                    p.rrect(z, 4, fondo);
                    self.note_di(p, (t, n as usize * 1000 + j), &f, z, segno, false);
                    zone.push((z.intersect(&c), Zona::Blocco(t, n, j)));
                }
            }
            p.restore(corsia);
            if n == 0 {
                b.testo(p, nome, 1, "Prova nuova", b.ink, false);
                b.destra(p, Rect::new(testa.x, testa.y, teste - 14, testa.h), 1, "adesso", b.sigillo);
            } else {
                let acceso = self.song.tracks[t].regions.iter().any(|r| r.prova == n);
                let c = if acceso || p.tocco(testa) > 0 { b.ink } else { b.ink2 };
                b.vero(p, nome, 1, &format!("{} {n}", crate::lang::tr("Prova")), c, false);
                zone.push((testa, Zona::Fila(t, n)));
            }
        }
    }

    /// Il pezzo che nasce, corallo.
    pub(super) fn nato(&self, p: &mut Painter, b: &Banco, z: Rect, g: &Region) {
        let (fondo, segno) = b.pezzo(b.sigillo);
        p.rrect(z, 4, fondo);
        self.note_di(p, (0, 0), g, z, segno, true);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::Event;

    /// Dalla finestra: si conta, si suona coi tasti del computer, il pezzo nasce dove si è suonato; col ciclo ogni giro
    /// è una prova, la cartella si apre e si sceglie.
    #[test]
    fn si_registra_dalla_finestra() {
        let mut d = crate::Desk::new(1680, 1050, 256);
        let id = d.open(AppKind::Diapason, None);
        d.settle();
        fn io(d: &mut crate::Desk, id: u32) -> &mut Diapason {
            d.frame(&mut vec![0; (d.dw * d.dh) as usize], d.dw as usize);
            unsafe { &mut *(d.app_of(id).unwrap().as_mut() as *mut dyn App as *mut Diapason) }
        }
        let (ctrl, no) = (Mods { ctrl: true, ..Mods::NONE }, Mods::NONE);
        let a = io(&mut d, id);
        a.motore = suona::tests::insieme();
        a.nuova_traccia(0);
        let (bar, vuoto) = (a.song.bar(), a.song.clone());
        // A 120 una battuta dura due secondi; ogni `settle` è un passo, quanto lo dice la scheda finta.
        let fino = |d: &mut crate::Desk, t: i64| {
            for _ in 0..4000 {
                let a = io(d, id);
                if suona::tick(&a.song, a.motore.sentito()) >= t {
                    return;
                }
                d.settle();
            }
            panic!("il brano non va avanti");
        };
        // Torna dove si sentiva il brano quando il tasto è sceso.
        let colpo = |d: &mut crate::Desk, c: char| {
            let a = io(d, id);
            let t = suona::tick(&a.song, a.motore.sentito());
            d.event(Event::Key(Key::Char(c), no));
            d.settle();
            d.event(Event::KeyUp(Key::Char(c)));
            t
        };
        d.key(Key::Char('r'), no);
        d.settle();
        let a = io(&mut d, id);
        assert!(a.presa.su && a.dita.su && a.motore.contando(&a.song) == Some(1) && a.testina == 0);
        fino(&mut d, 0);
        assert!(io(&mut d, id).motore.contando(&vuoto).is_none());
        let giusti: Vec<i64> = [(1, 'a'), (2, 's'), (3, 'd')].into_iter().map(|(m, c)| {
            fino(&mut d, m * TPQ as i64);
            colpo(&mut d, c)
        }).collect();
        fino(&mut d, bar as i64 + 100);
        assert_eq!(io(&mut d, id).nasce().map(|r| (r.at, r.notes().len())), Some((0, 3)));
        d.key(Key::Char(' '), no);
        let a = io(&mut d, id);
        assert!(!a.presa.su && !a.motore.suona() && a.testina == 0 && a.dita.su);
        let r = &a.song.tracks[a.traccia].regions;
        assert_eq!((r.len(), r[0].at, r[0].len, r[0].prova), (1, 0, bar, 0));
        assert_eq!(r[0].notes().iter().map(|n| n.key).collect::<Vec<_>>(), [60, 62, 64]);
        // Ogni nota cade dove si sentiva il brano quando il tasto è sceso, non quando la finestra se n'è accorta.
        assert!(r[0].notes().iter().zip(&giusti).all(|(n, &g)| (n.at as i64 - g).abs() < 8), "{:?} {giusti:?}", r[0].notes());
        d.key(Key::Char('z'), ctrl);
        assert!(io(&mut d, id).song == vuoto, "una registrazione, un Annulla");
        d.key(Key::Char('z'), Mods { shift: true, ..ctrl });
        // Tre giri sulla stessa battuta: con quello di prima fanno quattro prove, e la cartella si apre.
        let a = io(&mut d, id);
        (a.song.cycle, a.song.cycle_on, a.song.count_in) = ((0, 1), true, false);
        d.key(Key::Char('r'), no);
        for (g, c) in ['f', 'g', 'h'].into_iter().enumerate() {
            fino(&mut d, g as i64 * bar as i64 + TPQ as i64);
            colpo(&mut d, c);
        }
        fino(&mut d, 3 * bar as i64 + 50);
        let t = io(&mut d, id).traccia;
        assert_eq!(io(&mut d, id).song.tracks[t].prove.len(), 4);
        d.key(Key::Char(' '), no);
        let a = io(&mut d, id);
        assert_eq!((a.aperta, a.file(t), a.song.tracks[t].regions[0].prova), (Some(t), vec![4, 3, 2, 1], 4));
        assert_eq!(a.song.tracks[t].regions[0].notes().iter().map(|n| n.key).collect::<Vec<_>>(), [69]);
        // Un clic sul blocco della seconda prova: si sente quella. Alt e le frecce passano alle altre.
        let z = a.zone.iter().find(|z| z.1 == Zona::Blocco(t, 2, 0)).expect("il blocco si vede").0;
        d.click(z.cx(), z.cy());
        assert_eq!(io(&mut d, id).song.tracks[t].regions[0].notes()[0].key, 65);
        d.key(Key::Down, Mods { alt: true, ..no });
        assert_eq!(io(&mut d, id).song.tracks[t].regions[0].notes().len(), 3);
        // Suonato a brano fermo, senza registrare: si può tenere lo stesso.
        let a = io(&mut d, id);
        (a.testina, a.song.cycle_on) = (4 * bar, false);
        colpo(&mut d, 'j');
        d.settle();
        assert!(io(&mut d, id).da_tenere());
        io(&mut d, id).tieni();
        let r = io(&mut d, id).song.tracks[t].regions.last().cloned().unwrap();
        assert_eq!((r.at, r.notes()[0].at, r.notes()[0].key), (4 * bar, 0, 71));
    }
}
