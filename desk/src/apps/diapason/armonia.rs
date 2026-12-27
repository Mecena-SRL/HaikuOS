//! Il pannello «Accordi»: ogni accordo sono quattro voci che si muovono il meno possibile, e un posto sulla ruota
//! delle quinte, vicino o lontano da casa. Toccando la ruota un accordo si prova: si sente, e ogni traccia dice che cosa
//! cambierebbe; solo «Metti qui» lo scrive.
use super::*;
use crate::banco::{Banco, CAPO, FAMIGLIE};
use crate::geom::{fade, mix, rgb, sinf, sqrtf, Color};
use crate::icons::draw_sym;
use crate::raster::Seg;
use crate::text::{Face, Weight};
use suite::diapason::accordi::{accordo_di, dice, lettera, voci, Cambio, Tratto, GIRI, SEGUE};
use suite::diapason::{gen, studio::{diatonic, roman, Chord, QUALITIES}, Note};

/// Le voci del menu, da qui in poi: il tipo dell'accordo, i giri pronti, chi lo segue, da che traccia leggerli.
pub(super) const ACCORDI: u16 = 4560;
const TIPO: u16 = 4561;
const METTI: u16 = 4570;
const OVUNQUE: u16 = 4571;
const DUE: u16 = 4572;
const VIA_ACCORDO: u16 = 4573;
pub(super) const GIRO: u16 = 4574;
const SEGUI: u16 = 4580;
const GRADI: u16 = 4583;
const DA: u16 = 4590;
pub(super) const FINE: u16 = DA + 63;

/// I tipi di accordo, nell'ordine di `QUALITIES`.
const TIPI: [&str; 9] = ["Maggiore", "Minore", "Settima", "Settima maggiore", "Minore settima", "Sospeso quarta", "Diminuito", "Sospeso seconda", "Sesta"];
/// La riga degli accordi nel righello del brano, e la testa di ognuno nel pannello.
pub(super) const RIGA: i32 = 20;
const TESTA: i32 = 46;
const SCURO: Color = rgb(0x0E141C);

/// Che cosa si preme.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Cosa {
    /// Una scheda del pannello sotto (`Rullo::scheda`).
    Scheda(u8),
    Nomi(bool),
    PrimaDopo,
    Differenza,
    /// Un accordo, e il confine fra lui e quello prima: da dove comincia.
    Accordo(u32),
    Confine(u32),
    Ruota,
    Tipo,
    Segue(usize),
    Giri,
    Da,
    Tastiera,
    Metti,
    Ovunque,
    /// Lascia stare l'accordo che si prova.
    Lascia,
}

/// L'accordo che si prova: il brano come sarebbe, e che cosa cambia in ogni traccia.
struct Prova {
    c: Chord,
    song: Song,
    cambi: Vec<Cambio>,
    lista: Vec<Tratto>,
    voci: Vec<[u8; 4]>,
}

#[derive(Default)]
pub(super) struct Armonia {
    /// Da dove comincia l'accordo scelto.
    scelto: u32,
    prova: Option<Prova>,
    /// Si vede e si sente com'era prima; la Differenza spenta; i gradi al posto dei nomi.
    prima: bool,
    sola: bool,
    gradi: bool,
    /// La traccia di cui è aperto il menu.
    chi: usize,
    lista: Vec<Tratto>,
    voci: Vec<[u8; 4]>,
    /// Il brano per cui sono fatti i conti.
    di: u32,
    /// La prima battuta che si vede, e quante (0: otto).
    da: u32,
    quante: u32,
    /// Dov'era la testina.
    ora: u32,
    area: Rect,
    ruota: (i32, i32, i32),
}

/// Il posto `k` (dodicesimi di giro, in alto lo zero) a distanza `r`.
fn punto((cx, cy): (i32, i32), k: f32, r: f32) -> (f32, f32) {
    (cx as f32 + r * sinf(k / 12.0), cy as f32 - r * sinf(k / 12.0 + 0.25))
}

/// Che cosa si dice di una traccia: «Do → La», «3 note su 9», «sta bene così». Di un basso conta la prima nota.
fn dice_cambio(c: &Cambio, basso: bool) -> String {
    let una = |v: &[Note]| v.first().map(|n| n.key % 12).filter(|&k| basso || v.iter().all(|n| n.key % 12 == k));
    match (una(&c.via), una(&c.nuove)) {
        _ if c.tutte == 0 && c.nuove.is_empty() => String::new(),
        _ if c.via.is_empty() && c.nuove.is_empty() => crate::lang::tr("sta bene così").into(),
        (Some(a), Some(b)) if a != b => format!("{} → {}", lettera(a), lettera(b)),
        _ => {
            let mut alte: Vec<u8> = c.via.iter().map(|n| n.key).collect();
            alte.sort_unstable();
            alte.dedup();
            format!("{} {} {}", alte.len().max(1), crate::lang::tr("note su"), c.tutte.max(1))
        }
    }
}
/// Una parola di musica in mezzo a `r`: non si traduce.
fn in_mezzo(p: &mut Painter, r: Rect, size: i32, s: &str, c: Color, forte: bool) {
    let wt = if forte { Weight::Bold } else { Weight::Regular };
    let w = p.width_raw(size, s, Face::Ui, wt);
    p.text_raw(r.x + (r.w - w) / 2, r.y + (r.h - size * 5 / 4) / 2, size, s, c, Face::Ui, wt);
}

impl Diapason {
    /// Si stanno guardando gli accordi.
    pub(super) fn con_accordi(&self) -> bool {
        self.sotto() == Some(1)
    }
    /// Il brano con l'accordo che si prova, se è quello che si vede e si sente.
    pub(super) fn provato(&self) -> Option<&Song> {
        self.arm.provato()
    }
    /// L'accordo scelto.
    fn tratto(&self) -> Tratto {
        let t = self.arm.scelto;
        self.arm.lista.iter().rev().find(|x| x.0 <= t).or(self.arm.lista.first()).copied().unwrap_or((0, self.song.bar(), Chord { at: 0, root: 0, q: 0 }))
    }
    /// L'accordo scelto si vede: si lavora sugli accordi, o se ne prova uno.
    fn scelto_vivo(&self) -> bool {
        self.rullo.fuoco || self.arm.prova.is_some()
    }
    fn nome_accordo(&self, c: &Chord) -> String {
        let grado = roman(self.song.key, self.song.minor, c).filter(|_| self.arm.gradi);
        grado.map_or_else(|| c.scritto(), |g| format!("{g}{}", QUALITIES[c.q as usize % QUALITIES.len()].0.trim_start_matches("maj").trim_start_matches('m')))
    }
    /// I conti sugli accordi, rifatti solo quando il brano è cambiato; e il pannello va dov'è la testina, a pagine.
    pub(super) fn conta_accordi(&mut self) {
        if core::mem::replace(&mut self.arm.ora, self.testina) != self.testina && self.gesto == Gesto::No {
            let (b, n) = (self.testina / self.song.bar(), self.arm.quante());
            if !(self.arm.da..self.arm.da + n).contains(&b) {
                self.arm.da = if self.motore.suona() { b } else { b / 4 * 4 };
            }
        }
        if core::mem::replace(&mut self.arm.di, self.versione) != self.versione {
            self.arm.lista = self.song.accordi();
            self.arm.voci = voci(&self.arm.lista);
            self.arm.scelto = self.tratto().0;
            if let Some(c) = self.arm.prova.take().map(|p| p.c) {
                self.prova_accordo(c);
            }
        }
    }

