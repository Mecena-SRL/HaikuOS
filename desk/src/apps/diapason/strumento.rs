//! Il pannello «Suono»: lo strumento della traccia, disegnato con le misure vere e da suonare col puntatore; a sinistra
//! che suono è, a destra quattro manopole che dicono com'è il suono. Mentre il brano va, si vede che cosa sta suonando.
use super::*;
use crate::banco::{Banco, CAPO};
use crate::geom::{fade, mix, rgb, Color};
use crate::raster::Seg;
use crate::text::{Face, Weight};
use suite::diapason::sound::{Knob, Voice};
use suite::diapason::{musicisti::{tamburo, TAMBURI}, name, studio::{chord_at, diatonic, Chord}, Note, Track};

/// Le voci del menu, da qui in poi.
pub(super) const SUONI: u16 = 4744;

const ELENCO: i32 = 210;
const MANOPOLE: i32 = 230;
const ALTO: i32 = 34;
const SCURO: Color = rgb(0x0E141C);

/// Che cosa si preme.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Cosa {
    Patch(u16),
    Elenco,
    /// Uno degli otto accordi pronti, una corda da pizzicare (dalla più grave), una manopola.
    Accordo(u8),
    Corda(u8),
    Manopola(u8),
}

#[derive(Default)]
pub(super) struct Strumento {
    /// Le note del pezzo che sta suonando, lette una volta.
    di: Option<(u32, Pezzo)>,
    note: Vec<Note>,
    /// L'accordo scelto, e che nota ne fa ogni corda (0: non suona).
    scelto: Option<u8>,
    corde: Vec<u8>,
    /// La corda sotto il puntatore, mentre le si passa sopra.
    corda: Option<u8>,
    giu: i32,
}

/// Uno strumento a corde: le corde a vuoto dalla più grave, quanti tasti, quanto manico si vede, dove comincia il corpo e
/// dove finisce la tastiera (in tasti), mezza altezza al capotasto e al dodicesimo tasto, quanto ingrossano le corde.
struct Manico {
    vuote: &'static [u8],
    tasti: i32,
    vista: f32,
    attacco: f32,
    fine: f32,
    alto: (f32, f32),
    grossa: f32,
    corpo: Corpo,
}
#[derive(PartialEq)]
enum Corpo {
    Buca,
    Pickup,
    Effe,
}
const CHITARRA: Manico = Manico { vuote: &[40, 45, 50, 55, 59, 64], tasti: 19, vista: 0.86, attacco: 14.0, fine: 20.0, alto: (78.0, 98.0), grossa: 0.38, corpo: Corpo::Buca };
const ELETTRICA: Manico = Manico { tasti: 21, attacco: 17.0, fine: 21.5, corpo: Corpo::Pickup, ..CHITARRA };
const BASSO: Manico = Manico { vuote: &[28, 33, 38, 43], tasti: 20, vista: 0.86, attacco: 17.0, fine: 20.5, alto: (62.0, 84.0), grossa: 1.0, corpo: Corpo::Pickup };
const VIOLINO: Manico = Manico { vuote: &[55, 62, 69, 76], tasti: 0, vista: 1.09, attacco: 8.4, fine: 28.0, alto: (56.0, 80.0), grossa: 0.5, corpo: Corpo::Effe };
const VIOLONCELLO: Manico = Manico { vuote: &[36, 43, 50, 57], ..VIOLINO };

/// La metà, tante volte quante ottave: 2 alla meno `v`.
fn meta(v: f32) -> f32 {
    let (i, f) = (v as i32, v - v as i32 as f32);
    let x = -f * core::f32::consts::LN_2;
    (1.0 + x * (1.0 + x * (0.5 + x * (1.0 / 6.0 + x * (1.0 / 24.0 + x / 120.0))))) / (1 << i) as f32
}

