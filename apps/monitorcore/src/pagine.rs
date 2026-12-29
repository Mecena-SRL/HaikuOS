//! Gli elenchi, le pagine delle risorse e la modalità avanzata: storia, tempi, richieste.
use super::draw::*;
use super::*;
use alloc::{format, vec};
use haiku_testo::draw::*;

/// Le colonne dei Tempi: i luoghi (`foto::luogo`) messi insieme per strato.
const GRUPPI: [(&str, core::ops::Range<usize>); 6] = [
    ("Suo", luogo::SUO..luogo::GRAFICA),
    ("Grafica", luogo::GRAFICA..luogo::GUSCIO),
    ("Guscio", luogo::GUSCIO..luogo::SCRIVANIA),
    ("Servizi", luogo::SCRIVANIA..luogo::KERNEL),
    ("Kernel", luogo::KERNEL..luogo::MK_CPU),
    ("Microkernel", luogo::MK_CPU..LUOGHI),
];

/// Una colonna di tabella: titolo e larghezza.
type Colonna = (&'static str, i32);
/// Una riga: le celle, che cosa sceglie, la nota accanto al nome.
type Riga = (Vec<String>, Option<Sel>, String);

impl Monitor {
    /// Dove cadono le colonne in `w`: la prima prende quel che resta.
    fn colonne(&self, x: i32, w: i32, c: &[Colonna]) -> Vec<[i32; 2]> {
        let altre: i32 = c[1..].iter().map(|c| c.1).sum();
        let mut at = x;
        c.iter().enumerate().map(|(i, c)| {
            let l = if i == 0 { w - altre } else { c.1 };
            at += l;
            [at - l, l]
        }).collect()
    }

    /// Titoli di una tabella; quello che ordina è in grassetto. Torna dove comincia la prima riga.
    fn testa(&mut self, o: &mut Vec<u8>, y: i32, z: &[[i32; 2]], c: &[Colonna], ordina: Option<u8>) -> i32 {
        for (i, (c, q)) in c.iter().zip(z).enumerate() {
            let suo = ordina == Some(i as u8);
            let r = [q[0], y, q[1], 24];
            label(o, q[0] + if i == 0 { 14 } else { 0 }, y + 5, q[1] - if i == 0 { 14 } else { 12 }, self.nota(), if suo { TEXT } else { TEXT3 }, suo as u8 | if i == 0 { 8 } else { 2 }, c.0);
            if ordina.is_some() {
                self.hits.push((r, Hit::Ordina(i as u8)));
            }
        }
        let w = z.last().map_or(0, |q| q[0] + q[1]) - z[0][0];
        rect(o, [z[0][0] + 12, y + 25, w - 24, 1], 0, SEP);
        y + 28
    }

    /// Una riga di tabella: il nome a sinistra, i numeri a destra.
    fn riga_tab(&mut self, o: &mut Vec<u8>, y: i32, z: &[[i32; 2]], celle: &[String], sel: Option<Sel>, nota: &str) -> i32 {
        let h = self.m.riga();
        let w = z.last().map_or(0, |q| q[0] + q[1]) - z[0][0];
        let r = [z[0][0] + 4, y, w - 8, h];
        if let Some(sel) = sel {
            scelta(o, r, sel == self.sel);
            self.hits.push((r, Hit::Sel(sel)));
        }
        let ty = y + (h - self.m.fs * 5 / 4) / 2;
        for (i, (t, q)) in celle.iter().zip(z).enumerate() {
            if i == 0 {
                let mw = if nota.is_empty() { q[1] - 20 } else { (q[1] - 20) * 60 / 100 };
                label(o, q[0] + 14, ty, mw, 0, TEXT, 4 | 8, t);
                if !nota.is_empty() {
                    label(o, q[0] + 14 + mw + 6, ty + 1, q[1] - mw - 26, self.nota(), TEXT3, 8, nota);
                }
            } else {
                label(o, q[0], ty, q[1] - 12, 0, if t == "–" || t == "0" { TEXT3 } else { TEXT }, 4 | 2, t);
            }
        }
        y + h
    }

    /// Una tabella intera sul suo foglio.
    fn tabella(&mut self, o: &mut Vec<u8>, [x, y, w]: [i32; 3], titolo: &str, c: &[Colonna], ordina: Option<u8>, righe: Vec<Riga>) -> i32 {
        let su = if titolo.is_empty() { 0 } else { 34 };
        let h = su + 28 + righe.len().max(1) as i32 * self.m.riga() + 8;
        foglio(o, [x, y, w, h]);
        if su > 0 {
            occhiello(o, [x + 14, y + 13, w - 28, 16], titolo);
        }
        let z = self.colonne(x, w, c);
        let mut ry = self.testa(o, y + su, &z, c, ordina);
        for (celle, sel, nota) in righe {
            ry = self.riga_tab(o, ry, &z, &celle, sel, &nota);
        }
        y + h
    }

    pub(crate) fn elenco_app(&mut self, o: &mut Vec<u8>, r: [i32; 4]) -> i32 {
        let [x, _, w, _] = r;
        let y = self.titolo(o, r, "App e programmi", "Quello che è aperto adesso, chi pesa di più in cima. Canc chiude la scelta.");
        let c: &[Colonna] = if w < 420 { &[("Nome", 0), ("Processore", 84), ("Memoria", 84)] } else { &[("Nome", 0), ("Processore", 92), ("Memoria", 84), ("Grafica", 78), ("Richieste/s", 92)] };
        let righe = {
            let p = self.passo();
            self.app().iter().map(|a| {
                (vec![a.nome.clone(), p.parte(a), manca(a.n(APP_KB), kb), manca(p.di_un_core(a, APP_GPU).filter(|_| a.o0(APP_GPU) > 0), per), manca(self.richieste(a), mila)], Some(Sel::App(a.sigla.clone())), a.nota.clone())
            }).collect()
        };
        self.tabella(o, [x, y, w], "", c, Some(self.ordine.0), righe)
    }

    pub(crate) fn elenco_pezzi(&mut self, o: &mut Vec<u8>, r: [i32; 4], s: Strato) -> i32 {
        let [x, _, w, _] = r;
        let y = self.titolo(o, r, s.nome(), s.breve());
        let v: Vec<_> = strati::di(s).filter(|z| z.col != strati::C_NO || self.riga_di(z).is_some()).collect();
        let rh = 46;
        let h = v.len() as i32 * rh + 12;
        foglio(o, [x, y, w, h]);
        for (i, z) in v.into_iter().enumerate() {
            let q = [x + 6, y + 6 + i as i32 * rh, w - 12, rh];
            let sel = Sel::Pezzo(s, z.sigla);
            scelta(o, q, sel == self.sel);
            segno(o, q[0] + 12, q[1] + 14, 18, z.segno, TEXT2);
            label(o, q[0] + 42, q[1] + 6, w - 180, 0, TEXT, 8, z.nome);
            label(o, q[0] + 42, q[1] + 25, w - 180, self.nota(), TEXT2, 8, z.breve);
            label(o, x + w - 130, q[1] + 14, 112, 0, TEXT, 2, &self.lavoro(z));
            self.hits.push((q, Hit::Sel(sel)));
        }
        y + h
    }

    /// Il grafico grande di una serie, con la scala a sinistra e i tempi sotto.
    fn grande(&self, o: &mut Vec<u8>, [x, y, w, h]: [i32; 4], s: usize, n: usize) {
        let cima = if s < 3 { 1000 } else { self.cima(s, n) };
        let dice = |v: u64| if s < 3 { per(v) } else { format!("{}/s", kb(v)) };
        let gw = 52;
        for k in 0..=2 {
            label(o, x, y + (h - 1) * k / 2 - 7, gw - 8, self.nota(), TEXT3, 4 | 2, &dice(cima * (2 - k) as u64 / 2));
        }
        andamento(o, [x + gw, y, w - gw, h], true, ACCENT, &valori(&self.storia[s], n, cima).chunks(n.div_ceil(200)).map(|c| c.iter().copied().filter(|&v| v != IGNOTO).max().unwrap_or(IGNOTO)).collect::<Vec<_>>());
        label(o, x + gw, y + h + 6, 0, self.nota(), TEXT3, 0, &if n >= 120 { format!("{} minuti fa", n / 60) } else { format!("{n} secondi fa") });
        label(o, x + w - 80, y + h + 6, 80, self.nota(), TEXT3, 2, "adesso");
    }

    pub(crate) fn risorsa(&mut self, o: &mut Vec<u8>, r: [i32; 4], k: usize) -> i32 {
        let [x, _, w, _] = r;
        let p = self.passo();
        let prima = |t| self.foto.di(t).next();
        let (t, sotto) = match k {
            0 => (manca(p.cpu(), per), prima(Tipo::Cpu).map_or(String::new(), |c| format!("{} · {}", c.nome, c.nota))),
            1 => (manca(p.memoria(), per), format!("{} liberi su {}", manca(self.foto.ram(RAM_LIBERA), kb), manca(self.foto.ram(RAM_TOT), kb))),
            2 => (manca(p.gpu(), per), prima(Tipo::Gpu).map_or("Nessuna scheda grafica in uso: disegna il processore".into(), |g| g.nome.clone())),
            3 => (manca(p.flusso(Tipo::Disco), |v| format!("{}/s", kb(v))), prima(Tipo::Disco).map_or(String::new(), |d| format!("{} · {}", d.nome, d.posto()))),
            _ => (manca(p.flusso(Tipo::Rete), |v| format!("{}/s", kb(v))), prima(Tipo::Rete).map_or("Nessuna scheda di rete".into(), |d| d.nome.clone())),
        };
        let mut y = self.titolo(o, r, &format!("{} {t}", SERIE[k]), &sotto);
        let gh = 170;
        foglio(o, [x, y, w, gh + 52]);
        self.grande(o, [x + 12, y + 18, w - 30, gh], k, if self.avanzata { STORIA } else { 60 });
        y += gh + 52 + ARIA;
        match k {
            0 => {
                // Un core per riga di barra: piccoli multipli, stessa scala.
                let core: Vec<(u64, u64)> = self.foto.di(Tipo::Core).map(|c| (self.passo().di_un_core(c, US).unwrap_or(0), c.o0(CORE_RUOLO))).collect();
                let n = (w / 150).clamp(1, 4);
                let righe = (core.len() as i32 + n - 1) / n;
                let h = 42 + righe * 34 + 6;
                foglio(o, [x, y, w, h]);
                occhiello(o, [x + 14, y + 13, w - 28, 16], "Core");
                label(o, x + 14, y + 13, w - 28, self.nota(), TEXT2, 4, &self.passo().risvegli());
                let cw = (w - 28) / n;
                for (i, (m, ruolo)) in core.iter().enumerate() {
                    let (cx, cy) = (x + 14 + i as i32 % n * cw, y + 38 + i as i32 / n * 34);
                    label(o, cx, cy, cw - 60, self.nota(), TEXT2, 8, &format!("{} · {}", i, ["scrivania", "app", "rete"][(*ruolo as usize).min(2)]));
                    label(o, cx, cy, cw - 16, self.nota(), TEXT, 4 | 2, &per(*m));
                    barra(o, [cx, cy + 17, cw - 16, 6], *m, ACCENT);
                }
                y += h;
            }
            1 => y = self.pressione(o, [x, y, w, 0]),
            _ => {
                // Un pezzo per riga; «finora» è dall'accensione.
                let (tipo, c): (_, &[Colonna]) = match k {
                    2 => (Tipo::Gpu, &[("Scheda", 0), ("Occupata", 84), ("Lavori/s", 84), ("Memoria", 84)]),
                    3 => (Tipo::Disco, &[("Disco", 0), ("Liberi", 78), ("Grande", 78), ("Letti finora", 96), ("Scritti finora", 96)]),
                    _ => (Tipo::Rete, &[("Scheda", 0), ("Stato", 92), ("Ricevuti finora", 116), ("Mandati finora", 116)]),
                };
                let p = self.passo();
                let righe: Vec<Riga> = self.foto.di(tipo).map(|v| {
                    let q = |i| manca(v.n(i), kb);
                    let celle = match k {
                        2 => vec![manca(p.di_un_core(v, GPU_US), per), manca(p.al_secondo(v, GPU_LAVORI), mila), q(GPU_TOT)],
                        3 => vec![q(DISCO_LIBERO), q(DISCO_TOT), q(DISCO_LETTI), q(DISCO_SCRITTI)],
                        _ => vec![if v.o0(RETE_SU) > 0 { "collegata" } else { "scollegata" }.into(), q(RETE_DA), q(RETE_A)],
                    };
                    ([v.nome.clone()].into_iter().chain(celle).collect(), None, v.nota.clone())
                }).collect();
                y = if righe.is_empty() { y - ARIA } else { self.tabella(o, [x, y, w], "", if w < 420 { &c[..3] } else { c }, None, righe) };
            }
        }
        self.classifica(o, [x, y + ARIA, w, 0], k as u8)
    }

    /// Chi usa di più l'hardware della colonna `c`.
    fn classifica(&mut self, o: &mut Vec<u8>, [x, y, w, _]: [i32; 4], c: u8) -> i32 {
        let Some(z) = strati::di(Strato::Hardware).find(|z| z.col == c) else { return y - ARIA };
        let mut v = self.chi_usa(z);
        v.truncate(8);
        if v.is_empty() {
            return y - ARIA;
        }
        let h = 42 + v.len() as i32 * 28 + 8;
        foglio(o, [x, y, w, h]);
        occhiello(o, [x + 14, y + 13, w - 28, 16], "Chi lo usa adesso");
        let cima = v[0].0.max(1);
        for (i, (u, s, nome, q)) in v.into_iter().enumerate() {
            let r = [x + 6, y + 38 + i as i32 * 28, w - 12, 28];
            let ty = r[1] + (28 - self.m.fs * 5 / 4) / 2;
            if let Some(s) = s.map(Sel::App) {
                scelta(o, r, s == self.sel);
                self.hits.push((r, Hit::Sel(s)));
            }
            label(o, x + 14, ty, w * 30 / 100, 0, TEXT, 4 | 8, &nome);
            barra(o, [x + 14 + w * 32 / 100, r[1] + 11, w * 40 / 100, 6], u * 1000 / cima, ACCENT);
            label(o, x + w * 74 / 100, ty, w * 26 / 100 - 14, 0, TEXT, 4 | 2, &q);
        }
        y + h
    }

    pub(crate) fn pagina_storia(&mut self, o: &mut Vec<u8>, r: [i32; 4]) -> i32 {
        let [x, _, w, _] = r;
        let mut y = self.titolo(o, r, "Storia", &format!("Gli ultimi {} minuti, una lettura al secondo", STORIA / 60));
        for (k, t) in SERIE.iter().enumerate() {
            foglio(o, [x, y, w, 118]);
            occhiello(o, [x + 14, y + 11, w - 28, 16], t);
            self.grande(o, [x + 12, y + 36, w - 30, 52], k, STORIA);
            y += 118 + ARIA;
        }
        y - ARIA
    }

    /// Chi per dove: quanto processore prende ognuno in un secondo e in che strato lo passa; poi ogni luogo per conto suo.
    pub(crate) fn pagina_tempi(&mut self, o: &mut Vec<u8>, r: [i32; 4]) -> i32 {
        let [x, _, w, _] = r;
        let mut y = self.titolo(o, r, "Tempi", "Quanto processore prende ognuno in un secondo, e da dove passa. Un core intero è 1 s.");
        let lw = ((w - 130) / 7).clamp(58, 84);
        let c: Vec<Colonna> = [("Chi", 0), ("In tutto", lw)].into_iter().chain(GRUPPI.map(|g| (g.0, if g.0.len() > 8 { lw + 12 } else { lw - 2 }))).collect();
        let righe = {
            let p = self.passo();
            let dice = |us: u64| if us == 0 { "–".into() } else { durata(us * 1_000_000 / p.us()) };
            let mut somma = [0; GRUPPI.len()];
            let mut chi: Vec<_> = self.app().iter().map(|a| (a.nome.clone(), a.sigla.clone(), Some(Sel::App(a.sigla.clone())))).collect();
            chi.push(("Il sistema".into(), SISTEMA.into(), None));
            let mut v: Vec<_> = chi.into_iter().filter_map(|(nome, sigla, sel)| {
                let u = p.uso(&sigla)?;
                let g = GRUPPI.map(|g| g.1.filter_map(|l| p.di(u, l)).sum::<u64>());
                somma.iter_mut().zip(g).for_each(|(s, g)| *s += g);
                Some(([nome, dice(g.iter().sum())].into_iter().chain(g.map(dice)).collect::<Vec<_>>(), sel, String::new()))
            }).collect();
            v.push((["Tutti insieme".into(), dice(somma.iter().sum())].into_iter().chain(somma.map(dice)).collect(), Some(Sel::Tutto), String::new()));
            v
        };
        y = self.tabella(o, [x, y, w], "", &c, None, righe) + ARIA;
        let c: &[Colonna] = &[("Dove", 0), ("Dall'avvio", 88), ("In un secondo", 100), ("Volte/s", 80), ("Per volta", 84)];
        for (t, tipo, strato) in [("Servizi", Tipo::Srv, Strato::Servizi), ("Kernel", Tipo::Kern, Strato::Kernel), ("Microkernel", Tipo::Mk, Strato::Micro)] {
            let righe: Vec<Riga> = {
                let p = self.passo();
                let mut v: Vec<_> = self.foto.di(tipo).filter(|a| a.o0(US) > 0).map(|a| {
                    let (us, volte) = (p.di(a, US).unwrap_or(0), p.di(a, VOLTE).unwrap_or(0));
                    let z = strati::pezzo(strato, &a.sigla);
                    let volta = volta(us, volte).unwrap_or("–".into());
                    let celle = [z.map_or("Kernel", |z| z.nome).into(), manca(a.n(US), durata), durata(us * 1_000_000 / p.us()), mila(volte * 1_000_000 / p.us()), volta];
                    (us, (celle.into(), Some(z.map_or(Sel::Strato(strato), |z| Sel::Pezzo(strato, z.sigla))), String::new()))
                }).collect();
                v.sort_by_key(|a| core::cmp::Reverse(a.0));
                v.into_iter().map(|a| a.1).collect()
            };
            if !righe.is_empty() {
                y = self.tabella(o, [x, y, w], t, c, None, righe) + ARIA;
            }
        }
        y - ARIA
    }

    pub(crate) fn pagina_richieste(&mut self, o: &mut Vec<u8>, r: [i32; 4]) -> i32 {
        let [x, _, w, _] = r;
        let y = self.titolo(o, r, "Richieste", "Quante volte al secondo ogni app chiede qualcosa al kernel");
        let lw = ((w - 130) / RICHIESTE.len() as i32).max(56);
        let c: Vec<Colonna> = [("App", 0)].into_iter().chain(["Disegno", "File", "Rete", "Suono", "Tempo", "Tasti", "Messaggi"].into_iter().map(|t| (t, lw))).collect();
        let righe = {
            let p = self.passo();
            self.app().iter().map(|a| {
                let v = [a.nome.clone()].into_iter().chain((0..RICHIESTE.len()).map(|i| manca(p.al_secondo(a, APP_R + i), mila))).collect();
                (v, Some(Sel::App(a.sigla.clone())), String::new())
            }).collect()
        };
        self.tabella(o, [x, y, w], "", &c, None, righe)
    }
}
