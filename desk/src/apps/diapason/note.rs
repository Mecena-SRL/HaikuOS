//! Il pannello sotto, «Note»: le note del pezzo scelto, per ogni strumento e per la batteria. Quello che la mano
//! tira si vede già dov'è (`Song::muovi`); quando lascia diventa il brano, e si annulla come ogni altra mossa.
use super::*;
use crate::banco::{Banco, CAPO};
use crate::geom::{fade, mix, rgb};
use crate::icons::Sym;
use suite::diapason::{gen, name, scrivi::{fila, Mossa, RITMO}, studio::chord_at, Note};

/// Le griglie delle note.
pub(super) const GRIGLIE: [(&str, u32); 7] = [("1/4", TPQ), ("1/8", TPQ / 2), ("1/8 in terzine", TPQ / 3), ("1/16", TPQ / 4), ("1/16 in terzine", TPQ / 6), ("1/32", TPQ / 8), ("Libera", 1)];
/// Righello degli accordi e corsia della forza.
const ACCORDI: i32 = 22;
const FORZA: i32 = 52;

pub(super) struct Rullo {
    /// Aperto; e se i tasti (Canc, le frecce, copia) vanno alle note o ai pezzi.
    pub su: bool,
    /// Che cosa si vede sotto: 0 le note, 1 gli accordi (`armonia`), 2 i musicisti (`musica`).
    pub scheda: u8,
    pub fuoco: bool,
    pub pezzo: Option<Pezzo>,
    pub scelte: Vec<usize>,
    pub penna: bool,
    pub griglia: usize,
    /// Un'altra traccia, in trasparenza.
    pub velo: Option<usize>,
    prese: Vec<Note>,
    /// Il pannello si vedeva già al disegno prima.
    pub era: bool,
    /// Il pezzo per cui la vista è adattata.
    visto: Option<(Pezzo, u32, u32)>,
    /// Punti per battuta (in 1/64), primo tick, altezza di una riga, quanto si è scesi.
    zoom: i32,
    x0: u32,
    pub alta: i32,
    y0: i32,
    /// Semplice: le note delle righe, dal basso. Vuoto: tutte.
    scala: Vec<u8>,
    /// La prossima nota: lunga e forte come l'ultima toccata.
    lunga: u32,
    forza: u8,
    pub area: Rect,
}

impl Default for Rullo {
    fn default() -> Rullo {
        Rullo { su: false, scheda: 0, fuoco: false, pezzo: None, scelte: Vec::new(), penna: false, griglia: 3, velo: None, prese: Vec::new(), era: false, visto: None, zoom: 0, x0: 0, alta: 8, y0: 0, scala: Vec::new(), lunga: TPQ / 2, forza: 90, area: Rect::default() }
    }
}

/// Il nome di una nota, senza l'ottava.
fn nome(key: u8) -> String {
    name(key).trim_end_matches(|c: char| c.is_ascii_digit() || c == '-').replace('#', "♯")
}

/// Quanto dura una nota, come la si legge: «1/8», «3/16», se no in movimenti.
fn durata(len: u32) -> String {
    let (s, sedici) = (4 * TPQ, TPQ / 4);
    match len {
        0 => String::new(),
        _ if s % len == 0 && s / len <= 64 => format!("1/{}", s / len),
        _ if len % sedici == 0 => format!("{}/16", len / sedici),
        _ => format!("{},{:02} mov.", len / TPQ, len % TPQ * 100 / TPQ),
    }
}

