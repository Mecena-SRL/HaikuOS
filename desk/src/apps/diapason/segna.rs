//! L'evidenziatore sulle prove (`suite::diapason::segni`) e «Rifai solo quelle»: 3 verde, 2 giallo, 1 rosso su ciò che si è
//! appena sentito, anche mentre si registra; ciò che resta senza verde o giallo si riprova, una frase dopo l'altra.
use super::registra::Presa;
use super::*;
use crate::banco::Banco;
use crate::geom::{mix, rgb, Color};
use suite::diapason::segni::{GIALLO, ROSSO, VERDE};

/// La riga in fondo alla cartella, dopo le prove.
pub(super) const ALTRE: u8 = 255;
pub(super) const NOMI: [&str; 3] = ["Da rifare", "Così così", "Mi piace"];

/// Una prova, e da dove a dove: ciò a cui va il colore.
pub(super) type Tratto = (u8, u32, u32);

impl Diapason {
    /// La traccia a cui vanno i colori.
    fn colorata(&self) -> usize {
        if self.presa.su { self.presa.t } else { self.aperta.filter(|_| self.scelti.is_empty() || self.sopra.get().is_some()).unwrap_or(self.traccia) }
    }
    /// A che cosa va il colore. Mentre suona, al blocco che si è appena sentito: chi preme lo fa un attimo dopo. Da fermi, a
    /// quello sotto il puntatore, al pezzo scelto, o a quello alla testina. La prova 0 è quella che si sta registrando.
    fn da_segnare(&self) -> Option<Tratto> {
        let (s, t, p) = (&self.song, self.colorata(), &self.presa);
        let k = s.tracks.get(t)?;
        if !self.motore.suona() {
            if let Some((q, n, j)) = self.sopra.get().filter(|q| self.aperta == Some(q.0)) {
                return self.blocco_di(q, n, j).filter(|_| q == t);
            }
            if let Some(r) = self.scelti.first().filter(|q| q.0 == t).and_then(|&q| s.pezzo(q)).filter(|r| r.prova > 0) {
                return Some((r.prova, r.at, r.end()));
            }
        }
        let (qui, attimo) = (self.testina, if self.motore.suona() { s.beat() } else { 0 });
        if let Some(b) = p.fin.filter(|_| p.su) {
            // Fra una frase e l'altra vale ancora quella di prima.
            return if qui < p.da + attimo { p.ultima } else { Some((0, p.da, b)) };
        }
        let giro = s.giro_da(if p.su { p.da } else { self.da }).filter(|_| self.motore.suona());
        let nuovo = giro.is_some_and(|g| qui < g.0 + attimo);
        let m = if nuovo { giro.map_or(0, |g| g.1) - 1 } else { qui.saturating_sub(attimo) };
        let blocchi = s.blocchi(t);
        let qual = |m: u32| blocchi.iter().copied().find(|b| b.0 <= m && m < b.1);
        if p.su && !nuovo {
            let m = m.max(p.da);
            let due = 2 * s.bar();
            let (a, b) = qual(m).unwrap_or((m / due * due, m / due * due + due));
            return Some((0, a.max(p.da), b));
        }
        let (a, b) = qual(m)?;
        let n = s.si_sente(t, a, b);
        (n > 0 && k.prove.len() >= n as usize).then_some((n, a, b))
    }
    /// Il blocco `j` della prova `n`, dove quella prova c'è.
    fn blocco_di(&self, t: usize, n: u8, j: usize) -> Option<Tratto> {
        let &(a, b) = self.song.blocchi(t).get(j)?;
        let q = self.song.tracks[t].prove.get(n as usize - 1)?.iter().find(|q| q.at < b && a < q.end())?;
        Some((n, a.max(q.at), b.min(q.end())))
    }
    /// Se c'è qualcosa da colorare.
    pub(super) fn si_segna(&self) -> bool {
        self.song.tracks.get(self.colorata()).is_some_and(|k| self.presa.su || !k.prove.is_empty())
    }
    /// Un tasto o un comando: il colore `v` su ciò che si è appena sentito; di nuovo lo stesso, e si toglie.
    pub(super) fn vota(&mut self, v: u8) {
        let Some(q) = self.mira_voto.take().or_else(|| self.da_segnare()) else { return };
        self.colora(self.colorata(), q, v);
    }
    pub(super) fn colora(&mut self, t: usize, (n, a, b): Tratto, v: u8) {
        if n == 0 {
            // La prova non c'è ancora: il colore l'aspetta.
            let c_era = self.presa.voti.iter().any(|x| *x == (a, b, v));
            self.presa.voti.retain(|x| (x.0, x.1) != (a, b));
            self.presa.voti.extend((!c_era).then_some((a, b, v)));
            return;
        }
        let v = if self.song.voto(t, n, a, b) == v { 0 } else { v };
        let sotto = self.scelti.first().and_then(|&p| self.song.pezzo(p)).map(|r| r.at);
        self.cambia(|s| s.segna(t, n, a, b, v));
        // Il verde può aver diviso il pezzo scelto.
        self.scelti = sotto.and_then(|at| self.song.tracks[t].regions.iter().position(|r| r.at <= at && at < r.end())).map(|i| (t, i)).into_iter().collect();
    }
    /// Il blocco premuto su uno dei tre segni.
    pub(super) fn vota_blocco(&mut self, t: usize, n: u8, j: usize, v: u8) {
        if let Some(q) = self.blocco_di(t, n, j) {
            self.colora(t, q, v);
        }
    }
    /// I colori nel menu, per il blocco o la prova intera.
    pub(super) fn menu_voti(&mut self, t: usize, n: u8, j: Option<usize>) -> Vec<MenuItem> {
        self.mira_voto = match j {
            Some(j) => self.blocco_di(t, n, j),
            None => self.song.tracks[t].prove.get(n as usize - 1).and_then(|v| Some((n, v.first()?.at, v.last()?.end()))),
        };
        let su = self.mira_voto.map_or(0, |(n, a, b)| self.song.voto(t, n, a, b));
        voci_voti(true, su)
    }
    /// I colori presi dalla prova appena nata mentre nasceva.
    pub(super) fn posa_voti(&mut self, t: usize, n: u8, da: u32, a: u32) {
        for (x, y, v) in core::mem::take(&mut self.presa.voti) {
            let (x, y) = (x.max(da), y.min(a));
            if x < y {
                self.song.segna(t, n, x, y, v);
            }
        }
    }

