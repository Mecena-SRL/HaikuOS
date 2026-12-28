//! La consegna (docs/diapason.md §12): le parti del brano in riga, i mix in colonna, un punto dove li si vuole. Quanti
//! file escono, come si chiamano e quanto pesano si vede prima; la fila lavora mentre si fa altro.
use super::{consegna::{grande, minuti, quanti, Cosa, Lavoro, CONDIVIDI}, Diapason, Zona};
use crate::app::{Chiede, Ctx, MenuItem};
use crate::banco::{Banco, CAPO, LATO};
use crate::geom::Rect;
use crate::icons::{draw_sym, Sym};
use crate::paint::Painter;
use crate::text::{Face, Weight};
use alloc::{format, string::String, vec, vec::Vec};
use suite::diapason::consegna::{Come, Mix};

/// Id di menu: le tavole già pronte, il formato, i campioni al secondo, le code.
pub(super) const PRONTE: u16 = CONDIVIDI + 1;
const FORMATO: u16 = PRONTE + 5;
const CAMPIONI: u16 = FORMATO + 3;
const CODE: u16 = CAMPIONI + 3;
pub(super) const FINE: u16 = CODE + 3;

const COLONNE: [&str; 5] = ["Brano intero", "Senza voce", "Solo voce", "Tracce separate", "Per il film"];
/// Le tavole già pronte: chi riceve, e le colonne di tutto il brano.
const PER: [(&str, &[u8]); 5] = [("Solo il brano", &[0]), ("Per chi canta", &[0, 1]), ("Per chi mixa", &[0, 3]), ("Per chi monta un film", &[0, 4]), ("Proprio tutto", &[0, 1, 2, 3, 4])];
const FORMATI: [(&str, Come); 3] = [("WAV, 24 bit", Come::PIENA), ("WAV, 16 bit", Come { bit: 16, ..Come::PIENA }), ("MP3, 320", Come::LEGGERA)];
const HZ: [(&str, u32); 3] = [("44,1 kHz", 44_100), ("48 kHz", 48_000), ("96 kHz", 96_000)];
const SECONDI: [(&str, u32); 4] = [("Nessuna", 0), ("1 secondo", 1), ("3 secondi", 3), ("6 secondi", 6)];

impl Diapason {
    pub(super) fn in_consegna(&self) -> bool {
        self.momento == 1 && !self.facile && self.con.vista == 2
    }

    /// Le parti che si possono consegnare: tutto il brano, e ogni sezione una volta sola.
    fn parti(&self) -> Vec<(&str, (u32, u32))> {
        let bar = self.song.bar();
        let mut v = vec![("", (0, self.song.end()))];
        for m in &self.song.markers {
            if v.iter().all(|x| x.0 != m.name) {
                v.push((&m.name, (m.at * bar, (m.at + m.len) * bar)));
            }
        }
        v
    }
    /// I mix di una colonna che in quella parte hanno qualcosa da dare.
    fn colonna(&self, c: u8, parte: (u32, u32)) -> Vec<Mix> {
        let v = match c {
            0 => vec![Mix::Intero],
            // Senza una voce sarebbe il brano intero un'altra volta.
            1 if !self.song.ha(Mix::SoloVoce, parte) => Vec::new(),
            1 => vec![Mix::SenzaVoce],
            2 => vec![Mix::SoloVoce],
            3 => self.separate(),
            _ => (0..3).map(Mix::Film).collect(),
        };
        v.into_iter().filter(|&m| self.song.ha(m, parte)).collect()
    }
    fn acceso(&self, c: u8, parte: &str) -> bool {
        self.song.tavola.iter().any(|t| t.0 == c && t.1 == parte)
    }
    /// Come si scrive davvero: un MP3 non va oltre i 48 kHz.
    fn come(&self, mp3: bool) -> Come {
        let c = self.con.come;
        if mp3 || c.mp3 { Come { mp3: true, hz: c.hz.min(48_000), ..c } } else { c }
    }
    fn dalla_tavola(&self) -> Vec<Lavoro> {
        let mut v = Vec::new();
        for (nome, parte) in self.parti() {
            for c in (0..5).filter(|&c| self.acceso(c, nome)) {
                for m in self.colonna(c, parte) {
                    v.push(self.lavoro(m, self.come(false), nome, parte));
                    if self.con.leggero && !self.con.come.mp3 && c < 3 {
                        v.push(self.lavoro(m, self.come(true), nome, parte));
                    }
                }
            }
        }
        v
    }

