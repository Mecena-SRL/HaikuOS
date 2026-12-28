//! Semplice: la stessa finestra con meno cose (docs/diapason.md §11). Il brano è lo stesso, e quello che qui non si
//! vede continua a suonare. Le schede del pannello sotto sono quelle che servono alla traccia scelta; le scritte sono
//! un punto più grandi; restano i passi di chi suona la batteria, i giri pronti, quanto si va a tempo.
use super::*;
use crate::banco::{Banco, CAPO};
use crate::geom::{fade, mix, Color};
use crate::icons::draw_sym;
use crate::text::{Face, Weight};
use suite::diapason::{accordi::GIRI, carattere::CARATTERI, drummers, gen::Suona as Stile, musicisti::TAMBURI, Note};

pub(super) const FACILE: u16 = 4745;
pub(super) const AVANZATA: u16 = 4746;

/// Una scheda del pannello sotto: il nome, e quale `Rullo::scheda` è.
type Schede = &'static [(&'static str, u8)];
const TUTTE: Schede = &[("Suono", 3), ("Accordi", 1), ("Musicisti", 2), ("Note", 0)];

/// Quanto è alto il pannello sotto, e quanto è largo l'elenco dei giri.
const SOTTO: i32 = 350;
pub(super) const GIRI_W: i32 = 210;
const ALTO: i32 = 46;
const LATO_MIXA: i32 = 280;
const SCURO: Color = crate::geom::rgb(0x0E141C);

#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Cosa {
    /// Semplice o Avanzata.
    Vedi,
    Corsa(Quale),
    Giro(u8),
    /// Mixare: la sala (0) e l'eco (1) di una traccia, uno dei caratteri di tutto il brano, il brano senza.
    Manda(usize, usize),
    Carattere(u8),
    Era,
}
/// Che cosa si tira con una corsa: le note a tempo, il dondolio di chi suona a macchina, quanto carattere.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Quale {
    Tempo,
    Dondolio,
    Quanto,
    /// Registrando: quanto si sente la traccia, e quanto il resto.
    Tu,
    Musica,
}

#[derive(Default)]
pub(super) struct Facile {
    /// I cinque tamburi dei passi, scelti per questo pezzo.
    righe: Option<(Pezzo, [usize; 5])>,
    /// Il pezzo com'era quando la mano ha preso «A tempo», le sue note e quanto erano a tempo.
    prese: Option<(Body, Vec<Note>, f32)>,
    /// Il brano senza il suo carattere, mentre lo si sente così.
    pub era: Option<Song>,
    /// Il carattere del brano, per la versione che ne ha.
    car: Option<(u32, Option<(usize, u8)>)>,
    /// L'ultima dose scelta.
    quanto: Option<u8>,
}

/// Quanto le note stanno sui sedicesimi, da 0 a 1.
fn a_tempo(song: &Song, at: u32, v: &[Note]) -> f32 {
    let fuori: i64 = v.iter().map(|n| ((n.at + at) as i64 - song.aggancia((n.at + at) as i64, TPQ / 4) as i64).abs()).sum();
    1.0 - (fuori as f32 / (v.len().max(1) as u32 * TPQ / 16) as f32).min(1.0)
}

impl Diapason {
    /// Le misure e i colori: in Semplice le scritte sono un punto più grandi.
    pub(super) fn banco(&self, th: &crate::theme::Theme) -> Banco {
        let mut b = Banco::di(th);
        b.t = b.t.map(|t| t + self.facile as i32);
        b
    }
    /// Le schede che servono alla traccia scelta.
    pub(super) fn schede_di(&self) -> Schede {
        match self.song.tracks.get(self.traccia) {
            Some(_) if self.facile && self.a_colpi(self.traccia) => &[("Suono", 3), ("Passi", 0)],
            Some(t) if self.facile && t.kind == Suona::Audio => &TUTTE[..2],
            _ => TUTTE,
        }
    }
    /// La scheda che si vede sotto. In Semplice il pannello c'è sempre, e se quella di prima qui non serve c'è lo strumento.
    pub(super) fn sotto(&self) -> Option<u8> {
        let k = self.rullo.scheda;
        let k = if k == 2 && self.passi_su() { 0 } else { k };
        (self.momento == 0 && (self.facile || self.rullo.su)).then(|| if self.schede_di().iter().any(|s| s.1 == k) { k } else { 3 })
    }
    /// Al posto delle note, i passi: Semplice, su una batteria.
    pub(super) fn passi_su(&self) -> bool {
        self.facile && self.a_colpi(self.traccia)
    }
    pub(super) fn alto_sotto(&self, h: i32) -> i32 {
        (h * 9 / 20).min(SOTTO)
    }