    // ------------------------------------------------------------ provare e mettere

    /// Prova `c` al posto di quello scelto.
    fn prova_accordo(&mut self, c: Chord) {
        self.lascia_prova();
        let (da, a, era) = self.tratto();
        if era.uguale(&c) {
            return;
        }
        let mut song = self.song.clone();
        song.metti_accordo(da, a, c);
        let cambi = (0..song.tracks.len()).map(|t| if song.tracks[t].accorda() { self.song.cambio(&song, t, da, a) } else { Cambio::default() }).collect();
        let lista = song.accordi();
        self.arm.prova = Some(Prova { c, cambi, voci: voci(&lista), lista, song });
        self.motore.vecchio = true;
    }
    fn lascia_prova(&mut self) -> bool {
        self.forme.get_mut().retain(|k, _| k.0 < vista::PROVATO);
        self.motore.vecchio |= self.arm.prova.is_some();
        self.arm.prima = false;
        self.arm.prova.take().is_some()
    }
    /// Scrive l'accordo provato: qui, o in tutti i posti dove c'è quello di prima.
    fn metti_provato(&mut self, ovunque: bool) {
        let ((da, a, era), Some(c)) = (self.tratto(), self.arm.prova.as_ref().map(|p| p.c)) else { return };
        self.lascia_prova();
        self.cambia(|s| if ovunque { s.metti_ovunque(era, c) } else { s.metti_accordo(da, a, c) });
    }
    /// Una mossa sulla fila degli accordi; quello che si provava si lascia.
    fn su_accordi(&mut self, f: impl FnOnce(&mut Song)) {
        self.lascia_prova();
        self.cambia(f);
        self.conta_accordi();
    }
    /// La traccia che suona gli accordi che si toccano: quella scelta, o la prima che ne suona.
    fn chi_accorda(&self) -> Option<usize> {
        let suona = |t: &usize| self.song.tracks.get(*t).is_some_and(|k| k.accorda() && k.patch().cat != 4);
        Some(self.traccia).filter(suona).or_else(|| (0..self.song.tracks.len()).find(suona))
    }
    /// L'accordo si sente finché si tiene premuto.
    fn senti_accordo(&mut self, c: &Chord) {
        let Some(t) = self.chi_accorda() else { return };
        let vicine = self.arm.prova.as_ref().map_or(&self.arm.voci, |p| &p.voci);
        let da = self.tratto().0;
        let i = self.arm.lista.iter().position(|x| x.0 == da).unwrap_or(0);
        let v = vicine.get(i).filter(|v| (v[0] + 12 - c.root) % 12 == 0).copied().unwrap_or_else(|| voci(&[(0, 1, *c)])[0]);
        self.tocca_insieme(t, &v);
    }
    fn scegli_accordo(&mut self, at: u32) {
        if at != self.tratto().0 {
            self.lascia_prova();
        }
        self.arm.scelto = at;
        let (da, a, _) = self.tratto();
        let (bar, n) = (self.song.bar(), self.arm.quante());
        if da < self.arm.da * bar || a > (self.arm.da + n) * bar {
            self.arm.da = da / bar / 4 * 4;
        }
    }
    /// Chi suona dal vivo tiene giù tre tasti o più: è l'accordo che si prova.
    pub(super) fn ascolta_accordo(&mut self, giu: u128) {
        if self.con_accordi() && self.rullo.fuoco && giu.count_ones() >= 3 {
            let v: Vec<(u8, u32)> = (0..128u8).filter(|k| giu >> k & 1 == 1).map(|k| (k, 1000)).collect();
            if let Some((root, q)) = accordo_di(&v, &diatonic(self.song.key, self.song.minor)) {
                self.prova_accordo(Chord { at: 0, root, q });
            }
        }
    }

    // ------------------------------------------------------------ il disegno

    /// Le parole delle schede del pannello sotto; torna dove finiscono.
    pub(super) fn schede(&mut self, p: &mut Painter, b: &Banco, r: Rect) -> i32 {
        let mut x = r.x + 16;
        let ora = self.sotto();
        for &(nome, k) in self.schede_di() {
            let su = ora == Some(k);
            let q = Rect::new(x, r.y, p.text_w_ex(b.t[2], crate::lang::tr(nome), Face::Ui, if su { Weight::Bold } else { Weight::Regular }) + 2, CAPO);
            let c = if su { b.ink } else if p.tocco(q) > 0 { b.ink2 } else { b.ink3 };
            b.testo(p, q, 2, nome, c, su);
            if su && (self.rullo.fuoco || self.facile) {
                p.fill(Rect::new(q.x, q.b() - 2, q.w - 2, 2), b.accento);
            }
            self.zone.push((q, Zona::Armo(Cosa::Scheda(k))));
            x = q.r() + 18;
        }
        x - 18
    }

    /// Gli accordi nel righello del brano, fra le sezioni e le battute.
    pub(super) fn riga_accordi(&mut self, p: &mut Painter, b: &Banco, r: Rect) {
        let v = self.arm.prova.as_ref().filter(|_| !self.arm.prima).map_or(&self.arm.lista, |p| &p.lista);
        let (scelto, mut libero) = (if self.scelto_vivo() { self.tratto().0 } else { u32::MAX }, r.x);
        for &(da, a, c) in v {
            let (x, fine) = (self.x_di(da), self.x_di(a));
            if fine < r.x || x > r.r() {
                continue;
            }
            self.zone.push((Rect::new(x, r.y, fine - x, r.h).intersect(&r), Zona::Armo(Cosa::Accordo(da))));
            let (nome, ora) = (self.nome_accordo(&c), (da..a).contains(&self.testina));
            let forte = ora || da == scelto;
            // I nomi che non ci stanno si saltano, mai quello scelto.
            let k = (fine - x >= 44) as usize;
            if da == scelto || x + 3 >= libero && p.width_raw(b.t[k], &nome, Face::Ui, Weight::Regular) + 3 <= fine - x {
                let col = if da == scelto { b.accento } else if ora { b.ink } else { b.ink2 };
                libero = b.vero(p, Rect::new(x + if k == 1 { 7 } else { 3 }, r.y, 90, r.h), k, &nome, col, forte) + 3;
            }
        }
    }

