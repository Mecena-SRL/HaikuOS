//! Cruscotto, elenchi, pagine delle risorse e ispettore: fogli di carta sull'isola, la luce dice quanto.
use super::*;
use alloc::format;
use alloc::string::ToString;
use haiku_testo::draw::*;
use haiku_testo::posti::Posti;
use strati::{pezzo, Pezzo, STRATI};

/// Le parti della memoria (lago, sabbia, glicine, salvia del manuale: distinguibili anche senza rosso e verde).
const TINTE: [u32; 4] = [0x2B6FD8, 0xC97C14, 0x7653D6, 0x208F5A];
/// Margine dentro l'isola e aria fra i fogli.
pub(crate) const MG: i32 = 18;
pub(crate) const ARIA: i32 = 12;

pub(crate) fn manca(v: Option<u64>, f: impl Fn(u64) -> String) -> String {
    v.map_or("–".into(), f)
}

/// Un foglio: carta col filo, angoli dei riquadri dentro un'isola.
pub(crate) fn foglio(o: &mut Vec<u8>, [x, y, w, h]: [i32; 4]) {
    rect(o, [x - 1, y - 1, w + 2, h + 2], 11, SEP);
    rect(o, [x, y, w, h], 10, WINDOW);
}

/// Una barra che dice quanto: `m` millesimi di `r`, con la traccia incavata.
pub(crate) fn barra(o: &mut Vec<u8>, r: [i32; 4], m: u64, c: u8) {
    rect(o, r, (r[3] / 2) as u8, SOFT);
    let w = r[2] * m.min(1000) as i32 / 1000;
    if m > 0 {
        rect(o, [r[0], r[1], w.max(r[3]), r[3]], (r[3] / 2) as u8, c);
    }
}

/// Le ultime `n` letture di una serie per il grafico: `tutto` è il valore in cima. Se sono meno, l'inizio non si sa.
pub(crate) fn valori(s: &[u16], n: usize, tutto: u64) -> Vec<u8> {
    let v = &s[s.len().saturating_sub(n)..];
    let mut o = alloc::vec![IGNOTO; n - v.len()];
    o.extend(v.iter().map(|&x| if x == u16::MAX { IGNOTO } else { (x as u64 * 254 / tutto.max(1)).min(254) as u8 }));
    o
}

impl Monitor {
    pub(crate) fn nota(&self) -> u8 {
        (self.m.fs * 85 / 100) as u8
    }

    pub fn paint(&mut self, o: &mut Vec<u8>) {
        o.clear();
        self.hits.clear();
        let (w, h) = (self.m.w, self.m.h);
        rect(o, [0, 0, w, h], 0, WINDOW);
        let [lw, rw] = self.posti.larghi(&self.m);
        let r = self.posti.opera(o, &self.m);
        self.opera(o, r);
        if lw > 0 {
            self.lato(o, [0, 0, lw, h]);
        }
        if rw > 0 {
            self.aspetto(o, [w - rw, 0, rw, h]);
        }
        if let Some((k, col)) = self.posti.sopra(&self.m) {
            self.posti.velo(o, &self.m);
            self.hits.clear();
            if k == 0 { self.lato(o, col) } else { self.aspetto(o, col) }
        }
        if let Some((_, n)) = self.chiede.clone() {
            self.domanda(o, &n);
        }
    }

    fn opera(&mut self, o: &mut Vec<u8>, r: [i32; 4]) {
        if self.foto.ora == 0 {
            vuoto(o, &self.m, r, S_OROLOGIO, "Un momento", "Sto chiedendo al sistema che cosa sta facendo.", "");
            return;
        }
        let n = self.hits.len();
        let dentro = [r[0], r[1] + 2, r[2], r[3] - 4];
        self.giu = self.giu.min(self.fondo);
        scorre(o, dentro, self.giu);
        let q = [r[0] + MG, dentro[1] + MG, r[2] - 2 * MG, dentro[3] - 2 * MG];
        let y = match self.vista {
            Vista::Cruscotto => self.cruscotto(o, q),
            Vista::Mappa => self.mappa(o, q),
            Vista::App => self.elenco_app(o, q),
            Vista::Servizi => self.elenco_pezzi(o, q, Strato::Servizi),
            Vista::Micro => self.elenco_pezzi(o, q, Strato::Micro),
            Vista::Risorsa(k) => self.risorsa(o, q, k as usize),
            Vista::Storia => self.pagina_storia(o, q),
            Vista::Tempi => self.pagina_tempi(o, q),
            Vista::Richieste => self.pagina_richieste(o, q),
        };
        let alta = y + MG - dentro[1];
        self.fondo = (alta - dentro[3]).max(0);
        scorsa(o, dentro, self.giu, alta, &mut self.hits[n..]);
    }