impl Diapason {
    /// Il pezzo di cui si vedono le note: quello scelto, o l'ultimo guardato, o il primo della traccia.
    pub(super) fn sul_rullo(&mut self) -> Option<Pezzo> {
        let suona = |p: &Pezzo| self.song.pezzo(*p).is_some_and(|r| !matches!(r.body, Body::Audio(_)) && !gen::is_audio(r));
        let t = self.traccia;
        // In Semplice sotto c'è sempre la traccia scelta: il pezzo dov'è la testina, o il suo primo.
        let mia = |p: &Pezzo| !self.facile || p.0 == t;
        let q = self.scelti.first().copied().filter(mia).or(self.rullo.pezzo.filter(mia)).filter(suona).or_else(|| {
            let v = &self.song.tracks.get(t)?.regions;
            let qui = |p: &Pezzo| (v[p.1].at..v[p.1].end()).contains(&self.testina);
            (0..v.len()).map(|i| (t, i)).find(|p| self.facile && suona(p) && qui(p)).or_else(|| (0..v.len()).map(|i| (t, i)).find(suona))
        });
        if q != self.rullo.pezzo {
            self.rullo.pezzo = q;
            self.rullo.scelte.clear();
        }
        q
    }
    fn ritmo(&self, q: Pezzo) -> bool {
        self.a_colpi(q.0)
    }
    /// Le note del pezzo dopo la mossa `m`, e quelle scelte: copiando sono le copie.
    fn dopo(&self, q: Pezzo, m: Mossa, copia: bool) -> (Vec<Note>, Vec<usize>) {
        let (mut v, mut scelte) = (self.song.suonate(q), self.rullo.scelte.clone());
        if copia {
            let w: Vec<Note> = scelte.iter().filter_map(|&i| v.get(i).copied()).collect();
            scelte = (v.len()..v.len() + w.len()).collect();
            v.extend(w);
        }
        let len = self.song.pezzo(q).map_or(1, |r| r.len);
        // Su righe che non sono semitoni si sale di riga in riga.
        if let (Mossa::Sposta { dt, su, ritmo: false }, false) = (m, self.rullo.scala.is_empty()) {
            let righe: Vec<i32> = scelte.iter().filter_map(|&i| v.get(i)).map(|n| self.riga_di(false, n.key)).collect();
            let su = su.clamp(-righe.iter().min().copied().unwrap_or(0), self.quante_righe(false) - 1 - righe.iter().max().copied().unwrap_or(0));
            let mut w = self.song.muovi(len, &v, &scelte, Mossa::Sposta { dt, su: 0, ritmo: false });
            scelte.iter().zip(righe).for_each(|(&i, k)| if let Some(n) = w.get_mut(i) { n.key = self.nota_di(false, k + su) });
            return (w, scelte);
        }
        (self.song.muovi(len, &v, &scelte, m), scelte)
    }
    /// Le note come si vedono adesso, con la mano che tira.
    fn adesso(&self, q: Pezzo) -> (Vec<Note>, Vec<usize>) {
        match self.gesto {
            Gesto::Nota { m, copia, vivo: true, .. } => self.dopo(q, m, copia),
            _ => (self.song.suonate(q), self.rullo.scelte.clone()),
        }
    }
    /// Si vedono le note.
    fn note_su(&self) -> bool {
        self.sotto() == Some(0) && !self.passi_su()
    }
    /// Le note scelte del pezzo che si guarda, per il pannello di lato.
    pub(super) fn scelte_ora(&self) -> Vec<Note> {
        let Some(q) = self.rullo.pezzo.filter(|_| self.note_su() && self.rullo.fuoco) else { return Vec::new() };
        let (v, s) = self.adesso(q);
        s.iter().filter_map(|&i| v.get(i).copied()).collect()
    }
    /// Scrive le note e sceglie `scelte`.
    fn riscrivi(&mut self, q: Pezzo, v: Vec<Note>, scelte: Vec<usize>) {
        if v != self.song.suonate(q) {
            self.cambia(|s| s.scrivi(q, v));
        }
        self.rullo.scelte = scelte;
    }
    /// Una mossa sulle note scelte, o su tutte se non ce n'è.
    fn mossa(&mut self, m: Mossa) {
        let Some(q) = self.sul_rullo() else { return };
        let tutte = self.rullo.scelte.is_empty();
        if tutte {
            self.rullo.scelte = (0..self.song.suonate(q).len()).collect();
        }
        let (v, s) = self.dopo(q, m, false);
        self.riscrivi(q, v, if tutte { Vec::new() } else { s });
    }

    // ------------------------------------------------------------ lo spazio

    pub(super) fn nx(&self, t: u32) -> i32 {
        let l = &self.rullo;
        l.area.x + ((t as i64 - l.x0 as i64) * l.zoom as i64 / (64 * self.song.bar() as i64)) as i32
    }
    fn nt(&self, x: i32) -> i64 {
        let l = &self.rullo;
        l.x0 as i64 + (x - l.area.x) as i64 * 64 * self.song.bar() as i64 / l.zoom.max(1) as i64
    }
    pub(super) fn quante_righe(&self, ritmo: bool) -> i32 {
        if ritmo { RITMO.len() as i32 } else if self.rullo.scala.is_empty() { 128 } else { self.rullo.scala.len() as i32 }
    }
    fn riga_di(&self, ritmo: bool, key: u8) -> i32 {
        if ritmo { fila(key) as i32 } else if self.rullo.scala.is_empty() { key as i32 } else { self.rullo.scala.partition_point(|&k| k < key) as i32 }
    }
    /// La nota di una riga.
    fn nota_di(&self, ritmo: bool, riga: i32) -> u8 {
        if ritmo { RITMO[riga as usize].0 } else { self.rullo.scala.get(riga as usize).copied().unwrap_or(riga as u8) }
    }
    /// Semplice: una riga per ogni nota della scala. Se il pezzo ne ha una fuori, la sua riga si apre fra le altre.
    fn apri_righe(&mut self, ritmo: bool, v: &[Note]) {
        if self.gesto != Gesto::No {
            return;
        }
        let (s, scala) = (&self.song, self.song.scale());
        let righe: Vec<u8> = if !self.facile || ritmo { Vec::new() } else {
            (12..120u8).filter(|&k| scala.contains(&((k + 12 - s.key % 12) % 12)) || v.iter().any(|n| n.key == k)).collect()
        };
        if righe != self.rullo.scala {
            self.rullo.scala = righe;
            self.adatta_note();
        }
    }
    /// La riga sotto `y`, contata dal basso.
    fn riga_a(&self, ritmo: bool, y: i32) -> i32 {
        let l = &self.rullo;
        (self.quante_righe(ritmo) - 1 - (y - l.area.y + l.y0).div_euclid(l.alta.max(1))).clamp(0, self.quante_righe(ritmo) - 1)
    }
    fn ny(&self, ritmo: bool, riga: i32) -> i32 {
        let l = &self.rullo;
        l.area.y - l.y0 + (self.quante_righe(ritmo) - 1 - riga) * l.alta
    }
    /// Il punto della griglia del brano più vicino, dall'inizio del pezzo.
    fn aggancia_nota(&self, at: u32, t: i64, sotto: bool) -> i64 {
        let g = GRIGLIE[self.rullo.griglia].1;
        let t = t + at as i64;
        (if sotto { t.max(0) / g as i64 * g as i64 } else { self.song.aggancia(t, g) as i64 }) - at as i64
    }
    fn ferma_vista(&mut self, len: u32, ritmo: bool) {
        let (bar, righe) = (self.song.bar() as i64, self.quante_righe(ritmo));
        let l = &mut self.rullo;
        l.zoom = l.zoom.clamp((l.area.w as i64 * 64 * bar / len.max(1) as i64).min(4000 * 64) as i32, 4000 * 64);
        let vista = l.area.w as i64 * 64 * bar / l.zoom as i64;
        l.x0 = (l.x0 as i64).clamp(0, (len as i64 - vista).max(0)) as u32;
        l.y0 = l.y0.clamp(0, (righe * l.alta - l.area.h).max(0));
    }
    /// Il pezzo intero, fino a otto battute, e l'altezza che fa entrare le sue note.
    pub(super) fn adatta_note(&mut self) {
        self.rullo.visto = None;
    }
    fn inquadra(&mut self, q: Pezzo, v: &[Note]) {
        let Some(chi) = self.song.pezzo(q).map(|r| (q, r.at, r.len)) else { return };
        let ritmo = self.ritmo(q);
        if self.rullo.visto != Some(chi) {
            self.rullo.visto = Some(chi);
            let righe: Vec<i32> = v.iter().map(|n| self.riga_di(ritmo, n.key)).collect();
            let (lo, hi) = (righe.iter().min().copied().unwrap_or(if ritmo { 0 } else { self.riga_di(false, 60) }), righe.iter().max().copied().unwrap_or(if ritmo { 7 } else { self.riga_di(false, 72) }));
            let (tutte, larghe) = (self.quante_righe(ritmo), !self.rullo.scala.is_empty());
            let l = &mut self.rullo;
            l.alta = if ritmo { (l.area.h / tutte).clamp(12, 18) } else if larghe { (l.area.h / (hi - lo + 3)).clamp(22, 32) } else { (l.area.h / (hi - lo + 3)).clamp(6, 14) };
            l.zoom = (l.area.w as i64 * 64 * self.song.bar() as i64 / chi.2.min(8 * self.song.bar()).max(1) as i64) as i32;
            l.x0 = 0;
            l.y0 = if ritmo { i32::MAX } else { (tutte - 1) * l.alta - (lo + hi) * l.alta / 2 - (l.area.h - l.alta) / 2 };
        }
        self.ferma_vista(chi.2, ritmo);
    }