    /// Sulla corsia `q` della traccia `t`: il tratto dell'accordo scelto, e che cosa cambia provandone un altro.
    pub(super) fn sulla_traccia(&self, p: &mut Painter, b: &Banco, t: usize, q: Rect) {
        let (da, a, _) = self.tratto();
        let tr = &self.song.tracks[t];
        if !self.con_accordi() || !self.scelto_vivo() || !tr.accorda() {
            return;
        }
        let Some(i) = tr.regions.iter().position(|r| r.at < a && r.end() > da) else { return };
        let (x0, x1) = (self.x_di(da), self.x_di(a));
        p.fill(Rect::new(x0, q.y, x1 - x0, q.h), fade(b.accento, if self.arm.prova.is_some() { 60 } else { 26 }));
        let Some(pr) = &self.arm.prova else { return };
        [x0, x1 - 1].into_iter().for_each(|x| p.fill(Rect::new(x, q.y, 1, q.h), b.accento));
        let c = &pr.cambi[t];
        if !self.arm.sola {
            // Le note che se ne vanno tratteggiate, quelle che arrivano piene, alla loro altezza nel pezzo.
            let g = &self.provato().unwrap_or(&self.song).tracks[t].regions[i];
            let song = self.provato().unwrap_or(&self.song);
            if let Some(alta) = vista::altezze(&gen::notes(song, g), q.h - 4, 1) {
                for (v, nuove) in [(&c.via, false), (&c.nuove, true)] {
                    for n in v {
                        let (x, fine) = (self.x_di(n.at.max(da)), self.x_di(n.end().min(a)));
                        let y = (q.y + 2 + alta(n.key)).clamp(q.y + 2, q.b() - 5);
                        if nuove {
                            p.fill(Rect::new(x + 1, y, (fine - x - 1).max(3), 3), b.accento);
                        } else {
                            (x + 1..fine.max(x + 4)).step_by(6).for_each(|x| p.fill(Rect::new(x, y, 3, 2), b.ink2));
                        }
                    }
                }
            }
        }
        let parole = dice_cambio(c, tr.patch().cat == 4);
        if !parole.is_empty() {
            let z = Rect::new(x0 + 6, q.y + 6, p.text_w(b.t[0], &parole) + 14, 18);
            if !c.via.is_empty() || !c.nuove.is_empty() {
                p.rrect(z, 9, fade(rgb(0x0B0D10), 225));
            }
            b.vero(p, Rect::new(z.x + 7, z.y, z.w, z.h), 0, &parole, if self.arm_notte(b, c) { rgb(0xFFFFFF) } else { b.ink }, false);
        }
    }
    fn arm_notte(&self, b: &Banco, c: &Cambio) -> bool {
        b.notte || !c.via.is_empty() || !c.nuove.is_empty()
    }

    fn ax(&self, t: u32) -> i32 {
        let (a, bar) = (self.arm.area, self.song.bar() as i64);
        a.x + ((t as i64 - self.arm.da as i64 * bar) * a.w as i64 / (self.arm.quante() as i64 * bar)) as i32
    }

    pub(super) fn pannello_accordi(&mut self, cx: &mut Ctx, p: &mut Painter, b: &Banco, r: Rect) {
        p.fill(r, b.carta);
        let (testa, corpo) = r.split_top(CAPO);
        let fine = self.schede(p, b, testa);
        // A destra: nomi o gradi, e provando un accordo il confronto con quello di prima.
        let mut x = r.r() - 14;
        if self.facile {
            self.testa_accordi(p, b, Rect::new(fine + 20, r.y, r.r() - fine - 20, CAPO), self.arm.prova.is_some());
            x = 0;
        } else if self.arm.prova.is_some() {
            let parola = crate::lang::tr("Differenza");
            let d = Rect::new(x - p.text_w(b.t[2], parola) - 22, r.y + 4, p.text_w(b.t[2], parola) + 22, 24);
            p.rrect(d, 8, if self.arm.sola { b.incavo } else { b.linea });
            p.center_ex(d, b.t[2], parola, if self.arm.sola { b.ink2 } else { b.ink }, Face::Ui, Weight::Regular);
            self.zone.push((d, Zona::Armo(Cosa::Differenza)));
            let parole = [(None, crate::lang::tr("Prima")), (None, crate::lang::tr("Dopo"))];
            let w: i32 = parole.iter().map(|v| p.text_w(b.t[2], v.1) + 26).sum();
            x = d.x - 8 - w;
            for q in b.gruppo(p, cx.icons, Rect::new(x, d.y, w, 24), &parole, !self.arm.prima as usize) {
                self.zone.push((q, Zona::Armo(Cosa::PrimaDopo)));
            }
            x -= 12;
        }
        let parole = [(None, crate::lang::tr("Nomi")), (None, crate::lang::tr("Gradi"))];
        let w: i32 = parole.iter().map(|v| p.text_w(b.t[2], v.1) + 26).sum();
        if x - w > fine + 20 {
            x -= w;
            let zone = b.gruppo(p, cx.icons, Rect::new(x, r.y + 4, w, 24), &parole, self.arm.gradi as usize);
            self.zone.extend(zone.into_iter().zip([false, true]).map(|(q, g)| (q, Zona::Armo(Cosa::Nomi(g)))));
        }
        if x - 150 > fine {
            let t = b.tendina(p, cx.icons, Rect::new(x - 150, r.y, 134, CAPO), "Giri pronti");
            self.zone.push((t, Zona::Armo(Cosa::Giri)));
        }
        p.fill(Rect::new(corpo.x, corpo.y, corpo.w, corpo.h), b.incavo);
        if corpo.h < 120 {
            return;
        }
        let giri = if self.facile && corpo.w >= 860 { facile::GIRI_W } else { 0 };
        if giri > 0 {
            self.elenco_giri(p, b, Rect::new(corpo.x, corpo.y, giri - 1, corpo.h));
            p.fill(Rect::new(corpo.x + giri - 1, corpo.y, 1, corpo.h), b.giunto);
        }
        let corpo = Rect::new(corpo.x + giri, corpo.y, corpo.w - giri, corpo.h);
        let ruota = if corpo.w >= 520 { (corpo.h + 24).min(corpo.w * 2 / 5) } else { 0 };
        let q = Rect::new(corpo.x, corpo.y, corpo.w - ruota - (ruota > 0) as i32, corpo.h);
        self.quattro_voci(p, b, q);
        if ruota > 0 {
            p.fill(Rect::new(q.r(), q.y, 1, q.h), b.giunto);
            self.la_ruota(p, b, Rect::new(q.r() + 1, q.y, ruota, q.h));
        }
    }

