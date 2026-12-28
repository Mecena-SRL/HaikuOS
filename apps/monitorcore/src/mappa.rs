//! La mappa a strati: cinque fogli uno sopra l'altro, dall'app in alto all'hardware in basso. Ogni risorsa è una
//! colonna che li attraversa: scelta una cosa, la luce passa dai pezzi che usa davvero, più larga dove lavora di più.
use super::draw::*;
use super::strati::{Pezzo, C_NO, STRATI};
use super::*;
use alloc::format;
use haiku_testo::draw::*;

const TESTA: i32 = 27;
const CASA: i32 = 44;
/// L'hardware ha i nomi veri, che vanno a capo.
const CASA_HW: i32 = 62;
/// La nota di un'app che non è ancora uscita dal kernel: non ha un guscio.
const DENTRO: &str = "dentro il sistema";
/// Il guscio sotto ogni app: il microkernel che la separa dalle altre.
const GUSCIO: i32 = 18;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Luce {
    /// Niente è scelto: tutto si legge.
    Pari,
    Accesa,
    Scelta,
    Spenta,
}

impl Monitor {
    /// Le colonne accese dalla scelta: quanto (1-1000) ognuna è usata, `None` se niente è scelto.
    fn accese(&self) -> Option<[u64; 6]> {
        let mut o = [0; 6];
        let tutto = |c: u8| self.foto.di(Tipo::App).map(|a| self.usa(a, c)).max().unwrap_or(0).max(1);
        match &self.sel {
            Sel::Tutto => return None,
            Sel::App(s) => {
                let a = self.foto.una(Tipo::App, s)?;
                for (c, o) in o.iter_mut().enumerate() {
                    let u = self.usa(a, c as u8);
                    *o = if u == 0 { 0 } else { (u * 1000 / tutto(c as u8)).clamp(60, 1000) };
                }
            }
            Sel::Strato(_) | Sel::Pezzo(Strato::Kernel, _) => o = [300; 6],
            Sel::Pezzo(s, k) => {
                let c = strati::pezzo(*s, k)?.col;
                *o.get_mut(c as usize)? = 600;
            }
        }
        Some(o)
    }

    /// Una casa: nome, che cosa fa o quanto pesa, e la barra di quanto lavora.
    #[allow(clippy::too_many_arguments)]
    fn casa(&mut self, o: &mut Vec<u8>, r: [i32; 4], luce: Luce, nome: &str, sotto: &str, peso: u64, dice: &str, h: Sel) {
        let [x, y, w, alta] = r;
        let nota = self.nota();
        let fondo = match luce {
            Luce::Scelta => ACCENT,
            Luce::Accesa => PICK,
            _ => SIDEBAR,
        };
        rect(o, r, 8, fondo);
        if luce != Luce::Scelta {
            // Il passaggio del puntatore lo mette il sistema.
            scelta(o, r, false);
        }
        let (c1, c2) = match luce {
            Luce::Scelta => (SU_LUCE, SU_LUCE),
            Luce::Spenta => (TEXT3, TEXT3),
            _ => (TEXT, TEXT2),
        };
        if alta == CASA_HW {
            paragrafo(o, [x + 10, y + 5, w - 14, 36], 12, c1, nome);
        } else {
            label(o, x + 10, y + 5, w - 16, 0, c1, 8 | (luce == Luce::Scelta) as u8, nome);
        }
        label(o, x + 10, y + alta - 22, w - 16, nota, c2, 8, sotto);
        if peso > 0 {
            let bw = (w - 20) * peso.min(1000) as i32 / 1000;
            rect(o, [x + 10, y + alta - 6, bw.max(4), 3], 1, if luce == Luce::Scelta { SU_LUCE } else { ACCENT });
        }
        if !dice.is_empty() {
            cartellino(o, r, dice);
        }
        self.hits.push((r, Hit::Sel(h)));
    }

    /// Quanto lavora adesso la risorsa di una colonna, in millesimi (0 = ferma o non misurata).
    fn carico(&self, c: usize) -> u64 {
        let p = self.passo();
        match c {
            0 => p.cpu(),
            1 => p.memoria(),
            2 => p.gpu(),
            3 => p.flusso(Tipo::Disco).map(|v| v * 1000 / self.cima(3, STORIA).max(1)),
            4 => p.flusso(Tipo::Rete).map(|v| v * 1000 / self.cima(4, STORIA).max(1)),
            _ => self.foto.una(Tipo::Mk, "audio").and_then(|v| p.di_un_core(v, US)),
        }
        .unwrap_or(0)
    }

