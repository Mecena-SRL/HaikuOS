//! Suonare dal vivo: la traccia scelta risponde alle tastiere MIDI, ai tasti del computer e a quelli disegnati in
//! fondo alla finestra. Una voce o una chitarra vera invece si ascolta da ciò che entra. Quanto ci mette lo misura la
//! scheda. Anche da spento, una nota toccata nel pannello si sente: la traccia si apre per un momento.
use super::*;
use crate::banco::Banco;
use crate::geom::{mix, rgb, Color};
use crate::text::{Face, Weight};
use suite::diapason::{name, scrivi::RITMO};

/// I tasti del computer da un Do in su: la fila di mezzo sono i bianchi, quella sopra i neri.
const PIANO: &str = "awsedftgyhujkolpòà";
/// E sui tamburi (`RITMO`): prima la fila di mezzo, poi quella sopra.
const COLPI: &str = "asdfghjklòàqwertyuio";
/// Quanto è alta la tastiera in fondo, col suo titolo.
pub(super) const ALTA: i32 = TITOLO + 80;
const TITOLO: i32 = 26;

pub(super) struct Dita {
    /// Acceso da chi suona; e se l'ultima volta mancava la scheda o l'ingresso.
    pub su: bool,
    pub sordo: bool,
    /// La traccia aperta nel motore, se le è stato aperto l'ingresso, e quando si è provata l'ultima nota.
    pub aperta: Option<usize>,
    voce: bool,
    prova: u32,
    /// I tasti del computer giù: quale, che nota fa, quando si è ripetuto. E la nota sotto il puntatore.
    giu: Vec<(char, u8, u32)>,
    punta: Option<u8>,
    /// Un accordo toccato nel suo pannello.
    insieme: Vec<u8>,
    ottava: i32,
    forza: u8,
    ritardo: Option<u32>,
    letto: u32,
    pub(super) livello: [f32; 2],
    saltati: String,
    accesi: u128,
}

impl Default for Dita {
    fn default() -> Dita {
        Dita { su: false, sordo: false, aperta: None, voce: false, prova: 0, giu: Vec::new(), punta: None, insieme: Vec::new(), ottava: 0, forza: 90, ritardo: None, letto: 0, livello: [-120.0; 2], saltati: String::new(), accesi: 0 }
    }
}

/// Il bianco e il nero dei tasti.
pub(super) fn avorio(b: &Banco) -> (Color, Color) {
    if b.notte { (rgb(0xD9DCE0), rgb(0x17191C)) } else { (rgb(0xFFFFFF), rgb(0x2A2E33)) }
}

/// Quanti tasti bianchi ci sono prima di questo.
pub(super) fn bianchi(k: i32) -> i32 {
    k / 12 * 7 + [0, 1, 1, 2, 2, 3, 4, 4, 5, 5, 6, 6][(k % 12) as usize]
}

impl Diapason {
    /// La traccia si suona a colpi, un tamburo per tasto.
    pub(super) fn a_colpi(&self, t: usize) -> bool {
        self.song.tracks.get(t).is_some_and(|t| t.kind == Suona::Drummer || t.patch().cat == 7)
    }
    /// Il Do da cui partono i tasti del computer: i bassi e le chitarre più giù.
    fn primo_do(&self) -> i32 {
        let cat = self.song.tracks.get(self.viva()).map_or(0, |t| t.patch().cat);
        12 * (match cat { 4 => 3, 3 => 4, _ => 5 } + self.dita.ottava).clamp(1, 8)
    }
    /// Si vede la tastiera in fondo.
    pub(super) fn a_tasti(&self) -> bool {
        self.dita.su && !self.dita.voce
    }