    // ------------------------------------------------------------ rifai solo quelle

    /// Riprova le frasi senza un verde o un giallo, dalla `k`: una battuta per prendere il tempo, si registra la frase, e via
    /// alla prossima. Smette quando non ne manca più nessuna, o quando lo si ferma.
    pub(super) fn rifai(&mut self, cx: &mut Ctx, k: usize) {
        if self.presa.su {
            return self.smetti();
        }
        if self.aperta.is_some_and(|t| !self.song.tracks[t].segni.is_empty()) {
            self.traccia = self.aperta.unwrap_or(0);
        }
        let v = self.song.tracks.get(self.traccia).map(|_| self.song.da_rifare(self.traccia)).unwrap_or_default();
        let Some(&q) = v.get(k).or(v.first()) else { return };
        if !self.dita.su || self.dita.aperta != Some(self.traccia) {
            self.dal_vivo(true);
            if !self.dita.su {
                return;
            }
        }
        cx.media.playing = false;
        self.ricorda();
        self.presa = Presa::default();
        self.presa.t = self.traccia;
        self.frase(q);
    }
    /// Si prepara a registrare da `a` a `b`.
    fn frase(&mut self, (a, b): (u32, u32)) {
        let (t, ultima) = (self.presa.t, self.presa.ultima);
        self.nastri.nuovo(&self.nome, &self.song.tracks[t].name);
        let da = a.saturating_sub(self.song.bar());
        let p = &mut self.presa;
        *p = Presa::default();
        (p.su, p.t, p.da, p.fin, p.ultima) = (true, t, a, Some(b), ultima);
        p.zero = suona::fotogrammi(&self.song, (a - da) as i64);
        (self.da, self.testina) = (da, da);
        // In cima al brano la battuta la conta il metronomo.
        if a == da { self.motore.conta(&self.song, da) } else { self.motore.parti(da) }
        self.motore.vecchio = true;
    }
    /// La frase è finita: diventa una prova, e si passa alla prossima che manca.
    pub(super) fn frase_finita(&mut self, b: u32) {
        let Some(s) = &self.presa.sotto else { return };
        // Chi tiene l'ultima nota un poco oltre la sente finire.
        if self.presa.fino(s) < (b + s.beat() / 2) as i64 {
            return;
        }
        let s = s.clone();
        self.raccolta(&s);
        let v = self.song.da_rifare(self.presa.t);
        match v.iter().find(|q| q.0 >= b).or(v.first()) {
            Some(&q) => self.frase(q),
            None => {
                self.presa.su = false;
                self.presa.sotto = None;
                self.motore.ferma();
                self.motore.vecchio = true;
                self.testina = self.da;
            }
        }
    }