    // ------------------------------------------------------------ il disegno

    pub(super) fn note(&mut self, cx: &mut Ctx, p: &mut Painter, b: &Banco, r: Rect) {
        p.fill(r, b.carta);
        let (testa, corpo) = r.split_top(CAPO);
        let q = self.sul_rullo();
        let fine = self.schede(p, b, testa);
        if let Some(q) = q {
            let v = self.song.suonate(q);
            self.apri_righe(self.ritmo(q), &v);
        }
        let mut x;
        if self.facile {
            let v = q.map(|q| self.adesso(q).0).unwrap_or_default();
            x = self.testa_note(p, b, Rect::new(fine + 20, r.y, r.r() - fine - 20, CAPO), q, &v);
        } else {
            let g = Rect::new(r.r() - 14 - 56, r.y + 4, 56, 24);
            let zone = b.gruppo(p, cx.icons, g, &[(Some(Sym::Scegli), "Scegli e sposta"), (Some(Sym::Edit), "Disegna · B")], self.rullo.penna as usize);
            self.zone.extend(zone.into_iter().zip([Zona::Penna(false), Zona::Penna(true)]));
            let t = b.tendina(p, cx.icons, Rect::new(g.x - 140, r.y, 124, CAPO), GRIGLIE[self.rullo.griglia].0);
            x = b.destra(p, Rect::new(t.x - 80, r.y, 76, CAPO), 1, "Griglia", b.ink2);
            self.zone.push((t, Zona::Griglia));
            if r.w >= 700 {
                let velo = self.rullo.velo.and_then(|t| self.song.tracks.get(t)).map(|t| t.name.clone());
                let t = b.tendina(p, cx.icons, Rect::new(x - 150, r.y, 128, CAPO), velo.as_deref().unwrap_or("Nessuna"));
                x = b.destra(p, Rect::new(t.x - 100, r.y, 96, CAPO), 1, "In trasparenza", b.ink2);
                self.zone.push((t, Zona::Velo));
            }
        }
        let (Some(q), true) = (q, corpo.h > 60) else {
            p.fill(corpo, b.incavo);
            b.testo(p, Rect::new(r.x + 16, corpo.y + 8, r.w - 32, 24), 1, "Scegli un pezzo suonato da uno strumento: qui si vedono le sue note.", b.ink3, false);
            return;
        };
        let (v, scelte) = self.adesso(q);
        let ritmo = self.ritmo(q);
        let (tr, reg) = (&self.song.tracks[q.0], &self.song.tracks[q.0].regions[q.1]);
        let (at, len, bar) = (reg.at, reg.len, self.song.bar());
        // Di chi sono: e se le suona qualcuno da sé, che toccandole diventano di chi scrive.
        let da_se = !matches!(reg.body, Body::Midi(_));
        let di = if reg.name.is_empty() { tr.name.clone() } else { format!("{} · {}", tr.name, reg.name) };
        let largo = Rect::new(fine + 14, r.y, x - fine - 34, CAPO);
        let fine = if self.facile { largo.x - 12 } else { b.vero(p, largo, 1, &di, b.ink2, false) };
        if da_se && largo.r() - fine > 180 {
            b.testo(p, Rect::new(fine + 12, r.y, largo.r() - fine - 12, CAPO), 1, "Suona da sé: cambia una nota e diventa tuo", b.ink3, false);
        }
        let c = vista::aspetto(tr).1;
        let tasti = if ritmo { 124 } else if self.facile { 74 } else { 44 };
        let forza = if corpo.h > 170 && !self.facile { FORZA } else { 0 };
        self.rullo.area = Rect::new(r.x + tasti, corpo.y + ACCORDI, r.w - tasti, corpo.h - ACCORDI - forza);
        self.inquadra(q, &v);
        let a = self.rullo.area;
        let alta = self.rullo.alta;
        let t1 = (self.nt(a.r()).max(0) as u32).min(len);
        let x1 = self.nx(len).min(a.r());
        p.fill(Rect::new(r.x, corpo.y, r.w, corpo.h), b.incavo);
        p.fill(Rect::new(r.x, corpo.y, r.w, ACCORDI), b.carta);

        // Le righe: quelle fuori dalla scala un poco più spente.
        let old = p.clip_to(Rect::new(r.x, a.y, r.w, a.h));
        let (su, giu) = (self.riga_a(ritmo, a.y), self.riga_a(ritmo, a.b()));
        let scala = self.song.scale();
        let fuori = |k: i32| !scala.contains(&((self.nota_di(ritmo, k) as i32 - self.song.key as i32).rem_euclid(12) as u8));
        for k in giu..=su {
            let y = self.ny(ritmo, k);
            if !ritmo && fuori(k) {
                p.fill(Rect::new(a.x, y, x1 - a.x, alta), mix(b.incavo, b.giunto, 150));
            }
            if ritmo || alta >= 10 || matches!(k % 12, 0 | 5) {
                p.fill(Rect::new(a.x, y + alta - 1, x1 - a.x, 1), b.riga);
            }
        }
        // Il tempo: battute, movimenti, e la griglia quando si riesce a mirarla.
        let largo = |g: u32| self.rullo.zoom as i64 * g as i64 / (64 * bar as i64);
        let g = GRIGLIE[self.rullo.griglia].1;
        let g = [g, 2 * g, self.song.beat(), bar].into_iter().find(|&g| largo(g) >= if self.facile { 24 } else { 9 }).unwrap_or(bar);
        let da = at + self.rullo.x0;
        let mut t = da.div_ceil(g) * g;
        while t < at + t1 {
            let col = if t % bar == 0 { b.forte } else if t % self.song.beat() == 0 { b.linea } else { b.riga };
            p.fill(Rect::new(self.nx(t - at), a.y, 1, a.h), col);
            t += g;
        }

        // Un'altra traccia dietro, solo il suo filo.
        if let Some(o) = self.rullo.velo.filter(|&t| t != q.0).and_then(|t| self.song.tracks.get(t)) {
            let c = vista::aspetto(o).1;
            for z in o.regions.iter().filter(|z| z.at < at + len && z.end() > at) {
                for n in gen::notes(&self.song, z).iter().filter(|n| n.at < z.len) {
                    let (n0, n1) = ((z.at + n.at) as i64 - at as i64, (z.at + n.end().min(z.len)) as i64 - at as i64);
                    if n1 > 0 && n0 < len as i64 {
                        let (x, fine) = (self.nx(n0.max(0) as u32), self.nx(n1.min(len as i64) as u32));
                        let q = Rect::new(x, self.ny(ritmo, self.riga_di(ritmo, n.key)), (fine - x - 1).max(3), alta - 1);
                        p.rrect(q, 2, fade(c, 40));
                        p.stroke(q, 2, 1, fade(c, 120));
                    }
                }
            }
        }

        // Le note: più forte, più piena.
        let mut zone = vec![(a, Zona::Rullo)];
        let ora = self.testina as i64 - at as i64;
        let mut accesi = Vec::new();
        let colore = |n: &Note, scelta: bool| if scelta { b.ink } else { mix(b.incavo, c, 110 + n.vel as u32) };
        for (i, n) in v.iter().enumerate() {
            let k = self.riga_di(ritmo, n.key);
            if self.motore.suona() && (n.at as i64..n.end() as i64).contains(&ora) {
                accesi.push(k);
            }
            let (x, y) = (self.nx(n.at), self.ny(ritmo, k));
            // Un colpo non dura: la sua nota è lunga quanto un passo della griglia, al più.
            let fine = if ritmo { self.nx(n.at + n.len.min(TPQ / 4)) } else { self.nx(n.end().min(len)) };
            let z = Rect::new(x, y, (fine - x - 1).max(4), alta - 1);
            if z.r() < a.x || z.x > a.r() || z.b() < a.y || z.y > a.b() {
                continue;
            }
            let scelta = scelte.contains(&i);
            let z = if self.facile { Rect::new(z.x + 1, z.y + 1, z.w - 1, z.h - 2) } else { z };
            p.rrect(z, if self.facile { 4 } else { 2 }, colore(n, scelta));
            if alta >= 13 && z.w > 26 && !ritmo {
                b.vero(p, Rect::new(z.x + 6, z.y, z.w - 8, z.h), self.facile as usize, &nome(n.key), if scelta { b.carta } else { rgb(0x0E141C) }, self.facile);
            }
            zone.push((z.intersect(&a), Zona::Nota(i)));
        }
        if let Gesto::LazoNote { x, y, x1, y1 } = self.gesto {
            let q = Rect::new(x.min(x1), y.min(y1), (x1 - x).abs() + 1, (y1 - y).abs() + 1);
            p.fill(q, fade(b.accento, 36));
            p.stroke(q, 0, 1, b.accento);
        }

        // I tasti, o i nomi dei tamburi; quelli che suonano adesso si accendono.
        let (bianco, nero) = vivo::avorio(b);
        p.fill(Rect::new(r.x, a.y, tasti, a.h), if ritmo || self.facile { b.carta } else { bianco });
        for k in giu..=su {
            let z = Rect::new(r.x, self.ny(ritmo, k), tasti, alta);
            let acceso = accesi.contains(&k);
            // Si toccano, e si sentono.
            zone.push((z.intersect(&Rect::new(r.x, a.y, tasti, a.h)), Zona::Tasto(q.0, self.nota_di(ritmo, k))));
            if ritmo {
                b.testo(p, Rect::new(z.x + 16, z.y, z.w - 22, z.h), 0, RITMO[k as usize].1, if acceso { c } else { b.ink2 }, acceso);
                continue;
            }
            if self.facile {
                let n = self.nota_di(false, k);
                let casa = n % 12 == self.song.key % 12;
                b.vero(p, Rect::new(z.x + 16, z.y, z.w - 20, z.h), 2, &nome(n), if acceso { c } else if casa { b.ink } else { b.ink2 }, casa || acceso);
                continue;
            }
            let e_nero = matches!(k % 12, 1 | 3 | 6 | 8 | 10);
            if acceso {
                p.fill(z, c);
            }
            if e_nero {
                p.fill(Rect::new(z.x, z.y, z.w * 3 / 5, z.h), if acceso { c } else { nero });
            } else if matches!(k % 12, 0 | 5) {
                p.fill(Rect::new(z.x, z.b() - 1, z.w, 1), rgb(0xA3A8AF));
            }
            if k % 12 == 0 {
                b.destra(p, Rect::new(z.x, z.b() - 13, z.w - 4, 13), 0, &format!("{}", k / 12 - 1), rgb(0x5A616A));
            }
        }
        p.fill(Rect::new(a.x - 1, a.y, 1, a.h), b.giunto);
        p.restore(old);

        // Sopra, le battute con l'accordo che cambia; sotto, la forza a steli.
        let su = Rect::new(a.x, corpo.y, a.w, ACCORDI);
        let old = p.clip_to(Rect::new(a.x, corpo.y, a.w, corpo.h));
        let salta = [1, 2, 4, 8].into_iter().find(|n| largo(bar) * n >= 44).unwrap_or(16) as u32;
        let mut prima = None;
        for n in (at + self.rullo.x0) / bar..=(at + t1) / bar {
            let t = (n * bar).max(at);
            let x = self.nx(t - at);
            if n % salta != 0 || t >= at + len {
                continue;
            }
            p.fill(Rect::new(x, su.y + 2, 1, su.h - 2), b.forte);
            let fine = b.testo(p, Rect::new(x + 6, su.y, 40, su.h), 1, &format!("{}", n + 1), b.ink3, false);
            let acc = chord_at(&self.song, t);
            if prima != Some((acc.root, acc.q)) {
                b.vero(p, Rect::new(fine + 6, su.y, x + (largo(bar) * salta as i64) as i32 - fine - 8, su.h), 1, &acc.scritto(), b.ink, true);
            }
            prima = Some((acc.root, acc.q));
        }
        zone.push((su, Zona::Accordi));
        p.restore(old);
        if forza > 0 {
            let f = Rect::new(a.x, a.b(), a.w, forza);
            p.fill(Rect::new(r.x, f.y, r.w, f.h), b.carta);
            p.fill(Rect::new(r.x, f.y, r.w, 1), b.giunto);
            b.testo(p, Rect::new(r.x + if ritmo { 16 } else { 6 }, f.y + 4, tasti - 8, 18), 0, "Forza", b.ink3, false);
            let old = p.clip_to(f);
            // Le scelte per ultime, sopra alle altre dello stesso accordo.
            let (altre, mie): (Vec<_>, Vec<_>) = v.iter().enumerate().partition(|(i, _)| !scelte.contains(i));
            for (i, n) in altre.into_iter().chain(mie) {
                let (x, h) = (self.nx(n.at), (n.vel as i32 * (forza - 14) / 127).max(2));
                let col = colore(n, scelte.contains(&i));
                p.fill(Rect::new(x + 1, f.b() - 4 - h, 2, h), col);
                p.rrect(Rect::new(x - 1, f.b() - 6 - h, 6, 6), 3, col);
            }
            p.restore(old);
            zone.push((f, Zona::Forza));
        }
        if ora >= 0 && ora < len as i64 {
            let x = self.nx(ora as u32);
            if (a.x..a.r()).contains(&x) {
                p.fill(Rect::new(x, su.b() - 6, 1, corpo.b() - su.b() + 6), b.ink);
            }
        }
        self.zone.extend(zone);
    }