    /// Accende dal vivo la traccia scelta, o spegne.
    pub(super) fn dal_vivo(&mut self, su: bool) {
        self.lascia();
        let t = Some(self.traccia).filter(|&t| su && t < self.song.tracks.len());
        let ok = self.motore.vivo(&self.song, t);
        let d = &mut self.dita;
        (d.su, d.sordo, d.aperta) = (ok && t.is_some(), !ok, t.filter(|_| ok));
        d.voce = t.is_some_and(|t| suona::canta(&self.song, t));
        (d.ritardo, d.livello, d.accesi) = (None, [-120.0; 2], 0);
        d.letto = self.prima.wrapping_sub(1000);
        self.motore.chiede = true;
    }
    /// Lo strumento da aprire intero, perché lo si suona.
    pub(super) fn intero(&self) -> Option<usize> {
        self.dita.aperta.filter(|_| self.a_tasti())
    }
    /// Tutte le note tornano su.
    pub(super) fn lascia(&mut self) {
        for n in core::mem::take(&mut self.dita.giu).into_iter().map(|g| g.1).chain(self.dita.punta.take()).chain(core::mem::take(&mut self.dita.insieme)) {
            self.motore.nota(n, 0);
        }
    }

    /// A ogni passo, anche da fermi. Vero se c'è da ridisegnare.
    pub(super) fn passo_vivo(&mut self, tiene: bool) -> bool {
        let Some(t) = self.dita.aperta else { return false };
        let (ora, d) = (self.prima, &self.dita);
        let strumento = |t: usize| t < self.song.tracks.len() && !suona::canta(&self.song, t);
        if d.su && t != self.viva() {
            // La mano segue la traccia scelta, ma un microfono si apre solo quando lo si chiede.
            self.dal_vivo(!d.voce && strumento(self.traccia));
            return true;
        }
        // Le corde pizzicate e lasciate si spengono dopo un poco.
        if self.gesto == Gesto::No && !d.insieme.is_empty() && ora.wrapping_sub(d.prova) > 2500 {
            self.tocca(t, None);
            return true;
        }
        let finita = !d.su && d.punta.is_none() && d.insieme.is_empty() && ora.wrapping_sub(d.prova) > 4000;
        if finita || d.voce == strumento(t) || !self.motore.segui(&self.song) {
            self.dal_vivo(false);
            return true;
        }
        // Una tastiera che non dice quando un tasto torna su: si aspetta che smetta di ripetersi.
        while let Some(i) = self.dita.giu.iter().position(|g| !tiene && ora.wrapping_sub(g.2) > 700) {
            self.alza(i);
        }
        let (accesi, l) = (self.motore.giu(), self.motore.dal_vivo().map(|(l, s)| (l, s.join(", "))));
        let (l, saltati) = l.unwrap_or_default();
        let mut nuovo = accesi != self.dita.accesi || saltati != self.dita.saltati || l.iter().chain(&self.dita.livello).any(|&l| l > -70.0);
        if ora.wrapping_sub(self.dita.letto) >= 500 {
            let r = self.motore.ritardo();
            nuovo |= r != self.dita.ritardo;
            (self.dita.ritardo, self.dita.letto) = (r, ora);
        }
        if self.a_tasti() && accesi.count_ones() > self.dita.accesi.count_ones() && self.dita.insieme.is_empty() {
            self.ascolta_accordo(accesi);
        }
        (self.dita.accesi, self.dita.livello, self.dita.saltati) = (accesi, l, saltati);
        nuovo
    }

    // ------------------------------------------------------------ le mani