    // ------------------------------------------------------------ i disegni

    /// I colori della prova `n` fra `a` e `b`, in fondo al riquadro `z` che la mostra.
    pub(super) fn colori(&self, p: &mut Painter, b: &Banco, t: usize, n: u8, (a, e): (u32, u32), z: Rect) {
        for s in self.song.tracks[t].segni.iter().filter(|s| s.prova == n && s.da < e && a < s.a) {
            let (x, y) = (self.x_di(s.da.max(a)).max(z.x) + 2, self.x_di(s.a.min(e)).min(z.r()) - 2);
            segno(p, b, Rect::new(x, z.b() - 8, (y - x).max(2), 6), s.voto);
        }
    }
    /// Mentre nasce, i colori già dati.
    pub(super) fn colori_nuovi(&self, p: &mut Painter, b: &Banco, z: Rect) {
        for &(a, e, v) in &self.presa.voti {
            let (x, y) = (self.x_di(a).max(z.x) + 2, self.x_di(e).min(z.r()) - 2);
            segno(p, b, Rect::new(x, z.b() - 8, (y - x).max(2), 6), v);
        }
    }
    /// Sul blocco sotto il puntatore, i tre segni da premere.
    pub(super) fn tre_segni(&self, p: &mut Painter, b: &Banco, (t, n, j): (usize, u8, usize), z: Rect, su: u8, zone: &mut Vec<(Rect, Zona)>) {
        let q = Rect::new(z.r() - 50, z.y + 3, 47, 17);
        if z.w < 54 || q.x < self.corsie.x || z.r() > self.corsie.r() {
            return;
        }
        p.rrect(q, 6, b.viva);
        for v in ROSSO..=VERDE {
            let r = Rect::new(q.x + 1 + 15 * (v as i32 - 1), q.y, 15, q.h);
            if v == su || p.tocco(r) > 0 {
                p.rrect(r.inset(1), 5, b.forte);
            }
            segno(p, b, Rect::new(r.x + 3, r.y + 5, 9, 6), v);
            p.nome(r, &format!("{} · {v}", crate::lang::tr(NOMI[v as usize - 1])));
            zone.push((r, Zona::Voto(t, n, j, v)));
        }
    }
    /// L'ultima riga della cartella: le frasi che mancano, tratteggiate dove stanno.
    pub(super) fn riga_altre(&self, p: &mut Painter, b: &Banco, t: usize, testa: Rect, r: Rect, zone: &mut Vec<(Rect, Zona)>) {
        let v = self.song.da_rifare(t);
        let (nome, conto) = (Rect::new(testa.x + 37, testa.y, testa.w - 70, testa.h), Rect::new(testa.x, testa.y, testa.w - 14, testa.h));
        if v.is_empty() {
            b.testo(p, nome, 1, "Ogni frase ne ha una buona", b.ink3, false);
            return;
        }
        let gira = self.presa.su && self.presa.fin.is_some();
        let c = if gira { b.sigillo } else if p.tocco(testa) > 0 { b.ink } else { b.ink2 };
        b.testo(p, nome, 1, if gira { "Smetti di rifare" } else { "Rifai solo quelle" }, c, false);
        b.destra(p, conto, 1, &format!("{}", v.len()), b.ink3);
        zone.push((testa, Zona::Rifai(0)));
        let corsia = p.clip_to(self.corsie);
        for (i, &(a, e)) in v.iter().enumerate() {
            let z = Rect::new(self.x_di(a), r.y + 10, self.x_di(e) - self.x_di(a) - 1, r.h - 20);
            if z.r() < self.corsie.x || z.x > self.corsie.r() {
                continue;
            }
            let ora = gira && self.presa.da == a;
            let c = if ora { b.sigillo } else if p.tocco(z) > 0 { b.ink } else { b.ink3 };
            tratteggio(p, z, c);
            p.nome(z, "Rifai da qui");
            zone.push((z.intersect(&self.corsie), Zona::Rifai(i)));
        }
        p.restore(corsia);
    }
}

