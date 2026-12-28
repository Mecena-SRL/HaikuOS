//! Il disegno di Diapason: titolo, righello, teste, pezzi, pannello di lato. Ogni cosa disegnata
//! dice anche dove si preme (`Zona`).
use super::{LINEE_NO, LINEE_PAN, LINEE_VOL, armonia, suoni::Stato, Diapason, Gesto, Zona, AGGANCI, CICLO, CREA, MIXA, INIZIO, METRONOMO, REGISTRA, REGISTRATI, SUONA, VIVO};
use crate::app::Ctx;
use crate::banco::{in_db, Banco, CAPO, FAMIGLIE, LATO, RIGHELLO, TESTA};
use crate::geom::{fade, rgb, Color, Rect};
use crate::icons::{draw_sym, Icons, Sym};
use crate::paint::Painter;
use crate::raster::Mask;
use crate::text::{Face, Weight};
use crate::theme::Theme;
use alloc::{format, string::String, sync::Arc, vec, vec::Vec};
use suite::diapason::{gen, monta::Pezzo, name, nastro::ONDA, Body, Kind, Note, Region, Song, Track, BATTUTA, PERC, TPQ};

/// Le forme disegnate del brano con l'accordo che si prova stanno da questa traccia in poi.
pub(super) const PROVATO: usize = 4096;

/// A che altezza va ogni nota in un pezzo alto `h`; `k` è quanto vale un punto. Poche altezze non si allargano a tutta la
/// corsia: almeno un'ottava e mezza.
pub(super) fn altezze(note: &[Note], h: i32, k: i32) -> Option<impl Fn(u8) -> i32> {
    let (lo, hi) = (note.iter().map(|n| n.key).min()? as i32, note.iter().map(|n| n.key).max()? as i32);
    let larga = (hi - lo).max(18);
    let (bordo, alto, su) = (6 * k, 2 * k, (larga - (hi - lo)) / 2);
    Some(move |n: u8| bordo + (hi - n as i32 + su) * (h - 2 * bordo - alto) / larga)
}

/// Quanto è alta una traccia.
pub const ALTA: i32 = 66;

/// Il segno di una famiglia di suoni (`CATS`).
pub fn segno(cat: u8) -> Sym {
    [Sym::Tasti, Sym::Tasti, Sym::Tasti, Sym::Chitarra, Sym::Basso, Sym::Arco, Sym::Fiato, Sym::Tamburo, Sym::Voce, Sym::Chitarra][cat.min(9) as usize]
}
/// Il segno e il colore di una traccia.
pub(super) fn aspetto(t: &Track) -> (Sym, Color) {
    let cat = t.patch().cat;
    let sole_perc = !t.regions.is_empty() && t.regions.iter().all(|r| matches!(&r.body, Body::Drums(g) if g.parts == PERC));
    let s = if sole_perc { Sym::Passi } else if t.patch().name.starts_with("Coro aah") { Sym::Coro } else { segno(cat) };
    (s, FAMIGLIE[[3, 3, 3, 2, 1, 4, 4, 0, 5, 2][cat.min(9) as usize]])
}
/// Il volume del modello (80 = 0 dB, tre decimi per passo) in decibel.
pub(super) fn db(v: u8) -> f32 {
    if v == 0 { -120.0 } else { (v as f32 - 80.0) * 0.3 }
}

/// Le note di un pezzo, o la sua `onda`, come maschera, `w` per `h` pixel; `k` è quanto vale un punto.
fn forma(song: &Song, r: &Region, onda: Option<(u32, &[u8])>, w: i32, h: i32, k: i32) -> Mask {
    let (w, h) = (w.clamp(1, 16000), h.max(1));
    let mut a = vec![0u8; (w * h) as usize];
    let x = |t: u32| (t as i64 * w as i64 / r.len.max(1) as i64) as i32;
    let mut riga = |x0: i32, x1: i32, y: i32, alto: i32, f: u8| {
        for y in y.max(0)..(y + alto).min(h) {
            let (x0, x1) = (x0.clamp(0, w - 1), x1.clamp(1, w));
            if x0 < x1 {
                a[(y * w + x0) as usize..(y * w + x1) as usize].iter_mut().for_each(|p| *p = (*p).max(f));
            }
        }
    };
    if let (Body::Loop(id), true) = (&r.body, gen::is_audio(r)) {
        // Un giro registrato: la sua onda, ripetuta.
        let giro = gen::loop_at(*id).bars * BATTUTA;
        let n = (x(giro).max(1) / k.max(1)) as usize;
        let v = gen::loop_peaks(song, *id, r.shift, n);
        for c in 0..w {
            let t = c as i64 * r.len as i64 / w as i64 + r.skip as i64;
            let f = v[((t % giro as i64) * n as i64 / giro as i64) as usize % v.len().max(1)] as i32;
            let m = (f * (h - 4 * k) / 510).max(1);
            riga(c, c + 1, h / 2 - m, 2 * m, 255);
        }
        return Mask::new(0, 0, w, h, a);
    }
    if let Body::Audio(f) = &r.body {
        // Un file registrato: ogni colonna il picco del suo tratto, col guadagno del pezzo.
        let (hz, v) = onda.unwrap_or((1, &[]));
        let bpm = if f.flex && f.bpm > 0 { f.bpm as u64 } else { song.bpm as u64 };
        let posto = |c: i32| ((r.skip as u64 + c as u64 * r.len as u64 / w as u64) * hz as u64 * 60 / (bpm.max(1) * TPQ as u64)) as usize / ONDA;
        let su = prisma::audio::math::exp2(r.gain as f32 / 12.0);
        for c in 0..w {
            let (x, y) = (posto(c).min(v.len()), posto(c + 1).min(v.len()));
            let f = v[x..y.max((x + 1).min(v.len()))].iter().max().map_or(0.0, |&f| (f as f32 * su).min(255.0));
            let m = ((f * (h - 4 * k) as f32 / 510.0) as i32).max(k / 2).max(1);
            riga(c, c + 1, h / 2 - m, 2 * m, 255);
        }
        return Mask::new(0, 0, w, h, a);
    }
    let note = gen::notes(song, r);
    let ritmo = matches!(r.body, Body::Drums(_));
    if ritmo {
        // Piatti, charleston, rullante e tom, cassa: quattro righe, il più acuto in alto. Le
        // percussioni sono poche e vanno ognuna sulla sua.
        let perc = matches!(&r.body, Body::Drums(g) if g.parts == PERC);
        let fila = |k: u8| match k {
            _ if perc => 127 - k as i32,
            35 | 36 => 3,
            42 | 44 | 46 | 54 | 69 | 70 | 82 => 1,
            49 | 51 | 52 | 53 | 55 | 57 | 59 => 0,
            _ => 2,
        };
        let mut usate: Vec<i32> = note.iter().map(|n| fila(n.key)).collect();
        usate.sort_unstable();
        usate.dedup();
        for n in &note {
            let f = usate.iter().position(|&u| u == fila(n.key)).unwrap_or(0) as i32;
            let y = h * (2 * f + 1) / (2 * usate.len() as i32);
            let x = x(n.at) + 2 * k;
            riga(x, x + 2 * k, y - 2 * k, 4 * k, 110 + n.vel);
        }
    } else if let Some(alta) = altezze(&note, h, k) {
        for n in &note {
            riga(x(n.at) + k, (x(n.end().min(r.len)) - k / 2).max(x(n.at) + 2 * k), alta(n.key), 2 * k, 130 + n.vel.min(125));
        }
    }
    Mask::new(0, 0, w, h, a)
}