    pub(super) fn giu_facile(&mut self, z: Cosa, r: Rect, x: i32, y: i32) {
        match z {
            Cosa::Vedi => self.chiede = Some(Chiede::Menu(self.voci_vedi(), r.x, r.b() + 4)),
            Cosa::Giro(i) => self.verbo_accordi(armonia::GIRO + i as u16),
            Cosa::Corsa(che) => {
                if let Some(q) = self.sul_rullo().filter(|_| che == Quale::Tempo) {
                    let v = self.song.suonate(q);
                    let g = &self.song.tracks[q.0].regions[q.1];
                    self.fac.prese = Some((g.body.clone(), v.clone(), a_tempo(&self.song, g.at, &v)));
                }
                self.ricorda();
                self.gesto = Gesto::Corsa(che, r);
                self.tira_facile(che, r, x);
            }
            Cosa::Manda(c, _) => {
                self.scegli_canale(c);
                self.ricorda();
                self.gesto = Gesto::Tira(Zona::Faci(z), y, self.valore(Zona::Faci(z)));
            }
            Cosa::Carattere(k) => {
                let quanto = self.fac.quanto.unwrap_or(60);
                self.fac.era = None;
                self.cambia(|s| s.dai_carattere(k as usize, quanto));
            }
            Cosa::Era => {
                self.fac.era = if self.fac.era.is_some() { None } else { self.song.senza_carattere() };
                self.motore.vecchio = true;
            }
        }
    }
    /// Quanta sala o quanta eco ha una traccia.
    pub(super) fn valore_facile(&self, z: Cosa) -> i32 {
        let Cosa::Manda(c, k) = z else { return 0 };
        self.song.canale(c).map_or(0, |t| [t.fx.reverb, t.fx.echo][k] as i32)
    }
    pub(super) fn tira_manda(&mut self, z: Cosa, v: i32) {
        if let Cosa::Manda(c, k) = z {
            self.song.canale_mut(c).into_iter().for_each(|t| *[&mut t.fx.reverb, &mut t.fx.echo][k] = v.clamp(0, 100) as u8);
        }
    }
    /// Il carattere del brano e quanto: si guarda una volta per versione.
    fn carattere(&mut self) -> Option<(usize, u8)> {
        let c = self.fac.car.filter(|c| c.0 == self.versione && !matches!(self.gesto, Gesto::Corsa(..))).map_or_else(|| self.song.carattere(), |c| c.1);
        self.fac.car = Some((self.versione, c));
        c
    }
    pub(super) fn tira_facile(&mut self, che: Quale, r: Rect, x: i32) {
        let k = ((x - r.x) as f32 / r.w.max(1) as f32).clamp(0.0, 1.0);
        match che {
            Quale::Tempo => {}
            Quale::Dondolio => return self.tira_valore(musica::Cosa::Numero(2), (k * 100.0) as i32),
            Quale::Tu => {
                let t = self.viva();
                super::automa::porta_vol(&mut self.song, t, (k * 100.0 + 0.5) as u8, self.testina);
                return;
            }
            Quale::Musica => {
                self.can.musica = (k * 100.0 + 0.5) as u8;
                self.motore.vecchio |= self.presa.su;
                return;
            }
            Quale::Quanto => {
                if let Some((c, _)) = self.song.carattere() {
                    self.fac.quanto = Some((k * 100.0 + 0.5) as u8);
                    self.song.dai_carattere(c, (k * 100.0 + 0.5) as u8);
                    self.fac.era = None;
                }
                return;
            }
        }
        let (Some(q), Some((corpo, v, da))) = (self.rullo.pezzo, self.fac.prese.clone()) else { return };
        // Più a tempo di com'erano; meno, tornano com'erano.
        if k > da {
            let (tutte, quanto): (Vec<usize>, _) = ((0..v.len()).collect(), ((k - da) / (1.0 - da) * 100.0 + 0.5) as u8);
            let v = self.song.muovi(self.song.pezzo(q).map_or(1, |g| g.len), &v, &tutte, Mossa::ATempo { passo: TPQ / 4, quanto });
            self.song.scrivi(q, v);
        } else {
            self.song.tracks[q.0].regions[q.1].body = corpo;
        }
        self.sentito(q);
    }
    pub(super) fn voci_vedi(&self) -> Vec<MenuItem> {
        vec![MenuItem::new("Semplice", "", FACILE).on(self.facile), MenuItem::new("Avanzata", "", AVANZATA).on(!self.facile)]
    }
    /// Da Semplice ad Avanzata e ritorno: il brano non cambia.
    pub(super) fn vedi(&mut self, facile: bool) {
        if core::mem::replace(&mut self.facile, facile) != facile {
            (self.fin, self.forbici, self.rullo.penna, self.fac.era) = (None, false, false, None);
            self.adatta_note();
            self.adattato = false;
        }
    }