    // ------------------------------------------------------------ la mano

    /// Preme nel pannello.
    pub(super) fn giu_note(&mut self, z: Zona, x: i32, y: i32, clicks: u8, m: Mods) {
        let Some(q) = self.sul_rullo() else { return };
        let Some((at, len)) = self.song.pezzo(q).map(|r| (r.at, r.len)) else { return };
        let ritmo = self.ritmo(q);
        let v = self.song.suonate(q);
        let nota = |m: Mossa, copia: bool, nuova: bool, i: usize| Gesto::Nota { m, x, y, i, copia, nuova, vivo: false };
        match z {
            Zona::Accordi => {
                self.vai((self.aggancia_nota(at, self.nt(x), false).max(0) as u32 + at).min(at + len));
                self.gesto = Gesto::Testina;
            }
            Zona::Nota(i) if clicks == 2 || self.rullo.penna && m.alt => {
                // Due clic su una nota la tolgono.
                let mut w = v;
                w.remove(i);
                self.riscrivi(q, w, Vec::new());
            }
            Zona::Nota(i) => {
                let l = &mut self.rullo;
                if m.shift || m.cmd() {
                    match l.scelte.iter().position(|&k| k == i) {
                        Some(k) => drop(l.scelte.remove(k)),
                        None => l.scelte.push(i),
                    }
                    return;
                } else if !l.scelte.contains(&i) {
                    l.scelte = vec![i];
                }
                (l.lunga, l.forza) = (v[i].len, v[i].vel);
                self.tocca(q.0, Some((v[i].key, v[i].vel)));
                self.gesto = match self.bordo_nota(q, i, x) {
                    Some(da) => nota(Mossa::Bordo { da, dt: 0 }, false, false, i),
                    None => nota(Mossa::Sposta { dt: 0, su: 0, ritmo }, m.alt, false, i),
                };
            }
            Zona::Rullo if self.rullo.penna || self.facile || clicks == 2 || m.cmd() => {
                // Una nota nuova, lunga come l'ultima; tirando si allunga.
                let t = self.aggancia_nota(at, self.nt(x), true).clamp(0, len as i64 - 1);
                let k = self.riga_a(ritmo, y);
                let key = if ritmo { RITMO[k as usize].0 } else { self.nota_di(false, k) };
                let lunga = if ritmo { TPQ / 4 } else { self.rullo.lunga };
                let mut w = v;
                w.push(Note::new(t, (lunga as i64).min(len as i64 - t), key as i64, self.rullo.forza as i64));
                let i = w.len() - 1;
                self.riscrivi(q, w, vec![i]);
                self.tocca(q.0, Some((key, self.rullo.forza)));
                self.gesto = nota(Mossa::Bordo { da: false, dt: 0 }, false, true, i);
            }
            Zona::Rullo => {
                if !m.shift {
                    self.rullo.scelte.clear();
                }
                self.gesto = Gesto::LazoNote { x, y, x1: x, y1: y };
            }
            Zona::Forza => {
                // Lo stelo più vicino, prima fra quelli scelti.
                let vicino = |solo: bool| {
                    let k = v.iter().enumerate().filter(|(i, _)| !solo || self.rullo.scelte.contains(i));
                    k.map(|(i, n)| ((self.nx(n.at) + 2 - x).abs(), 127 - n.vel, i)).min().filter(|k| k.0 <= 7).map(|k| k.2)
                };
                match vicino(true).or_else(|| vicino(false)) {
                    Some(i) => {
                        if !self.rullo.scelte.contains(&i) {
                            self.rullo.scelte = vec![i];
                        }
                        self.gesto = nota(Mossa::Forza(0), false, false, i);
                    }
                    None => self.rullo.scelte.clear(),
                }
            }
            _ => {}
        }
    }