/// Il brano in un francobollo, per «Comincia da».
pub fn piccolo(song: &Song, p: &mut Painter, r: Rect, th: &Theme) {
    let b = Banco::di(th);
    p.rrect(r, 5, b.incavo);
    let (n, len) = (song.tracks.len().max(5) as i32, song.end().max(8 * song.bar()) as i64);
    let q = r.inset(8);
    let h = q.h / n;
    for (i, t) in song.tracks.iter().enumerate() {
        let c = aspetto(t).1;
        for g in &t.regions {
            let x = |t: u32| q.x + (t as i64 * q.w as i64 / len) as i32;
            let z = Rect::new(x(g.at), q.y + i as i32 * h, x(g.end()) - x(g.at) - 1, h - 2);
            p.rrect(z, 2, b.pezzo(c).0);
            let d = p.dev(z);
            p.mask_dev(&Arc::new(forma(song, g, None, d.w, d.h, 1)), d.x, d.y, b.pezzo(c).1);
        }
    }
}

impl Diapason {
    /// Titolo: il momento, il trasporto al centro della finestra, il visore, il metronomo.
    pub(super) fn titolo(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect) {
        let b = Banco::di(cx.th);
        let mut z = Vec::new();
        let y = r.y + (r.h - 30) / 2;
        let s = &self.song;
        let (bpm, tono) = (format!("{}", s.bpm), suite::diapason::name(s.key));
        let tono = tono.trim_end_matches(|c: char| c.is_ascii_digit() || c == '-');
        let modo = if s.minor { "minore" } else { "maggiore" };
        let sig = format!("{}/{}", s.sig.0, s.sig.1);
        let (t1, t2) = (b.t[1], b.t[2]);
        let celle = [92, p.text_w(t2, &bpm) + p.text_w(t1, &sig) + 34, p.text_w(t2, tono) + p.text_w(t1, modo) + 34];
        let lcd: i32 = celle.iter().sum();
        // A finestra intera il tasto rosso è quello grande: qui non se ne mette un altro.
        let grande = self.canta_su();
        let tutto = 34 + 8 + 38 + 8 + if grande { 0 } else { 42 } + 30 + 14 + lcd + 14 + 30;
        let mut x = (self.area.cx() - tutto / 2).min(r.r() - tutto).max(r.x);
        // Il momento, a sinistra del trasporto se c'è posto: ognuno è una disposizione dello stesso brano.
        let momenti = [(None, crate::lang::tr("Crea")), (None, crate::lang::tr("Registra")), (None, crate::lang::tr("Mixa"))];
        let largo: i32 = momenti.iter().map(|m| p.text_w(t2, m.1) + 26).sum();
        if x - largo - 12 >= r.x {
            for (q, id) in b.gruppo(p, cx.icons, Rect::new(x - largo - 12, y + 3, largo, 24), &momenti, [0, 2, 1][self.momento as usize]).into_iter().zip([CREA, super::canta::CANTA, MIXA]) {
                z.push((q, Zona::Voce(id)));
            }
        }
        let mut tasto = |p: &mut Painter, ic: &mut Icons, x: i32, s: Sym, nome: &str, id: u16, su: bool| {
            let q = Rect::new(x, y, 30, 30);
            b.tasto(p, ic, q, s, nome, if su { b.accento } else { b.ink2 });
            z.push((q, Zona::Voce(id)));
        };
        tasto(p, cx.icons, x, Sym::Prev, "Torna all'inizio · Invio", INIZIO, false);
        x += 38;
        let q = Rect::new(x, y, 38, 30);
        p.rrect(q, 8, b.accento);
        draw_sym(p, cx.icons, if self.motore.suona() { Sym::Pause } else { Sym::Play }, q.centered(16, 16), b.su_accento);
        p.nome(q, if self.motore.suona() { "Ferma · Spazio" } else { "Riproduci · Spazio" });
        x += 46;
        // Corallo solo mentre registra.
        let (rosso, si) = (Rect::new(x, y, 38, 30), !grande && (self.presa.su || self.si_registra()));
        if grande {
            x -= 42;
        } else if self.presa.su {
            p.rrect(rosso, 8, b.sigillo);
            p.rrect(rosso.centered(12, 12), 6, rgb(0xFFFFFF));
        } else {
            if si && p.tocco(rosso) > 0 {
                p.rrect(rosso, 8, b.riga);
            }
            p.rrect(rosso.centered(12, 12), 6, if si { b.sigillo } else { b.forte });
        }
        if !grande {
            p.nome(rosso, if self.presa.su { "Smetti di registrare · R" } else { "Registra · R" });
        }
        x += 38 + 4;
        tasto(p, cx.icons, x, Sym::Repeat, "Ripeti il ciclo · C", CICLO, s.cycle_on);
        x += 40;
        // Il visore: dove siamo, quanto va, in che tono.
        p.rrect(Rect::new(x, y - 1, lcd, 32), 8, b.incavo);
        let (bt, mv, sd) = s.bbt(self.testina);
        let secondi = self.testina as u64 * 60 / (s.bpm.max(1) as u64 * TPQ as u64);
        // Mentre conta dice il movimento, uno due tre quattro.
        let (dove, col) = self.motore.contando(s).map_or_else(|| (if self.facile { format!("{}:{:02}", secondi / 60, secondi % 60) } else { format!("{bt}.{mv}.{sd}") }, b.ink), |n| (format!("{n}"), b.sigillo));
        p.center_ex(Rect::new(x, y - 1, celle[0], 32), b.t[2] * 20 / 13, &dove, col, Face::Ui, Weight::Regular);
        x += celle[0];
        for (k, (grande, piccolo)) in [(bpm.as_str(), sig.as_str()), (tono, modo)].into_iter().enumerate() {
            let w = celle[k + 1];
            p.fill(Rect::new(x, y + 7, 1, 16), b.linea);
            let fine = b.testo(p, Rect::new(x + 14, y, w, 30), 2, grande, b.ink, false);
            b.testo(p, Rect::new(fine + 6, y, w, 30), 1, piccolo, b.ink3, false);
            z.push((Rect::new(x, y, w, 30), if k == 0 { Zona::Tempo } else { Zona::Tono }));
            x += w;
        }
        let mut tasto = |p: &mut Painter, ic: &mut Icons, x: i32, s: Sym, nome: &str, id: u16, su: bool| {
            let q = Rect::new(x, y, 30, 30);
            b.tasto(p, ic, q, s, nome, if su { b.accento } else { b.ink2 });
            z.push((q, Zona::Voce(id)));
        };
        tasto(p, cx.icons, x + 14, Sym::Metronomo, "Metronomo · K", METRONOMO, s.click);
        // Quanto si vuole vedere, in fondo al titolo.
        let nome = if self.facile { "Semplice" } else { "Avanzata" };
        let w = p.text_w(b.t[1], nome) + 22;
        if r.r() - w > x + 14 + 30 + 16 {
            z.push((b.tendina(p, cx.icons, Rect::new(r.r() - w, y, w, 30), nome), Zona::Faci(super::facile::Cosa::Vedi)));
        }
        z.push((q, Zona::Voce(SUONA)));
        if si {
            z.push((rosso, Zona::Voce(REGISTRA)));
        }
        self.titolo = z;
    }