    pub(super) fn giu_tavola(&mut self, cx: &mut Ctx, c: Cosa, r: Rect) {
        match c {
            Cosa::Vista(k) => {
                self.chiudi();
                self.con.vista = k;
                self.motore.vecchio |= self.fac.era.take().is_some();
            }
            Cosa::Punto(c, riga) => {
                let Some(nome) = self.parti().get(riga as usize).map(|p| String::from(p.0)) else { return };
                self.etichetta(|s| match s.tavola.iter().position(|t| t.0 == c && t.1 == nome) {
                    Some(i) => drop(s.tavola.remove(i)),
                    None => s.tavola.push((c, nome)),
                });
            }
            Cosa::Parte(riga) => {
                if let Some(p) = self.parti().get(riga as usize).map(|p| p.1) {
                    self.vai(p.0);
                }
            }
            Cosa::Leggero => self.con.leggero ^= true,
            Cosa::Consegna => self.consegna(cx, self.dalla_tavola()),
            Cosa::Menu(k) => {
                let c = self.con.come;
                let v: Vec<MenuItem> = match k {
                    0 => PER.iter().enumerate().map(|(i, x)| MenuItem::new(x.0, "", PRONTE + i as u16).on(self.pronta() == Some(i))).collect(),
                    1 => FORMATI.iter().enumerate().map(|(i, x)| MenuItem::new(x.0, "", FORMATO + i as u16).on((x.1.mp3, x.1.bit) == (c.mp3, c.bit))).collect(),
                    2 => HZ.iter().take(if c.mp3 { 2 } else { 3 }).enumerate().map(|(i, x)| MenuItem::new(x.0, "", CAMPIONI + i as u16).on(x.1 == self.come(false).hz)).collect(),
                    _ => SECONDI.iter().enumerate().map(|(i, x)| MenuItem::new(x.0, "", CODE + i as u16).on(x.1 == c.coda)).collect(),
                };
                self.chiede = Some(Chiede::Menu(v, r.x, r.b() + 4));
            }
            _ => {}
        }
    }
    /// Quale delle tavole già pronte è quella che si vede.
    fn pronta(&self) -> Option<usize> {
        let t = &self.song.tavola;
        PER.iter().position(|(_, c)| t.len() == c.len() && c.iter().all(|&c| self.acceso(c, "")))
    }
    pub(super) fn menu_tavola(&mut self, id: u16) {
        let c = &mut self.con.come;
        match id {
            PRONTE..FORMATO => self.etichetta(|s| s.tavola = PER[(id - PRONTE) as usize].1.iter().map(|&c| (c, String::new())).collect()),
            FORMATO..CAMPIONI => (c.mp3, c.bit) = { let x = FORMATI[(id - FORMATO) as usize].1; (x.mp3, x.bit) },
            CAMPIONI..CODE => c.hz = HZ[(id - CAMPIONI) as usize].1,
            _ => c.coda = SECONDI[(id - CODE) as usize].1,
        }
    }

    /// Le tre viste di Mixa, scritte in testa.
    pub(super) fn viste(&mut self, p: &mut Painter, b: &Banco, r: Rect) {
        let mut x = r.x;
        for (k, nome) in [(0, "Mixer"), (1, "Brano finito"), (2, "Consegna")] {
            let su = self.con.vista == k;
            let w = p.text_w_ex(b.t[2], crate::lang::tr(nome), Face::Ui, if su { Weight::Bold } else { Weight::Regular });
            let q = Rect::new(x - 8, r.y, w + 16, r.h);
            if x + w > r.r() {
                break;
            }
            let c = if su || p.tocco(q) > 0 { b.ink } else { b.ink2 };
            b.testo(p, Rect::new(x, r.y, w + 4, r.h), 2, nome, c, su);
            self.zone.push((q, Zona::Dai(Cosa::Vista(k))));
            x += w + 22;
        }
    }
    /// Il brano da un capo all'altro: le sezioni, l'onda, la testina.
    pub(super) fn mappa(&mut self, p: &mut Painter, b: &Banco, r: Rect) {
        p.fill(r, b.incavo);
        let fine = self.song.end().max(1);
        let x = |t: u32| r.x + (t.min(fine) as i64 * r.w as i64 / fine as i64) as i32;
        self.onda_brano(p, b, Rect::new(r.x, r.y + 20, r.w, r.h - 24));
        for m in &self.song.markers {
            let bar = self.song.bar();
            let (a, z) = (x(m.at * bar), x((m.at + m.len) * bar));
            p.fill(Rect::new(a, r.y, 1, r.h), b.forte);
            b.vero(p, Rect::new(a + 8, r.y + 2, z - a - 10, 18), 1, &m.name, b.ink, true);
        }
        p.fill(Rect::new(x(self.testina), r.y, 1, r.h), b.ink);
        self.zone.push((r, Zona::Volume(r, fine)));
    }