    // ------------------------------------------------------------ il disegno

    /// Una parola e la sua corsa a destra della testata; torna dove comincia.
    fn corsa_facile(&mut self, p: &mut Painter, b: &Banco, r: Rect, nome: &str, z: Cosa, v: f32) -> i32 {
        let q = Rect::new(r.r() - 14 - 110, r.y, 110, r.h);
        b.cursa(p, q, v);
        self.zone.push((q, Zona::Faci(z)));
        b.destra(p, Rect::new(r.x, r.y, q.x - 12 - r.x, r.h), 1, nome, b.ink2)
    }
    pub(super) fn testa_note(&mut self, p: &mut Painter, b: &Banco, r: Rect, q: Option<Pezzo>, v: &[Note]) -> i32 {
        let Some(at) = q.and_then(|q| self.song.pezzo(q)).map(|g| g.at).filter(|_| !v.is_empty()) else { return r.r() };
        let v = a_tempo(&self.song, at, v);
        self.corsa_facile(p, b, r, "A tempo", Cosa::Corsa(Quale::Tempo), v)
    }
    /// Sopra a chi suona: un'altra idea, e se è una macchina quanto dondola.
    pub(super) fn testa_musica(&mut self, p: &mut Painter, b: &Banco, r: Rect, q: Option<Pezzo>) {
        let Some(corpo) = q.and_then(|q| self.song.pezzo(q)).map(|g| g.body.clone()).filter(|c| c.chi().is_some()) else { return };
        let mut x = r.r() - 14;
        if let Body::Drums(g) = &corpo {
            if matches!(drummers()[g.who as usize].suona, Stile::Macchina(..)) {
                x = self.corsa_facile(p, b, r, "Dondolio", Cosa::Corsa(Quale::Dondolio), g.swing as f32 / 100.0) - 20;
            }
        }
        let w = p.text_w(b.t[2], "Un'altra idea") + 26;
        if x - w > r.x {
            let q = Rect::new(x - w, r.y + 4, w, 24);
            b.bottone(p, q, "Un'altra idea", false);
            self.zone.push((q, Zona::Musi(musica::Cosa::Idea)));
        }
    }
    /// Sopra agli accordi: provandone uno, metterlo o lasciar stare.
    pub(super) fn testa_accordi(&mut self, p: &mut Painter, b: &Banco, r: Rect, prova: bool) {
        if !prova {
            if r.w > 260 {
                b.destra(p, Rect::new(r.x, r.y, r.w - 16, r.h), 1, "Tocca la ruota per provarne un altro", b.ink3);
            }
            return;
        }
        let mut x = r.r() - 14;
        for (s, su, z) in [("Metti qui", true, Zona::Armo(armonia::Cosa::Metti)), ("Com'era", false, Zona::Armo(armonia::Cosa::Lascia))] {
            let w = p.text_w(b.t[2], s) + 28;
            x -= w;
            b.bottone(p, Rect::new(x, r.y + 4, w, 24), s, su);
            self.zone.push((Rect::new(x, r.y + 4, w, 24), z));
            x -= 8;
        }
    }
    /// I giri pronti, ognuno coi suoi accordi in questa tonalità.
    pub(super) fn elenco_giri(&mut self, p: &mut Painter, b: &Banco, r: Rect) {
        p.fill(r, b.carta);
        let old = p.clip_to(r);
        for (i, s) in self.nomi_giri().into_iter().enumerate().take(GIRI.len()) {
            let q = Rect::new(r.x, r.y + 6 + i as i32 * ALTO, r.w, ALTO);
            if p.tocco(q) > 0 {
                p.fill(q, b.riga);
            }
            b.testo(p, Rect::new(q.x + 16, q.y + 5, q.w - 24, 19), 2, GIRI[i].0, b.ink, false);
            b.vero(p, Rect::new(q.x + 16, q.y + 23, q.w - 24, 17), 1, &s, b.ink3, false);
            self.zone.push((q.intersect(&r), Zona::Faci(Cosa::Giro(i as u8))));
        }
        p.restore(old);
    }