    pub(super) fn disegna(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect) {
        let b = self.banco(cx.th);
        self.zone.clear();
        if !self.con.foglio {
            return self.tutto(cx, p, &b, r);
        }
        // Sotto a un foglio niente risponde al puntatore.
        let (mano, nomi) = (p.mano.take(), p.nomi.len());
        self.tutto(cx, p, &b, r);
        p.mano = mano;
        p.nomi.truncate(nomi);
        self.foglio(cx, p, &b, r);
    }
    fn tutto(&mut self, cx: &mut Ctx, p: &mut Painter, b: &Banco, r: Rect) {
        self.conta_accordi();
        p.fill(r, b.giunto);
        // In fondo i tasti, quando si suona dal vivo.
        let tasti = if self.a_tasti() && r.h >= 300 { super::vivo::ALTA } else { 0 };
        let sotto = Rect::new(r.x, r.b() - tasti, r.w, tasti);
        let r = Rect::new(r.x, r.y, r.w, r.h - tasti - (tasti > 0) as i32);
        // Il pannello delle note, quanto lo vuole chi lo tira: di suo meno di metà.
        let voluto = p.posti[2];
        let note = if self.facile && r.h >= 300 { self.alto_sotto(r.h) } else if self.rullo.su && r.h >= 300 { if voluto == 0 { (r.h * 9 / 20).min(340) } else { crate::ui::alto_di(voluto, r.h) } } else { 0 };
        let intero = r;
        if self.momento > 0 {
            if self.canta_su() { self.disegna_canta(cx, p, b, r) } else { self.disegna_mixa(cx, p, b, r) }
            if tasti > 0 {
                self.tastiera(p, b, sotto);
            }
            return self.finestra(cx, p, b, intero);
        }
        let lato = if self.lato && !self.facile && r.w >= 720 { LATO } else { 0 };
        // Semplice non ha attrezzi: sopra alle tracce c'è subito il righello.
        let capo = if self.facile { 0 } else { CAPO };
        let br = Rect::new(r.x, r.y, r.w - lato - (lato > 0) as i32, r.h - note - (note > 0) as i32);
        if lato > 0 {
            self.di_lato(cx, p, b, Rect::new(br.r() + 1, r.y, lato, r.h));
        }
        let testa = if br.w < 620 { 150 } else { TESTA };
        // Lavorando sugli accordi, il righello ne ha una riga.
        let righello = RIGHELLO + if self.con_accordi() { armonia::RIGA } else { 0 };
        self.corsie = Rect::new(br.x + testa, br.y + capo + righello, br.w - testa, br.h - capo - righello);
        if !core::mem::replace(&mut self.adattato, true) {
            self.adatta();
        }
        self.scorri_a(self.x0 as i64);
        if core::mem::replace(&mut self.rullo.era, note > 0) != (note > 0) {
            self.mostra_traccia();
        }
        let tutte = self.giu_di(self.song.tracks.len()) + 44;
        self.y0 = self.y0.clamp(0, (tutte - self.corsie.h).max(0));
        let c = self.corsie;
        // Testata: che cosa si guarda, e i comandi di chi monta.
        p.fill(Rect::new(br.x, br.y, br.w, capo + righello - 1), b.carta);
        if capo > 0 {
            b.testo(p, Rect::new(br.x + 16, br.y, 100, CAPO), 2, "Brano", b.ink, true);
            let q = Rect::new(br.r() - 14 - 56, br.y + 4, 56, 24);
            let zone = b.gruppo(p, cx.icons, q, &[(Some(Sym::Scegli), "Scegli e sposta"), (Some(Sym::Cut), "Taglia con un clic")], self.forbici as usize);
            self.zone.extend(zone.into_iter().zip([Zona::Attrezzo(false), Zona::Attrezzo(true)]));
            let q = b.tendina(p, cx.icons, Rect::new(q.x - 140, br.y, 124, CAPO), AGGANCI[self.aggancio].0);
            b.destra(p, Rect::new(q.x - 80, br.y, 76, CAPO), 1, "Aggancio", b.ink2);
            self.zone.push((q, Zona::Agganci));
            // Che cosa si tocca sulle corsie: i pezzi, o una delle due linee.
            if br.w >= 560 && !self.facile {
                let voci = [(None, crate::lang::tr("Pezzi")), (None, crate::lang::tr("Volume")), (None, crate::lang::tr("Direzione"))];
                let zone = b.gruppo(p, cx.icons, Rect::new(br.x + 70, br.y + 4, 0, 24), &voci, self.auto.map_or(0, |p| 1 + p as usize));
                self.zone.extend(zone.into_iter().zip([LINEE_NO, LINEE_VOL, LINEE_PAN].map(Zona::Voce)));
            }
        }

        let old = p.clip_to(Rect::new(c.x, br.y, c.w, br.h));
        self.righello(p, b, Rect::new(c.x, br.y + capo, c.w, righello));
        p.restore(old);
        self.tracce(cx, p, b, Rect::new(br.x, c.y, testa, c.h));
        // Ingrandito, una barra in fondo dice dove si è e ci porta altrove.
        let (vista, tutto) = (c.w as i64 * 64 * self.song.bar() as i64 / self.zoom.max(1) as i64, self.lungo() as i64 * self.song.bar() as i64);
        if vista < self.song.end() as i64 {
            // Il filo in fondo alla finestra è di chi la allarga: la barra sta un poco sopra.
            let q = Rect::new(c.x, c.b() - 18, c.w, 12);
            let w = ((c.w as i64 * vista / tutto) as i32).max(24);
            let x = c.x + ((c.w - w) as i64 * self.x0 as i64 / (tutto - vista)) as i32;
            let col = if p.tocco(q) > 0 { b.ink3 } else { b.forte };
            p.rrect(Rect::new(x, q.y + 4, w, 5), 2, col);
            self.zone.push((q, Zona::Scorri));
        }
        // La testina, sopra a tutto.
        let x = self.x_di(self.testina);
        if (c.x..c.r()).contains(&x) {
            let old = p.clip_to(Rect::new(c.x - 5, br.y, c.w + 5, br.h));
            p.fill(Rect::new(x, c.y - 12, 1, c.h + 12), b.ink);
            p.rrect(Rect::new(x - 4, c.y - 17, 9, 9), 3, b.ink);
            p.restore(old);
        }
        if note > 0 {
            let q = Rect::new(br.x, intero.b() - note, br.w, note);
            if self.con_accordi() { self.pannello_accordi(cx, p, b, q) } else if self.con_musica() { self.pannello_musica(cx, p, b, q) } else if self.con_strumento() { self.pannello_suono(cx, p, b, q) } else { self.note(cx, p, b, q) }
            if !self.facile {
                crate::ui::bordo(p, 2, q, cx.th);
            }
        }
        if tasti > 0 {
            self.tastiera(p, b, sotto);
        }
        self.finestra(cx, p, b, intero);
    }