    pub(super) fn tavola(&mut self, cx: &mut Ctx, p: &mut Painter, b: &Banco, r: Rect) {
        let lato = if r.w >= 720 { LATO } else { 200 };
        let br = Rect::new(r.x, r.y, r.w - lato - 1, r.h);
        let v = self.dalla_tavola();
        self.lato_tavola(cx, p, b, Rect::new(br.r() + 1, r.y, lato, r.h), &v);
        p.fill(Rect::new(br.x, br.y, br.w, CAPO), b.carta);
        self.viste(p, b, Rect::new(br.x + 16, br.y, br.w - 200, CAPO));
        let q = b.tendina(p, cx.icons, Rect::new(br.r() - 180, br.y, 164, CAPO), self.pronta().map_or("Su misura", |k| PER[k].0));
        self.zone.push((q, Zona::Dai(Cosa::Menu(0))));
        let mut y = br.y + CAPO;
        if br.h >= 560 {
            self.mappa(p, b, Rect::new(br.x, y, br.w, br.h / 8));
            y += br.h / 8 + 1;
        }
        let sotto = if br.h >= 480 { (br.h * 28 / 100).clamp(130, 270) } else { 0 };
        self.punti(p, b, Rect::new(br.x, y, br.w, br.b() - sotto - y - (sotto > 0) as i32));
        if sotto > 0 {
            let meta = br.w / 2;
            self.nomi(cx, p, b, Rect::new(br.x, br.b() - sotto, meta, sotto), &v);
            self.in_fila(cx, p, b, Rect::new(br.x + meta + 1, br.b() - sotto, br.w - meta - 1, sotto));
        }
    }

    /// La tavola: una riga per parte, una colonna per mix.
    fn punti(&mut self, p: &mut Painter, b: &Banco, r: Rect) {
        p.fill(r, b.carta);
        let parti: Vec<(String, (u32, u32))> = self.parti().into_iter().map(|(n, q)| (n.into(), q)).collect();
        let (primo, ultimo) = ((r.w / 5).clamp(130, 260), if r.w > 700 { 60 } else { 0 });
        let w = (r.w - primo - ultimo) / 5;
        let testa = if r.h > 260 { 52 } else { 34 };
        let alta = ((r.h - testa) / parti.len() as i32).clamp(20, 62);
        let tutto = parti[0].1;
        for (c, nome) in COLONNE.into_iter().enumerate() {
            let n = self.colonna(c as u8, tutto).len();
            let q = Rect::new(r.x + primo + w * c as i32, r.y, w, testa);
            p.center_ex(Rect::new(q.x, q.y + 7, w, 20), b.t[2], crate::lang::tr(nome), if n > 0 { b.ink } else { b.ink3 }, Face::Ui, Weight::Bold);
            if testa > 40 {
                let dice = match n {
                    0 => String::from(crate::lang::tr("non canta nessuno")),
                    _ => quanti(n),
                };
                let dw = p.width_raw(b.t[1], &dice, Face::Ui, Weight::Regular);
                b.vero(p, Rect::new(q.cx() - dw / 2, q.y + 27, dw + 2, 18), 1, &dice, b.ink3, false);
            }
        }
        for (i, (nome, parte)) in parti.iter().enumerate() {
            let q = Rect::new(r.x, r.y + testa + alta * i as i32, r.w, alta);
            if q.b() > r.b() + 1 {
                break;
            }
            p.fill(Rect::new(q.x, q.y, q.w, 1), b.giunto);
            let z = Rect::new(q.x, q.y + 1, primo, alta - 1);
            let col = if p.tocco(z) > 0 || i == 0 { b.ink } else { b.ink2 };
            let nome = if i == 0 { crate::lang::tr("Tutto il brano") } else { nome };
            let nw = p.width_raw(b.t[2], nome, Face::Ui, if i == 0 { Weight::Bold } else { Weight::Regular }).min(primo - 66);
            b.vero(p, Rect::new(q.x + 16, q.y, nw + 2, alta), 2, nome, col, i == 0);
            b.vero(p, Rect::new(q.x + 26 + nw, q.y, 40, alta), 1, &minuti(self.song.ms(parte.1) - self.song.ms(parte.0)), b.ink3, false);
            self.zone.push((z, Zona::Dai(Cosa::Parte(i as u8))));
            let mut tanti = 0;
            for c in 0..5u8 {
                let n = self.colonna(c, *parte).len();
                if n == 0 {
                    continue;
                }
                let z = Rect::new(r.x + primo + w * c as i32, q.y + 1, w, alta - 1);
                let (su, sopra) = (self.acceso(c, &parti[i].0), p.tocco(z) > 0);
                let rad = 8.min(alta / 2 - 2);
                if su {
                    p.circle(z.cx(), z.cy(), rad, b.accento);
                    tanti += n * (1 + (self.con.leggero && !self.con.come.mp3 && c < 3) as usize);
                } else if sopra {
                    p.ring(z.cx(), z.cy(), rad, 1, b.ink3);
                } else {
                    p.circle(z.cx(), z.cy(), 3, b.forte);
                }
                self.zone.push((z, Zona::Dai(Cosa::Punto(c, i as u8))));
            }
            if ultimo > 0 {
                b.destra(p, Rect::new(r.r() - 60, q.y, 44, alta), 2, &format!("{tanti}"), if tanti > 0 { b.ink } else { b.ink3 });
            }
        }
    }