/// Come si suona il suono di una traccia.
enum Come {
    Corde(&'static Manico),
    Tasti,
    Colpi,
    Voce,
}

impl Manico {
    /// Dove sta il tasto `n`, da 0 al capotasto verso 1 al ponte.
    fn tasto(n: f32) -> f32 {
        1.0 - meta(n / 12.0)
    }
    /// Che nota fa ogni corda per l'accordo `c`, 0 se tace.
    fn presa(&self, c: &Chord) -> Vec<u8> {
        if self.vuote.len() == 6 {
            return c.corde().into();
        }
        let nota = |i: u8| (c.root + i) % 12;
        let sopra = |v: u8, n: u8| v + (n + 12 - v % 12) % 12;
        if self.corpo == Corpo::Pickup {
            // Il basso prende fondamentale, quinta e ottava, dalla corda grave se la mano ci arriva senza spostarsi.
            let (r, q) = (sopra(28, c.root), c.intervals()[2]);
            return if r - 28 <= 4 { vec![r, r + q, r + 12, 0] } else { let r = sopra(33, c.root); vec![0, r, r + q, r + 12] };
        }
        self.vuote.iter().map(|&v| c.intervals().iter().map(|&i| sopra(v, nota(i))).min().unwrap_or(v)).collect()
    }
}

fn come(tr: &Track) -> Come {
    match (tr.kind, tr.patch().cat, tr.patch().voice) {
        (Suona::Audio, ..) => Come::Voce,
        (Suona::Drummer, ..) | (_, 7, _) => Come::Colpi,
        (_, 3, Voice::Guitar(2)) => Come::Corde(&ELETTRICA),
        (_, 3, _) => Come::Corde(&CHITARRA),
        (_, 4, Voice::Guitar(_)) => Come::Corde(&BASSO),
        (_, 5, _) if tr.patch().name == "Violoncello" => Come::Corde(&VIOLONCELLO),
        (_, 5, _) if tr.patch().name != "Arpa" => Come::Corde(&VIOLINO),
        _ => Come::Tasti,
    }
}

/// Il nome di una manopola e cinque parole per dove sta: niente numeri, e niente parole da tecnici.
fn parole(k: Knob) -> (&'static str, [&'static str; 5]) {
    match k {
        Knob::Tone | Knob::Bright | Knob::Cutoff => ("Luce", ["scura", "morbida", "giusta", "chiara", "brillante"]),
        Knob::Comp => ("Corpo", ["leggero", "asciutto", "giusto", "pieno", "compatto"]),
        Knob::Sustain => ("Durata", ["secca", "corta", "giusta", "lunga", "infinita"]),
        Knob::Chorus => ("Ampiezza", ["stretta", "raccolta", "giusta", "larga", "enorme"]),
        Knob::Drive => ("Grinta", ["pulita", "calda", "ruvida", "sporca", "feroce"]),
        Knob::Crush => ("Grana", ["liscia", "sottile", "ruvida", "grossa", "a pezzi"]),
        Knob::Reso => ("Timbro", ["liscio", "dolce", "deciso", "nasale", "acido"]),
        Knob::Attack => ("Attacco", ["subito", "rapido", "morbido", "lento", "da lontano"]),
        Knob::Release => ("Coda", ["secca", "corta", "giusta", "lunga", "infinita"]),
        Knob::Tremolo => ("Tremolo", ["fermo", "appena", "ondeggia", "trema", "tantissimo"]),
        Knob::Room => ("Sala", ["niente", "poca", "media", "grande", "una chiesa"]),
        Knob::Echo => ("Eco", ["niente", "appena", "un po'", "tanta", "tantissima"]),
    }
}
/// La parola che dice dove sta la manopola: agli estremi solo quando ci è davvero.
fn parola(k: Knob, v: u8) -> &'static str {
    parole(k).1[match v { 0..=7 => 0, 8..=35 => 1, 36..=64 => 2, 65..=92 => 3, _ => 4 }]
}

fn senza_ottava(k: u8) -> String {
    name(k).trim_end_matches(|c: char| c.is_ascii_digit() || c == '-').into()
}

impl Diapason {
    /// Si sta guardando lo strumento.
    pub(super) fn con_strumento(&self) -> bool {
        self.momento == 0 && self.rullo.su && self.rullo.scheda == 3
    }
    /// Gli accordi che stanno bene in questa tonalità, dal più di casa, e in fondo due a sorpresa.
    fn pronti(&self) -> [Chord; 8] {
        let s = &self.song;
        let mut v = diatonic(s.key, s.minor).into_iter().filter(|c| c.q != 6);
        let nuovo = |d: u8, q: u8| Chord { at: 0, root: (s.key + d) % 12, q };
        core::array::from_fn(|i| match (i, s.minor) {
            (6, false) => nuovo(10, 0),
            (7, false) => nuovo(5, 1),
            (6, true) => nuovo(5, 0),
            (7, true) => nuovo(7, 0),
            _ => v.next().unwrap_or(nuovo(0, 0)),
        })
    }
    /// L'accordo sotto le dita: quello del brano mentre va, se no quello scelto, se no quello dov'è la testina.
    fn sotto_le_dita(&self) -> Chord {
        let qui = chord_at(&self.song, self.testina);
        if self.motore.suona() { qui } else { self.sn.scelto.map_or(qui, |i| self.pronti()[i as usize % 8]) }
    }
    /// Le note che la traccia `t` sta suonando: quelle sotto le dita, e quelle del brano.
    fn suonanti(&mut self, t: usize) -> u128 {
        let mut v = if self.dita_su(t) { self.motore.giu() } else { 0 };
        let at = self.testina;
        let Some(i) = self.song.tracks[t].regions.iter().position(|r| self.motore.suona() && (r.at..r.end()).contains(&at)) else { return v };
        if self.sn.di != Some((self.versione, (t, i))) {
            (self.sn.note, self.sn.di) = (self.song.suonate((t, i)), Some((self.versione, (t, i))));
        }
        let ora = at - self.song.tracks[t].regions[i].at;
        for n in self.sn.note.iter().filter(|n| (n.at..n.end().max(n.at + TPQ / 6)).contains(&ora)) {
            v |= 1 << n.key;
        }
        v
    }