    /// I passi: una battuta, cinque tamburi, un sedicesimo per casella. Un clic mette o toglie; il pieno dice quanto forte.
    pub(super) fn passi(&mut self, p: &mut Painter, b: &Banco, r: Rect, q: Pezzo, colpi: &[Vec<u8>; 9], col: Color) {
        p.fill(r, b.carta);
        let reg = &self.song.tracks[q.0].regions[q.1];
        let tuoi = if let Body::Drums(g) = &reg.body { g.tuoi } else { Default::default() };
        let righe = match self.fac.righe {
            Some((k, v)) if k == q => v,
            _ => {
                // Cassa, rullante e charleston ci sono sempre; poi i due più suonati, se no piatto e ride.
                let mut v: [usize; 9] = [0, 1, 2, 6, 7, 8, 3, 4, 5];
                v[3..].sort_by_key(|&i| core::cmp::Reverse(colpi[i].iter().filter(|c| **c > 0).count()));
                v[3..5].sort_unstable();
                let v = [v[0], v[1], v[2], v[3], v[4]];
                self.fac.righe = Some((q, v));
                v
            }
        };
        let n = colpi[0].len().max(1) as i32;
        let s = self.song.bar() / n as u32;
        let ora = (reg.at..reg.end()).contains(&self.testina).then(|| ((self.testina - reg.at) % self.song.bar() / s) as i32);
        // Una nota scritta sta nella sua battuta; quello che suona un batterista torna in tutte.
        let quale = matches!(reg.body, Body::Midi(_)).then(|| format!("{} {}", crate::lang::tr("Battuta"), self.battuta(q) + 1 + reg.at / self.song.bar()));
        let nomi = 104;
        let griglia = Rect::new(r.x + nomi, r.y + 26, r.w - nomi - 18, r.h - 40);
        let (gruppo, alta) = (8, griglia.h / 5);
        let larga = (griglia.w - (n - 1) / 4 * gruppo) as f32 / n as f32;
        let x = |j: i32| griglia.x + (j as f32 * larga) as i32 + j / 4 * gruppo;
        if let Some(s) = quale {
            b.vero(p, Rect::new(r.x + 16, r.y + 4, nomi - 20, 20), 0, &s, b.ink3, false);
        }
        for j in 0..n {
            let qui = ora == Some(j);
            if j % 4 == 0 || qui {
                b.vero(p, Rect::new(x(j) + 1, r.y + 4, 30, 20), 1, &format!("{}", j + 1), if qui { b.ink } else { b.ink3 }, qui);
            }
        }
        let mut zone = Vec::new();
        for (k, &i) in righe.iter().enumerate() {
            let y = griglia.y + k as i32 * alta;
            let nome = Rect::new(r.x, y, nomi, alta - 6);
            let suona = self.motore.suona() && ora.is_some_and(|o| colpi[i][o as usize] > 0);
            let su = suona || p.tocco(nome) > 0;
            b.testo(p, Rect::new(r.x + 16, y, nomi - 20, alta - 6), 2, TAMBURI[i].0, if su { b.ink } else { b.ink2 }, suona);
            zone.push((nome, Zona::Musi(musica::Cosa::Tamburo(i))));
            for j in 0..n {
                let z = Rect::new(x(j), y, x(j + 1) - x(j) - if j % 4 == 3 && j + 1 < n { gruppo } else { 0 } - 5, alta - 6);
                let f = colpi[i][j as usize] as i32;
                let fondo = if f > 0 { mix(b.carta, col, 80) } else { b.incavo };
                p.rrect(z, 4, if ora == Some(j) && f == 0 { b.viva } else { fondo });
                if f > 0 {
                    let h = (z.h * f / 127).clamp(5, z.h);
                    p.rrect(Rect::new(z.x, z.b() - h, z.w, h), 4, col);
                }
                if p.tocco(z) > 0 {
                    p.stroke(z, 4, 1, b.forte);
                }
                if (tuoi[i].0 | tuoi[i].1) >> j & 1 == 1 {
                    p.rrect(Rect::new(z.r() - 9, z.y + 4, 5, 5), 2, if f > 0 && z.h * f / 127 > z.h - 10 { SCURO } else { b.ink });
                }
                zone.push((z, Zona::Musi(musica::Cosa::Colpo(i, j as u32))));
            }
        }
        self.zone.extend(zone);
    }