    /// Il bordo di una nota sotto la mano: vero il sinistro.
    pub(super) fn bordo_nota(&self, q: Pezzo, i: usize, x: i32) -> Option<bool> {
        if self.ritmo(q) {
            return None;
        }
        let n = *self.song.suonate(q).get(i)?;
        let (a, z) = (self.nx(n.at), self.nx(n.end()));
        let m = ((z - a) / 4).min(6);
        if x < a + m { Some(true) } else if x >= z - m - 1 { Some(false) } else { None }
    }

    pub(super) fn tira_note(&mut self, x: i32, y: i32) {
        match self.gesto {
            Gesto::LazoNote { x: x0, y: y0, .. } => {
                self.gesto = Gesto::LazoNote { x: x0, y: y0, x1: x, y1: y };
                let r = Rect::new(x0.min(x), y0.min(y), (x - x0).abs() + 1, (y - y0).abs() + 1);
                self.rullo.scelte = self.zone.iter().filter_map(|z| match z.1 {
                    Zona::Nota(i) if !z.0.intersect(&r).is_empty() => Some(i),
                    _ => None,
                }).collect();
            }
            Gesto::Nota { m, x: x0, y: y0, i, copia, nuova, vivo } => {
                let Some(q) = self.rullo.pezzo else { return };
                let Some((n, at)) = self.song.suonate(q).get(i).copied().zip(self.song.pezzo(q).map(|r| r.at)) else { return };
                let vivo = vivo || (x - x0).abs() + (y - y0).abs() > 3;
                // Quella sotto la mano va sulla griglia, le altre la seguono.
                let va = |da: u32| self.aggancia_nota(at, da as i64 + self.nt(x) - self.nt(x0), false) - da as i64;
                let m = match m {
                    Mossa::Sposta { ritmo, .. } => Mossa::Sposta { dt: if (x - x0).abs() > 3 { va(n.at) } else { 0 }, su: self.riga_a(ritmo, y) - self.riga_a(ritmo, y0), ritmo },
                    Mossa::Bordo { da, .. } => {
                        // Non più corta di un passo.
                        let g = GRIGLIE[self.rullo.griglia].1.min(n.len) as i64;
                        let dt = va(if da { n.at } else { n.end() });
                        Mossa::Bordo { da, dt: if da { dt.min(n.len as i64 - g) } else { dt.max(g - n.len as i64) } }
                    }
                    Mossa::Forza(_) => Mossa::Forza((y0 - y) * 127 / (FORZA - 14)),
                    m => m,
                };
                self.gesto = Gesto::Nota { m, x: x0, y: y0, i, copia, nuova, vivo };
                // Salendo e scendendo si sente dove si va.
                if let (Mossa::Sposta { .. }, Some(k)) = (m, self.rullo.scelte.iter().position(|&k| k == i)) {
                    let (v, s) = self.adesso(q);
                    self.tocca(q.0, s.get(k).and_then(|&k| v.get(k)).map(|n| (n.key, n.vel)));
                }
            }
            _ => {}
        }
    }