    // ------------------------------------------------------------ il disegno

    pub(super) fn pannello_suono(&mut self, cx: &mut Ctx, p: &mut Painter, b: &Banco, r: Rect) {
        p.fill(r, b.carta);
        let (testa, corpo) = r.split_top(CAPO);
        let fine = self.schede(p, b, testa);
        let t = self.traccia;
        let Some(tr) = self.song.tracks.get(t).cloned() else { return };
        let col = vista::aspetto(&tr).1;
        let come = come(&tr);
        if matches!(come, Come::Corde(_) | Come::Tasti) {
            self.accordi_pronti(cx, p, b, Rect::new(fine + 20, r.y, r.r() - 14 - fine - 20, CAPO));
        }
        let elenco = if corpo.w >= 760 { ELENCO } else { 0 };
        let mano = if corpo.w >= 520 { MANOPOLE } else { 0 };
        let mezzo = Rect::new(corpo.x + elenco, corpo.y, corpo.w - elenco - mano, corpo.h);
        if elenco > 0 {
            self.elenco_suoni(p, b, cx.th, Rect::new(corpo.x, corpo.y, elenco - 1, corpo.h), &tr);
            p.fill(Rect::new(mezzo.x - 1, corpo.y, 1, corpo.h), b.giunto);
        }
        let old = p.clip_to(mezzo);
        let giu = self.suonanti(t);
        match come {
            Come::Corde(m) => self.manico(p, b, mezzo, m, t, col, giu),
            Come::Tasti => {
                let q = Rect::new(mezzo.x + 14, mezzo.y + 14, mezzo.w - 28, mezzo.h - 28);
                let n = (q.w / 38).clamp(14, 36);
                p.rrect(q.inset(-1), 5, b.giunto);
                let da = vivo::bianchi(64) - n / 2;
                let c = self.sotto_le_dita();
                // Fermi si vede l'accordo, mentre va quello che suona davvero.
                let accese = if giu != 0 || self.motore.suona() { giu } else { c.voicing(55, 3).into_iter().fold(0, |v, k| v | 1 << k) };
                let mut zone = Vec::new();
                self.tasti(p, b, q, (da, n), None, accese, col, t, &mut zone);
                self.zone.extend(zone);
            }
            Come::Colpi => self.pelli(p, b, mezzo, t, col, giu),
            Come::Voce => {
                let y = mezzo.cy() - 26;
                p.center_ex(Rect::new(mezzo.x, y, mezzo.w, 24), b.t[2], "Qui si canta", b.ink, Face::Ui, Weight::Bold);
                p.center_ex(Rect::new(mezzo.x, y + 24, mezzo.w, 20), b.t[1], "Il cerchio rosso in alto registra dalla testina.", b.ink3, Face::Ui, Weight::Regular);
            }
        }
        p.restore(old);
        if mano > 0 {
            self.manopole(p, b, Rect::new(mezzo.r(), corpo.y, mano, corpo.h), &tr, col);
        }
    }

    fn accordi_pronti(&mut self, cx: &mut Ctx, p: &mut Painter, b: &Banco, r: Rect) {
        let nomi: Vec<String> = self.pronti().iter().map(|c| c.scritto()).collect();
        let voci: Vec<_> = nomi.iter().map(|s| (None, s.as_str())).collect();
        let ora = self.sotto_le_dita();
        let su = self.pronti().iter().position(|c| (c.root, c.q) == (ora.root, ora.q)).unwrap_or(9);
        let largo = |p: &mut Painter, v: &[(Option<crate::icons::Sym>, &str)]| v.iter().map(|v| p.text_w(b.t[2], v.1) + 26).sum::<i32>();
        let (a, z) = (largo(p, &voci[..6]), largo(p, &voci[6..]));
        if a + z + 10 > r.w {
            return;
        }
        let mut q = b.gruppo(p, cx.icons, Rect::new(r.r() - z - 10 - a, r.y + 4, a, 24), &voci[..6], su);
        q.extend(b.gruppo(p, cx.icons, Rect::new(r.r() - z, r.y + 4, z, 24), &voci[6..], su.wrapping_sub(6)));
        self.zone.extend(q.into_iter().enumerate().map(|(i, q)| (q, Zona::Stru(Cosa::Accordo(i as u8)))));
    }