    /// Un tasto del computer, mentre si suona; falso se non è suo.
    pub(super) fn tasto_vivo(&mut self, k: Key, m: Mods) -> bool {
        if k == Key::Esc && self.dita.su {
            if self.presa.su {
                self.smetti();
            } else {
                self.dal_vivo(false);
            }
            return true;
        }
        let Key::Char(c) = k else { return false };
        if !self.a_tasti() || m.cmd() || m.alt {
            return false;
        }
        let ora = self.prima;
        if let Some(g) = self.dita.giu.iter_mut().find(|g| g.0 == c) {
            g.2 = ora;
            return true;
        }
        let colpi = self.a_colpi(self.viva());
        if let Some(i) = if colpi { COLPI } else { PIANO }.chars().position(|x| x == c) {
            let n = if colpi { RITMO[i].0 } else { (self.primo_do() + i as i32).min(127) as u8 };
            // Col Maiusc più forte.
            let f = (self.dita.forza + 25 * m.shift as u8).min(127);
            self.dita.giu.push((c, n, ora));
            self.motore.nota(n, f);
            return true;
        }
        match c {
            'z' | 'x' if !colpi => {
                let o = self.dita.ottava + if c == 'x' { 1 } else { -1 };
                self.dita.ottava = o.clamp(-3, 3);
            }
            'c' | 'v' => self.dita.forza = if c == 'v' { (self.dita.forza + 10).min(120) } else { (self.dita.forza - 10).max(20) },
            _ => return false,
        }
        true
    }
    /// Il tasto `i` di quelli giù torna su.
    fn alza(&mut self, i: usize) {
        let n = self.dita.giu.swap_remove(i).1;
        if self.dita.punta != Some(n) && !self.dita.giu.iter().any(|g| g.1 == n) {
            self.motore.nota(n, 0);
        }
    }
    pub(super) fn tasto_su(&mut self, c: char) {
        if let Some(i) = self.dita.giu.iter().position(|g| Some(g.0) == c.to_lowercase().next()) {
            self.alza(i);
        }
    }
    /// Il puntatore su una nota della traccia `t` (altezza e forza): si sente quella, e tace quella di prima.
    pub(super) fn tocca(&mut self, t: usize, nota: Option<(u8, u8)>) {
        core::mem::take(&mut self.dita.insieme).into_iter().for_each(|n| self.motore.nota(n, 0));
        if nota.map(|n| n.0) == self.dita.punta {
            return;
        }
        if let Some(n) = self.dita.punta.take() {
            self.motore.nota(n, 0);
        }
        let Some((n, f)) = nota else { return };
        if self.apri_traccia(t) {
            self.dita.punta = Some(n);
            self.motore.nota(n, f.max(1));
        }
    }
    /// Le note `v` tutte insieme sulla traccia `t`, finché non se ne tocca un'altra o si lascia.
    pub(super) fn tocca_insieme(&mut self, t: usize, v: &[u8]) {
        self.tocca(t, None);
        if self.apri_traccia(t) {
            self.dita.insieme = v.into();
            v.iter().for_each(|&n| self.motore.nota(n, 84));
        }
    }
    /// Altre note sulle stesse dita: quelle di prima suonano ancora.
    pub(super) fn aggiungi(&mut self, t: usize, v: &[u8]) {
        if self.apri_traccia(t) {
            for &n in v {
                self.motore.nota(n, 0);
                self.motore.nota(n, 88);
                self.dita.insieme.push(n);
            }
        }
    }
    pub(super) fn dita_su(&self, t: usize) -> bool {
        self.dita.aperta == Some(t)
    }
    /// La traccia `t` risponde a ciò che si tocca nella finestra, almeno per un momento.
    fn apri_traccia(&mut self, t: usize) -> bool {
        if self.dita.aperta != Some(t) {
            if suona::canta(&self.song, t) || !self.motore.vivo(&self.song, Some(t)) {
                return false;
            }
            (self.dita.aperta, self.dita.voce) = (Some(t), false);
        }
        self.dita.prova = self.prima;
        true
    }
    /// Il puntatore su un tasto disegnato: più giù si preme, più forte suona.
    pub(super) fn tocca_tasto(&mut self, x: i32, y: i32) {
        if let Some((_, Zona::Stru(z))) = self.zona(x, y) {
            return self.pizzica(z);
        }
        if let Some((r, Zona::Tasto(t, n))) = self.zona(x, y) {
            let f = if r.h > 24 { 45 + 80 * (y - r.y) / r.h } else { self.dita.forza as i32 };
            self.tocca(t, Some((n, f as u8)));
        }
    }

    // ------------------------------------------------------------ il disegno