    fn righello(&mut self, p: &mut Painter, b: &Banco, r: Rect) {
        let s = &self.song;
        let bar = s.bar();
        let accordi = r.h - RIGHELLO;
        let (su, giu) = (Rect::new(r.x, r.y, r.w, 19), Rect::new(r.x, r.y + 19 + accordi, r.w, r.h - 20 - accordi));
        for m in &s.markers {
            let (x, fine) = (self.x_di(m.at * bar), self.x_di((m.at + m.len) * bar));
            p.fill(Rect::new(x, su.y + 1, 1, 18), b.forte);
            b.vero(p, Rect::new(x + 7, su.y, fine - x - 10, 19), 1, &m.name, b.ink, true);
        }
        let (a, z) = (self.x_di(s.cycle.0 * bar), self.x_di(s.cycle.1 * bar));
        if s.cycle_on {
            p.fill(Rect::new(a, giu.y, z - a, giu.h), fade(b.accento, 50));
            p.fill(Rect::new(a, giu.b() - 2, z - a, 2), b.accento);
        }
        let ogni = [1, 2, 4, 8, 16, 32].into_iter().find(|n| n * self.zoom / 64 >= 38).unwrap_or(64);
        for n in (0..self.lungo()).step_by(ogni as usize) {
            let x = self.x_di(n * bar);
            if x > r.x - 40 && x < r.r() {
                b.testo(p, Rect::new(x + 7, giu.y, 40, giu.h), 1, &format!("{}", n + 1), b.ink3, false);
            }
        }
        self.zone.push((su, Zona::Sezioni));
        self.zone.push((giu, Zona::Numeri));
        if accordi > 0 {
            self.riga_accordi(p, b, Rect::new(r.x, su.b(), r.w, accordi));
        }
    }