    pub(crate) fn mappa(&mut self, o: &mut Vec<u8>, r: [i32; 4]) -> i32 {
        let [x, y0, w, h] = r;
        let colonne = if w < 520 { 3 } else { 6 };
        let righe = 6 / colonne;
        let spazio = 8;
        let cw = (w - 24 - spazio * (colonne - 1)) / colonne;
        let cx = |i: i32| x + 12 + i % colonne * (cw + spazio);
        let app: Vec<(String, String, String, u64, bool)> = {
            let p = self.passo();
            let mut v: Vec<&Voce> = self.foto.di(Tipo::App).collect();
            v.sort_by_key(|a| core::cmp::Reverse((p.di_tutto(a), a.o0(APP_KB))));
            // La scelta resta in vista anche se pesa poco.
            if let Some(i) = v.iter().position(|a| self.sel == Sel::App(a.sigla.clone())).filter(|&i| i >= (colonne * righe) as usize - 1) {
                let a = v.remove(i);
                v.insert((colonne * righe) as usize - 2, a);
            }
            // La barra dice quanto pesa accanto alla più pesante.
            let cima = v.iter().filter_map(|a| p.di_tutto(a)).max().unwrap_or(0).max(50);
            v.iter().map(|a| (a.sigla.clone(), a.nome.clone(), a.nota.clone(), p.di_tutto(a).unwrap_or(0) * 1000 / cima, a.nota == DENTRO)).collect()
        };
        let posti_app = (colonne * righe) as usize;
        let mostra = if app.len() > posti_app { posti_app - 1 } else { app.len() };
        let righe_app = (app.len().min(posti_app) as i32 + colonne - 1) / colonne;
        let alti: [i32; 5] = [
            TESTA + righe_app.max(1) * (CASA + GUSCIO + spazio) + 4,
            TESTA + righe * (CASA + spazio) + 4,
            TESTA + if colonne == 6 { 1 } else { 2 } * (CASA + spazio) + 4,
            TESTA + righe * (CASA + spazio) + 4,
            TESTA + righe * (CASA_HW + spazio) + 4,
        ];
        let tot: i32 = alti.iter().sum();
        let salto = ((h - tot) / 4).clamp(12, 40);
        let mut ys = [y0; 5];
        for i in 1..5 {
            ys[i] = ys[i - 1] + alti[i - 1] + salto;
        }
        let accese = self.accese();
        // I fili passano dietro ai fogli: si vedono nel vuoto fra l'uno e l'altro.
        if colonne == 6 {
            for i in 0..4 {
                let (a, b) = (ys[i] + alti[i], ys[i + 1]);
                for c in 0..6 {
                    let m = cx(c) + cw / 2;
                    let forza = accese.map_or(self.carico(c as usize), |v| v[c as usize]);
                    let spesso = 2 + (forza * 6 / 1000) as i32;
                    let acceso = if accese.is_some() { forza > 0 } else { forza > 4 };
                    if i == 0 {
                        // Dall'app al servizio: giù fino a metà, di lato, e giù nella colonna.
                        let mezzo = (a + b) / 2;
                        let Some(k) = app.iter().take(mostra).position(|a| self.sel == Sel::App(a.0.clone())).filter(|_| acceso) else {
                            if accese.is_none() {
                                rect(o, [m - 1, a, 2, b - a], 0, SEP);
                            }
                            continue;
                        };
                        let da = cx(k as i32) + cw / 2;
                        rect(o, [da - 1, a, 3, mezzo - a + 1], 0, ACCENT);
                        rect(o, [da.min(m) - 1, mezzo - 1, (da - m).abs() + 3, 3], 0, ACCENT);
                        rect(o, [m - spesso / 2, mezzo, spesso, b - mezzo], 0, ACCENT);
                    } else {
                        rect(o, [m - spesso / 2, a, spesso, b - a], 0, if acceso { ACCENT } else { SEP });
                    }
                }
            }
        }
        for (i, s) in STRATI.into_iter().enumerate() {
            let f = [x, ys[i], w, alti[i]];
            foglio(o, f);
            let acceso = self.sel == Sel::Strato(s);
            occhiello(o, [x + 12, ys[i] + 9, 110, 16], s.nome());
            label(o, x + 118, ys[i] + 8, w - 130, self.nota(), if acceso { TEXT } else { TEXT3 }, 8, s.breve());
            self.hits.push(([x, ys[i], w, TESTA], Hit::Sel(Sel::Strato(s))));
            let y = ys[i] + TESTA;
            match s {
                Strato::App => {
                    for (k, (sigla, nome, nota, m, suo)) in app.iter().take(mostra).enumerate() {
                        let q = [cx(k as i32), y + k as i32 / colonne * (CASA + GUSCIO + spazio), cw, CASA];
                        let a = self.foto.una(Tipo::App, sigla).cloned();
                        let luce = match (&self.sel, accese) {
                            (Sel::App(s), _) if s == sigla => Luce::Scelta,
                            (Sel::Tutto | Sel::Strato(Strato::App), _) => Luce::Pari,
                            (Sel::Pezzo(Strato::Kernel, _) | Sel::Strato(_), _) => Luce::Accesa,
                            // Chi usa la risorsa scelta.
                            (Sel::Pezzo(..), Some(v)) if a.as_ref().is_some_and(|a| (0..6).any(|c| v[c as usize] > 0 && self.usa(a, c) > 0)) => Luce::Accesa,
                            _ => Luce::Spenta,
                        };
                        let (cpu, mem) = a.as_ref().map_or(Default::default(), |a| (self.passo().parte(a), manca(a.n(APP_KB), kb)));
                        self.casa(o, q, luce, nome, &format!("{cpu} · {mem}"), *m, &format!("{nome}: {cpu} del processore, {mem} di memoria"), Sel::App(sigla.clone()));
                        // Il guscio, attaccato sotto: chi ne ha uno, e di che tipo.
                        let g = [q[0] + 6, q[1] + CASA, cw - 12, GUSCIO - 4];
                        if *suo {
                            label(o, g[0], g[1] + 1, g[2], 10, TEXT3, 0, DENTRO);
                        } else {
                            rect(o, g, 5, if luce == Luce::Scelta || luce == Luce::Accesa { PICK } else { SOFT });
                            label(o, g[0] + 4, g[1] + 1, g[2] - 8, 10, if luce == Luce::Spenta { TEXT3 } else { TEXT2 }, 0, nota);
                            cartellino(o, g, "Il suo microkernel: la separa dalle altre app e parla per lei col kernel");
                        }
                    }
                    if app.len() > mostra {
                        let q = [cx(mostra as i32), y + mostra as i32 / colonne * (CASA + GUSCIO + spazio), cw, CASA];
                        rect(o, q, 8, SIDEBAR);
                        scelta(o, q, false);
                        label(o, q[0], q[1] + 15, cw, 0, TEXT2, 0, &format!("+ altre {}", app.len() - mostra));
                        self.hits.push((q, Hit::Vista(Vista::App)));
                    }
                    if app.is_empty() {
                        label(o, x + 12, y + 14, w - 24, 0, TEXT3, 0, "Nessuna app aperta");
                    }
                }
                Strato::Kernel => {
                    let n = if colonne == 6 { 4 } else { 2 };
                    let kw = (w - 24 - spazio * (n - 1)) / n;
                    for (k, z) in strati::di(s).enumerate() {
                        let k = k as i32;
                        let q = [x + 12 + k % n * (kw + spazio), y + k / n * (CASA + spazio), kw, CASA];
                        let scelto = self.sel == Sel::Pezzo(s, z.sigla);
                        // Ogni richiesta passa di qui: con una scelta il kernel è sempre acceso.
                        let luce = if scelto { Luce::Scelta } else if accese.is_some() { Luce::Accesa } else { Luce::Pari };
                        self.casa(o, q, luce, z.nome, z.breve, 0, "", Sel::Pezzo(s, z.sigla));
                    }
                }
                _ => {
                    for z in strati::di(s).filter(|z| z.col != C_NO) {
                        let c = z.col as i32;
                        let alta = if s == Strato::Hardware { CASA_HW } else { CASA };
                        let q = [cx(c), y + c / colonne * (alta + spazio), cw, alta];
                        let luce = if self.sel == Sel::Pezzo(s, z.sigla) {
                            Luce::Scelta
                        } else {
                            accese.map_or(Luce::Pari, |v| if v[c as usize] > 0 { Luce::Accesa } else { Luce::Spenta })
                        };
                        let (nome, sotto, dice) = self.scritta(z);
                        // Solo l'hardware ha una misura piena: quanto è occupato.
                        let peso = if s == Strato::Hardware { self.carico(c as usize) } else { 0 };
                        self.casa(o, q, luce, &nome, &sotto, peso, &dice, Sel::Pezzo(s, z.sigla));
                    }
                }
            }
        }
        ys[4] + alti[4]
    }