    // ------------------------------------------------------------ mixare

    /// Un cursore a testa, la sala e l'eco; a destra il carattere di tutto il brano.
    pub(super) fn mixa_facile(&mut self, cx: &mut Ctx, p: &mut Painter, b: &Banco, r: Rect) {
        let lato = if r.w >= 720 { LATO_MIXA } else { 0 };
        let br = Rect::new(r.x, r.y, r.w - lato - (lato > 0) as i32, r.h);
        if lato > 0 {
            self.tutto_il_brano(p, b, Rect::new(br.r() + 1, r.y, lato, r.h));
        }
        let alto = if br.h >= 480 { 84 } else { 0 };
        if alto > 0 {
            self.volume_brano(p, b, Rect::new(br.x, br.y, br.w, alto));
        }
        let area = Rect::new(br.x, br.y + alto + (alto > 0) as i32, br.w, br.h - alto - (alto > 0) as i32);
        p.fill(area, b.carta);
        let n = self.song.tracks.len() as i32;
        // Tutti i canali riempiono la finestra; se sono troppi scorrono, se sono pochi non si allargano oltre.
        let tot = area.w.clamp(104 * n, 240 * n);
        self.mx.x = self.mx.x.clamp(0, tot - area.w.min(tot));
        self.mx.posti.clear();
        let old = p.clip_to(area);
        let mut zone = Vec::new();
        for c in 0..n as usize {
            let (x, dopo) = (tot * c as i32 / n, tot * (c as i32 + 1) / n);
            let (q, w) = (Rect::new(area.x + x - self.mx.x, area.y, dopo - x, area.h), dopo - x);
            if q.r() < area.x || q.x > area.r() {
                continue;
            }
            let t = &self.song.tracks[c];
            let ((segno, col), su) = (vista::aspetto(t), c == self.traccia);
            if su {
                p.fill(q, mix(b.carta, b.viva, 110));
            }
            p.fill(Rect::new(q.r() - 1, q.y, 1, q.h), b.giunto);
            p.fill(Rect::new(q.x, q.y, q.w - 1, 2), col);
            zone.push((q, Zona::Canale(c)));
            let nw = p.width_raw(b.t[2], &t.name, Face::Ui, if su { Weight::Bold } else { Weight::Regular }).min(w - 40);
            let x = q.cx() - (nw + 24) / 2;
            draw_sym(p, cx.icons, segno, Rect::new(x, q.y + 22, 16, 16), col);
            b.vero(p, Rect::new(x + 24, q.y + 20, nw + 2, 20), 2, &t.name, b.ink, su);
            // In fondo M e S, sopra le due manopole, il resto è la corsa.
            let y = q.b() - 118;
            let corsa = Rect::new(q.cx() - 46, q.y + 62, 80, y - 24 - q.y - 62);
            if corsa.h > 40 {
                zone.push((b.fader_di(p, corsa, vista::db(t.vol_at(self.testina)), self.motore.livelli.0.get(c).copied().unwrap_or([-120.0; 2]), false, Some(col)), Zona::Cursore(c)));
            }
            for (k, (nome, v)) in [("Sala", t.fx.reverb), ("Eco", t.fx.echo)].into_iter().enumerate() {
                let z = Rect::new(q.cx() - 52 + 52 * k as i32, y, 52, 64);
                let tinta = if p.tocco(z) > 0 { mix(col, b.ink, 90) } else { col };
                b.manopola(p, z.cx(), z.y + 20, 16, -1.0, v as f32 / 50.0 - 1.0, tinta);
                p.center_ex(Rect::new(z.x, z.y + 42, z.w, 18), b.t[1], nome, b.ink2, Face::Ui, Weight::Regular);
                zone.push((z, Zona::Faci(Cosa::Manda(c, k))));
            }
            for (k, (s, acceso, z, tinta)) in [("M", t.mute, Zona::Muto(c), b.accento), ("S", t.solo, Zona::Solo(c), b.ambra)].into_iter().enumerate() {
                if su || acceso {
                    let l = Rect::new(q.cx() - 22 + 24 * k as i32, q.b() - 38, 20, 18);
                    b.lettera(p, l, s, acceso.then_some(tinta), su);
                    zone.push((l, z));
                }
            }
        }
        p.restore(old);
        zone.iter_mut().for_each(|z| z.0 = z.0.intersect(&area));
        self.zone.extend(zone);
    }