    fn tracce(&mut self, cx: &mut Ctx, p: &mut Painter, b: &Banco, teste: Rect) {
        let c = self.corsie;
        let bar = self.song.bar();
        let old = p.clip_to(Rect::new(teste.x, c.y, teste.w + c.w, c.h));
        p.fill(Rect::new(teste.x, c.y, teste.w + c.w, c.h), b.incavo);
        let y0 = c.y - self.y0;
        let y: Vec<i32> = (0..=self.song.tracks.len()).map(|t| y0 + self.giu_di(t)).collect();
        let fine = y[self.song.tracks.len()];
        // La griglia: le battute quando sono larghe, se no ogni quattro.
        let dentro = p.clip_to(c);
        let ogni = if self.zoom >= 48 * 64 { 1 } else { 4 };
        for n in (0..self.lungo()).step_by(ogni) {
            p.fill(Rect::new(self.x_di(n * bar), c.y, 1, fine.min(c.b()) - c.y), if n % 4 == 0 { b.linea } else { b.riga });
        }
        p.restore(dentro);
        let (mut zone, mut mano) = (Vec::new(), Vec::new());
        for t in 0..self.song.tracks.len() {
            let q = Rect::new(c.x, y[t], c.w, ALTA - 1);
            if y[t + 1] < c.y || q.y > c.b() {
                continue;
            }
            if self.aperta == Some(t) {
                self.cartella(p, b, t, teste.w, Rect::new(teste.x, q.b() + 1, teste.w + c.w, 0), &mut zone);
            }
            p.fill(Rect::new(teste.x, q.b(), teste.w + c.w, 1), b.giunto);
            zone.push((q, Zona::Corsia(t)));
            let dentro = p.clip_to(c);
            self.pezzi(p, b, t, q, &mut zone, &mut mano);
            self.sulla_traccia(p, b, t, q);
            self.linee(p, b, t, q, &mut zone);
            if !self.facile {
                self.automazione(p, b, t, q, &mut zone);
            }
            p.restore(dentro);
            self.testa(cx, p, b, t, Rect::new(teste.x, q.y, teste.w, q.h), &mut zone);
        }
        // Quelli che la mano sta portando, sopra a tutte le corsie.
        let dentro = p.clip_to(c);
        for ((t, i), z, col) in mano {
            self.pezzo(p, b, t, i, z, col, true, false, None);
        }
        p.restore(dentro);
        let q = Rect::new(teste.x, fine, teste.w, 40);
        p.fill(q, b.carta);
        let col = if p.tocco(q) > 0 { b.ink } else { b.ink3 };
        draw_sym(p, cx.icons, Sym::Plus, Rect::new(q.x + 12, q.y + 13, 14, 14), col);
        b.testo(p, Rect::new(q.x + 37, q.y, 120, 40), 2, "Traccia", col, false);
        p.fill(Rect::new(teste.x, q.b(), teste.w, 1), b.giunto);
        zone.push((q, Zona::Nuova));
        zone.push((Rect::new(c.x, fine, c.w, (c.b() - fine).max(0)), Zona::Corsia(usize::MAX)));
        // Chi sta sotto il righello non si preme dal righello.
        zone.iter_mut().for_each(|z| z.0 = z.0.intersect(&Rect::new(teste.x, c.y, teste.w + c.w, c.h)));
        self.zone.extend(zone);
        if let Gesto::Lazo { x, y, x1, y1 } = self.gesto {
            let q = Rect::new(x.min(x1), y.min(y1), (x1 - x).abs() + 1, (y1 - y).abs() + 1);
            p.fill(q, fade(b.accento, 36));
            p.stroke(q, 0, 1, b.accento);
        }
        p.restore(old);
    }

    /// I pezzi della traccia `t` nella corsia `q`; quelli in mano si vedono dove andranno.
    pub(super) fn pezzi(&self, p: &mut Painter, b: &Banco, t: usize, q: Rect, zone: &mut Vec<(Rect, Zona)>, mano: &mut Vec<(Pezzo, Rect, Color)>) {
        // Un bordo in mano: si vede già com'è la traccia lasciandolo lì.
        let com_e = match self.gesto {
            Gesto::Bordo { p: k, da, at } if k.0 == t => {
                let mut s = self.song.clone();
                s.rifila(k, da, at);
                Some(s)
            }
            _ => None,
        };
        let tr = &com_e.as_ref().unwrap_or(&self.song).tracks[t];
        let zitta = tr.mute || self.song.solo_any() && !tr.solo;
        let colore = if zitta { FAMIGLIE[6] } else { aspetto(tr).1 };
        let posto = |a: u32, z: u32| Rect::new(self.x_di(a), q.y + 2, self.x_di(z) - self.x_di(a) - 1, q.h - 4);
        for (i, g) in tr.regions.iter().enumerate() {
            let scelto = self.scelti.contains(&(t, i));
            let mut z = posto(g.at, g.end());
            if z.r() < q.x || z.x > q.r() {
                continue;
            }
            zone.push((z.intersect(&q), Zona::Pezzo((t, i))));
            match self.gesto {
                Gesto::Sposta { dt, copia, vivo: true, di, .. } if scelto => {
                    if copia {
                        self.pezzo(p, b, t, i, z, colore, false, zitta, None);
                    }
                    let a = (g.at as i64 + dt).max(0) as u32;
                    let n = self.song.tracks.len() as i32 - 1;
                    z = posto(a, a + g.len).offset(0, self.giu_di((t as i32 + di).clamp(0, n) as usize) - self.giu_di(t));
                    mano.push(((t, i), z, colore));
                    continue;
                }
                _ => {}
            }
            self.pezzo(p, b, t, i, z, colore, scelto, zitta, com_e.is_some().then_some(g));
            if g.prova > 0 && z.w > 60 {
                zone.push((Rect::new(z.x, z.y, 70.min(z.w), 18).intersect(&q), Zona::Quale((t, i))));
            }
        }
        if let Some(g) = self.nasce().filter(|_| self.presa.t == t && self.aperta != Some(t)) {
            self.nato(p, b, posto(g.at, g.end().max(g.at + 1)), &g);
        }
    }