pub(super) fn voci_voti(si: bool, su: u8) -> Vec<MenuItem> {
    (ROSSO..=VERDE).rev().map(|v| MenuItem::new(NOMI[v as usize - 1], ["1", "2", "3"][v as usize - 1], VOTO + v as u16).enabled(si).on(v == su)).collect()
}

/// Ogni colore ha la sua altezza, così si legge anche senza distinguere i colori.
pub(super) fn segno(p: &mut Painter, b: &Banco, r: Rect, voto: u8) {
    let h = [2, 4, 6][(voto - 1) as usize];
    p.rrect(Rect::new(r.x, r.b() - h, r.w, h), h / 3, colore(b, voto));
}
/// Lo stesso, passato sulle parole: il verde le copre, il giallo arriva a metà, il rosso le barra.
pub(super) fn banda(p: &mut Painter, b: &Banco, r: Rect, voto: u8, parole: bool) {
    let c = colore(b, voto);
    // Sotto le parole è più quieto, perché si leggano.
    let c = if parole && voto > ROSSO { mix(b.carta, c, 145) } else { c };
    let q = match voto {
        VERDE => r,
        GIALLO => Rect::new(r.x, r.cy(), r.w, r.b() - r.cy()),
        _ => Rect::new(r.x, r.cy() - 1, r.w, 2),
    };
    p.rrect(q, (q.h / 3).min(4), c);
}
pub(super) fn colore(b: &Banco, voto: u8) -> Color {
    let c = match voto {
        VERDE => 0x3DA672,
        GIALLO => 0xDDB03A,
        _ => 0xE2636B,
    };
    rgb(if b.notte { c } else { [0xE0525A, 0xD9AE43, 0x35A56B][(voto - 1) as usize] })
}