    /// Come si chiameranno i file.
    fn nomi(&self, cx: &mut Ctx, p: &mut Painter, b: &Banco, r: Rect, v: &[Lavoro]) {
        p.fill(r, b.carta);
        b.testo(p, Rect::new(r.x + 16, r.y, r.w - 100, CAPO), 2, "Come si chiameranno", b.ink, true);
        b.destra(p, Rect::new(r.r() - 90, r.y, 76, CAPO), 1, &quanti(v.len()), b.ink2);
        let ci = ((r.h - CAPO - 6) / 24) as usize;
        for (i, l) in v.iter().take(if v.len() > ci { ci.saturating_sub(1) } else { ci }).enumerate() {
            let q = Rect::new(r.x + 16, r.y + CAPO + 24 * i as i32, r.w - 32, 24);
            draw_sym(p, cx.icons, Sym::Music, Rect::new(q.x, q.y + 5, 14, 14), b.ink3);
            let (dir, nome) = l.nome.rsplit_once('/').map_or((String::new(), &*l.nome), |(a, n)| (format!("{a}/"), n));
            let w = p.width_raw(b.t[1], &dir, Face::Ui, Weight::Regular);
            b.vero(p, Rect::new(q.x + 24, q.y, w + 2, 24), 1, &dir, b.ink3, false);
            b.vero(p, Rect::new(q.x + 24 + w, q.y, q.w - 24 - w, 24), 1, nome, b.ink, false);
        }
        if v.len() > ci {
            let dice = format!("{} {}", crate::lang::tr("e altri"), v.len() + 1 - ci);
            b.vero(p, Rect::new(r.x + 40, r.y + CAPO + 24 * (ci as i32 - 1), r.w - 60, 24), 1, &dice, b.ink3, false);
        }
    }