    /// Le note di `g` nel riquadro `z`; già fatte se `chi` (traccia e posto) le ha, se no `fresche` ogni volta.
    pub(super) fn note_di(&self, p: &mut Painter, chi: (usize, usize), g: &Region, z: Rect, c: Color, fresche: bool) {
        let (d, k) = (p.dev(z), p.d(1).max(1));
        let song = self.provato().filter(|_| chi.0 >= PROVATO).unwrap_or(&self.song);
        let fai = || Arc::new(forma(song, g, self.onda(g), d.w, d.h, k));
        let m = if fresche { fai() } else { self.forme.borrow_mut().entry((chi.0, chi.1, d.w, d.h)).or_insert_with(fai).clone() };
        p.mask_dev(&m, d.x, d.y, c);
    }

    #[allow(clippy::too_many_arguments)]
    fn pezzo(&self, p: &mut Painter, b: &Banco, t: usize, i: usize, z: Rect, c: Color, scelto: bool, zitto: bool, prova: Option<&Region>) {
        // Con un accordo che si prova, le note come sarebbero.
        let altro = self.provato().filter(|_| prova.is_none());
        let g = prova.unwrap_or(&altro.unwrap_or(&self.song).tracks[t].regions[i]);
        let (fondo, segno) = if scelto { (c, rgb(0x0E141C)) } else if zitto { (b.riga, b.ink3) } else { b.pezzo(c) };
        p.rrect(z, 4, fondo);
        // Di una prova si scrive il numero: le note stanno sotto.
        let capo = if g.prova > 0 { 14 } else { 0 };
        self.note_di(p, (t + if altro.is_some() { PROVATO } else { 0 }, i), g, Rect::new(z.x, z.y + capo, z.w, z.h - capo), segno, prova.is_some());
        if let (Some(perche), true) = (self.muto(g), z.w > 90) {
            p.fit_raw(z.x + 6, z.b() - 18, b.t[0], crate::lang::tr(perche), b.ambra, z.w - 10, Face::Ui, Weight::Regular);
        }
        if scelto {
            p.stroke(z, 4, 1, b.ink);
        }
        if g.prova > 0 {
            self.colori(p, b, t, g.prova, (g.at, g.end()), z);
            if z.w < 52 {
                return;
            }
            let nome = format!("{} {}", crate::lang::tr("Prova"), g.prova);
            p.fit_raw(z.x + 6, z.y + 3, b.t[0], &nome, segno, z.w - 10, Face::Ui, Weight::Regular);
            return;
        }
        // Il nome solo se dice qualcosa che il righello non dice già.
        let sez = self.song.markers.iter().find(|m| (m.at..m.at + m.len).contains(&(g.at / self.song.bar())));
        if !g.name.is_empty() && sez.is_none_or(|m| m.name != g.name) && z.w > 40 {
            p.fit_raw(z.x + 6, z.y + 3, b.t[0], &g.name, segno, z.w - 10, Face::Ui, Weight::Regular);
        }
    }

    fn testa(&mut self, cx: &mut Ctx, p: &mut Painter, b: &Banco, t: usize, r: Rect, zone: &mut Vec<(Rect, Zona)>) {
        let tr = &self.song.tracks[t];
        let (seg, col) = aspetto(tr);
        let su = t == self.traccia;
        p.fill(r, if su { b.viva } else { b.carta });
        p.fill(Rect::new(r.x, r.y, 3, r.h), col);
        zone.push((r, Zona::Testa(t)));
        let y = r.y + r.h / 2 - 20;
        draw_sym(p, cx.icons, seg, Rect::new(r.x + 12, y + 2, 16, 16), col);
        let mut x = r.r() - 14;
        for (s, acceso, z, c) in [("S", tr.solo, Zona::Solo(t), b.ambra), ("M", tr.mute, Zona::Muto(t), b.accento)] {
            if self.facile && !su && !acceso {
                continue;
            }
            let q = Rect::new(x - 20, y + 1, 20, 18);
            b.lettera(p, q, s, acceso.then_some(c), su);
            zone.push((q, z));
            x -= 23;
        }
        // R: risponde alle mani o ascolta il microfono, pronta a registrare.
        let viva = self.dita.su && t == self.viva();
        if su || viva {
            let q = Rect::new(x - 20, y + 1, 20, 18);
            b.lettera(p, q, "R", viva.then_some(b.sigillo), su);
            p.nome(q, "Pronta a registrare · Ctrl+K");
            zone.push((q, Zona::Arma(t)));
            x -= 23;
        }
        // Quante prove ha dentro, e la freccia che apre la cartella.
        let n = self.quante(t);
        let quante = if n > 0 { format!("{n}") } else { String::new() };
        let posto = if n > 0 { p.text_w(b.t[1], &quante) + 20 } else { 0 };
        let nome = Rect::new(r.x + 37, y, x - r.x - 41 - posto, 20);
        let fine = b.vero(p, nome, 2, &tr.name, b.ink, su);
        if n > 0 {
            let q = Rect::new(fine + 2, y, posto + 2, 20);
            let c = if p.tocco(q) > 0 { b.ink } else { b.ink3 };
            b.vero(p, Rect::new(q.x + 4, y, posto, 20), 1, &quante, c, false);
            draw_sym(p, cx.icons, if self.aperta == Some(t) { Sym::ChevronDown } else { Sym::Chevron }, Rect::new(q.r() - 13, y + 5, 10, 10), c);
            p.nome(q, "Prove");
            zone.push((q, Zona::Cartella(t)));
        }
        let v = db(tr.vol_at(self.testina));
        let liv = self.livello(t);
        let liv = liv[0].max(liv[1]);
        let largo = su && r.w >= 200 && !self.facile;
        let corsa = Rect::new(r.x + 12, y + 22, r.w - 26 - if largo { 72 } else { 0 }, 18);
        b.corsa(p, corsa, v, liv, su || self.facile);
        zone.push((corsa, Zona::Corsa(t)));
        if largo {
            b.destra(p, Rect::new(corsa.r(), corsa.y, 44, 18), 1, &in_db(v), b.ink2);
            let q = Rect::new(r.r() - 14 - 20, corsa.y - 1, 20, 20);
            b.pomello(p, q.cx(), q.cy(), 7, tr.pan_at(self.testina) as f32 / 50.0);
            zone.push((q, Zona::Pan(t)));
        }
    }

