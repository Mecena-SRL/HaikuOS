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

/// Un'app sulla mappa.
struct Casa {
    sigla: String,
    nome: String,
    nota: String,
    /// La barra: quanto pesa accanto alla più pesante.
    peso: u64,
    luce: Luce,
    sotto: String,
    dice: String,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Luce {
    /// Niente è scelto: tutto si legge.
    Pari,
    Accesa,
    Scelta,
    Spenta,
}

impl Monitor {
    /// Quanto la scelta usa un pezzo, per la luce e per lo spessore dei fili: `None` = niente è scelto, 0 = non lo usa.
    fn forza(&self, z: &Pezzo) -> Option<u64> {
        Some(match &self.sel {
            Sel::Tutto => return None,
            // Il disco prende a un'app un millesimo di quel che prende il processore: conta l'ordine di grandezza.
            Sel::App(s) => match self.usa(self.foto.una(Tipo::App, s)?, z).0 {
                0 => 0,
                n => ((64 - n.leading_zeros() as u64).saturating_sub(6) * 72).clamp(60, 1000),
            },
            // Ogni richiesta passa dal kernel.
            Sel::Strato(Strato::Kernel) | Sel::Pezzo(Strato::Kernel, _) => 300,
            Sel::Strato(s) => (*s == z.strato) as u64 * 600,
            Sel::Pezzo(s, k) => strati::pezzo(*s, k).is_some_and(|x| x.col == z.col) as u64 * 600,
        })
    }