    pub(super) fn su_note(&mut self, m: Mossa, copia: bool, nuova: bool, i: usize) {
        let Some(q) = self.rullo.pezzo else { return };
        let (v, s) = self.dopo(q, m, copia);
        if let Some(n) = v.get(i) {
            (self.rullo.lunga, self.rullo.forza) = (n.len, n.vel);
        }
        let fatte = self.fatte.len();
        self.riscrivi(q, v, s);
        // Metterla e allungarla è una mossa sola.
        if nuova && self.fatte.len() > fatte {
            self.fatte.pop();
        }
    }

    /// Un tasto mentre si lavora sulle note; falso se non è suo.
    pub(super) fn tasto_note(&mut self, k: Key, m: Mods) -> bool {
        let Some(q) = self.sul_rullo().filter(|_| self.note_su() && self.rullo.fuoco) else { return false };
        let ritmo = self.ritmo(q);
        let passo = GRIGLIE[self.rullo.griglia].1.max(TPQ / 32) as i64;
        let scelte = !self.rullo.scelte.is_empty();
        match k {
            Key::Esc if self.rullo.penna || scelte => {
                self.rullo.penna = false;
                self.rullo.scelte.clear();
            }
            Key::Char('b') if !m.cmd() => self.rullo.penna ^= true,
            Key::Char('q') if !m.cmd() => self.mossa(Mossa::ATempo { passo: passo as u32, quanto: 100 }),
            Key::Char('z') if !m.cmd() => self.adatta_note(),
            Key::Char('+' | '=') => self.zoom_note(true, self.rullo.area.cx()),
            Key::Char('-') => self.zoom_note(false, self.rullo.area.cx()),
            Key::Char('a') if m.cmd() => self.rullo.scelte = (0..self.song.suonate(q).len()).collect(),
            Key::Char('v') if m.cmd() => self.incolla_note(q),
            Key::Char('c' | 'x' | 'd') | Key::Delete | Key::Backspace if scelte && (m.cmd() || !matches!(k, Key::Char(_))) => {
                let v = self.song.suonate(q);
                let prese: Vec<Note> = self.rullo.scelte.iter().filter_map(|&i| v.get(i).copied()).collect();
                if matches!(k, Key::Char('c' | 'x')) {
                    self.rullo.prese = prese.clone();
                }
                match k {
                    Key::Char('c') => {}
                    Key::Char('d') => {
                        // La copia comincia dove finisce il gruppo, sulla griglia dei movimenti.
                        let (a, z) = (prese.iter().map(|n| n.at).min().unwrap_or(0), prese.iter().map(|n| n.end()).max().unwrap_or(0));
                        let dt = ((z - a).div_ceil(self.song.beat()) * self.song.beat()) as i64;
                        let len = self.song.pezzo(q).map_or(0, |r| r.len) as i64;
                        if prese.iter().all(|n| n.at as i64 + dt < len) {
                            let (v, s) = self.dopo(q, Mossa::Sposta { dt, su: 0, ritmo }, true);
                            self.riscrivi(q, v, s);
                        }
                    }
                    _ => self.via_note(),
                }
            }
            Key::Up | Key::Down if scelte => {
                // Un'ottava, di righe quante ne ha.
                let ottava = if self.rullo.scala.is_empty() { 12 } else { self.song.scale().len() as i32 };
                let n = if m.shift && !ritmo { ottava } else { 1 };
                self.mossa(Mossa::Sposta { dt: 0, su: if k == Key::Up { n } else { -n }, ritmo });
            }
            Key::Left | Key::Right if scelte => self.mossa(Mossa::Sposta { dt: if k == Key::Right { passo } else { -passo }, su: 0, ritmo }),
            _ => return false,
        }
        true
    }

