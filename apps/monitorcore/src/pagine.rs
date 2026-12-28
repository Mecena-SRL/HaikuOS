//! Gli elenchi, le pagine delle risorse e la modalità avanzata: storia, tempi, richieste.
use super::draw::*;
use super::*;
use alloc::format;
use haiku_testo::draw::*;

/// Una colonna di tabella: titolo, larghezza in parti, a destra.
type Colonna = (&'static str, i32);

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
    fn riga_tab(&mut self, o: &mut Vec<u8>, y: i32, z: &[[i32; 2]], celle: &[String], sel: Sel, nota: &str) -> i32 {
        let h = self.m.riga();
        let w = z.last().map_or(0, |q| q[0] + q[1]) - z[0][0];
        let r = [z[0][0] + 4, y, w - 8, h];
        scelta(o, r, sel == self.sel);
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
        self.hits.push((r, Hit::Sel(sel)));
        y + h
    }

    pub(crate) fn elenco_app(&mut self, o: &mut Vec<u8>, r: [i32; 4]) -> i32 {
        let [x, _, w, _] = r;
        let y = self.titolo(o, r, "App e programmi", "Quello che è aperto adesso, chi pesa di più in cima. Canc chiude la scelta.");
        let c: &[Colonna] = if w < 420 { &[("Nome", 0), ("Processore", 84), ("Memoria", 84)] } else { &[("Nome", 0), ("Processore", 92), ("Memoria", 84), ("Disegno", 84), ("Richieste/s", 92)] };
        let z = self.colonne(x, w, c);
        let righe: Vec<(Vec<String>, String, String)> = {
            let p = self.passo();
            self.app().iter().map(|a| {
                (alloc::vec![a.nome.clone(), p.parte(a), manca(a.n(APP_KB), kb), manca(p.di(a, APP_DISEGNO), |u| format!("{}/s", durata(u * 1_000_000 / p.us()))), mila(self.richieste(a))], a.sigla.clone(), a.nota.clone())
            }).collect()
        };
        let h = 28 + righe.len().max(1) as i32 * self.m.riga() + 8;
        foglio(o, [x, y, w, h]);
        let mut ry = self.testa(o, y, &z, c, Some(self.ordine.0));
        for (celle, s, nota) in righe {
            ry = self.riga_tab(o, ry, &z, &celle, Sel::App(s), &nota);
        }
        y + h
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
            3 => (manca(p.flusso(Tipo::Disco), |v| format!("{}/s", kb(v))), prima(Tipo::Disco).map_or(String::new(), |d| format!("{} · {} liberi", d.nome, manca(d.n(DISCO_LIBERO), kb)))),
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
            _ => y -= ARIA,
        }
        if k < 3 {
            y += ARIA;
            y = self.classifica(o, [x, y, w, 0], k as u8);
        }
        y
    }

    /// Chi usa di più la risorsa della colonna `c`.
    fn classifica(&mut self, o: &mut Vec<u8>, [x, y, w, _]: [i32; 4], c: u8) -> i32 {
        let mut v: Vec<(u64, String, String, String)> = self.foto.di(Tipo::App).map(|a| (self.usa(a, c), a.sigla.clone(), a.nome.clone(), self.quanto(a, c))).filter(|a| a.0 > 0).collect();
        v.sort_by_key(|a| core::cmp::Reverse(a.0));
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
            let s = Sel::App(s);
            scelta(o, r, s == self.sel);
            let ty = r[1] + (28 - self.m.fs * 5 / 4) / 2;
            label(o, x + 14, ty, w * 30 / 100, 0, TEXT, 4 | 8, &nome);
            barra(o, [x + 14 + w * 32 / 100, r[1] + 11, w * 40 / 100, 6], u * 1000 / cima, ACCENT);
            label(o, x + w * 74 / 100, ty, w * 26 / 100 - 14, 0, TEXT, 4 | 2, &q);
            self.hits.push((r, Hit::Sel(s)));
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

    pub(crate) fn pagina_tempi(&mut self, o: &mut Vec<u8>, r: [i32; 4]) -> i32 {
        let [x, _, w, _] = r;
        let mut y = self.titolo(o, r, "Tempi", "Quanto processore ha preso ognuno da quando è acceso, e quanto adesso");
        let c: &[Colonna] = &[("Chi", 0), ("In tutto", 88), ("Al secondo", 92), ("Volte/s", 80), ("Per volta", 84)];
        let z = self.colonne(x, w, c);
        for (t, tipo) in [("App e programmi", Tipo::App), ("Servizi", Tipo::Srv), ("Microkernel", Tipo::Mk)] {
            let righe: Vec<(u64, Vec<String>, Sel)> = {
                let p = self.passo();
                let mut v: Vec<_> = self.foto.di(tipo).map(|a| {
                    let (us, volte) = (p.di(a, US), if tipo == Tipo::App { None } else { p.di(a, VOLTE) });
                    let strato = if tipo == Tipo::Srv { Strato::Servizi } else { Strato::Micro };
                    let z = strati::pezzo(strato, &a.sigla);
                    let sel = if tipo == Tipo::App { Sel::App(a.sigla.clone()) } else { z.map_or(Sel::Strato(strato), |z| Sel::Pezzo(strato, z.sigla)) };
                    let nome = z.filter(|_| tipo != Tipo::App).map_or(a.nome.clone(), |z| z.nome.into());
                    let volta = us.zip(volte).filter(|v| v.1 > 0).map(|v| v.0 / v.1);
                    (us.unwrap_or(0), alloc::vec![nome, manca(a.n(US), durata), manca(us, |u| durata(u * 1_000_000 / p.us())), manca(volte, |n| mila(n * 1_000_000 / p.us())), manca(volta, durata)], sel)
                }).collect();
                v.sort_by_key(|a| core::cmp::Reverse(a.0));
                v
            };
            if righe.is_empty() {
                continue;
            }
            let h = 36 + 28 + righe.len() as i32 * self.m.riga() + 8;
            foglio(o, [x, y, w, h]);
            occhiello(o, [x + 14, y + 13, w - 28, 16], t);
            let mut ry = self.testa(o, y + 34, &z, c, None);
            for (_, celle, s) in righe {
                ry = self.riga_tab(o, ry, &z, &celle, s, "");
            }
            y += h + ARIA;
        }
        y - ARIA
    }

    pub(crate) fn pagina_richieste(&mut self, o: &mut Vec<u8>, r: [i32; 4]) -> i32 {
        let [x, _, w, _] = r;
        let y = self.titolo(o, r, "Richieste", "Quante volte al secondo ogni app chiede qualcosa al kernel");
        let lw = ((w - 130) / RICHIESTE.len() as i32).max(56);
        let c: Vec<Colonna> = [("App", 0)].into_iter().chain(["Disegno", "File", "Rete", "Suono", "Tempo", "Tasti", "Messaggi"].into_iter().map(|t| (t, lw))).collect();
        let z = self.colonne(x, w, &c);
        let righe: Vec<(Vec<String>, String)> = {
            let p = self.passo();
            self.app().iter().map(|a| {
                let v = [a.nome.clone()].into_iter().chain((0..RICHIESTE.len()).map(|i| manca(p.al_secondo(a, APP_R + i), mila))).collect();
                (v, a.sigla.clone())
            }).collect()
        };
        let h = 28 + righe.len().max(1) as i32 * self.m.riga() + 8;
        foglio(o, [x, y, w, h]);
        let mut ry = self.testa(o, y, &z, &c, None);
        for (celle, s) in righe {
            ry = self.riga_tab(o, ry, &z, &celle, Sel::App(s), "");
        }
        y + h
    }
}