    /// Lo stesso strumento registrato dal vero: si scarica, arriva, si apre, suona. Falso se non c'è niente da dire.
    pub(super) fn dal_vero(&self, p: &mut Painter, b: &Banco, th: &Theme, q: Rect, tr: &Track, zone: &mut Vec<(Rect, Zona)>) -> bool {
        if tr.patch().recorded().is_none() || tr.sampler.is_some() {
            return false;
        }
        match self.suoni.stato() {
            Stato::Senza => return false,
            Stato::Manca => {
                b.destra(p, q, 0, if self.suoni.guasto { "Non arriva. Riprova" } else { "Scarica quello vero, 47 MB" }, b.accento);
                zone.push((q, Zona::Voce(REGISTRATI)));
            }
            Stato::Arriva(m) => crate::ui::avanza(p, Rect::new(q.x, q.y + 10, q.w, 4), m, b.accento, th),
            Stato::Pronti if self.motore.manca(tr) => {
                b.destra(p, q, 0, "Poca memoria. Riprova", b.accento);
                zone.push((q, Zona::Voce(REGISTRATI)));
            }
            Stato::Pronti => drop(b.destra(p, q, 0, if self.motore.registrata(tr) { "Registrato dal vero" } else { "Apro le registrazioni…" }, b.ink3)),
        }
        true
    }