    /// Toglie le note scelte.
    pub(super) fn via_note(&mut self) {
        let Some(q) = self.rullo.pezzo else { return };
        let (v, s) = (self.song.suonate(q), core::mem::take(&mut self.rullo.scelte));
        self.riscrivi(q, v.into_iter().enumerate().filter(|(i, _)| !s.contains(i)).map(|n| n.1).collect(), Vec::new());
    }

    /// Le note copiate, dalla testina se è dentro il pezzo, se no dal suo inizio.
    fn incolla_note(&mut self, q: Pezzo) {
        let Some((at, len)) = self.song.pezzo(q).map(|r| (r.at, r.len)) else { return };
        let Some(primo) = self.rullo.prese.iter().map(|n| n.at).min() else { return };
        let da = if (at..at + len).contains(&self.testina) { self.testina - at } else { 0 };
        let mut v = self.song.suonate(q);
        let n = v.len();
        v.extend(self.rullo.prese.iter().map(|n| Note { at: n.at - primo + da, ..*n }).filter(|n| n.at < len));
        let s = (n..v.len()).collect();
        self.riscrivi(q, v, s);
    }

    pub(super) fn zoom_note(&mut self, piu: bool, x: i32) {
        let Some((q, len)) = self.rullo.pezzo.and_then(|q| Some((q, self.song.pezzo(q)?.len))) else { return };
        let t = self.nt(x);
        self.rullo.zoom = if piu { self.rullo.zoom.saturating_mul(5) / 4 } else { self.rullo.zoom * 4 / 5 };
        let bar = self.song.bar() as i64;
        self.ferma_vista(len, self.ritmo(q));
        self.rullo.x0 = (t - (x - self.rullo.area.x) as i64 * 64 * bar / self.rullo.zoom as i64).max(0) as u32;
        self.ferma_vista(len, self.ritmo(q));
    }
    /// La rotella: sugli accordi ingrandisce, sulla forza va avanti, sulle note sale e scende.
    pub(super) fn rotella_note(&mut self, z: Zona, x: i32, d: i32) {
        match z {
            Zona::Accordi => self.zoom_note(d > 0, x),
            Zona::Forza => {
                let passo = 64 * self.song.bar() as i64 * 12 / self.rullo.zoom.max(1) as i64;
                self.rullo.x0 = (self.rullo.x0 as i64 - d as i64 * passo).max(0) as u32;
            }
            _ => self.rullo.y0 -= d * 8,
        }
    }
    /// La testina che esce dalla vista se la porta dietro.
    pub(super) fn segui_note(&mut self) {
        let Some(r) = self.rullo.pezzo.filter(|_| self.note_su()).and_then(|q| self.song.pezzo(q)) else { return };
        if (r.at..r.end()).contains(&self.testina) && self.gesto == Gesto::No {
            let (t, a) = (self.testina - r.at, self.rullo.area);
            if !(a.x..a.r() - 4).contains(&self.nx(t)) {
                self.rullo.x0 = t;
            }
        }
    }