    /// Le voci, da un accordo al prossimo: dritte dove la nota resta, in curva dove si muove. Il basso ha il suo spazio.
    fn quattro_voci(&mut self, p: &mut Painter, b: &Banco, r: Rect) {
        self.arm.area = r;
        let bar = self.song.bar();
        let (v0, v1) = (self.arm.da * bar, (self.arm.da + self.arm.quante()) * bar);
        let old = p.clip_to(r);
        p.fill(Rect::new(r.x, r.y, r.w, TESTA), b.carta);
        let vede = |l: &[Tratto]| {
            let i = l.iter().position(|x| x.1 > v0).unwrap_or(0).saturating_sub(1);
            i..l.iter().position(|x| x.0 >= v1).map_or(l.len(), |k| (k + 1).min(l.len())).max(i)
        };
        let scelto = self.tratto();
        let prova = self.arm.prova.as_ref();
        let ora = prova.filter(|_| !self.arm.prima).map_or((&self.arm.lista, &self.arm.voci), |p| (&p.lista, &p.voci));
        let sotto = prova.filter(|_| !self.arm.sola).map(|p| if self.arm.prima { (&p.lista, &p.voci) } else { (&self.arm.lista, &self.arm.voci) });
        // Le tre di sopra e il basso, ognuno nella sua fascia, alte quanto le note che si vedono.
        let hb = (r.h - TESTA) * 36 / 100;
        let tutte = || ora.1[vede(ora.0)].iter().chain(sotto.into_iter().flat_map(|s| s.1[vede(s.0)].iter()));
        let estremi = |k: core::ops::Range<usize>| {
            let v = tutte().flat_map(|v| v[k.clone()].iter().copied());
            v.fold((127, 0), |e, n| (n.min(e.0), n.max(e.1)))
        };
        let (su, giu) = (estremi(1..4), estremi(0..1));
        let alta = ((r.h - TESTA) / 14).clamp(8, 20);
        let posto = |n: u8, k: usize| {
            let ((lo, hi), y0, h) = if k == 0 { (giu, r.b() - hb, hb) } else { (su, r.y + TESTA, r.h - TESTA - hb) };
            let h = h - alta - 16;
            y0 + 8 + alta / 2 + if hi > lo { h * (hi - n.min(hi)) as i32 / (hi - lo) as i32 } else { h / 2 }
        };
        let vivo = self.scelto_vivo();
        if vivo {
            let x = self.ax(scelto.0);
            p.fill(Rect::new(x, r.y, self.ax(scelto.1) - x, r.h), fade(b.accento, 44));
        }
        p.fill(Rect::new(r.x, r.b() - hb, r.w, 1), b.riga);
        let tinta = FAMIGLIE[3];
        let nastro = |p: &mut Painter, (l, w): (&Vec<Tratto>, &Vec<[u8; 4]>), k: usize, c: Color| {
            // Il profilo del nastro: i punti di mezzo, poi un bordo in andata e l'altro in ritorno.
            let vede = vede(l);
            let mut mezzo: Vec<(f32, f32, f32, f32)> = Vec::new();
            for i in vede.clone() {
                let (x, y) = (self.ax(l[i].0) as f32, posto(w[i][k], k) as f32);
                match (i > vede.start).then(|| posto(w[i - 1][k], k) as f32) {
                    Some(y0) if y0 != y => {
                        let e = 15.0f32.min((self.ax(l[i].1) as f32 - x) / 3.0).min((x - self.ax(l[i - 1].0) as f32) / 3.0);
                        for j in 0..=12 {
                            let t = j as f32 / 12.0;
                            let (dx, dy) = (2.0 * e, (y - y0) * 6.0 * t * (1.0 - t));
                            let n = sqrtf(dx * dx + dy * dy).max(0.01);
                            mezzo.push((x - e + dx * t, y0 + (y - y0) * t * t * (3.0 - 2.0 * t), -dy / n, dx / n));
                        }
                    }
                    Some(_) => {}
                    None => mezzo.push((x, y, 0.0, 1.0)),
                }
                if i + 1 == vede.end {
                    mezzo.push((self.ax(l[i].1) as f32, y, 0.0, 1.0));
                }
            }
            let h = alta as f32 / 2.0;
            let pt = |m: &(f32, f32, f32, f32), h: f32| ((m.0 + m.2 * h - r.x as f32), (m.1 + m.3 * h - r.y as f32));
            let mut segs: Vec<Seg> = mezzo.iter().map(|m| pt(m, -h)).chain(mezzo.iter().rev().map(|m| pt(m, h))).map(|(x, y)| Seg::L(x, y)).collect();
            if let Some(Seg::L(x, y)) = segs.first().copied() {
                segs[0] = Seg::M(x, y);
                segs.push(Seg::Z);
                p.path(Rect::new(r.x, r.y, 1000, 1000), 1000.0, &segs, c);
            }
        };
        if let Some(s) = sotto {
            (0..4).for_each(|k| nastro(p, s, k, b.forte));
        }
        for k in 0..4 {
            nastro(p, ora, k, if k == 0 { tinta } else { mix(b.incavo, tinta, 205) });
        }
        // La nota scritta sulla sua striscia, e in testa ogni accordo con quello che dà.
        for i in vede(ora.0) {
            let (da, a, c) = ora.0[i];
            if a <= v0 {
                continue;
            }
            let (x, fine) = (self.ax(da), self.ax(a));
            if fine - x > 30 {
                for (k, &n) in ora.1[i].iter().enumerate() {
                    let y = posto(n, k);
                    b.vero(p, Rect::new(x.max(r.x) + 20, y - alta / 2, fine - x - 22, alta), 0, lettera(n), SCURO, k == 0);
                }
            }
            if i > 0 {
                p.fill(Rect::new(x, r.y + 8, 1, r.h - 8), b.linea);
            }
            let (qui, mia) = ((da..a).contains(&self.testina), da == scelto.0 && vivo);
            let largo = fine - x - 10;
            let mut tx = x + 9;
            if fine - x > 74 && da % bar == 0 {
                tx = b.testo(p, Rect::new(tx, r.y + 4, 30, 20), 0, &format!("{}", da / bar + 1), b.ink3, false) + 7;
            }
            let grande = if fine - x > 74 { b.t[2] * 17 / 13 } else { b.t[1] };
            let col = if mia && prova.is_some() { b.accento } else { b.ink };
            let nome = self.nome_accordo(&c);
            p.fit_raw(tx, r.y + 14 - grande * 5 / 8, grande, &nome, col, x + largo - tx + 8, Face::Ui, Weight::Bold);
            if fine - x > 74 {
                let era = prova.filter(|_| mia).map(|p| if self.arm.prima { p.c } else { scelto.2 });
                if let Some(e) = era {
                    let x = tx + p.width_raw(grande, &nome, Face::Ui, Weight::Bold) + 6;
                    b.vero(p, Rect::new(x, r.y + 5, fine - x - 4, 20), 0, &self.nome_accordo(&e), b.ink3, false);
                }
                b.testo(p, Rect::new(tx, r.y + 24, fine - tx - 4, 18), 0, dice(self.song.key, self.song.minor, &c), if qui { b.ink } else { b.ink3 }, false);
            }
        }
        let x = self.ax(self.testina);
        if (r.x..r.r()).contains(&x) {
            p.fill(Rect::new(x, r.y + TESTA, 1, r.h - TESTA), b.ink);
        }
        let mut zone = Vec::new();
        for &(da, a, _) in &self.arm.lista[vede(&self.arm.lista)] {
            zone.push((Rect::new(self.ax(da), r.y, self.ax(a) - self.ax(da), r.h).intersect(&r), Zona::Armo(Cosa::Accordo(da))));
        }
        for &(da, ..) in self.arm.lista[vede(&self.arm.lista)].iter().filter(|x| x.0 > 0) {
            zone.push((Rect::new(self.ax(da) - 4, r.y, 9, r.h).intersect(&r), Zona::Armo(Cosa::Confine(da))));
        }
        if let Gesto::Confine { dove, .. } = self.gesto {
            p.fill(Rect::new(self.ax(dove) - 1, r.y, 2, r.h), b.accento);
        }
        p.restore(old);
        self.zone.extend(zone);
    }

    /// Dove sta un accordo sulla ruota: il dodicesimo di giro, e se nell'anello dentro (i minori).
    fn sulla_ruota(&self, c: &Chord) -> (u8, bool) {
        let cima = if self.song.minor { self.song.key + 3 } else { self.song.key };
        let root = if c.minore() { c.root + 3 } else { c.root };
        ((root + 24 - cima % 12) % 12 * 7 % 12, c.minore())
    }
    /// E il contrario.
    fn dalla_ruota(&self, (k, dentro): (u8, bool)) -> Chord {
        let cima = if self.song.minor { self.song.key + 3 } else { self.song.key };
        let root = (cima + k * 7) % 12;
        if dentro { Chord { at: 0, root: (root + 9) % 12, q: 1 } } else { Chord { at: 0, root, q: 0 } }
    }