    /// Che cosa si legge su una casa: nome, riga sotto, cartellino.
    fn scritta(&self, z: &Pezzo) -> (String, String, String) {
        let v = self.riga_di(z);
        if z.strato != Strato::Hardware {
            return (z.nome.into(), self.lavoro(z), format!("{}: {}", z.nome, z.breve));
        }
        let p = self.passo();
        let nome = v.map(|v| v.nome.clone()).filter(|n| !n.is_empty());
        let corto = match z.sigla {
            "cpu" => format!("{} core · {}", p.quanti_core(), manca(p.cpu(), per)),
            "ram" => format!("{} libera", manca(self.foto.ram(RAM_LIBERA), kb)),
            "gpu" => v.map_or("non c'è".into(), |_| manca(p.gpu(), per)),
            "disco" => v.map_or("non c'è".into(), |v| format!("{} liberi", manca(v.n(DISCO_LIBERO), kb))),
            "rete" => v.map_or("non c'è".into(), |v| if v.n(RETE_SU) == Some(1) { format!("{}/s", manca(p.flusso(Tipo::Rete), kb)) } else { "scollegata".into() }),
            _ => if v.is_some() { "pronta".into() } else { "non c'è".into() },
        };
        let ram = self.foto.ram(RAM_TOT);
        let titolo = match z.sigla {
            "ram" => manca(ram, |t| format!("{} di RAM", kb(t))),
            _ => nome.clone().unwrap_or(z.nome.into()),
        };
        let nota = v.map(|v| v.nota.clone()).filter(|n| !n.is_empty());
        let dice = [Some(z.nome.into()), nome, nota].into_iter().flatten().collect::<Vec<String>>().join(" · ");
        (titolo, corto, dice)
    }
}