    /// Le app nell'ordine del peso, con la luce che dà loro la scelta. La scelta resta fra le prime `posti`.
    fn case(&self, posti: usize) -> Vec<Casa> {
        let p = self.passo();
        let mut v: Vec<&Voce> = self.foto.di(Tipo::App).collect();
        v.sort_by_key(|a| core::cmp::Reverse((p.di_tutto(a), a.o0(APP_KB))));
        if let Some(i) = v.iter().position(|a| self.sel == Sel::App(a.sigla.clone())).filter(|&i| i + 1 >= posti && v.len() > posti) {
            let a = v.remove(i);
            v.insert(posti - 2, a);
        }
        let cima = v.iter().filter_map(|a| p.di_tutto(a)).max().unwrap_or(0).max(50);
        let scelto = if let Sel::Pezzo(s, k) = &self.sel { strati::pezzo(*s, k).filter(|_| *s != Strato::Kernel) } else { None };
        let tutto = scelto.map(|z| v.iter().map(|a| self.usa(a, z).0).max().unwrap_or(0).max(2));
        v.iter().map(|a| {
            let (cpu, mem) = (p.parte(a), manca(a.n(APP_KB), kb));
            let mut sotto = match a.n(APP_KB) {
                _ if a.o0(APP_STATO) & AL_FERMA != 0 => "non è partita".into(),
                Some(_) => format!("{cpu} · {mem}"),
                None => cpu.clone(),
            };
            let mut peso = p.di_tutto(a).unwrap_or(0) * 1000 / cima;
            let luce = match &self.sel {
                Sel::App(s) if *s == a.sigla => Luce::Scelta,
                Sel::Tutto => Luce::Pari,
                Sel::Strato(Strato::App | Strato::Kernel) | Sel::Pezzo(Strato::Kernel, _) => Luce::Accesa,
                Sel::App(_) | Sel::Strato(_) => Luce::Spenta,
                // Chi usa il pezzo scelto, e quanto.
                Sel::Pezzo(..) => {
                    let (u, dice) = scelto.map_or((0, String::new()), |z| self.usa(a, z));
                    if u > 0 {
                        sotto = dice;
                    }
                    peso = u.saturating_sub(1) * 1000 / tutto.unwrap_or(2);
                    if u > 0 { Luce::Accesa } else { Luce::Spenta }
                }
            };
            let dice = a.n(APP_KB).map_or(String::new(), |_| format!(", {mem} di memoria"));
            let dice = format!("{}: {cpu} del processore{dice}", a.nome);
            Casa { sigla: a.sigla.clone(), nome: a.nome.clone(), nota: a.nota.clone(), peso, luce, sotto, dice }
        }).collect()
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

    fn luce(&self, z: &Pezzo) -> Luce {
        self.forza(z).map_or(Luce::Pari, |f| if f > 0 { Luce::Accesa } else { Luce::Spenta })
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
        let posti_app = (colonne * righe) as usize;
        let app = self.case(posti_app);
        let mostra = if app.len() > posti_app { posti_app - 1 } else { app.len() };
        let righe_app = (app.len().min(posti_app) as i32 + colonne - 1) / colonne;
        // Un nome lungo va a capo, e allora tutta la riga è alta come l'hardware.
        let lungo = strati::di(Strato::Servizi).any(|z| z.col != C_NO && self.m.largo(z.nome, self.m.fs) > cw - 16);
        let casa_srv = if lungo { CASA_HW } else { CASA };
        let alti: [i32; 5] = [
            TESTA + righe_app.max(1) * (CASA + GUSCIO + spazio) + 4,
            TESTA + righe * (casa_srv + spazio) + 4,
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
        // I fili passano dietro ai fogli: si vedono nel vuoto fra l'uno e l'altro.
        if colonne == 6 {
            let fili = [Strato::Servizi, Strato::Micro, Strato::Hardware].map(|s| {
                let mut v = [None; 6];
                strati::di(s).filter(|z| z.col != C_NO).for_each(|z| v[z.col as usize] = self.forza(z));
                v
            });
            let solo_strato = matches!(self.sel, Sel::Strato(s) if s != Strato::Kernel);
            for i in 0..4 {
                let (a, b) = (ys[i] + alti[i], ys[i + 1]);
                let mezzo = (a + b) / 2;
                let mut capi: Vec<i32> = Vec::new();
                for c in 0..6 {
                    let m = cx(c) + cw / 2;
                    let c = c as usize;
                    // Un filo scende finché sotto c'è qualcuno che lavora.
                    let forza = fili[i.saturating_sub(1)..].iter().filter_map(|f| f[c]).max();
                    let acceso = !solo_strato && forza.map_or(i > 0 && self.carico(c) > 4, |f| f > 0);
                    let spesso = if solo_strato { 2 } else { 2 + (forza.unwrap_or(self.carico(c)).min(1000) * 6 / 1000) as i32 };
                    if i > 0 || !acceso {
                        let w = if i > 0 { spesso } else { 2 };
                        rect(o, [m - w / 2, a, w, b - a], 0, if acceso { ACCENT } else { SEP });
                    } else {
                        // Dalle app ai servizi: giù fino a metà, di lato, e giù nella colonna.
                        rect(o, [m - spesso / 2, mezzo, spesso, b - mezzo], 0, ACCENT);
                        capi.push(m);
                    }
                }
                if !capi.is_empty() {
                    for (k, _) in app.iter().take(mostra).enumerate().filter(|(_, a)| matches!(a.luce, Luce::Scelta | Luce::Accesa)) {
                        let m = cx(k as i32) + cw / 2;
                        rect(o, [m - 1, a, 3, mezzo - a + 1], 0, ACCENT);
                        capi.push(m);
                    }
                    let (da, al) = (capi.iter().min().copied().unwrap_or(0), capi.iter().max().copied().unwrap_or(0));
                    rect(o, [da - 1, mezzo - 1, al - da + 3, 3], 0, ACCENT);
                }
            }
        }
        let quanto = STRATI.map(|s| self.passo().per(self.strato(s)));
        for (i, s) in STRATI.into_iter().enumerate() {
            let f = [x, ys[i], w, alti[i]];
            foglio(o, f);
            let acceso = self.sel == Sel::Strato(s);
            occhiello(o, [x + 12, ys[i] + 9, 110, 16], s.nome());
            let largo = if colonne == 6 { 160 } else { 0 };
            label(o, x + 118, ys[i] + 8, w - 130 - largo, self.nota(), if acceso { TEXT } else { TEXT3 }, 8, s.breve());
            if largo > 0 {
                // I primi quattro insieme fanno l'ultimo.
                label(o, x + w - 172, ys[i] + 8, 160, self.nota(), TEXT2, 4 | 2, &match s {
                    // Ogni app dice il suo totale, in tutti gli strati; qui c'è solo quel che fa da sé.
                    Strato::App => format!("{} nel loro codice", quanto[i]),
                    Strato::Hardware => format!("in tutto {} del processore", quanto[i]),
                    _ => format!("{} del processore", quanto[i]),
                });
            }
            self.hits.push(([x, ys[i], w, TESTA], Hit::Sel(Sel::Strato(s))));
            let y = ys[i] + TESTA;
            match s {
                Strato::App => {
                    for (k, a) in app.iter().take(mostra).enumerate() {
                        let q = [cx(k as i32), y + k as i32 / colonne * (CASA + GUSCIO + spazio), cw, CASA];
                        self.casa(o, q, a.luce, &a.nome, &a.sotto, a.peso, &a.dice, Sel::App(a.sigla.clone()));
                        // Il guscio, attaccato sotto: chi ne ha uno, e di che tipo.
                        let g = [q[0] + 6, q[1] + CASA, cw - 12, GUSCIO - 4];
                        if a.nota == DENTRO {
                            label(o, g[0], g[1] + 1, g[2], 10, TEXT3, 0, DENTRO);
                        } else {
                            rect(o, g, 5, if matches!(a.luce, Luce::Scelta | Luce::Accesa) { PICK } else { SOFT });
                            label(o, g[0] + 4, g[1] + 1, g[2] - 8, 10, if a.luce == Luce::Spenta { TEXT3 } else { TEXT2 }, 0, &a.nota);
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
                        let luce = if scelto { Luce::Scelta } else { self.luce(z) };
                        self.casa(o, q, luce, z.nome, z.breve, 0, "", Sel::Pezzo(s, z.sigla));
                    }
                }
                _ => {
                    for z in strati::di(s).filter(|z| z.col != C_NO) {
                        let c = z.col as i32;
                        let alta = match s {
                            Strato::Hardware => CASA_HW,
                            Strato::Servizi => casa_srv,
                            _ => CASA,
                        };
                        let q = [cx(c), y + c / colonne * (alta + spazio), cw, alta];
                        let luce = if self.sel == Sel::Pezzo(s, z.sigla) { Luce::Scelta } else { self.luce(z) };
                        let (nome, mut sotto, dice) = self.scritta(z);
                        // Con un'app scelta ogni pezzo dice quanto lo usa lei.
                        if let (Luce::Accesa, Sel::App(s)) = (luce, &self.sel) {
                            sotto = self.foto.una(Tipo::App, s).map_or(sotto, |a| self.usa(a, z).1);
                        }
                        // Solo l'hardware ha una misura piena: quanto è occupato.
                        let peso = if s == Strato::Hardware && self.riga_di(z).is_some() { self.carico(c as usize) } else { 0 };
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
            "disco" => v.map_or("non c'è".into(), Voce::posto),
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