    /// La ruota delle quinte: gli accordi della tonalità stanno in uno spicchio, in alto. Il filo è il giro che si vede.
    fn la_ruota(&mut self, p: &mut Painter, b: &Banco, r: Rect) {
        let c = (r.cx(), r.cy());
        let g = (r.w.min(r.h) / 2 - 8) as f32;
        let (r1, r2) = (g * 0.71, g * 0.45);
        self.arm.ruota = (c.0, c.1, g as i32);
        p.fill(r, b.carta);
        p.circle(c.0, c.1, g as i32, b.incavo);
        // Lo spicchio di casa.
        let arco = |k0: f32, k1: f32, rag: f32| (0..=12).map(move |i| punto((g as i32, g as i32), k0 + (k1 - k0) * i as f32 / 12.0, rag));
        let mut segs: Vec<Seg> = arco(-1.5, 1.5, g).chain(arco(1.5, -1.5, r2)).map(|(x, y)| Seg::L(x, y)).collect();
        if let Seg::L(x, y) = segs[0] {
            segs[0] = Seg::M(x, y);
        }
        segs.push(Seg::Z);
        p.path(Rect::new(c.0 - g as i32, c.1 - g as i32, 2 * g as i32, 2 * g as i32), 2.0 * (g as i32) as f32, &segs, b.viva);
        for k in 0..12 {
            let (a, z) = (punto(c, k as f32 + 0.5, r2), punto(c, k as f32 + 0.5, g));
            p.seg((a.0 * 16.0) as i32, (a.1 * 16.0) as i32, (z.0 * 16.0) as i32, (z.1 * 16.0) as i32, 16, b.carta);
        }
        p.ring(c.0, c.1, r1 as i32, 1, b.carta);
        p.circle(c.0, c.1, r2 as i32, b.carta);
        let dove = |k: u8, dentro: bool| punto(c, k as f32, if dentro { (r1 + r2) / 2.0 } else { (g + r1) / 2.0 });
        // Il filo fra gli accordi che si vedono nel pannello.
        let bar = self.song.bar();
        let (v0, v1) = (self.arm.da * bar, (self.arm.da + self.arm.quante()) * bar);
        let giro = |l: &[Tratto]| l.iter().filter(|x| x.1 > v0 && x.0 < v1).map(|x| self.sulla_ruota(&x.2)).collect::<Vec<_>>();
        let filo = |p: &mut Painter, v: &[(u8, bool)], col: Color, w: i32| {
            let mut fatti: Vec<((u8, bool), (u8, bool))> = Vec::new();
            for w2 in v.windows(2) {
                let k = (w2[0].min(w2[1]), w2[0].max(w2[1]));
                if k.0 == k.1 || fatti.contains(&k) {
                    continue;
                }
                fatti.push(k);
                let (a, z) = (dove(k.0 .0, k.0 .1), dove(k.1 .0, k.1 .1));
                let m = ((a.0 + z.0) * 0.4 + c.0 as f32 * 0.2, (a.1 + z.1) * 0.4 + c.1 as f32 * 0.2);
                let q = |t: f32| {
                    let f = |a: f32, m: f32, z: f32| ((a * (1.0 - t) * (1.0 - t) + 2.0 * m * t * (1.0 - t) + z * t * t) * 16.0) as i32;
                    (f(a.0, m.0, z.0), f(a.1, m.1, z.1))
                };
                for i in 0..12 {
                    let (s, e) = (q(i as f32 / 12.0), q((i + 1) as f32 / 12.0));
                    p.seg(s.0, s.1, e.0, e.1, w, col);
                }
            }
        };
        let prova = self.arm.prova.as_ref();
        let vero = giro(&self.arm.lista);
        let nuovo = prova.map(|p| giro(&p.lista));
        let dopo = prova.is_some() && !self.arm.prima;
        if !dopo || !self.arm.sola {
            filo(p, &vero, if dopo { b.forte } else { b.ink3 }, if dopo { 16 } else { 28 });
        }
        if let Some(n) = nuovo.as_ref().filter(|_| dopo) {
            filo(p, n, b.accento, 28);
        }
        let scelto = self.tratto();
        let adesso = self.arm.lista.iter().find(|x| (x.0..x.1).contains(&self.testina)).map(|x| if dopo && x.0 == scelto.0 { prova.unwrap().c } else { x.2 });
        let attivo = if dopo { prova.unwrap().c } else { scelto.2 };
        let rag = (g * 0.13) as i32;
        for k in 0..12u8 {
            for dentro in [false, true] {
                let (x, y) = dove(k, dentro);
                let (x, y) = (x as i32, y as i32);
                let q = Rect::new(x - rag - 6, y - rag, 2 * rag + 12, 2 * rag);
                let qui = (k, dentro);
                let mio = self.scelto_vivo() && self.sulla_ruota(&attivo) == qui;
                let suona = adesso.filter(|a| self.sulla_ruota(a) == qui);
                let nel = vero.contains(&qui) || nuovo.as_ref().is_some_and(|n| n.contains(&qui));
                let casa = k.min(12 - k) < 2;
                let mut col = if casa || p.tocco(q) > 0 { b.ink } else { b.ink3 };
                let mut nome = self.dalla_ruota(qui).scritto();
                if mio {
                    p.circle(x, y, rag, b.accento);
                    (col, nome) = (b.su_accento, attivo.scritto());
                } else if let Some(a) = suona {
                    p.circle(x, y, rag, b.ink);
                    (col, nome) = (b.carta, a.scritto());
                } else if nel {
                    p.circle(x, y, rag, if casa { b.viva } else { b.incavo });
                    p.ring(x, y, rag, 1, b.ink3);
                }
                let k = if dentro || nome.chars().count() > 4 { 0 } else { 1 };
                in_mezzo(p, q, b.t[k], &nome, col, false);
            }
        }
        let grande = b.t[2] * 20 / 13;
        let m = Rect::new(c.0 - r2 as i32 + 4, c.1 - 24, 2 * r2 as i32 - 8, 26);
        in_mezzo(p, m, grande, lettera(self.song.key), b.ink, true);
        p.center_ex(Rect::new(m.x, m.b() + 2, m.w, 18), b.t[1], if self.song.minor { "minore" } else { "maggiore" }, b.ink3, Face::Ui, Weight::Regular);
        self.zone.push((r, Zona::Armo(Cosa::Ruota)));
        self.zone.push((Rect::new(m.x, m.y - 4, m.w, 52), Zona::Tono));
    }