fn tratteggio(p: &mut Painter, r: Rect, c: Color) {
    for x in (r.x..r.r() - 2).step_by(7) {
        let w = 4.min(r.r() - x);
        p.fill(Rect::new(x, r.y, w, 1), c);
        p.fill(Rect::new(x, r.b() - 1, w, 1), c);
    }
    for y in (r.y..r.b() - 2).step_by(7) {
        let h = 4.min(r.b() - y);
        p.fill(Rect::new(r.x, y, 1, h), c);
        p.fill(Rect::new(r.r() - 1, y, 1, h), c);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Si colora col puntatore, coi tasti da fermi e mentre suona; poi si rifanno solo le frasi che mancano, e quando ce le
    /// hanno tutte si smette da soli.
    #[test]
    fn si_colora_e_si_rifa_solo_cio_che_manca() {
        nastri::set_casa(&nastri::tests::FINTA);
        let mut d = crate::Desk::new(1680, 1050, 256);
        let id = d.open(AppKind::Diapason, None);
        d.settle();
        fn io(d: &mut crate::Desk, id: u32) -> &mut Diapason {
            d.frame(&mut vec![0; (d.dw * d.dh) as usize], d.dw as usize);
            unsafe { &mut *(d.app_of(id).unwrap().as_mut() as *mut dyn App as *mut Diapason) }
        }
        let no = Mods::NONE;
        let a = io(&mut d, id);
        (a.motore, a.nome) = (suona::tests::insieme(), "Colori".into());
        a.nuova_traccia(8);
        let (t, bar) = (a.traccia, a.song.bar());
        for _ in 0..3 {
            a.song.prova(t, Region::new(4 * bar, 8 * bar, "", Body::Midi(Vec::new())));
        }
        a.aperta = Some(t);
        a.scelti.clear();
        assert_eq!(a.file(t), [3, 2, 1], "senza colori niente da rifare in fondo");
        let posto = |d: &mut crate::Desk, z: Zona| io(d, id).zone.iter().rev().find(|q| q.1 == z).unwrap_or_else(|| panic!("{z:?} si vede")).0;
        let voti = |d: &mut crate::Desk, n: u8| io(d, id).song.tracks[t].segni.iter().filter(|s| s.prova == n).map(|s| (s.da / bar, s.a / bar, s.voto)).collect::<Vec<_>>();
        // Da fermi, il tasto vale per il blocco sotto il puntatore; il verde si sente.
        let z = posto(&mut d, Zona::Blocco(t, 2, 0));
        d.pointer(z.x + 12, z.cy());
        io(&mut d, id);
        d.key(Key::Char('3'), no);
        assert_eq!((voti(&mut d, 2), io(&mut d, id).song.si_sente(t, 4 * bar, 6 * bar)), (vec![(4, 6, VERDE)], 2));
        assert_eq!(io(&mut d, id).file(t), [3, 2, 1, ALTRE]);
        d.key(Key::Char('3'), no);
        assert!(voti(&mut d, 2).is_empty(), "di nuovo lo stesso, e si toglie");
        // I tre segni sul blocco.
        let z = posto(&mut d, Zona::Blocco(t, 1, 1));
        d.pointer(z.x + 12, z.cy());
        io(&mut d, id);
        let z = posto(&mut d, Zona::Voto(t, 1, 1, GIALLO));
        d.click(z.cx(), z.cy());
        assert_eq!((voti(&mut d, 1), io(&mut d, id).song.si_sente(t, 6 * bar, 8 * bar)), (vec![(6, 8, GIALLO)], 3), "il giallo non si mette da solo");
        // Mentre suona, il colore va a ciò che si è appena sentito.
        let fino = |d: &mut crate::Desk, f: &dyn Fn(&Diapason) -> bool| {
            for _ in 0..6000 {
                if f(io(d, id)) {
                    return;
                }
                d.settle();
            }
            panic!("non ci si arriva: {} {:?}", io(d, id).testina / bar, io(d, id).presa.fin);
        };
        io(&mut d, id).testina = 7 * bar;
        d.key(Key::Char(' '), no);
        fino(&mut d, &|a| a.testina > 8 * bar + 100);
        d.key(Key::Char('3'), no);
        fino(&mut d, &|a| a.testina > 9 * bar);
        d.key(Key::Char('1'), no);
        d.key(Key::Char(' '), no);
        assert_eq!(voti(&mut d, 3), [(6, 8, VERDE), (8, 10, ROSSO)]);
        assert_eq!(io(&mut d, id).song.da_rifare(t), [(4 * bar, 6 * bar), (8 * bar, 12 * bar)]);
        // Si rifà la prima frase: una battuta prima, solo quella, e il colore dato subito dopo è suo.
        let prima = io(&mut d, id).song.clone();
        let z = posto(&mut d, Zona::Rifai(0));
        d.click(z.x + 60, z.cy());
        assert!(io(&mut d, id).presa.su && io(&mut d, id).testina < 4 * bar && io(&mut d, id).nasce().is_none());
        fino(&mut d, &|a| a.testina > 5 * bar);
        assert!(io(&mut d, id).nasce().is_some_and(|r| r.at == 4 * bar));
        fino(&mut d, &|a| a.presa.da == 8 * bar);
        let r = io(&mut d, id).song.tracks[t].prove[3][0].clone();
        assert!((r.at, r.len) == (4 * bar, 2 * bar) && matches!(&r.body, Body::Audio(f) if f.path == "Colori Voce 1.wav"), "{r:?}");
        d.key(Key::Char('2'), no);
        assert_eq!(voti(&mut d, 4), [(4, 6, GIALLO)]);
        // La seconda è già verde mentre la si canta: finita, non manca più niente e ci si ferma.
        fino(&mut d, &|a| a.testina > 9 * bar + 960);
        d.key(Key::Char('3'), no);
        fino(&mut d, &|a| !a.motore.suona());
        let a = io(&mut d, id);
        assert!(!a.presa.su && a.song.da_rifare(t).is_empty() && a.song.si_sente(t, 8 * bar, 12 * bar) == 4, "{:?}", a.song.tracks[t].segni);
        assert_eq!(a.song.cycle_on, prima.cycle_on);
        // Annullando si torna indietro un gesto alla volta, fino a prima di rifare.
        for _ in 0..4 {
            if io(&mut d, id).song != prima {
                d.key(Key::Char('z'), Mods { ctrl: true, ..no });
            }
        }
        assert!(io(&mut d, id).song == prima);
    }
}