    /// Il picco della traccia `t`: ciò che suona il brano, e ciò che si suona adesso.
    pub(super) fn livello(&self, t: usize) -> [f32; 2] {
        let l = self.motore.livelli.0.get(t).copied().unwrap_or([-120.0; 2]);
        if self.dita.aperta == Some(t) { [0, 1].map(|c| l[c].max(self.dita.livello[c])) } else { l }
    }
    /// Le righe nel pannello di lato, sotto il suono della traccia: ognuna un nome, un valore, e se è un avviso.
    pub(super) fn voci_vivo(&self) -> Vec<(&'static str, String, bool)> {
        let d = &self.dita;
        if d.sordo {
            let voce = self.traccia < self.song.tracks.len() && suona::canta(&self.song, self.traccia);
            return vec![("", crate::lang::tr(if voce { "Nessun microfono" } else { "Nessuna scheda audio" }).into(), true)];
        }
        if !d.su {
            return Vec::new();
        }
        let mut v = vec![match d.ritardo {
            Some(r) => ("Ritardo", format!("{},{} ms", r / 1000, r % 1000 / 100), false),
            None if d.voce => ("Ritardo", crate::lang::tr("Servono le cuffie").into(), true),
            None => ("Ritardo", "–".into(), false),
        }];
        if !d.saltati.is_empty() {
            v.push(("Saltati", d.saltati.clone(), false));
        }
        v
    }