    /// Il pannello di lato, mentre si lavora sugli accordi.
    pub(super) fn lato_accordo(&mut self, cx: &mut Ctx, p: &mut Painter, b: &Banco, r: Rect) {
        let (da, a, era) = self.tratto();
        let bar = self.song.bar();
        let (x, w) = (r.x + 16, r.w - 32);
        let old = p.clip_to(r);
        let mut zone = Vec::new();
        let mut y = r.y;
        let prova = self.arm.prova.as_ref();
        let c = prova.map_or(era, |p| p.c);
        b.vero(p, Rect::new(x, y, w, 30), 2, &c.scritto(), b.ink, true);
        let (bt, mv, _) = self.song.bbt(da);
        b.destra(p, Rect::new(x + 60, y, w - 60, 30), 1, &format!("{} {bt}{}", crate::lang::tr("battuta"), if mv > 1 { format!(".{mv}") } else { String::new() }), b.ink3);
        y += 30;
        let nome = |p: &mut Painter, y: i32, s: &str| _ = b.testo(p, Rect::new(x, y, w, 26), 1, s, b.ink2, false);
        if prova.is_some() {
            nome(p, y, "Al posto di");
            let s = era.scritto();
            let l = p.width_raw(b.t[1], &s, Face::Ui, Weight::Regular);
            b.vero(p, Rect::new(r.r() - 16 - l, y, l + 1, 26), 1, &s, b.ink, false);
            y += 26;
        }
        nome(p, y, "Tipo");
        zone.push((b.tendina(p, cx.icons, Rect::new(x + 50, y, w - 50, 26), TIPI[c.q as usize % TIPI.len()]), Zona::Armo(Cosa::Tipo)));
        y += 26;
        nome(p, y, "Grado");
        let grado = roman(self.song.key, self.song.minor, &c).unwrap_or_else(|| crate::lang::tr("fuori tonalità").into());
        let l = p.width_raw(b.t[1], &grado, Face::Ui, Weight::Regular);
        b.vero(p, Rect::new(r.r() - 16 - l, y, l + 1, 26), 1, &grado, b.ink, false);
        y += 26;
        nome(p, y, "Dura");
        let mov = (a - da) / self.song.beat();
        b.destra(p, Rect::new(x + 50, y, w - 50, 26), 1, &if (a - da) == bar { crate::lang::tr("1 battuta").into() } else { format!("{mov} mov.") }, b.ink);
        y += 32;
        // Le sue quattro note sui tasti.
        let i = self.arm.lista.iter().position(|x| x.0 == da).unwrap_or(0);
        let mie = prova.map_or(&self.arm.voci, |p| &p.voci).get(i).copied().unwrap_or_default();
        let (bianco, nero) = vivo::avorio(b);
        let tasti: Vec<u8> = (36..84).collect();
        let largo = w as f32 / 28.0;
        for e_nero in [false, true] {
            for &k in tasti.iter().filter(|k| matches!(*k % 12, 1 | 3 | 6 | 8 | 10) == e_nero) {
                let j = (vivo::bianchi(k as i32) - vivo::bianchi(36)) as f32;
                let col = if mie.contains(&k) { b.accento } else if e_nero { nero } else { bianco };
                let (x0, x1) = if e_nero { (j * largo - largo * 0.3, j * largo + largo * 0.3) } else { (j * largo, (j + 1.0) * largo - 1.0) };
                p.fill(Rect::new(x + x0 as i32, y, (x1 as i32 - x0 as i32).max(3), if e_nero { 26 } else { 44 }), col);
            }
        }
        y += 56;
        p.fill(Rect::new(r.x, y, r.w, 1), b.giunto);
        y += 4;
        b.testo(p, Rect::new(x, y, w, 30), 1, "Chi lo segue", b.ink, true);
        y += 30;
        let fondo = r.b() - if prova.is_some() { 100 } else { 0 };
        for (t, tr) in self.song.tracks.iter().enumerate() {
            let canta = tr.kind == Suona::Audio;
            if !canta && !tr.accorda() || y + 36 > fondo {
                continue;
            }
            let (seg, col) = vista::aspetto(tr);
            draw_sym(p, cx.icons, seg, Rect::new(x, y + 9, 15, 15), col);
            let dice = if canta { crate::lang::tr("Registrata, non si tocca").into() } else { prova.map_or_else(String::new, |p| dice_cambio(&p.cambi[t], tr.patch().cat == 4)) };
            let q = if dice.is_empty() { Rect::new(x + 24, y, w - 100, 34) } else { Rect::new(x + 24, y + 1, w - 100, 18) };
            b.vero(p, q, 1, &tr.name, b.ink, false);
            b.vero(p, Rect::new(q.x, y + 17, w - 24 - if canta { 0 } else { 76 }, 16), 0, &dice, b.ink3, false);
            if !canta {
                zone.push((b.tendina(p, cx.icons, Rect::new(r.r() - 16 - 110, y, 110, 34), SEGUE[tr.segue as usize % 3]), Zona::Armo(Cosa::Segue(t))));
            }
            y += 36;
        }
        y += 6;
        if y + 60 < fondo {
            p.fill(Rect::new(r.x, y, r.w, 1), b.giunto);
            y += 4;
            b.testo(p, Rect::new(x, y, w, 30), 1, "Riconosci", b.ink, true);
            y += 30;
            nome(p, y, "Da una traccia");
            zone.push((b.tendina(p, cx.icons, Rect::new(x + 90, y, w - 90, 26), "Scegli"), Zona::Armo(Cosa::Da)));
            y += 26;
            if y + 26 < fondo {
                nome(p, y, "Dalla tastiera");
                let punto = Rect::new(r.r() - 24, y + 9, 8, 8);
                if self.a_tasti() { p.rrect(punto, 4, b.accento) } else { p.stroke(punto, 4, 1, b.ink3) }
                zone.push((Rect::new(x, y, w, 26), Zona::Armo(Cosa::Tastiera)));
            }
        }
        if prova.is_some() {
            p.fill(Rect::new(r.x, fondo, r.w, 100), b.carta);
            p.fill(Rect::new(r.x, fondo, r.w, 1), b.giunto);
            let (q, z) = (Rect::new(x, fondo + 14, w, 32), Rect::new(x, fondo + 54, w, 32));
            p.rrect(q, 8, b.accento);
            p.center_ex(q, b.t[2], "Metti qui", b.su_accento, Face::Ui, Weight::Bold);
            p.nome(q, "Metti qui · Invio");
            p.rrect(z, 8, b.incavo);
            p.stroke(z, 8, 1, b.linea);
            let s = format!("{} {}", crate::lang::tr("Al posto di ogni"), era.scritto());
            in_mezzo(p, z, b.t[2], &s, b.ink, false);
            zone.extend([(q, Zona::Armo(Cosa::Metti)), (z, Zona::Armo(Cosa::Ovunque))]);
        }
        p.restore(old);
        self.zone.extend(zone);
    }

    // ------------------------------------------------------------ la mano