    /// Quanto è alto il brano, a parole.
    pub(super) fn dice_volume(&self, b: &Banco) -> (&'static str, Color) {
        match self.mx.volume.tutto {
            None => ("Lo ascolto tutto…", b.ink3),
            Some((_, punta)) if punta > -0.1 => ("In qualche punto gracchia: abbassa le tracce", b.ambra),
            Some((l, _)) if l < mixer::OBIETTIVO - 3.0 => ("Più piano degli altri brani", b.ink2),
            Some((l, _)) if l > mixer::OBIETTIVO + 3.0 => ("Più forte degli altri brani", b.ink2),
            _ => ("Alto quanto gli altri brani", b.ink2),
        }
    }

    /// I quattro caratteri, quanto, e se il brano è forte come gli altri.
    fn tutto_il_brano(&mut self, p: &mut Painter, b: &Banco, r: Rect) {
        p.fill(r, b.carta);
        let (x, w) = (r.x + 16, r.w - 32);
        b.testo(p, Rect::new(x, r.y, w, CAPO), 2, "Tutto il brano", b.ink, true);
        let mut y = r.y + CAPO + 2;
        let ha = self.carattere();
        for (k, (nome, dice)) in CARATTERI.into_iter().enumerate() {
            let (q, su) = (Rect::new(r.x, y, r.w, 52), ha.is_some_and(|h| h.0 == k));
            if su || p.tocco(q) > 0 {
                p.fill(q, if su { fade(b.accento, 40) } else { b.riga });
            }
            b.testo(p, Rect::new(x, y + 7, w, 20), 2, nome, b.ink, su);
            b.testo(p, Rect::new(x, y + 27, w, 18), 1, dice, if su { b.ink2 } else { b.ink3 }, false);
            self.zone.push((q, Zona::Faci(Cosa::Carattere(k as u8))));
            y += 52;
        }
        if let Some((_, quanto)) = ha {
            b.testo(p, Rect::new(x, y + 4, 90, 36), 2, "Quanto", b.ink, false);
            let q = Rect::new(r.r() - 16 - 140, y + 4, 140, 36);
            b.cursa(p, q, quanto as f32 / 100.0);
            self.zone.push((q, Zona::Faci(Cosa::Corsa(Quale::Quanto))));
            y += 44;
        }
        y += 6;
        p.fill(Rect::new(r.x, y, r.w, 1), b.giunto);
        b.testo(p, Rect::new(x, y + 6, w, 24), 2, "Volume", b.ink, true);
        // Da −30 a −6 LUFS: la tacca è dove stanno gli altri brani.
        let posto = |l: f32| (((l + 30.0) / 24.0).clamp(0.0, 1.0) * w as f32) as i32;
        let barra = Rect::new(x, y + 38, w, 6);
        p.rrect(barra, 3, b.linea);
        if let Some((l, _)) = self.mx.volume.tutto {
            p.rrect(Rect::new(x, barra.y, posto(l).max(6), 6), 3, b.ink3);
        }
        p.fill(Rect::new(x + posto(mixer::OBIETTIVO), barra.y - 3, 2, 12), b.ink2);
        let (dice, col) = self.dice_volume(b);
        b.testo(p, Rect::new(x, y + 52, w, 24), 1, dice, col, false);
        let q = Rect::new(x, r.b() - 52, w, 34);
        p.fill(Rect::new(r.x, q.y - 16, r.w, 1), b.giunto);
        self.bottone_condividi(p, b, q);
        if ha.is_some() && q.y - y > 150 {
            let q = Rect::new(x, q.y - 60, w, 34);
            b.bottone(p, q, if self.fac.era.is_some() { "Torna a com'è adesso" } else { "Senti com'era" }, self.fac.era.is_some());
            self.zone.push((q, Zona::Faci(Cosa::Era)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// In Semplice si mettono passi e note della scala, un giro pronto, si va a tempo, si mixa e si dà un carattere:
    /// ogni gesto è un solo Annulla, e tornando ad Avanzata il brano è lo stesso.
    #[test]
    fn semplice_e_lo_stesso_brano() {
        let mut d = crate::Desk::new(1680, 1050, 256);
        d.cfg.dia_facile = true;
        let id = d.open(AppKind::Diapason, None);
        d.app_of(id).unwrap().modello(1, 0);
        d.settle();
        fn io(d: &mut crate::Desk, id: u32) -> &mut Diapason {
            d.frame(&mut vec![0; (d.dw * d.dh) as usize], d.dw as usize);
            unsafe { &mut *(d.app_of(id).unwrap().as_mut() as *mut dyn App as *mut Diapason) }
        }
        fn dove(d: &mut crate::Desk, id: u32, z: Zona) -> Rect {
            io(d, id).zone.iter().rev().find(|q| q.1 == z).unwrap_or_else(|| panic!("{z:?} si vede")).0
        }
        let (no, ctrl) = (Mods::NONE, Mods { ctrl: true, ..Mods::NONE });
        io(&mut d, id).motore = suona::tests::diretta();
        let intero = io(&mut d, id).song.clone();
        let torna = |d: &mut crate::Desk| {
            assert!(io(d, id).song != intero, "qualcosa è cambiato");
            d.key(Key::Char('z'), ctrl);
            assert!(io(d, id).song == intero, "un solo Annulla lo riporta");
        };
        // La batteria ha lo strumento e i passi; un passo vuoto si mette in quella battuta.
        assert_eq!(io(&mut d, id).schede_di().len(), 2);
        d.key(Key::Char('n'), no);
        let a = io(&mut d, id);
        assert!(a.sotto() == Some(0) && a.passi_su());
        let s = io(&mut d, id).mus.colpi[0].iter().position(|&c| c == 0).unwrap() as u32;
        let z = dove(&mut d, id, Zona::Musi(musica::Cosa::Colpo(0, s)));
        d.click(z.cx(), z.cy());
        assert!(io(&mut d, id).mus.colpi[0][s as usize] > 0);
        torna(&mut d);
        // Gli archi: solo le righe della scala, e la corsa mette a tempo quello che c'è.
        (0..6).for_each(|_| d.key(Key::Down, no));
        let a = io(&mut d, id);
        assert!(a.sotto() == Some(0) && !a.passi_su() && a.quante_righe(false) < 70, "{} righe", a.quante_righe(false));
        let z = dove(&mut d, id, Zona::Faci(Cosa::Corsa(Quale::Tempo)));
        d.click(z.r() - 1, z.cy());
        let (q, a) = (io(&mut d, id).sul_rullo().unwrap(), io(&mut d, id));
        let (v, at) = (a.song.suonate(q), a.song.tracks[q.0].regions[q.1].at);
        assert!(a_tempo(&a.song, at, &v) > 0.97, "{}", a_tempo(&a.song, at, &v));
        torna(&mut d);
        // Un giro pronto, diverso da quello dell'inizio.
        d.key(Key::Char('a'), no);
        let z = dove(&mut d, id, Zona::Faci(Cosa::Giro(3)));
        d.click(z.cx(), z.cy());
        torna(&mut d);
        // Mixare: il cursore, la sala, il carattere e quanto.
        d.key(Key::Char('x'), no);
        let z = dove(&mut d, id, Zona::Faci(Cosa::Manda(2, 0)));
        d.drag_mouse(z.cx(), z.y + 20, z.cx(), z.y - 20);
        assert!(io(&mut d, id).song.tracks[2].fx.reverb > intero.tracks[2].fx.reverb);
        torna(&mut d);
        let z = dove(&mut d, id, Zona::Cursore(2));
        d.drag_mouse(z.cx(), z.cy(), z.cx(), z.cy() + 60);
        torna(&mut d);
        let z = dove(&mut d, id, Zona::Faci(Cosa::Carattere(1)));
        d.click(z.cx(), z.cy());
        let caldo = io(&mut d, id).song.clone();
        assert_eq!(caldo.carattere().map(|c| c.0), Some(1));
        let z = dove(&mut d, id, Zona::Faci(Cosa::Corsa(Quale::Quanto)));
        d.drag_mouse(z.cx(), z.cy(), z.r() + 20, z.cy());
        assert_eq!(io(&mut d, id).song.carattere(), Some((1, 100)));
        d.key(Key::Char('z'), ctrl);
        // «Senti com'era» non tocca il brano, e segue quello che si cambia intanto.
        let z = dove(&mut d, id, Zona::Faci(Cosa::Era));
        d.click(z.cx(), z.cy());
        d.key(Key::Char(' '), no);
        d.settle();
        let a = io(&mut d, id);
        assert!(a.motore.suona() && a.song == caldo && a.fac.era.as_ref().is_some_and(|s| s.carattere().is_none() && s.tracks == caldo.tracks));
        d.key(Key::Char(' '), no);
        // Di nuovo ad Avanzata: stesso brano, il carattere sono cinque effetti sull'uscita.
        d.menu_action(AVANZATA);
        d.settle();
        let a = io(&mut d, id);
        assert!(!a.facile && a.fac.era.is_none() && a.song == caldo && a.song.master.fxs.len() == intero.master.fxs.len() + 5);
        assert!(!d.cfg.dia_facile);
        torna(&mut d);
    }
}