    /// La fila: l'ultimo fatto, quello di adesso, quelli dopo.
    fn in_fila(&mut self, cx: &mut Ctx, p: &mut Painter, b: &Banco, r: Rect) {
        p.fill(r, b.carta);
        b.testo(p, Rect::new(r.x + 16, r.y, r.w - 32, CAPO), 2, "In fila", b.ink, true);
        let corto = |n: &str| String::from(n.rsplit('/').next().unwrap_or_default());
        let (mut righe, mut y) = (Vec::new(), r.y + CAPO + 4);
        match (&self.con.fila, &self.con.esito) {
            (Some(f), _) => {
                b.destra(p, Rect::new(r.x + 90, r.y, r.w - 106, CAPO), 1, "Puoi continuare a lavorare", b.ink2);
                righe.extend(f.fatti.last().filter(|&&i| cx.fs.exists(i)).map(|&i| (cx.fs.node(i).name.clone(), 1.0, String::from(crate::lang::tr("fatto")), false)));
                righe.extend(f.ora.iter().map(|o| (corto(&o.l.nome), o.u.fatto(), f.manca(cx.now_ms).unwrap_or_default(), true)));
                let dopo = f.resta.iter().chain(self.con.dopo.iter().flat_map(|f| &f.resta));
                righe.extend(dopo.map(|l| (corto(&l.nome), 0.0, crate::lang::tr("dopo").into(), false)));
            }
            (None, Some(Ok(v))) => {
                draw_sym(p, cx.icons, Sym::Check, Rect::new(r.x + 16, y + 8, 16, 16), b.accento);
                let dice = if v.len() == 1 { crate::lang::tr("Il file è in Musica.").into() } else { format!("{} {}", v.len(), crate::lang::tr("file sono in Musica.")) };
                b.vero(p, Rect::new(r.x + 40, y, r.w - 170, 32), 2, &dice, b.ink, false);
                let q = Rect::new(r.r() - 16 - 110, y + 1, 110, 30);
                b.bottone(p, q, "Ascolta", false);
                self.zone.push((q, Zona::Dai(Cosa::Ascolta)));
            }
            (None, Some(Err(dice))) => _ = b.testo(p, Rect::new(r.x + 16, y, r.w - 32, 32), 1, dice, b.ambra, false),
            _ => _ = b.testo(p, Rect::new(r.x + 16, y, r.w - 32, 32), 1, "Niente per ora: scegli che cosa ti serve e premi Consegna.", b.ink3, false),
        }
        for (nome, fatto, dice, ora) in righe {
            if y + 36 > r.b() {
                break;
            }
            // Quello che si sta scrivendo si può fermare, con tutta la sua consegna.
            let via = Rect::new(r.r() - 36, y, 24, 24);
            if ora {
                let c = if p.tocco(via) > 0 { b.ink } else { b.ink3 };
                draw_sym(p, cx.icons, Sym::Close, via.centered(12, 12), c);
                p.nome(via, "Ferma questa consegna");
                self.zone.push((via, Zona::Dai(Cosa::Basta)));
            }
            b.destra(p, Rect::new(r.r() - 130, y, 114 - 24 * ora as i32, 24), 1, &dice, b.ink3);
            b.vero(p, Rect::new(r.x + 16, y, r.w - 150, 24), 1, &nome, if fatto < 1.0 { b.ink } else { b.ink2 }, false);
            let q = Rect::new(r.x + 16, y + 25, r.w - 32, 3);
            p.rrect(q, 1, b.linea);
            if fatto > 0.0 {
                p.rrect(Rect::new(q.x, q.y, ((q.w as f32 * fatto) as i32).max(3), 3), 1, if fatto < 1.0 { b.accento } else { b.ink3 });
            }
            y += 38;
        }
    }

    /// Di lato: come si scrivono, quanti sono, quanto pesano.
    fn lato_tavola(&mut self, cx: &mut Ctx, p: &mut Painter, b: &Banco, r: Rect, v: &[Lavoro]) {
        p.fill(r, b.carta);
        let (x, w) = (r.x + 16, r.w - 32);
        b.testo(p, Rect::new(x, r.y, w, CAPO), 2, "Consegna", b.ink, true);
        let c = self.come(false);
        let nome = |v: &[(&'static str, u32)], k: u32| v.iter().find(|x| x.1 == k).map_or("", |x| x.0);
        let formato = FORMATI.iter().find(|x| (x.1.mp3, x.1.bit) == (c.mp3, c.bit)).map_or(FORMATI[2].0, |x| x.0);
        let mut y = r.y + CAPO + 2;
        for (k, (voce, val)) in [("Formato", formato), ("Campioni", nome(&HZ, c.hz)), ("Code degli effetti", nome(&SECONDI, c.coda))].into_iter().enumerate() {
            b.testo(p, Rect::new(x, y, w, 28), 1, voce, b.ink2, false);
            let q = b.tendina(p, cx.icons, Rect::new(x + 90, y, w - 90, 28), val);
            self.zone.push((q, Zona::Dai(Cosa::Menu(k as u8 + 1))));
            y += 28;
        }
        if !c.mp3 {
            b.testo(p, Rect::new(x, y, w, 28), 1, "Anche in MP3", b.ink2, false);
            let q = Rect::new(r.r() - 32, y, 24, 28);
            if self.con.leggero { p.circle(q.cx(), q.cy(), 4, b.accento) } else { p.ring(q.cx(), q.cy(), 4, 1, b.ink3) }
            self.zone.push((Rect::new(x, y, w, 28), Zona::Dai(Cosa::Leggero)));
        }
        let y = r.b() - 100;
        p.fill(Rect::new(r.x, y - 8, r.w, 1), b.giunto);
        p.fit_raw(x, y + 7, 21, &quanti(v.len()), b.ink, 110, Face::Ui, Weight::Regular);
        b.destra(p, Rect::new(x + 90, y, w - 90, 40), 1, &format!("{} {}", crate::lang::tr("circa"), grande(v.iter().map(|l| l.come.byte(&self.song, l.parte)).sum())), b.ink2);
        let q = Rect::new(x, r.b() - 52, w, 34);
        if self.con.lavora() && v.is_empty() {
            return;
        }
        b.bottone(p, q, if self.con.lavora() { "Metti in fila" } else { "Consegna" }, !v.is_empty());
        if !v.is_empty() {
            self.zone.push((q, Zona::Dai(Cosa::Consegna)));
        }
    }
}