    pub(super) fn giu_accordi(&mut self, z: Cosa, r: Rect, x: i32, y: i32, clicks: u8) {
        let sotto = |v: Vec<MenuItem>| Some(Chiede::Menu(v, r.x, r.b() + 4));
        match z {
            Cosa::Scheda(k) => {
                (self.rullo.scheda, self.rullo.fuoco) = (k, true);
                if k == 1 {
                    self.conta_accordi();
                    self.scegli_accordo(self.arm.lista.iter().find(|x| (x.0..x.1).contains(&self.testina)).map_or(0, |x| x.0));
                }
            }
            Cosa::Nomi(g) => self.arm.gradi = g,
            Cosa::PrimaDopo => {
                self.arm.prima ^= true;
                self.motore.vecchio = true;
            }
            Cosa::Differenza => self.arm.sola ^= true,
            Cosa::Accordo(at) => {
                self.scegli_accordo(at);
                let c = self.arm.prova.as_ref().filter(|_| !self.arm.prima).map_or(self.tratto().2, |p| p.c);
                self.senti_accordo(&c);
            }
            Cosa::Confine(at) => self.gesto = Gesto::Confine { at, dove: at },
            Cosa::Ruota => {
                let (cx, cy, g) = self.arm.ruota;
                let g = g as f32;
                let lontano = |k: u8, dentro: bool| {
                    let (a, b) = punto((cx, cy), k as f32, if dentro { g * 0.58 } else { g * 0.855 });
                    ((a - x as f32) * (a - x as f32) + (b - y as f32) * (b - y as f32)) as i32
                };
                let posti = (0..12u8).flat_map(|k| [(k, false), (k, true)]);
                let Some(q) = posti.min_by_key(|q| lontano(q.0, q.1)).filter(|q| lontano(q.0, q.1) < (g * g / 16.0) as i32) else { return };
                // Lo stesso posto tiene il tipo che si era scelto.
                let c = self.arm.prova.as_ref().map(|p| p.c).filter(|c| self.sulla_ruota(c) == q).unwrap_or_else(|| self.dalla_ruota(q));
                if clicks == 2 && self.arm.prova.is_some() {
                    return self.metti_provato(false);
                }
                self.prova_accordo(c);
                self.senti_accordo(&c);
            }
            Cosa::Tipo => {
                let q = self.arm.prova.as_ref().map_or(self.tratto().2, |p| p.c).q;
                self.chiede = sotto(TIPI.iter().enumerate().map(|(i, t)| MenuItem::new(t, "", TIPO + i as u16).on(i == q as usize)).collect());
            }
            Cosa::Segue(t) => {
                self.arm.chi = t;
                self.chiede = sotto(SEGUE.iter().enumerate().map(|(i, s)| MenuItem::new(s, "", SEGUI + i as u16).on(i == self.song.tracks[t].segue as usize)).collect());
            }
            Cosa::Giri => self.chiede = sotto(self.voci_giri()),
            Cosa::Da => self.chiede = sotto(self.song.tracks.iter().enumerate().take(63).filter(|t| t.1.accorda() && !t.1.regions.is_empty()).map(|(t, k)| MenuItem::vera(k.name.clone(), DA + t as u16)).collect()),
            Cosa::Tastiera => {
                self.traccia = self.chi_accorda().unwrap_or(self.traccia);
                self.dal_vivo(!self.dita.su);
            }
            Cosa::Metti => self.metti_provato(false),
            Cosa::Ovunque => self.metti_provato(true),
            Cosa::Lascia => _ = self.lascia_prova(),
        }
    }
    pub(super) fn tira_confine(&mut self, x: i32) {
        if let Gesto::Confine { at, .. } = self.gesto {
            let (a, bar) = (self.arm.area, self.song.bar() as i64);
            let t = self.arm.da as i64 * bar + (x - a.x) as i64 * self.arm.quante() as i64 * bar / a.w.max(1) as i64;
            self.gesto = Gesto::Confine { at, dove: self.song.aggancia(t, self.song.beat()) };
        }
    }
    pub(super) fn su_confine(&mut self, at: u32, dove: u32) {
        if at != dove {
            self.arm.scelto = dove;
            self.su_accordi(|s| s.sposta_accordo(at, dove));
        } else {
            self.scegli_accordo(at);
        }
    }
    pub(super) fn rotella_accordi(&mut self, d: i32) {
        self.arm.da = (self.arm.da as i64 - d.signum() as i64).clamp(0, self.lungo() as i64 - 2) as u32;
    }

    /// Un tasto mentre si lavora sugli accordi; falso se non è suo.
    pub(super) fn tasto_accordi(&mut self, k: Key, m: Mods) -> bool {
        if !self.con_accordi() || !self.rullo.fuoco || m.cmd() || m.alt {
            return false;
        }
        match k {
            Key::Enter if self.arm.prova.is_some() => self.metti_provato(m.shift),
            Key::Esc => return self.lascia_prova(),
            Key::Left | Key::Right => {
                let (da, i) = (self.tratto().0, self.arm.lista.iter());
                let v = if k == Key::Left { i.rev().find(|x| x.0 < da) } else { i.clone().find(|x| x.0 > da) };
                if let Some(at) = v.map(|x| x.0) {
                    self.scegli_accordo(at);
                    self.vai(at);
                }
            }
            Key::Delete | Key::Backspace => self.verbo_accordi(VIA_ACCORDO),
            Key::Char('t') => self.verbo_accordi(DUE),
            Key::Char('+' | '=') => self.arm.quante = (self.arm.quante() / 2).max(2),
            Key::Char('-') => self.arm.quante = (self.arm.quante() * 2).min(32),
            _ => return false,
        }
        true
    }

    /// Gli accordi di ogni giro pronto, in questa tonalità.
    pub(super) fn nomi_giri(&self) -> Vec<String> {
        let d = diatonic(self.song.key, self.song.minor);
        GIRI.iter().map(|g| (if self.song.minor { g.2 } else { g.1 }).map(|k| self.nome_accordo(&d[k as usize])).join("  ")).collect()
    }
    fn voci_giri(&self) -> Vec<MenuItem> {
        self.nomi_giri().iter().enumerate().map(|(i, v)| MenuItem::vera(format!("{}:  {v}", crate::lang::tr(GIRI[i].0)), GIRO + i as u16)).collect()
    }
    /// Le voci sugli accordi, nel menu e col tasto destro.
    pub(super) fn menu_accordi(&self) -> Vec<MenuItem> {
        let (su, prova) = (self.con_accordi(), self.arm.prova.is_some());
        let mut v = vec![
            MenuItem::new("Metti l'accordo provato", "Invio", METTI).enabled(prova), MenuItem::new("Mettilo al posto di tutti quelli uguali", "Maiusc+Invio", OVUNQUE).enabled(prova), MenuItem::sep(),
            MenuItem::new("Dividi l'accordo a metà", "T", DUE).enabled(su), MenuItem::new("Elimina l'accordo", "Canc", VIA_ACCORDO).enabled(su), MenuItem::sep(),
        ];
        v.extend(self.voci_giri().into_iter().map(|m| m.enabled(su)));
        v
    }
    pub(super) fn verbo_accordi(&mut self, id: u16) {
        let (da, _, era) = self.tratto();
        match id {
            ACCORDI => {
                let su = self.con_accordi();
                self.rullo.su = !su;
                if !su {
                    self.giu_accordi(Cosa::Scheda(1), Rect::default(), 0, 0, 1);
                }
                self.rullo.fuoco = !su;
            }
            TIPO..METTI => {
                let c = Chord { q: (id - TIPO) as u8, ..self.arm.prova.as_ref().map_or(era, |p| p.c) };
                self.prova_accordo(c);
            }
            METTI | OVUNQUE => self.metti_provato(id == OVUNQUE),
            DUE => {
                let mut nuovo = None;
                self.su_accordi(|s| nuovo = s.dividi_accordo(da));
                nuovo.into_iter().for_each(|n| self.scegli_accordo(n));
            }
            VIA_ACCORDO => self.su_accordi(|s| s.togli_accordo(da)),
            GIRO..=4578 => {
                // Sulla sezione dov'è l'accordo scelto, o sulle quattro battute da lì.
                let (bar, b) = (self.song.bar(), da / self.song.bar());
                let s = self.song.markers.iter().find(|m| (m.at..m.at + m.len).contains(&b)).map_or((b, b + 4), |m| (m.at, m.at + m.len));
                self.su_accordi(|k| k.metti_giro(s.0 * bar, s.1 * bar, (id - GIRO) as usize));
            }
            SEGUI..GRADI => {
                let (t, v) = (self.arm.chi, (id - SEGUI) as u8);
                self.cambia(|s| s.tracks.get_mut(t).into_iter().for_each(|k| k.segue = v));
            }
            DA..=FINE if ((id - DA) as usize) < self.song.tracks.len() => self.su_accordi(|s| s.accordi_da((id - DA) as usize)),
            _ => {}
        }
    }
}