    /// Il titolo di una pagina e la frase sotto; torna dove si continua.
    pub(crate) fn titolo(&self, o: &mut Vec<u8>, [x, y, w, _]: [i32; 4], t: &str, sotto: &str) -> i32 {
        label(o, x, y, w, 19, TEXT, 1 | 8, t);
        label(o, x, y + 28, w, 0, TEXT2, 8, sotto);
        y + 28 + self.m.lh + ARIA
    }

    /// Che cosa succede, in una frase.
    fn come_va(&self) -> String {
        let p = self.passo();
        let v = self.app();
        let prima = v.iter().max_by_key(|a| p.di_tutto(a).unwrap_or(0));
        match (p.pressione(), p.cpu().unwrap_or(0)) {
            (3, _) => "La memoria è al limite: chiudi qualcosa".into(),
            (2, _) => "La memoria è sotto pressione".into(),
            (_, 850..) => match prima.filter(|a| p.di_tutto(a) > Some(300)) {
                Some(a) => format!("{} tiene occupato il processore", a.nome),
                None => "Il processore è molto occupato".into(),
            },
            (1, _) => "Tutto bene, la memoria si sta riempiendo".into(),
            _ => "Va tutto bene".into(),
        }
    }

    fn cruscotto(&mut self, o: &mut Vec<u8>, r: [i32; 4]) -> i32 {
        let [x, _, w, _] = r;
        let p = self.passo();
        let nota = self.nota();
        let libera = self.foto.ram(RAM_LIBERA);
        let sotto = format!("{} core al {} · {} di memoria liberi · acceso da {}", p.quanti_core(), manca(p.cpu(), per), manca(libera, kb), acceso(self.foto.ora));
        let mut y = self.titolo(o, r, &self.come_va(), &sotto);
        // Le quattro risorse: il numero, che cosa vuol dire, l'ultimo minuto.
        let rete = p.flusso(Tipo::Rete);
        let gpu = self.foto.di(Tipo::Gpu).next();
        let carte = [
            (manca(p.cpu(), per), format!("{} core", p.quanti_core()), 0),
            (manca(p.memoria(), per), format!("{} di {}", manca(libera.and_then(|l| Some(self.foto.ram(RAM_TOT)? - l)), kb), manca(self.foto.ram(RAM_TOT), kb)), 1),
            (manca(p.gpu(), per), if p.gpu().is_some() { gpu.map_or(String::new(), |g| g.nome.clone()) } else if gpu.is_some() { "non misurata".into() } else { "disegna il processore".into() }, 2),
            (manca(rete, |v| format!("{}/s", kb(v))), "in arrivo e in partenza".into(), 4),
        ];
        let n = if w < 520 { 2 } else { 4 };
        let (cw, ch) = ((w - ARIA * (n - 1)) / n, 126);
        for (i, (grande, piccolo, serie)) in carte.into_iter().enumerate() {
            let c = [x + i as i32 % n * (cw + ARIA), y + i as i32 / n * (ch + ARIA), cw, ch];
            foglio(o, c);
            label(o, c[0] + 14, c[1] + 11, cw - 28, 0, TEXT2, 8, SERIE[serie]);
            label(o, c[0] + 14, c[1] + 30, 0, 26, TEXT, 4, &grande);
            label(o, c[0] + 14, c[1] + 64, cw - 28, nota, TEXT3, 8, &piccolo);
            let tutto = if serie < 3 { 1000 } else { self.cima(serie, 60) };
            andamento(o, [c[0] + 14, c[1] + 84, cw - 28, 32], false, ACCENT, &valori(&self.storia[serie], 60, tutto));
            self.hits.push((c, Hit::Vista(Vista::Risorsa(serie as u8))));
        }
        y += (4 / n) * (ch + ARIA);
        y = self.pressione(o, [x, y, w, 0]) + ARIA;
        // Chi pesa e chi serve, fianco a fianco se ci stanno.
        let due = w >= 520;
        let hw = if due { (w - ARIA) / 2 } else { w };
        let a = self.chi_pesa(o, [x, y, hw, 0], 5);
        let b = self.chi_serve(o, if due { [x + hw + ARIA, y, w - hw - ARIA, 0] } else { [x, a + ARIA, w, 0] });
        a.max(b)
    }