    /// I suoni della stessa famiglia; in fondo, se c'è, lo stesso strumento registrato dal vero.
    fn elenco_suoni(&mut self, p: &mut Painter, b: &Banco, th: &crate::theme::Theme, r: Rect, tr: &Track) {
        let cat = tr.patch().cat;
        let v: Vec<(u16, &'static str)> = PATCHES.iter().enumerate().filter(|k| k.1.cat == cat).map(|(i, k)| (i as u16, k.name)).collect();
        let mut zone = Vec::new();
        let vero = self.dal_vero(p, b, th, Rect::new(r.x + 16, r.b() - 34, r.w - 28, 24), tr, &mut zone);
        let r = Rect::new(r.x, r.y, r.w, r.h - if vero { 40 } else { 0 });
        self.sn.giu = self.sn.giu.clamp(0, (v.len() as i32 * ALTO + 12 - r.h).max(0));
        self.zone.push((r, Zona::Stru(Cosa::Elenco)));
        let old = p.clip_to(r);
        for (k, (i, nome)) in v.into_iter().enumerate() {
            let q = Rect::new(r.x, r.y + 6 + k as i32 * ALTO - self.sn.giu, r.w, ALTO);
            let su = i == tr.patch;
            if su || p.tocco(q) > 0 {
                p.fill(q, if su { fade(b.accento, 40) } else { b.riga });
            }
            b.testo(p, Rect::new(q.x + 16, q.y, q.w - 24, q.h), 2, nome, b.ink, su);
            self.zone.push((q.intersect(&r), Zona::Stru(Cosa::Patch(i))));
        }
        p.restore(old);
        self.zone.extend(zone);
    }

    fn manopole(&mut self, p: &mut Painter, b: &Banco, r: Rect, tr: &Track, col: Color) {
        p.fill(Rect::new(r.x, r.y, 1, r.h), b.giunto);
        let (w, h) = (r.w / 2, (r.h / 2).min(150));
        let y0 = r.cy() - h;
        for (i, &k) in tr.patch().knobs.iter().enumerate() {
            let q = Rect::new(r.x + i as i32 % 2 * w, y0 + i as i32 / 2 * h, w, h);
            let (v, rag) = (tr.knob(i), ((h - 66) / 2).clamp(14, 27));
            let cy = q.y + (h - 2 * rag - 38) / 2 + rag;
            let c = if p.tocco(q) > 0 { mix(col, b.ink, 90) } else { col };
            b.manopola(p, q.cx(), cy, rag, -1.0, v as f32 / 50.0 - 1.0, c);
            let y = cy + rag + 4;
            p.center_ex(Rect::new(q.x, y, w, 18), b.t[2], parole(k).0, b.ink, Face::Ui, Weight::Regular);
            p.center_ex(Rect::new(q.x, y + 18, w, 17), b.t[1], parola(k, v), b.ink3, Face::Ui, Weight::Regular);
            self.zone.push((q, Zona::Stru(Cosa::Manopola(i as u8))));
        }
    }

    /// La batteria dall'alto, da suonare.
    fn pelli(&mut self, p: &mut Painter, b: &Banco, r: Rect, t: usize, col: Color, giu: u128) {
        let (ox, oy, k) = musica::posto_batteria(r);
        for (i, &(x, y, rag, piatto)) in musica::POSTI.iter().enumerate() {
            let q = (ox + x as f32 * k, oy + y as f32 * k, rag as f32 * k * 1.14);
            let su = (0..128u8).any(|n| giu >> n & 1 == 1 && tamburo(n) == i);
            let z = Rect::new((q.0 - q.2) as i32, (q.1 - q.2) as i32, (2.0 * q.2) as i32, (2.0 * q.2) as i32);
            let luce = if su { 255 } else if p.tocco(z) > 0 { 40 } else { 0 };
            musica::pelle(p, b, i, q, piatto, col, luce, true);
            self.zone.push((z, Zona::Tasto(t, TAMBURI[i].1)));
        }
    }

    /// Il manico, coi tasti alle distanze vere: le dita sull'accordo, le corde che suonano vibrano.
    #[allow(clippy::too_many_arguments)]
    fn manico(&mut self, p: &mut Painter, b: &Banco, r: Rect, m: &Manico, t: usize, col: Color, giu: u128) {
        let [legno, metallo, osso, corda, corda2, buca] = if b.notte { [0x26221F, 0x6B6F75, 0xDCDDDB, 0xF1F2F3, 0xC9CDD2, 0x0E0F10] } else { [0x5B4A3D, 0xB8BDC4, 0xC2BAA8, 0xE4E6E9, 0x858B92, 0x3B342E] }.map(rgb);
        let k = (r.h as f32 / 318.0).min(1.15);
        let (x0, cy) = (r.x as f32 + 34.0, r.y as f32 + r.h as f32 / 2.0);
        let lungo = (r.w as f32 - 34.0) / m.vista;
        let tasto = |n: f32| x0 + lungo * Manico::tasto(n);
        let (xf, x12) = (tasto(m.fine), if m.tasti > 0 { tasto(12.0) } else { tasto(m.fine) });
        let mezzo = |x: f32| k * (m.alto.0 + (m.alto.1 - m.alto.0) * ((x - x0) / (x12 - x0)).clamp(0.0, 1.0));
        let n = m.vuote.len();
        // Le corde vanno dalla più acuta, in alto, alla più grave.
        let y_di = |i: usize, x: f32| cy + ((n - 1 - i) as f32 / (n - 1) as f32 * 2.0 - 1.0) * (mezzo(x) - 12.0 * k);
        let dev = p.dev(r);
        let u = dev.w as f32 / r.w as f32;
        let q = |x: f32, y: f32| (dev.x as f32 + (x - r.x as f32) * u, dev.y as f32 + (y - r.y as f32) * u);
        let area = |p: &mut Painter, v: &[(f32, f32)], c: Color| {
            let mut s: Vec<Seg> = v.iter().map(|&(x, y)| q(x, y)).map(|(x, y)| Seg::L(x, y)).collect();
            if let Seg::L(x, y) = s[0] {
                s[0] = Seg::M(x, y);
            }
            s.push(Seg::Z);
            p.path_dev(&s, c);
        };
        let linea = |p: &mut Painter, x0: f32, y0: f32, x1: f32, y1: f32, w: f32, c: Color| {
            p.seg((x0 * 16.0) as i32, (y0 * 16.0) as i32, (x1 * 16.0) as i32, (y1 * 16.0) as i32, (w * 16.0) as i32, c);
        };
        // Il corpo esce dalla finestra: una spalla tonda col suo filo appena dentro, o le due corna di un'elettrica.
        let xb = tasto(m.attacco);
        let (dx, su, giu_c) = (r.r() as f32 + 9.0, r.y as f32 - 40.0, r.b() as f32 + 40.0);
        let curva = |v: &mut Vec<(f32, f32)>, b: (f32, f32), c: (f32, f32), d: (f32, f32)| {
            let a = v[v.len() - 1];
            for i in 1..=20 {
                let t = i as f32 / 20.0;
                let s = 1.0 - t;
                let f = |a: f32, b: f32, c: f32, d: f32| a * s * s * s + 3.0 * b * s * s * t + 3.0 * c * s * t * t + d * t * t * t;
                v.push((f(a.0, b.0, c.0, d.0), f(a.1, b.1, c.1, d.1)));
            }
        };
        let spalla = |e: f32| {
            let mut v = vec![(dx, su + e)];
            if m.corpo == Corpo::Pickup {
                let (e2, y) = (e * 0.7, |d: f32| cy + d * k);
                v.push((xb + 30.0, su + e));
                curva(&mut v, (xb - 70.0 + e, su + 10.0), (xb - 120.0 + e, y(-138.0) + e2), (xb - 60.0 + e, y(-128.0) + e2));
                curva(&mut v, (xb + e, y(-118.0) + e2), (xb + 30.0 + e, y(-100.0)), (xb + 34.0 + e, cy));
                curva(&mut v, (xb + 34.0 + e, y(106.0)), (xb + 16.0 + e, y(122.0) - e2), (xb - 16.0 + e, y(128.0) - e2));
                curva(&mut v, (xb - 66.0 + e, y(136.0) - e2), (xb - 50.0 + e, giu_c - 34.0), (xb + 20.0 + e, giu_c - e));
            } else {
                let (ax, bx) = (xb + 2.0 + e, xb + if m.corpo == Corpo::Buca { 150.0 } else { 210.0 } * k + e / 2.0);
                curva(&mut v, (bx, su + e), (ax + 4.0, cy - 150.0 * k), (ax, cy));
                curva(&mut v, (ax + 4.0, cy + 150.0 * k), (bx, giu_c - e), (dx, giu_c - e));
            }
            v.push((dx, giu_c - e));
            v
        };
        let bordo = spalla(0.0);
        area(p, &bordo, mix(b.incavo, col, 66));
        let filo = |p: &mut Painter, v: &[(f32, f32)], w: f32, c: Color| v.windows(2).for_each(|s| linea(p, s[0].0, s[0].1, s[1].0, s[1].1, w, c));
        filo(p, &bordo, 1.5, mix(b.incavo, col, 150));
        filo(p, &spalla(13.0), 1.0, mix(b.incavo, col, 100));
        match m.corpo {
            Corpo::Buca => {
                let (x, y) = ((x0 + lungo * 0.745) as i32, cy as i32);
                p.ring(x, y, (114.0 * k) as i32, 1, mix(b.incavo, col, 170));
                p.ring(x, y, (107.0 * k) as i32, 3, mix(b.incavo, col, 220));
                p.circle(x, y, (98.0 * k) as i32, buca);
            }
            Corpo::Pickup => for z in [0.745, 0.818] {
                let x = x0 + lungo * z;
                p.rrect(Rect::new((x - 17.0) as i32, (cy - mezzo(xf) - 4.0) as i32, 34, (2.0 * mezzo(xf) + 8.0) as i32), 7, buca);
                for i in 0..n {
                    p.circle(x as i32, y_di(i, x) as i32, 4, metallo);
                }
            },
            Corpo::Effe => for s in [-1.0, 1.0] {
                // La effe: due riccioli uniti da una gamba.
                let (x, y) = (x0 + lungo * 0.985, cy + s * 122.0 * k);
                let v: Vec<(f32, f32)> = (0..=20).map(|i| {
                    let a = i as f32 / 20.0;
                    (x + (a - 0.5) * 150.0 * k, y - s * crate::geom::sinf(a * 0.5 + 0.25) * 10.0 * k)
                }).collect();
                filo(p, &v, 6.0, buca);
                for (c, d) in [(0, 9.0), (20, -9.0)] {
                    p.circle(v[c].0 as i32, (v[c].1 + s * d * k) as i32, (5.0 * k) as i32, buca);
                }
            },
        }
        // Il manico, i tasti, i segni, il capotasto.
        area(p, &[(x0, cy - mezzo(x0)), (x12, cy - mezzo(x12)), (xf, cy - mezzo(xf)), (xf, cy + mezzo(xf)), (x12, cy + mezzo(x12)), (x0, cy + mezzo(x0))], legno);
        for i in 1..=m.tasti {
            let x = tasto(i as f32);
            linea(p, x, cy - mezzo(x) + 1.0, x, cy + mezzo(x) - 1.0, 2.0, mix(legno, metallo, 190));
        }
        if m.tasti > 0 {
            for i in [3, 5, 7, 9, 12, 15, 17] {
                let x = (tasto(i as f32) + tasto(i as f32 - 1.0)) / 2.0;
                for y in if i == 12 { [-32.0, 32.0] } else { [0.0, 0.0] } {
                    p.circle(x as i32, (cy + y * k) as i32, 5, mix(legno, metallo, 170));
                }
            }
        }
        p.rrect(Rect::new(x0 as i32 - 6, (cy - mezzo(x0)) as i32, 7, (2.0 * mezzo(x0)) as i32), 1, osso);
        // Le corde. Chi suona vibra: una pancia sfumata fra le dita e il ponte.
        let presa = m.presa(&self.sotto_le_dita());
        let fine = r.r() as f32 + 4.0;
        // Ogni nota che suona va sulla corda che la fa già, se no su quella dove la mano si sposta meno.
        let mut dita: Vec<(u8, bool)> = presa.iter().map(|&k| (k, k > 0 && giu >> k & 1 == 1)).collect();
        for k in (0..128u8).filter(|&k| giu >> k & 1 == 1 && !presa.contains(&k)) {
            let su = (0..n).filter(|&i| !dita[i].1 && (m.vuote[i]..m.vuote[i] + 16).contains(&k)).min_by_key(|&i| k - m.vuote[i]);
            if let Some(i) = su {
                dita[i] = (k, true);
            }
        }
        for i in 0..n {
            let g = 0.9 + (n - 1 - i) as f32 * m.grossa;
            let (a, z) = (y_di(i, x0), y_di(i, x12));
            linea(p, x0 - 6.0, a, x12, z, g, corda);
            linea(p, x12, z, xf, z, g, corda);
            linea(p, xf, z, fine, z, g, corda2);
            let (nota, vibra) = dita[i];
            if vibra {
                let da = x_dito(&tasto, m, nota - m.vuote[i]).max(x0);
                let ponte = x0 + lungo;
                let mut v = Vec::new();
                for s in [-1.0f32, 1.0] {
                    for j in 0..=16 {
                        let a = if s < 0.0 { j } else { 16 - j } as f32 / 16.0;
                        let x = da + (ponte - da) * a;
                        v.push((x, y_di(i, x) + s * crate::geom::sinf(a * 0.5) * (2.5 + g)));
                    }
                }
                area(p, &v, fade(corda, 90));
            }
        }
        // Le dita, coi nomi delle note. Una corda a vuoto ha il suo cerchietto prima del capotasto.
        for i in 0..n {
            let (nota, vibra) = dita[i];
            let y = y_di(i, x0);
            if nota == 0 {
                for s in [-1.0, 1.0] {
                    linea(p, x0 - 21.0, y - 3.0 * s, x0 - 15.0, y + 3.0 * s, 1.5, b.ink3);
                }
            } else if nota == m.vuote[i] {
                p.ring(x0 as i32 - 18, y as i32, 5, 2, if vibra { col } else { b.ink3 });
            } else {
                let x = x_dito(&tasto, m, nota - m.vuote[i]);
                let (x, y) = (x as i32, y_di(i, x) as i32);
                p.circle(x, y, 13, if vibra { mix(col, rgb(0xFFFFFF), 90) } else { col });
                p.center_ex(Rect::new(x - 16, y - 9, 32, 18), b.t[0], &senza_ottava(nota), SCURO, Face::Ui, Weight::Bold);
            }
        }
        // Dove si preme: sul manico una nota sola, dalla bocca in là si pizzica quello che c'è sotto le dita.
        let mezza = |i: usize, x: f32| if n > 1 { (y_di(0, x) - y_di(1, x)).abs() / 2.0 } else { 12.0 * i as f32 };
        let mut zone = Vec::new();
        for i in 0..n {
            let quanti = if m.tasti > 0 { m.tasti } else { 14 };
            for f in 0..=quanti {
                let (a, z) = if f == 0 { (x0 - 34.0, x0) } else { (tasto(f as f32 - 1.0), tasto(f as f32)) };
                let c = (a + z) / 2.0;
                let h = mezza(i, c);
                zone.push((Rect::new(a as i32, (y_di(i, c) - h) as i32, (z - a) as i32 + 1, (2.0 * h) as i32 + 1), Zona::Tasto(t, m.vuote[i] + f as u8)));
            }
            let (x, h) = (xf + 1.0, mezza(i, xf) * 1.25);
            let y = cy + (y_di(i, xf) - cy) * 1.25;
            zone.push((Rect::new(x as i32, (y - h) as i32, r.r() - x as i32, (2.0 * h) as i32 + 1), Zona::Stru(Cosa::Corda(i as u8))));
        }
        self.sn.corde = dita.iter().map(|d| d.0).collect();
        self.zone.extend(zone);
    }

    // ------------------------------------------------------------ la mano

    pub(super) fn giu_strumento(&mut self, z: Cosa, y: i32, clicks: u8) {
        let t = self.traccia;
        match z {
            Cosa::Elenco => {}
            Cosa::Patch(i) => {
                if self.song.tracks[t].patch != i {
                    self.cambia(|s| s.cambia_suono(t, i));
                }
            }
            Cosa::Accordo(i) => {
                self.sn.scelto = Some(i);
                let c = self.pronti()[i as usize % 8];
                let v = match come(&self.song.tracks[t]) {
                    Come::Corde(m) => m.presa(&c).into_iter().filter(|&k| k > 0).collect(),
                    _ => c.voicing(55, 3),
                };
                self.gesto = Gesto::Dito;
                self.tocca_insieme(t, &v);
            }
            Cosa::Corda(_) => {
                self.gesto = Gesto::Dito;
                self.tocca(t, None);
                self.pizzica(z);
            }
            Cosa::Manopola(k) if clicks == 2 => self.cambia(|s| s.tracks[t].set_knob(k as usize, 50)),
            Cosa::Manopola(_) => {
                self.ricorda();
                self.gesto = Gesto::Tira(Zona::Stru(z), y, self.valore_strumento(z));
            }
        }
    }
    /// Il puntatore su una corda: suona lei, e quelle saltate da chi va svelto.
    pub(super) fn pizzica(&mut self, z: Cosa) {
        let Cosa::Corda(i) = z else { return };
        let prima = self.sn.corda.replace(i);
        let v: Vec<u8> = match prima {
            Some(a) if a == i => return,
            Some(a) if a < i => (a + 1..=i).collect(),
            Some(a) => (i..a).rev().collect(),
            None => vec![i],
        };
        let v: Vec<u8> = v.into_iter().filter_map(|i| self.sn.corde.get(i as usize).copied()).filter(|&k| k > 0).collect();
        self.aggiungi(self.traccia, &v);
    }
    /// Lasciate, le corde suonano ancora un poco. Vero se si stavano pizzicando.
    pub(super) fn lascia_corde(&mut self) -> bool {
        self.sn.corda.take().is_some()
    }
    pub(super) fn valore_strumento(&self, z: Cosa) -> i32 {
        if let Cosa::Manopola(k) = z { self.song.tracks.get(self.traccia).map_or(0, |t| t.knob(k as usize) as i32) } else { 0 }
    }
    pub(super) fn tira_strumento(&mut self, z: Cosa, v: i32) {
        if let (Cosa::Manopola(k), Some(t)) = (z, self.song.tracks.get_mut(self.traccia)) {
            t.set_knob(k as usize, v.clamp(0, 100) as u8);
            self.motore.vecchio = true;
        }
    }
    pub(super) fn rotella_strumento(&mut self, x: i32, y: i32, d: i32) {
        if matches!(self.zona(x, y), Some((_, Zona::Stru(Cosa::Patch(_) | Cosa::Elenco)))) {
            self.sn.giu -= d * 8;
        }
    }
    pub(super) fn verbo_strumento(&mut self) {
        let su = !self.con_strumento();
        (self.rullo.su, self.rullo.scheda, self.rullo.fuoco) = (su, 3, su);
    }
}

/// Dove si posa il dito per il tasto `f`: appena prima del metallo. Senza tasti, proprio lì.
fn x_dito(tasto: &impl Fn(f32) -> f32, m: &Manico, f: u8) -> f32 {
    let x = tasto(f as f32);
    if m.tasti == 0 || f == 0 { x } else { x - (x - tasto(f as f32 - 1.0)) * 0.42 }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::Event;

    /// Il manico alle distanze vere, e le mani: un accordo tenuto, le corde pizzicate che restano, un tasto, un tamburo,
    /// una manopola, un altro suono. Niente di ciò che si suona cambia il brano.
    #[test]
    fn si_suona_quello_che_si_vede() {
        assert!((Manico::tasto(12.0) - 0.5).abs() < 1e-3 && (Manico::tasto(5.0) - 0.2508).abs() < 1e-3);
        let sol = Chord { at: 0, root: 7, q: 0 };
        assert_eq!((CHITARRA.presa(&sol), BASSO.presa(&sol)), (vec![43, 47, 50, 55, 62, 67], vec![31, 38, 43, 0]));
        let mut d = crate::Desk::new(1680, 1050, 256);
        let id = d.open(AppKind::Diapason, None);
        d.app_of(id).unwrap().modello(1, 0);
        d.settle();
        fn io(d: &mut crate::Desk, id: u32) -> &mut Diapason {
            d.frame(&mut vec![0; (d.dw * d.dh) as usize], d.dw as usize);
            unsafe { &mut *(d.app_of(id).unwrap().as_mut() as *mut dyn App as *mut Diapason) }
        }
        fn dove(d: &mut crate::Desk, id: u32, z: Zona) -> Rect {
            io(d, id).zone.iter().rev().find(|k| k.1 == z).unwrap_or_else(|| panic!("{z:?} si vede")).0
        }
        fn mano(d: &mut crate::Desk, r: Rect, su: bool) {
            d.event(Event::Motion(r.cx() - d.mx, r.cy() - d.my));
            d.event(Event::Button { left: su, right: false, middle: false });
        }
        let note = |g: u128| (0..128u8).filter(|&k| g >> k & 1 == 1).collect::<Vec<_>>();
        io(&mut d, id).motore = suona::tests::diretta();
        let intero = io(&mut d, id).song.clone();
        d.key(Key::Char('u'), Mods::NONE);
        (0..3).for_each(|_| drop(d.key(Key::Down, Mods::NONE)));
        assert!(io(&mut d, id).con_strumento() && io(&mut d, id).traccia == 3);
        // Sol: sei corde insieme finché si tiene, e sotto le dita resta lui.
        let z = dove(&mut d, id, Zona::Stru(Cosa::Accordo(0)));
        mano(&mut d, z, true);
        assert_eq!(note(io(&mut d, id).motore.giu()), [43, 47, 50, 55, 62, 67]);
        mano(&mut d, z, false);
        assert_eq!((io(&mut d, id).motore.giu(), io(&mut d, id).sn.corde.clone()), (0, vec![43, 47, 50, 55, 62, 67]));
        // Dalla corda più grave alla quarta in un colpo: suonano tutte quelle in mezzo, e lasciate si spengono da sé.
        let (a, b) = (dove(&mut d, id, Zona::Stru(Cosa::Corda(0))), dove(&mut d, id, Zona::Stru(Cosa::Corda(3))));
        mano(&mut d, a, true);
        d.event(Event::Motion(b.cx() - d.mx, b.cy() - d.my));
        assert_eq!(note(io(&mut d, id).motore.giu()), [43, 47, 50, 55]);
        mano(&mut d, b, false);
        assert_eq!(io(&mut d, id).motore.giu().count_ones(), 4);
        for _ in 0..30 {
            let ora = d.now + 100;
            d.tick(ora);
        }
        assert_eq!(io(&mut d, id).motore.giu(), 0);
        // Il terzo tasto della corda più acuta è un Sol.
        let z = dove(&mut d, id, Zona::Tasto(3, 67));
        mano(&mut d, z, true);
        assert_eq!(note(io(&mut d, id).motore.giu()), [67]);
        mano(&mut d, z, false);
        assert!(io(&mut d, id).song == intero);
        // Una manopola si tira e si annulla; un altro suono pure.
        let z = dove(&mut d, id, Zona::Stru(Cosa::Manopola(0)));
        d.drag_mouse(z.cx(), z.cy(), z.cx(), z.cy() - 90);
        assert_eq!((io(&mut d, id).song.tracks[3].knob(0), parola(Knob::Bright, 80)), (80, "chiara"));
        let i = suite::diapason::sound::patch("Chitarra jazz");
        let z = dove(&mut d, id, Zona::Stru(Cosa::Patch(i)));
        d.click(z.cx(), z.cy());
        assert_eq!(io(&mut d, id).song.tracks[3].patch().name, "Chitarra jazz");
        (0..2).for_each(|_| drop(d.key(Key::Char('z'), Mods { ctrl: true, ..Mods::NONE })));
        assert!(io(&mut d, id).song == intero);
        // La batteria si suona dall'alto, il pianoforte dai suoi tasti.
        (0..3).for_each(|_| drop(d.key(Key::Up, Mods::NONE)));
        for (t, k) in [(0, 38), (5, 60)] {
            (0..t).for_each(|_| drop(d.key(Key::Down, Mods::NONE)));
            let z = dove(&mut d, id, Zona::Tasto(t, k));
            mano(&mut d, z, true);
            assert_eq!(note(io(&mut d, id).motore.giu()), [k]);
            mano(&mut d, z, false);
        }
    }
}