    /// Un tratto di tastiera di `n` tasti bianchi da `da`; `giu` quelli premuti, del colore `c`. Con `primo` ognuno ha la
    /// lettera del computer che lo suona, senza i premuti dicono che nota sono.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn tasti(&self, p: &mut Painter, b: &Banco, r: Rect, (da, n): (i32, i32), primo: Option<i32>, giu: u128, c: Color, t: usize, zone: &mut Vec<(Rect, Zona)>) {
        let (bianco, nero) = avorio(b);
        let scuro = rgb(0x0E141C);
        let lettera = |i: i32| PIANO.chars().nth(i.max(0) as usize).filter(|_| i >= 0).map(|c| c.to_uppercase().collect::<String>());
        let a = |j: i32| r.x + (j - da) * r.w / n;
        let old = p.clip_to(r);
        for e_nero in [false, true] {
            for k in 21..=108 {
                let j = bianchi(k);
                if matches!(k % 12, 1 | 3 | 6 | 8 | 10) != e_nero || !(da..da + n + e_nero as i32).contains(&j) {
                    continue;
                }
                let su = giu >> k & 1 == 1;
                let largo = r.w / n * 3 / 5;
                let z = if e_nero { Rect::new(a(j) - largo / 2, r.y, largo, r.h * 3 / 5) } else { Rect::new(a(j), r.y, a(j + 1) - a(j) - 1, r.h - 1) };
                // Tondi solo in fondo.
                p.rrect(Rect::new(z.x, z.y - 6, z.w, z.h + 6), 4, if su { c } else if e_nero { nero } else { bianco });
                let col = if su { scuro } else if e_nero { rgb(0xC4C9CF) } else { rgb(0x3A4048) };
                let mut y = z.b() - if primo.is_some() { 18 } else { 24 };
                if let Some(l) = primo.and_then(|q| lettera(k - q)) {
                    p.center_ex(Rect::new(z.x, y, z.w, 16), b.t[0], &l, col, Face::Ui, Weight::Bold);
                    y -= 14;
                }
                if k % 12 == 0 || su && primo.is_none() {
                    p.center_ex(Rect::new(z.x - 4, y, z.w + 8, 16), b.t[0], &name(k as u8), if su { scuro } else { rgb(0x868D96) }, Face::Ui, if su { Weight::Bold } else { Weight::Regular });
                }
                zone.push((z.intersect(&r), Zona::Tasto(t, k as u8)));
            }
        }
        p.restore(old);
    }

    /// La tastiera in fondo alla finestra: i tasti che si suonano col computer hanno la loro lettera, quelli giù
    /// (anche da una tastiera MIDI) il colore della traccia. Per la batteria, un riquadro per tamburo.
    pub(super) fn tastiera(&mut self, p: &mut Painter, b: &Banco, r: Rect) {
        let t = self.viva();
        let Some(tr) = self.song.tracks.get(t) else { return };
        let c = vista::aspetto(tr).1;
        let (testa, corpo) = r.split_top(TITOLO);
        p.fill(r, b.giunto);
        p.fill(testa, mix(b.carta, c, 40));
        p.fill(Rect::new(r.x, r.y, r.w, 2), c);
        let colpi = self.a_colpi(t);
        let riga = |x: i32| Rect::new(x, r.y + 2, r.r() - x - 16, TITOLO - 2);
        let mut x = b.vero(p, riga(r.x + 16), 1, &tr.name, b.ink, true) + 22;
        let primo = self.primo_do();
        let voci = [("Ottava", name(primo as u8), "Z X"), ("Forza", format!("{}", self.dita.forza), "C V")];
        for (nome, val, tasti) in voci.iter().skip(colpi as usize) {
            x = b.testo(p, riga(x), 1, nome, b.ink2, false) + 6;
            x = b.vero(p, riga(x), 1, val, b.ink, false) + 6;
            x = b.vero(p, riga(x), 0, tasti, b.ink3, false) + 20;
        }
        b.destra(p, riga(x), 0, "Esc per smettere", b.ink3);
        let giu = |k: u8| self.dita.accesi >> k & 1 == 1;
        let scuro = rgb(0x0E141C);
        let lettera = |s: &str, i: i32| s.chars().nth(i.max(0) as usize).filter(|_| i >= 0).map(|c| c.to_uppercase().collect::<String>());
        let mut zone = Vec::new();
        if colpi {
            let q = corpo.inset(6);
            let (n, h) = (11, (q.h - 5) / 2);
            for (i, &(k, nome)) in RITMO.iter().enumerate() {
                let i = i as i32;
                // La fila di sopra sta mezzo tasto più in là, come sulla tastiera del computer.
                let (su, j) = (i >= n, i % n);
                let a = |j: i32| q.x + (2 * j + 2 * su as i32) * q.w / (2 * n);
                let z = Rect::new(a(j), q.y + if su { 0 } else { h + 5 }, a(j + 1) - a(j) - 5, h);
                p.rrect(z, 6, if giu(k) { c } else { b.carta });
                let col = |c: Color| if giu(k) { scuro } else { c };
                b.vero(p, Rect::new(z.x + 8, z.y + 2, 16, h / 2), 0, &lettera(COLPI, i).unwrap_or_default(), col(b.ink3), false);
                b.testo(p, Rect::new(z.x + 8, z.y + h / 2 - 1, z.w - 10, h / 2), 0, nome, col(b.ink), false);
                zone.push((z, Zona::Tasto(t, k)));
            }
        } else {
            let n = (r.w / 32).clamp(15, 52);
            let da = (bianchi(primo) - (n - 11) / 2).clamp(bianchi(21), bianchi(108) + 1 - n);
            self.tasti(p, b, corpo, (da, n), Some(primo), self.dita.accesi, c, t, &mut zone);
        }
        self.zone.extend(zone);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::Event;

    /// Coi tasti del computer, col puntatore sui tasti disegnati, e toccando una nota del pannello.
    #[test]
    fn si_suona_dalla_finestra() {
        let mut d = crate::Desk::new(1680, 1050, 256);
        let id = d.open(AppKind::Diapason, None);
        d.app_of(id).unwrap().modello(1, 0);
        d.settle();
        fn io(d: &mut crate::Desk, id: u32) -> &mut Diapason {
            d.frame(&mut vec![0; (d.dw * d.dh) as usize], d.dw as usize);
            unsafe { &mut *(d.app_of(id).unwrap().as_mut() as *mut dyn App as *mut Diapason) }
        }
        fn giu(d: &mut crate::Desk, id: u32) -> Vec<u8> {
            let g = io(d, id).motore.giu();
            (0..128).filter(|k| g >> k & 1 == 1).collect()
        }
        let (ctrl, no) = (Mods { ctrl: true, ..Mods::NONE }, Mods::NONE);
        let a = io(&mut d, id);
        (a.motore, a.traccia) = (suona::tests::diretta(), 5);
        let alto = a.corsie.h;
        // Il pianoforte: Do e Mi tenuti giù, il Mi si ripete; le altre scorciatoie tacciono, Ctrl+Z no.
        d.key(Key::Char('k'), ctrl);
        assert!(io(&mut d, id).dita.su && io(&mut d, id).corsie.h == alto - ALTA - 1);
        ['a', 'd', 'd'].into_iter().for_each(|c| d.event(Event::Key(Key::Char(c), no)));
        assert_eq!(giu(&mut d, id), [60, 64]);
        d.event(Event::KeyUp(Key::Char('a')));
        assert_eq!(giu(&mut d, id), [64]);
        // Un'ottava su mentre il Mi resta giù: torna su lui, non quello nuovo.
        d.event(Event::Key(Key::Char('x'), no));
        d.event(Event::Key(Key::Char('s'), no));
        d.event(Event::KeyUp(Key::Char('d')));
        assert_eq!((giu(&mut d, id), io(&mut d, id).song.tracks[5].solo), (vec![74], false));
        d.event(Event::KeyUp(Key::Char('s')));
        // Il puntatore scivola dal Do al Re disegnati.
        let dove = |a: &Diapason, k: u8| a.zone.iter().find(|z| z.1 == Zona::Tasto(5, k)).unwrap().0;
        let (x, y) = (dove(io(&mut d, id), 60), dove(io(&mut d, id), 62));
        let tasto = |left| Event::Button { left, right: false, middle: false };
        d.event(Event::Motion(x.cx() - d.mx, x.b() - 8 - d.my));
        d.event(tasto(true));
        assert_eq!(giu(&mut d, id), [60]);
        d.event(Event::Motion(y.cx() - d.mx, 0));
        assert_eq!(giu(&mut d, id), [62]);
        d.event(tasto(false));
        assert!(giu(&mut d, id).is_empty());
        // La batteria: la fila di mezzo sono cassa e rullante.
        io(&mut d, id).traccia = 0;
        d.settle();
        ['a', 's'].into_iter().for_each(|c| d.event(Event::Key(Key::Char(c), no)));
        assert_eq!(giu(&mut d, id), [36, 38]);
        // Scegliendo una voce si spegne: il microfono si apre solo se lo si chiede.
        let a = io(&mut d, id);
        let v = a.song.add_track(Suona::Audio, None);
        a.traccia = v;
        d.settle();
        assert!(!io(&mut d, id).dita.su && giu(&mut d, id).is_empty());
        d.key(Key::Char('k'), ctrl);
        let a = io(&mut d, id);
        assert!(a.dita.su && !a.a_tasti());
        d.key(Key::Esc, no);
        assert!(!io(&mut d, id).dita.su);
        // Da spento, una nota del pannello si sente finché la si tiene, e dopo un poco la traccia si chiude.
        let a = io(&mut d, id);
        (a.traccia, a.scelti, a.rullo.su) = (5, vec![(5, 0)], true);
        let a = io(&mut d, id);
        let (z, i) = a.zone.iter().find_map(|z| if let Zona::Nota(i) = z.1 { Some((z.0, i)) } else { None }).unwrap();
        let k = a.song.suonate((5, 0))[i].key;
        d.event(Event::Motion(z.cx() - d.mx, z.cy() - d.my));
        d.event(tasto(true));
        assert_eq!(giu(&mut d, id), [k]);
        d.event(tasto(false));
        assert!(giu(&mut d, id).is_empty() && io(&mut d, id).dita.aperta == Some(5));
        let a = io(&mut d, id);
        a.prima += 5000;
        assert!(a.passo_vivo(true) && a.dita.aperta.is_none());
    }
}