    /// Il valore più alto di una serie nelle ultime `n` letture, mai meno di 100 KB al secondo.
    pub(crate) fn cima(&self, s: usize, n: usize) -> u64 {
        let v = &self.storia[s];
        v[v.len().saturating_sub(n)..].iter().filter(|&&x| x != u16::MAX).max().map_or(100, |&m| m.max(80) as u64 * 5 / 4)
    }

    /// Le parti della memoria: nome e KB.
    pub(crate) fn parti(&self) -> [(&'static str, Option<u64>); 5] {
        let r = |i| self.foto.ram(i);
        [("Sistema", r(RAM_SISTEMA)), ("App", r(RAM_APP)), ("Programmi", r(RAM_PROGRAMMI)), ("Compressa", r(RAM_STRETTA)), ("Libera", r(RAM_LIBERA))]
    }

    /// Il foglio della memoria: lo stato, la barra a parti e la legenda coi numeri.
    pub(crate) fn pressione(&mut self, o: &mut Vec<u8>, [x, y, w, _]: [i32; 4]) -> i32 {
        let (k, tot) = (self.passo().pressione(), self.foto.ram(RAM_TOT).unwrap_or(0).max(1));
        let parti = self.parti();
        let col = if w < 420 { 3 } else { 5 };
        let h = 74 + (4 / col + 1) * 38;
        foglio(o, [x, y, w, h]);
        self.hits.push(([x, y, w, h], Hit::Vista(Vista::Risorsa(1))));
        occhiello(o, [x + 14, y + 13, w / 2, 16], "Pressione della memoria");
        let c = [VERDE, VERDE, MARK, RED][k as usize];
        label(o, x + w / 2, y + 11, w / 2 - 30, 0, if k == 3 { RED } else { TEXT }, 1 | 2, PRESSIONE[k as usize]);
        rect(o, [x + w - 22, y + 15, 8, 8], 4, c);
        let b = [x + 14, y + 38, w - 28, 16];
        rect(o, b, 5, SOFT);
        let mut bx = b[0];
        for (i, (nome, v)) in parti.iter().enumerate().take(4) {
            let pw = (v.unwrap_or(0) * b[2] as u64 / tot) as i32;
            if pw > 1 {
                tinta(o, TINTE[i]);
                rect(o, [bx, b[1], pw - 2 + (pw < 4) as i32, b[3]], if pw > 12 { 4 } else { 1 }, TINTA);
                cartellino(o, [bx, b[1], pw, b[3]], &format!("{nome}: {}", kb(v.unwrap_or(0))));
                bx += pw;
            }
        }
        for (i, (nome, v)) in parti.iter().enumerate() {
            let (cx, cy) = (x + 14 + (w - 28) * (i as i32 % col) / col, y + 66 + i as i32 / col * 38);
            if i < 4 {
                tinta(o, TINTE[i]);
            }
            rect(o, [cx, cy + 4, 8, 8], 2, if i < 4 { TINTA } else { SOFT });
            label(o, cx + 14, cy, (w - 28) / col - 18, 0, TEXT, 8, nome);
            label(o, cx + 14, cy + 19, (w - 28) / col - 18, self.nota(), TEXT2, 4 | 8, &manca(*v, kb));
        }
        y + h
    }

    /// Le app più pesanti adesso, con quanto processore e quanta memoria.
    fn chi_pesa(&mut self, o: &mut Vec<u8>, [x, y, w, _]: [i32; 4], n: usize) -> i32 {
        let p = Passo { ora: &self.foto, prima: &self.prima };
        let mut v: Vec<&Voce> = self.foto.di(Tipo::App).collect();
        v.sort_by_key(|a| core::cmp::Reverse((p.di_tutto(a), a.o0(APP_KB))));
        let h = 42 + v.len().clamp(1, n) as i32 * 28 + 8;
        foglio(o, [x, y, w, h]);
        occhiello(o, [x + 14, y + 13, w - 28, 16], "Chi pesa di più");
        self.hits.push(([x, y, w, 36], Hit::Vista(Vista::App)));
        if v.is_empty() {
            label(o, x + 14, y + 42, w - 28, 0, TEXT3, 8, "Nessuna app aperta");
        }
        let massimo = v.first().and_then(|a| p.di_tutto(a)).unwrap_or(0).max(50);
        for (i, a) in v.iter().take(n).enumerate() {
            let r = [x + 6, y + 38 + i as i32 * 28, w - 12, 28];
            let s = Sel::App(a.sigla.clone());
            scelta(o, r, s == self.sel);
            let ty = r[1] + (r[3] - self.m.fs * 5 / 4) / 2;
            // A destra due colonne di numeri, il nome e la barra si dividono il resto.
            let (nx, resto) = (x + w - 14 - 116, w - 28 - 116);
            let (bw, bx) = (resto * 42 / 100, x + 14 + resto * 54 / 100);
            label(o, x + 14, ty, bx - x - 22, 0, TEXT, 4 | 8, &a.nome);
            barra(o, [bx, r[1] + 11, bw, 6], p.di_tutto(a).unwrap_or(0) * 1000 / massimo, ACCENT);
            label(o, nx, ty, 48, 0, TEXT, 4 | 2, &p.parte(a));
            label(o, nx + 52, ty + 1, 64, self.nota(), TEXT3, 4 | 2, &manca(a.n(APP_KB), kb));
            self.hits.push((r, Hit::Sel(s)));
        }
        y + h
    }

    /// I servizi della mappa: stato e quanto lavorano.
    fn chi_serve(&mut self, o: &mut Vec<u8>, [x, y, w, _]: [i32; 4]) -> i32 {
        let v: Vec<&Pezzo> = strati::di(Strato::Servizi).filter(|p| p.col != strati::C_NO).take(6).collect();
        let v = &v[1..];
        let h = 42 + v.len() as i32 * 28 + 8;
        foglio(o, [x, y, w, h]);
        occhiello(o, [x + 14, y + 13, w - 28, 16], "Servizi");
        self.hits.push(([x, y, w, 36], Hit::Vista(Vista::Servizi)));
        for (i, z) in v.iter().enumerate() {
            let r = [x + 6, y + 38 + i as i32 * 28, w - 12, 28];
            let s = Sel::Pezzo(z.strato, z.sigla);
            scelta(o, r, s == self.sel);
            let ty = r[1] + (r[3] - self.m.fs * 5 / 4) / 2;
            segno(o, x + 14, r[1] + 6, 16, z.segno, TEXT2);
            label(o, x + 38, ty, w - 38 - 110, 0, TEXT, 8, z.nome);
            label(o, x + w - 114, ty + 1, 100, self.nota(), TEXT2, 2, &self.lavoro(z));
            self.hits.push((r, Hit::Sel(s)));
        }
        y + h
    }

    /// La riga della lettura che parla di un pezzo.
    pub(crate) fn riga_di(&self, z: &Pezzo) -> Option<&Voce> {
        let t = match z.strato {
            Strato::Servizi => Tipo::Srv,
            Strato::Micro => Tipo::Mk,
            Strato::Hardware => match z.sigla {
                "cpu" => Tipo::Cpu,
                "ram" => Tipo::Ram,
                "gpu" => Tipo::Gpu,
                "disco" => Tipo::Disco,
                "rete" => Tipo::Rete,
                _ => Tipo::Audio,
            },
            _ => return None,
        };
        if z.strato == Strato::Hardware { self.foto.di(t).next() } else { self.foto.una(t, z.sigla) }
    }

    /// Quanto lavora un servizio o un microkernel, in una parola: la parte del processore, o che è fermo.
    pub(crate) fn lavoro(&self, z: &Pezzo) -> String {
        let Some(v) = self.riga_di(z) else { return "–".into() };
        let stato = v.n(if z.strato == Strato::Micro { MK_STATO } else { SRV_STATO });
        match (stato, self.passo().di(v, US)) {
            (Some(0), _) => "spento".into(),
            (Some(2), _) => "guasto".into(),
            (_, Some(0)) => "a riposo".into(),
            (_, Some(_)) => self.passo().parte(v),
            (_, None) => "in funzione".into(),
        }
    }

    fn lato(&mut self, o: &mut Vec<u8>, col: [i32; 4]) {
        let n = self.hits.len();
        let mut l = self.posti.barra(o, col, &self.m);
        let p = Passo { ora: &self.foto, prima: &self.prima };
        for (i, &(v, t, s)) in VISTE.iter().enumerate() {
            match i {
                2 => l.occhiello("Chi lavora"),
                5 => l.occhiello("Risorse"),
                10 if !self.avanzata => break,
                10 => l.occhiello("Avanzate"),
                _ => {}
            }
            let coda = match v {
                Vista::App => format!("{}", self.foto.di(Tipo::App).count()),
                Vista::Servizi => format!("{}", self.foto.di(Tipo::Srv).filter(|s| s.n(SRV_STATO) != Some(0)).count()),
                Vista::Micro => format!("{}", self.foto.di(Tipo::Mk).filter(|s| s.n(MK_STATO) != Some(0)).count()),
                Vista::Risorsa(0) => manca(p.cpu(), per),
                Vista::Risorsa(1) => manca(p.memoria(), per),
                Vista::Risorsa(2) => manca(p.gpu(), per),
                _ => String::new(),
            };
            let r = l.voce(o, (s, 0), t, &coda, (v == self.vista) as u8);
            self.hits.push((r, Hit::Vista(v)));
        }
        if !self.avanzata {
            l.filo(o);
            let r = l.voce(o, (S_COMANDI, 0), "Modalità avanzata", "", 0);
            self.hits.push((r, Hit::Avanzata));
        }
        self.posti.fine(o, l, &mut self.hits[n..]);
    }

    /// L'ispettore: che cos'è la cosa scelta, che cosa fa, quanto pesa e che cosa usa.
    fn aspetto(&mut self, o: &mut Vec<u8>, col: [i32; 4]) {
        let q = Posti::aspetto(&self.posti, o, col, &self.m);
        if self.foto.ora == 0 {
            return;
        }
        match self.sel.clone() {
            Sel::Tutto => self.asp_computer(o, q),
            Sel::App(s) => self.asp_app(o, q, &s),
            Sel::Strato(s) => _ = self.asp_testa(o, q, "Strato", s.nome(), s.breve(), s.spiega()),
            Sel::Pezzo(s, k) => self.asp_pezzo(o, q, s, k),
        }
    }

    /// Testa dell'ispettore: che cos'è, il nome, in due parole, e la spiegazione. Torna dove si continua.
    fn asp_testa(&self, o: &mut Vec<u8>, [x, y, w, _]: [i32; 4], tipo: &str, nome: &str, breve: &str, spiega: &str) -> i32 {
        let nota = self.nota() as i32;
        occhiello(o, [x, y, w - 28, 16], tipo);
        label(o, x, y + 24, w, 15, TEXT, 1 | 8, nome);
        label(o, x, y + 46, w, nota as u8, TEXT2, 8, breve);
        // Le lettere le misura il sistema: qui le righe si stimano, larghe.
        let righe = spiega.chars().count() as i32 * self.m.fs * 53 / 100 / w + 1 + (spiega.len() > 120) as i32;
        let h = righe * self.m.fs * 3 / 2;
        frase(o, [x, y + 70, w, h], 0, TEXT, spiega);
        y + 70 + h + 10
    }

    /// Una riga dell'ispettore: che cosa a sinistra, quanto a destra.
    fn riga(&self, o: &mut Vec<u8>, [x, y, w, _]: [i32; 4], cosa: &str, quanto: &str) -> i32 {
        label(o, x, y, w * 55 / 100, 0, TEXT2, 8, cosa);
        label(o, x + w * 40 / 100, y, w * 60 / 100, 0, TEXT, 4 | 2, quanto);
        y + 23
    }

    /// Una riga con la barra sotto.
    fn misura(&self, o: &mut Vec<u8>, [x, y, w, _]: [i32; 4], cosa: &str, quanto: &str, m: u64) -> i32 {
        self.riga(o, [x, y, w, 0], cosa, quanto);
        barra(o, [x, y + 20, w, 4], m, ACCENT);
        y + 34
    }

    fn asp_computer(&mut self, o: &mut Vec<u8>, q: [i32; 4]) {
        let [x, _, w, _] = q;
        let p = self.passo();
        let cpu = self.foto.di(Tipo::Cpu).next();
        let mut y = self.asp_testa(o, q, "Questo computer", cpu.map_or("Computer", |c| &c.nome), cpu.map_or("", |c| &c.nota), "Scegli un'app, un servizio o un pezzo della mappa: qui leggi che cos'è, quanto pesa e che cosa usa.");
        for (t, v) in [
            ("Core", format!("{}", p.quanti_core())),
            ("Memoria", manca(self.foto.ram(RAM_TOT), kb)),
            ("Scheda grafica", self.foto.di(Tipo::Gpu).next().map_or("nessuna".into(), |g| g.nome.clone())),
            ("Disco", self.foto.di(Tipo::Disco).next().map_or("–".into(), |d| manca(d.n(DISCO_TOT), kb))),
            ("Temperatura", manca(cpu.and_then(|c| c.n(CPU_GRADI)), |g| format!("{g}°"))),
            ("Ventola", manca(cpu.and_then(|c| c.n(CPU_GIRI)), |g| format!("{} giri", mila(g)))),
            ("Acceso da", acceso(self.foto.ora)),
        ] {
            y = self.riga(o, [x, y, w, 0], t, &v);
        }
    }

    /// In che modo pesa, a parole.
    fn impatto(&self, a: &Voce) -> String {
        let p = self.passo();
        let (c, tot) = (p.di_tutto(a).unwrap_or(0), self.foto.ram(RAM_TOT).unwrap_or(0).max(1));
        let m = a.o0(APP_KB) * 1000 / tot;
        let quanto = match c.max(m) {
            0..=9 => "Quasi non si sente",
            10..=59 => "Pesa poco",
            60..=199 => "Pesa abbastanza",
            _ => "Pesa molto",
        };
        if a.o0(APP_STATO) & AL_SISTEMA != 0 {
            return format!("{quanto}. Fa parte del sistema, per questo non si chiude.");
        }
        format!("{quanto}. Chiudendola si liberano {} di memoria e il {} del processore.", kb(a.o0(APP_KB)), per(c))
    }

    fn asp_app(&mut self, o: &mut Vec<u8>, q: [i32; 4], s: &str) {
        let [x, qy, w, qh] = q;
        let Some(a) = self.foto.una(Tipo::App, s) else { return };
        let (p, st) = (self.passo(), a.o0(APP_STATO));
        let dove = if st & AL_MUTA != 0 { "non risponde" } else if st & AL_DAVANTI != 0 { "davanti" } else if st & AL_RIDOTTA != 0 { "ridotta" } else { "aperta" };
        let mut y = self.asp_testa(o, q, "App", &a.nome, &format!("{} · {dove}", a.nota), &self.impatto(a));
        let tot = self.foto.ram(RAM_TOT).unwrap_or(0).max(1);
        y = self.misura(o, [x, y, w, 0], "Processore", &p.parte(a), p.di_tutto(a).unwrap_or(0));
        y = self.misura(o, [x, y, w, 0], "Memoria", &manca(a.n(APP_KB), kb), a.o0(APP_KB) * 1000 / tot);
        if let Some(v) = a.n(APP_VRAM).filter(|&v| v > 0) {
            y = self.misura(o, [x, y, w, 0], "Memoria grafica", &kb(v), v * 1000 / self.foto.di(Tipo::Gpu).next().map_or(0, |g| g.o0(GPU_TOT)).max(1));
        }
        if let Some((_, v)) = self.storie.iter().find(|x| x.0 == s) {
            let cima = v.iter().filter(|&&x| x != u16::MAX).max().map_or(50, |&m| m.max(50) as u64);
            andamento(o, [x, y, w, 40], false, ACCENT, &valori(v, 60, cima));
            y += 52;
        }
        occhiello(o, [x, y, w, 16], "Che cosa chiede al sistema");
        y += 24;
        let mut niente = true;
        for (i, t) in RICHIESTE.iter().enumerate() {
            let Some(tutte) = a.n(APP_R + i).filter(|&t| t > 0) else { continue };
            let v = p.al_secondo(a, APP_R + i).unwrap_or(0);
            y = self.riga(o, [x, y, w, 0], t, &if v > 0 { format!("{} al secondo", mila(v)) } else { format!("{} in tutto", mila(tutte)) });
            niente = false;
        }
        if niente {
            label(o, x, y, w, 0, TEXT3, 8, "Niente: per ora non si misura da fuori");
        }
        if st & AL_SISTEMA == 0 && a.o0(APP_FIN) > 0 {
            let (f, by, bw) = (a.o0(APP_FIN) as u32, qy + qh - 28, (w - 10) / 2);
            let (r1, r2) = ([x, by, bw, 28], [x + bw + 10, by, bw, 28]);
            tasto(o, r1, 0, "Chiudi");
            tasto(o, r2, GRAVE, "Ferma subito");
            self.hits.push((r1, Hit::Chiudi(f)));
            self.hits.push((r2, Hit::Ferma(f)));
        }
    }

    fn asp_pezzo(&mut self, o: &mut Vec<u8>, q: [i32; 4], s: Strato, k: &str) {
        let [x, _, w, _] = q;
        let Some(z) = pezzo(s, k) else { return };
        let v = self.riga_di(z);
        let nome = if s == Strato::Hardware { v.map(|v| v.nome.as_str()).filter(|n| !n.is_empty()).unwrap_or(z.nome) } else { z.nome };
        let mut y = self.asp_testa(o, q, if s == Strato::Kernel { "Kernel" } else { &s.nome()[..] }, nome, z.breve, z.spiega);
        for (t, v) in self.numeri(z) {
            y = self.riga(o, [x, y, w, 0], t, &v);
        }
        // Chi se ne serve di più adesso.
        let col = z.col;
        if s == Strato::Kernel || col == strati::C_NO {
            return;
        }
        let mut chi: Vec<(u64, &Voce)> = self.foto.di(Tipo::App).map(|a| (self.usa(a, col), a)).filter(|a| a.0 > 0).collect();
        chi.sort_by_key(|a| core::cmp::Reverse(a.0));
        if !chi.is_empty() {
            y += 8;
            occhiello(o, [x, y, w, 16], "Chi lo usa adesso");
            y += 24;
            for (_, a) in chi.iter().take(6) {
                let r = [x - 8, y - 5, w + 16, 26];
                let s = Sel::App(a.sigla.clone());
                scelta(o, r, false);
                self.riga(o, [x, y, w, 0], &a.nome, &self.quanto(a, col));
                self.hits.push((r, Hit::Sel(s)));
                y += 26;
            }
        }
    }

    /// Quanto un'app usa la risorsa della colonna `c`, in millesimi di chi la usa di più al mondo: serve a ordinare
    /// e a dire se è accesa. Zero = non la usa.
    pub(crate) fn usa(&self, a: &Voce, c: u8) -> u64 {
        let p = self.passo();
        match c {
            strati::C_CPU => p.di(a, US).unwrap_or(0) / 100 + (a.o0(US) > 0) as u64,
            strati::C_RAM => a.o0(APP_KB),
            strati::C_GPU => p.di(a, APP_DISEGNO).unwrap_or(0) + p.di(a, R_DISEGNO).unwrap_or(0) + a.o0(APP_VRAM),
            strati::C_DISCO => p.di(a, R_FILE).unwrap_or(0) * 1000 + a.o0(R_FILE),
            strati::C_RETE => p.di(a, R_RETE).unwrap_or(0) * 1000 + a.o0(R_RETE),
            _ => p.di(a, R_SUONO).unwrap_or(0) * 1000 + a.o0(R_SUONO),
        }
    }

    /// Lo stesso, detto a parole.
    pub(crate) fn quanto(&self, a: &Voce, c: u8) -> String {
        let p = self.passo();
        let r = |i: usize| match p.al_secondo(a, i) {
            Some(v) if v > 0 => format!("{} al secondo", mila(v)),
            _ => manca(a.n(i), |t| format!("{} in tutto", mila(t))),
        };
        match c {
            strati::C_CPU => p.parte(a),
            strati::C_RAM => manca(a.n(APP_KB), kb),
            strati::C_GPU => r(R_DISEGNO),
            strati::C_DISCO => r(R_FILE),
            strati::C_RETE => r(R_RETE),
            _ => r(R_SUONO),
        }
    }

    /// I numeri di un pezzo per l'ispettore.
    fn numeri(&self, z: &Pezzo) -> Vec<(&'static str, String)> {
        let (p, mut o) = (self.passo(), Vec::new());
        let Some(v) = self.riga_di(z) else {
            if z.strato != Strato::Kernel {
                o.push(("Stato", "non misurato".into()));
            }
            return o;
        };
        let s = |v: Option<u64>| manca(v, |v| format!("{}/s", kb(v)));
        match (z.strato, z.sigla) {
            (Strato::Servizi | Strato::Micro, _) => {
                o.push(("Processore", self.lavoro(z)));
                o.push(("Lavoro in tutto", manca(v.n(US), durata)));
                o.push((if z.strato == Strato::Micro { "Chiamate" } else { "Giri" }, manca(p.al_secondo(v, VOLTE), |n| format!("{} al secondo", mila(n)))));
                if z.strato == Strato::Micro {
                    if let Some(k) = v.n(MK_KB) {
                        o.push(("Dati passati", kb(k)));
                    }
                    o.push(("Riavvii", manca(v.n(MK_RIAVVII), |n| n.to_string())));
                }
            }
            (_, "cpu") => {
                o.push(("Occupato", manca(p.cpu(), per)));
                o.push(("Core", format!("{}", p.quanti_core())));
                o.push(("Velocità", manca(v.n(CPU_MHZ), |m| format!("{},{} GHz", m / 1000, m % 1000 / 100))));
                o.push(("Temperatura", manca(v.n(CPU_GRADI), |g| format!("{g}°"))));
                o.push(("Istruzioni", v.nota.clone()));
            }
            (_, "ram") => {
                o.push(("In tutto", manca(v.n(RAM_TOT), kb)));
                o.push(("Libera", manca(v.n(RAM_LIBERA), kb)));
                o.push(("Pressione", PRESSIONE[p.pressione() as usize].into()));
                o.push(("Compressa", manca(v.n(RAM_DATI), kb)));
                o.push(("Sul disco", manca(v.n(RAM_DISCO), kb)));
            }
            (_, "gpu") => {
                o.push(("Occupata", manca(p.di_un_core(v, GPU_US), per)));
                o.push(("Memoria", manca(v.n(GPU_TOT), kb)));
                o.push(("In uso", manca(v.n(GPU_USATA), kb)));
                o.push(("Lavori", manca(p.al_secondo(v, GPU_LAVORI), |n| format!("{} al secondo", mila(n)))));
            }
            (_, "disco") => {
                o.push(("In tutto", manca(v.n(DISCO_TOT), kb)));
                o.push(("Libero", manca(v.n(DISCO_LIBERO), kb)));
                o.push(("Legge", s(p.al_secondo(v, DISCO_LETTI))));
                o.push(("Scrive", s(p.al_secondo(v, DISCO_SCRITTI))));
            }
            (_, "rete") => {
                o.push(("Collegata", if v.n(RETE_SU) == Some(1) { "sì".into() } else { "no".into() }));
                o.push(("Riceve", s(p.al_secondo(v, RETE_DA))));
                o.push(("Manda", s(p.al_secondo(v, RETE_A))));
            }
            _ => {}
        }
        o
    }

    /// La domanda prima di fermare un'app: quel che non è salvato si perde.
    fn domanda(&mut self, o: &mut Vec<u8>, n: &str) {
        let cw = (self.m.w - 24).min(380);
        let [x, y, w, h] = domanda(o, &self.m, cw, 142);
        label(o, x + 20, y + 18, w - 40, 15, TEXT, 1 | 4 | 8, &format!("Fermare {n}?"));
        frase(o, [x + 20, y + 44, w - 40, 44], 0, TEXT2, "Si chiude subito, senza salvare. Quello che non hai salvato va perso.");
        let bw = (w - 50) / 2;
        for (k, (t, peso, b)) in [("Annulla", 0, false), ("Ferma subito", GRAVE, true)].into_iter().enumerate() {
            let r = [x + 20 + k as i32 * (bw + 10), y + h - 44, bw, 28];
            tasto(o, r, peso, t);
            self.hits.push((r, Hit::Conferma(b)));
        }
    }

    pub fn declare(&self, o: &mut Vec<u8>) {
        o.clear();
        o.push(6);
        menu(o, "App");
        let no = self.chiudibile().is_none() as u8;
        item(o, V_MOSTRA, no, "", "Porta davanti");
        item(o, V_CHIUDI, no, "Canc", "Chiudi");
        item(o, V_FERMA, no, "", "Ferma subito…");
        menu(o, "Vista");
        for (i, v) in VISTE.iter().enumerate() {
            if i < 10 || self.avanzata {
                item(o, V_VISTA + i as u16, ((v.0 == self.vista) as u8) << 1, ["Alt 1", "Alt 2", "Alt 3", "Alt 4", "Alt 5", "Alt 6", "Alt 7", "Alt 8", "Alt 9"].get(i).unwrap_or(&""), v.1);
            }
        }
        o.push(3);
        self.posti.declare(o, &self.m);
        menu(o, "Misure");
        item(o, V_AVANZATA, (self.avanzata as u8) << 1, "", "Modalità avanzata");
        item(o, V_PAUSA, (self.pausa as u8) << 1, "Spazio", "Pausa");
        item(o, V_ESPORTA, 0, "", "Esporta in un file di testo");
        o.push(4);
        put_str(o, &if self.pausa { "In pausa".into() } else { format!("{} app · {} servizi · una lettura al secondo", self.foto.di(Tipo::App).count(), self.foto.di(Tipo::Srv).count()) });
        let _ = STRATI;
    }
}