    /// Il pannello di lato: il pezzo scelto, la traccia, il suo volume in grande.
    pub(super) fn di_lato(&mut self, cx: &mut Ctx, p: &mut Painter, b: &Banco, r: Rect) {
        p.fill(r, b.carta);
        if self.con_accordi() && self.rullo.fuoco {
            return self.lato_accordo(cx, p, b, r);
        }
        if self.con_musica() && self.lato_musica(cx, p, b, r) {
            return;
        }
        let (x, w) = (r.x + 16, r.w - 32);
        b.testo(p, Rect::new(x, r.y, w, CAPO), 2, "Aspetto", b.ink, true);
        let mut y = r.y + CAPO;
        let voce = |p: &mut Painter, y: i32, nome: &str, val: &str| {
            b.testo(p, Rect::new(x, y, w, 26), 1, nome, b.ink2, false);
            b.destra(p, Rect::new(x + 70, y, w - 70, 26), 1, val, b.ink);
        };
        let scelte = self.scelte_ora();
        let s = &self.song;
        if let Some(n) = scelte.first() {
            let titolo = if scelte.len() == 1 { "1 nota".into() } else { format!("{} {}", scelte.len(), crate::lang::tr("note")) };
            b.testo(p, Rect::new(x, y, w, 30), 1, &titolo, b.ink, true);
            let q = self.rullo.pezzo.unwrap_or_default();
            let (bt, mv, sd) = s.bbt(s.pezzo(q).map_or(0, |r| r.at) + scelte.iter().map(|n| n.at).min().unwrap_or(n.at));
            b.destra(p, Rect::new(x + 60, y, w - 60, 30), 1, &format!("{bt}.{mv}.{sd}"), b.ink3);
            y += 30;
            let ritmo = s.tracks[q.0].kind == Kind::Drummer;
            for (nome, val) in Diapason::voci_note(&scelte, ritmo) {
                voce(p, y, nome, &val);
                if nome == "Forza" {
                    self.zone.push((Rect::new(x, y, w, 26), Zona::ForzaScelte));
                }
                y += 26;
            }
            y += 8;
            p.fill(Rect::new(r.x, y, r.w, 1), b.giunto);
        }
        if let Some(g) = self.scelti.first().and_then(|&q| s.pezzo(q)) {
            let tanti = self.scelti.len();
            b.testo(p, Rect::new(x, y, w, 30), 1, if tanti > 1 { "Pezzi" } else { "Pezzo" }, b.ink, true);
            let nome = if tanti > 1 { format!("{tanti}") } else if g.prova > 0 { format!("{} {}", crate::lang::tr("Prova"), g.prova) } else { g.name.clone() };
            b.destra(p, Rect::new(x + 60, y, w - 60, 30), 1, &nome, b.ink3);
            y += 30;
            let quanto = |t: u32| {
                let (bt, resto) = (t / s.bar(), t % s.bar() / s.beat());
                match (bt, resto) {
                    (1, 0) => "1 battuta".into(),
                    (n, 0) => format!("{n} battute"),
                    (0, m) => format!("{m} mov."),
                    (n, m) => format!("{n} batt. e {m}"),
                }
            };
            let inizio = s.bbt(g.at);
            voce(p, y, "Comincia", &format!("battuta {}{}", inizio.0, if inizio.1 > 1 || inizio.2 > 1 { format!(".{}", inizio.1) } else { String::new() }));
            voce(p, y + 26, "Dura", &quanto(g.len));
            y += 52;
            if let Some(st) = Diapason::stile(g) {
                voce(p, y, if matches!(g.body, Body::Drums(_)) { "Ritmo" } else { "Suona" }, &st);
                y += 26;
            } else {
                let note = gen::notes(s, g);
                if let (Some(a), Some(z)) = (note.iter().map(|n| n.key).min(), note.iter().map(|n| n.key).max()) {
                    voce(p, y, "Note", &format!("{}, da {} a {}", note.len(), name(a), name(z)));
                    y += 26;
                }
            }
            if gen::is_audio(g) {
                voce(p, y, "Guadagno", &format!("{} dB", in_db(g.gain as f32)));
                self.zone.push((Rect::new(x, y, w, 26), Zona::Guadagno));
                y += 26;
            }
            y += 8;
            p.fill(Rect::new(r.x, y, r.w, 1), b.giunto);
        }
        let Some(tr) = s.tracks.get(self.traccia) else { return };
        let t = self.traccia;
        let (seg, col) = aspetto(tr);
        y += 10;
        draw_sym(p, cx.icons, seg, Rect::new(x, y + 4, 16, 16), col);
        b.vero(p, Rect::new(x + 25, y, w - 80, 24), 2, &tr.name, b.ink, true);
        let mut zone = Vec::new();
        for (k, (s, acceso, z, c)) in [("M", tr.mute, Zona::Muto(t), b.accento), ("S", tr.solo, Zona::Solo(t), b.ambra)].into_iter().enumerate() {
            let q = Rect::new(r.r() - 16 - 43 + 23 * k as i32, y + 3, 20, 18);
            b.lettera(p, q, s, acceso.then_some(c), true);
            zone.push((q, z));
        }
        y += 28;
        b.testo(p, Rect::new(x, y, w, 26), 1, if tr.kind == Kind::Drummer { "Batteria" } else { "Suono" }, b.ink2, false);
        zone.push((b.tendina(p, cx.icons, Rect::new(x + 60, y, w - 60, 26), tr.patch().name), Zona::Suono));
        y += 26;
        if self.dal_vero(p, b, cx.th, Rect::new(x + 60, y, w - 60, 24), tr, &mut zone) {
            y += 24;
        }
        let q = Rect::new(x, y, w, 26);
        b.testo(p, q, 1, if super::suona::canta(s, t) { "Ascoltati dal vivo" } else { "Suona dal vivo" }, b.ink2, false);
        let punto = Rect::new(q.r() - 8, y + 9, 8, 8);
        if self.dita.su { p.rrect(punto, 4, b.accento) } else { p.stroke(punto, 4, 1, b.ink3) }
        p.nome(q, "Dal vivo · Ctrl+K");
        zone.push((q, Zona::Voce(VIVO)));
        y += 26;
        for (nome, val, avviso) in self.voci_vivo() {
            b.testo(p, Rect::new(x, y, w, 26), 1, nome, b.ink2, false);
            b.destra(p, Rect::new(x + 60, y, w - 60, 26), 1, &val, if avviso { b.ambra } else { b.ink });
            y += 26;
        }
        voce(p, y, "Va a", "Uscita");
        y += 26;
        // Il volume in grande, in fondo.
        let alto = (r.b() - 20 - y - 24).min(300);
        if alto > 110 {
            let f = Rect::new(x, r.b() - 18 - alto, 72, alto);
            p.fill(Rect::new(r.x, f.y - 18, r.w, 1), b.giunto);
            let liv = self.livello(t);
            zone.push((b.fader(p, f, db(tr.vol_at(self.testina)), liv, true), Zona::Cursore(t)));
            let cx_ = f.r() + 28;
            let grande = b.t[2] * 20 / 13;
            p.text_ex(cx_, f.y - 2, grande, &in_db(db(tr.vol_at(self.testina))), b.ink, Face::Ui, Weight::Regular);
            b.testo(p, Rect::new(cx_, f.y + grande + 2, 60, 18), 0, "dB", b.ink3, false);
            let q = Rect::new(cx_, f.y + grande + 30, 30, 30);
            b.pomello(p, q.cx(), q.cy(), 13, tr.pan_at(self.testina) as f32 / 50.0);
            zone.push((q, Zona::Pan(t)));
            let dove = match tr.pan_at(self.testina) {
                0 => "al centro".into(),
                v if v < 0 => format!("{} a sinistra", -v),
                v => format!("{v} a destra"),
            };
            b.testo(p, Rect::new(cx_, q.b() + 2, r.r() - cx_ - 6, 20), 0, &dove, b.ink2, false);
            // L'uscita del brano: quanto è forte tutto insieme.
            let u = self.motore.livelli.1;
            let y = f.b() - 34;
            b.testo(p, Rect::new(cx_, y, 90, 16), 0, "Uscita", b.ink3, false);
            for (k, l) in u.into_iter().enumerate() {
                b.misura(p, Rect::new(cx_, y + 18 + 5 * k as i32, r.r() - cx_ - 16, 4), l, b.linea);
            }
        }
        self.zone.extend(zone);
    }
}