impl Armonia {
    pub fn provato(&self) -> Option<&Song> {
        self.prova.as_ref().filter(|_| !self.prima).map(|p| &p.song)
    }
    fn quante(&self) -> u32 {
        if self.quante == 0 { 8 } else { self.quante }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::Event;

    /// La ruota prova senza scrivere, Invio scrive, Annulla torna; i confini si tirano; tre tasti suonati sono un accordo.
    #[test]
    fn si_prova_e_poi_si_mette() {
        let mut d = crate::Desk::new(1680, 1050, 256);
        let id = d.open(AppKind::Diapason, None);
        d.app_of(id).unwrap().modello(1, 0);
        d.settle();
        fn io(d: &mut crate::Desk, id: u32) -> &mut Diapason {
            d.frame(&mut vec![0; (d.dw * d.dh) as usize], d.dw as usize);
            unsafe { &mut *(d.app_of(id).unwrap().as_mut() as *mut dyn App as *mut Diapason) }
        }
        fn dove(d: &mut crate::Desk, id: u32, c: Cosa) -> Rect {
            io(d, id).zone.iter().rev().find(|z| z.1 == Zona::Armo(c)).unwrap_or_else(|| panic!("{c:?} si vede")).0
        }
        let nomi = |d: &mut crate::Desk, da: usize| io(d, id).song.accordi()[da..da + 3].iter().map(|x| x.2.scritto()).collect::<Vec<_>>();
        let (no, ctrl) = (Mods::NONE, Mods { ctrl: true, ..Mods::NONE });
        io(&mut d, id).motore = suona::tests::diretta();
        let intero = io(&mut d, id).song.clone();
        let bar = intero.bar();
        d.key(Key::Char('a'), no);
        assert!(io(&mut d, id).con_accordi() && io(&mut d, id).rullo.fuoco);
        // Dal righello si sceglie il Do della battuta 17; sulla ruota si tocca La minore: si sente e si vede, il brano è lo stesso.
        let z = dove(&mut d, id, Cosa::Accordo(16 * bar));
        d.click(z.cx(), z.cy());
        assert_eq!((io(&mut d, id).tratto().0, nomi(&mut d, 15)), (16 * bar, vec!["Mi m".into(), String::from("Do"), "Sol".into()]));
        let a = io(&mut d, id);
        let (cx, cy, g) = a.arm.ruota;
        let q = punto((cx, cy), 11.0, g as f32 * 0.58);
        d.event(Event::Motion(q.0 as i32 - d.mx, q.1 as i32 - d.my));
        d.event(Event::Button { left: true, right: false, middle: false });
        let a = io(&mut d, id);
        assert_eq!((a.motore.giu().count_ones(), a.arm.prova.as_ref().map(|p| p.c.scritto())), (4, Some("La m".into())));
        d.event(Event::Button { left: false, right: false, middle: false });
        let a = io(&mut d, id);
        assert!(a.motore.giu() == 0 && a.song == intero && a.provato().is_some_and(|s| *s != intero));
        let p = a.arm.prova.as_ref().unwrap();
        assert_eq!((dice_cambio(&p.cambi[2], true), dice_cambio(&p.cambi[0], false)), ("Do → La".into(), String::new()));
        // Prima: si torna a sentire il Do, senza lasciare la prova. Esc la lascia.
        let z = dove(&mut d, id, Cosa::PrimaDopo);
        d.click(z.cx(), z.cy());
        assert!(io(&mut d, id).provato().is_none() && io(&mut d, id).arm.prova.is_some());
        d.key(Key::Esc, no);
        assert!(io(&mut d, id).arm.prova.is_none());
        // Due clic lo mettono; Annulla riporta anche le note.
        d.double_click(q.0 as i32, q.1 as i32);
        assert_eq!((nomi(&mut d, 15)[1].clone(), io(&mut d, id).song.tracks[2] != intero.tracks[2]), ("La m".into(), true));
        d.key(Key::Char('z'), ctrl);
        assert!(io(&mut d, id).song == intero);
        // Diviso a metà, il confine un movimento più in là; poi via.
        d.key(Key::Char('t'), no);
        assert_eq!(io(&mut d, id).tratto().0, 16 * bar + bar / 2);
        let (z, mov) = (dove(&mut d, id, Cosa::Confine(16 * bar + bar / 2)), io(&mut d, id).ax(TPQ) - io(&mut d, id).ax(0));
        d.drag_mouse(z.cx(), z.cy(), z.cx() + mov, z.cy());
        assert_eq!(io(&mut d, id).song.accordi()[17].0, 16 * bar + 3 * TPQ);
        d.key(Key::Delete, no);
        (0..3).for_each(|_| d.key(Key::Char('z'), ctrl));
        assert!(io(&mut d, id).song == intero);
        // Dal vivo: Re, Fa diesis, La giù insieme si provano al posto suo, e Invio li mette.
        let z = dove(&mut d, id, Cosa::Tastiera);
        d.click(z.cx(), z.cy());
        assert_eq!((io(&mut d, id).a_tasti(), io(&mut d, id).traccia), (true, 3));
        d.settle();
        ['s', 't', 'h'].into_iter().for_each(|c| d.event(Event::Key(Key::Char(c), no)));
        let ora = d.now + 16;
        d.tick(ora);
        assert_eq!(io(&mut d, id).arm.prova.as_ref().map(|p| p.c.scritto()), Some("Re".into()));
        ['s', 't', 'h'].into_iter().for_each(|c| d.event(Event::KeyUp(Key::Char(c))));
        assert_eq!((io(&mut d, id).tratto().0, io(&mut d, id).arm.prova.is_some()), (16 * bar, true));
        d.key(Key::Enter, no);
        assert_eq!(nomi(&mut d, 15)[1], "Re");
        // Chi non lo segue lo dice il suo menu; un giro pronto riempie il ritornello.
        let z = dove(&mut d, id, Cosa::Segue(2));
        d.click(z.cx(), z.cy());
        d.menu_action(SEGUI + 2);
        d.menu_action(GIRO);
        let s = &io(&mut d, id).song;
        assert_eq!((s.tracks[2].segue, s.accordi()[12..17].iter().map(|x| x.2.scritto()).collect::<Vec<_>>().join(" ")), (2, "Sol Re Mi m Do Sol".into()));
    }
}