    /// Le righe delle note scelte nel pannello di lato: quante, altezza, forza, durata.
    pub(super) fn voci_note(v: &[Note], ritmo: bool) -> [(&'static str, String); 3] {
        let min_max = |f: &dyn Fn(&Note) -> u32| (v.iter().map(f).min().unwrap_or(0), v.iter().map(f).max().unwrap_or(0));
        let tra = |(a, z): (u32, u32), f: &dyn Fn(u32) -> String| if a == z { f(a) } else { format!("{}–{}", f(a), f(z)) };
        let alta = |k: u32| if ritmo { crate::lang::tr(RITMO[fila(k as u8)].1).into() } else { name(k as u8) };
        let d = min_max(&|n| n.len);
        [("Altezza", if ritmo && v.len() > 1 { crate::lang::tr("varie").into() } else { tra(min_max(&|n| n.key as u32), &alta) }),
         ("Forza", tra(min_max(&|n| n.vel as u32), &|k| format!("{k}"))),
         ("Durata", if d.0 == d.1 { durata(d.0) } else { crate::lang::tr("varie").into() })]
    }
    pub(super) fn verbo_note(&mut self, id: u16) {
        let passo = GRIGLIE[self.rullo.griglia].1;
        let su = |su| Mossa::Sposta { dt: 0, su, ritmo: false };
        self.mossa(match id {
            ATEMPO => Mossa::ATempo { passo, quanto: 100 },
            LEGATE => Mossa::Legate,
            STACCATE => Mossa::Staccate,
            SCALA => Mossa::Scala,
            OTTAVA_SU => su(12),
            _ => su(-12),
        });
    }
    /// Le voci sulle note, nel menu e col tasto destro.
    pub(super) fn menu_note(&self) -> Vec<MenuItem> {
        let ce = self.note_su() && self.rullo.pezzo.is_some();
        let tono = ce && self.rullo.pezzo.is_some_and(|q| !self.ritmo(q));
        vec![
            MenuItem::new("A tempo", "Q", ATEMPO).enabled(ce), MenuItem::new("Lega fino alla prossima", "", LEGATE).enabled(tono), MenuItem::new("Accorcia a metà", "", STACCATE).enabled(tono), MenuItem::sep(),
            MenuItem::new("Un'ottava su", "Maiusc+↑", OTTAVA_SU).enabled(tono), MenuItem::new("Un'ottava giù", "Maiusc+↓", OTTAVA_GIU).enabled(tono),
            MenuItem::new("Solo note della scala", "", SCALA).enabled(tono),
        ]
    }
}
