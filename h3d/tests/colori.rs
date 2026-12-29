//! Dai vertici ai colori: scene intere su una scheda finta, contro un disegnatore scritto a parte.
mod banco;
mod carta;
mod scene;

use banco::Banco;
use carta::{campioni, casuale, centro, fra, giri, intero, seme, Sottile, Tri};
use h3d::formati::{Formato, Numeri};
use h3d::immagini::{Bordo, Domanda, Lettore, Lettura, Lontana, Vista};
use h3d::miscela::{Chi, Conto, Miscela, Peso, Uscita};
use h3d::programmi::*;
use h3d::quadro::*;
use scene::*;
use std::collections::HashMap;

/// Posizione e quattro numeri per vertice, e un passo di cui si sposta ogni istanza. Costanti: il passo (2), una tinta, i vertici.
/// Il primo dei quattro dice anche il numero della figura.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct Prova {
    scarta: bool,
    tardi: bool,
    /// La profondità si prova prima di colorare, anche se il pixel poi si butta.
    presto: bool,
    /// Rosso e verde si scambiano: un programma diverso che fa le stesse cose.
    gira: bool,
    /// Rosso e verde dicono dove si è dentro al punto.
    punti: bool,
    /// Dei campioni coperti ne tiene solo alcuni.
    maschera: bool,
    /// I numeri si leggono in un punto che il triangolo copre di sicuro, non nel centro del pixel.
    coperto: bool,
    /// Il verde non sfuma: lo dice un vertice solo.
    piatto: bool,
    /// Nel primo numero di ogni vertice c'è anche quello della figura.
    numera: bool,
    /// Le stesse figure, ma le crea un programma di geometria.
    crea: Option<Crea>,
}
/// Come le rifà.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Crea {
    /// Restituisce quella che entra, che ha tanti vertici. Se gira più volte lo fa solo l'ultima, e intanto dà vertici che non finiscono
    /// una figura.
    Passa { entrano: u32, giri: u32, forma: Forma },
    /// Da un punto un pezzo di striscia: gli indici, e dove ricomincia, li legge da sé.
    Striscia(Forma),
}
/// Quanti indici legge per volta.
const PEZZO: u32 = 7;
impl Prova {
    /// Da che numero viene ogni colore. Dietro, il blu è la tinta.
    fn quale(&self, k: usize) -> usize {
        if self.gira && k < 2 { 1 - k } else { k }
    }
}
/// I campioni che si tengono: quelli prima di uno coperto, e altri a seconda del pixel.
fn tiene<T: std::ops::Mul<u32, Output = T> + std::ops::Shr<u32, Output = T> + std::ops::Add<Output = T> + std::ops::BitOr<Output = T>>(coperti: T, x: T, y: T) -> T {
    coperti >> 1 | (x + y * 3) * 37 >> 2
}
impl Fase for Prova {
    fn valori(&self) -> u32 {
        4
    }
    fn vertice<'a>(&self, v: &Vertice<'a>) -> ([F<'a>; 4], Vec<F<'a>>) {
        let dato = |k: u32| v.mem.at(v.costanti + 3 + v.indice * 8 + k).bits::<f32>();
        let n = (v.istanza + v.prima * 3).f() * dato(3);
        let passo = |k: u32| v.mem.at(v.costanti + k).bits::<f32>() * n;
        let mut valori = [4, 5, 6, 7].map(dato);
        if self.numera {
            valori[0] = valori[0] + (v.figura & 3).f() * 0.125;
        }
        ([dato(0) + passo(0), dato(1) + passo(1), dato(2), dato(3)], valori.to_vec())
    }
    fn geometria(&self) -> Option<Geometria> {
        self.crea.map(|c| match c {
            Crea::Passa { entrano, giri, forma } => Geometria { entrano, giri, vertici: forma as u32 + giri - 1, forma, file: 1, disegna: 0 },
            Crea::Striscia(forma) => Geometria { entrano: 1, giri: 1, vertici: PEZZO, forma, file: 1, disegna: 0 },
        })
    }
    fn crea<'a>(&self, v: &[Vertice<'a>], fuori: &[Fuori<'a>]) {
        let fuori = &fuori[0];
        let (g, dai) = (v[0].g, |v: &Vertice<'a>| {
            let (posto, valori) = self.vertice(v);
            fuori.vertice(posto, valori);
        });
        // Dei vicini non si fa niente.
        let suoi = || match v.len() {
            4 => v[1..3].iter().for_each(dai),
            6 => v.iter().step_by(2).for_each(dai),
            _ => v.iter().for_each(dai),
        };
        match self.crea.unwrap() {
            Crea::Passa { giri: 1, .. } => suoi(),
            Crea::Passa { giri, forma, .. } => g.each(giri, |giro| {
                if forma != Forma::Punti {
                    dai(&v[0]);
                    fuori.finisci();
                }
                g.when(giro.eq(giri - 1), suoi);
                fuori.finisci();
            }),
            Crea::Striscia(_) => g.each(PEZZO, |k| {
                let indice = v[0].mem.at(v[0].numero + v[0].indice * PEZZO + k);
                g.when(indice.eq(!0), || fuori.finisci());
                g.when(indice.ne(!0), || dai(&Vertice { indice, ..v[0] }));
            }),
        }
    }
    fn colore<'a>(&self, p: &Pixel<'a>) -> Tinta<'a> {
        let qui = if self.coperto { let [dx, dy] = p.coperto(); p.punto(Some(dx), Some(dy)) } else { p.qui };
        let mut c = [0, 1, 2, 3].map(|k| p.valore(self.quale(k) as u32, qui));
        if self.punti {
            c[..2].copy_from_slice(&p.nel_punto(None, None));
        }
        if self.piatto {
            c[1] = p.piatto(self.quale(1) as u32).bits();
        }
        c[2] = p.davanti.sel(c[2], p.mem.at(p.costanti + 2).bits());
        Tinta {
            colori: vec![c, [c[3], c[0] * c[1], (p.x.f() + p.dentro[0]) * 0.01, c[2] - c[0]]],
            secondo: Some([c[1], c[2], c[3], c[0]]),
            scarta: self.scarta.then(|| c[0].lt(0.3)),
            maschera: self.maschera.then(|| tiene(p.coperti(), p.x, p.y)),
            fondo: self.tardi.then(|| ((p.x + p.y * 3) & 7).f() * 0.125),
        }
    }
    fn scarta(&self) -> bool {
        self.scarta || self.maschera
    }
    fn tardi(&self) -> bool {
        self.tardi
    }
    fn presto(&self) -> bool {
        self.presto
    }
}

/// Un disegno a caso, coi dati da cui lo rifà chi controlla.
#[derive(Clone)]
struct Colpo {
    prova: Prova,
    uscite: Vec<Uscita>,
    d: Disegno,
    passo: [f32; 2],
    tinta: f32,
    vertici: Vec<[f32; 8]>,
    /// `!0` = la striscia riparte.
    indici: Vec<u32>,
    /// In quale dei tre conti finiscono i pixel che passano.
    conta: Option<usize>,
    /// Che cosa si fa dei campioni.
    modo: Modo,
}

/// Un pixel come dovrebbe venire.
#[derive(Clone)]
struct Px {
    colori: [[f64; 4]; 2],
    /// Fra quali valori sta la profondità, e da che piano viene: due uguali danno la stessa.
    z: [f64; 2],
    piano: u64,
    stampo: u32,
    /// Di quanto può essere lontano, perché fra un tratto e l'altro i colori si arrotondano; e se non ci si può giurare.
    scarto: [f64; 2],
    coperto: bool,
    incerto: bool,
}

/// Lo stampo di un pixel dopo una prova: passa? E che cosa diventa.
fn timbra(t: &Stampo, ora: u32, fondo: bool) -> (bool, u32) {
    let (rif, ce) = (t.valore & t.guarda, ora & t.guarda);
    let si = t.passa & if rif < ce { 1 } else if rif == ce { 2 } else { 4 } != 0;
    let nuovo = match t.mosse[if !si { 0 } else if fondo { 2 } else { 1 }] {
        0 => ora,
        1 => 0,
        2 => t.valore,
        3 => (ora + 1).min(255),
        4 => ora.saturating_sub(1),
        5 => !ora,
        6 => ora + 1,
        _ => ora.wrapping_sub(1),
    };
    (si, (ora & !t.scrive | nuovo & t.scrive) & 255)
}

fn curva(c: f64) -> f64 {
    if c < 0.0031308 { c * 12.92 } else { c.powf(1.0 / 2.4) * 1.055 - 0.055 }
}
fn lineare(c: f64) -> f64 {
    if c < 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
}
/// Quanto può essere lontano un colore dal suo prima che i bit siano altri, se lo è di `scarto`: niente se non si sa quali sono.
fn bit(c: [f64; 4], scarto: f64) -> Option<[u32; 4]> {
    let sicuro = c.iter().all(|v| { let v = v.clamp(0.0, 1.0) * 255.0; (v - v.floor() - 0.5).abs() > scarto * 255.0 + 0.001 });
    sicuro.then(|| c.map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u32))
}
/// Senza `scarto`: i bit si sanno.
fn mescola(u: &Uscita, [s, secondo]: [[f64; 4]; 2], d: [f64; 4], f: [f32; 4]) -> [f64; 4] {
    let v = match u.miscela {
        None => s,
        Some(Miscela::Bit(_)) if u.formato == Formato::RGBA8_SRGB => s,
        Some(Miscela::Bit(casi)) => {
            let [s, d] = [s, d].map(|c| bit(c, 0.0).unwrap_or_default());
            core::array::from_fn(|k| (0..8).map(|b| (casi >> (match (s[k] >> b & 1, d[k] >> b & 1) { (1, 1) => 0, (1, _) => 1, (_, 1) => 2, _ => 3 }) & 1) << b).sum::<u32>() as f64 / 255.0)
        }
        Some(Miscela::Pesi(m)) => {
            let [s, secondo, f] = [s, secondo, f.map(|v| v as f64)].map(|c| c.map(|v| v.clamp(0.0, 1.0)));
            core::array::from_fn(|k| {
                let (a, b, conto) = m[(k == 3) as usize];
                let di = |c| match c {
                    Chi::Nuovo => s,
                    Chi::Secondo => secondo,
                    Chi::Sotto => d,
                    Chi::Fisso => f,
                };
                let peso = |p| match p {
                    Peso::Zero => 0.0,
                    Peso::Uno => 1.0,
                    Peso::Colore(c) => di(c)[k],
                    Peso::MenoColore(c) => 1.0 - di(c)[k],
                    Peso::Alfa(c) => di(c)[3],
                    Peso::MenoAlfa(c) => 1.0 - di(c)[3],
                    Peso::Satura => if k == 3 { 1.0 } else { s[3].min(1.0 - d[3]) },
                };
                let (x, y) = (s[k] * peso(a), d[k] * peso(b));
                match conto {
                    Conto::Somma => x + y,
                    Conto::Meno => x - y,
                    Conto::Contro => y - x,
                    Conto::Minimo => s[k].min(d[k]),
                    Conto::Massimo => s[k].max(d[k]),
                }
                .clamp(0.0, 1.0)
            })
        }
    };
    core::array::from_fn(|k| if u.maschera >> k & 1 != 0 { v[k].clamp(0.0, 1.0) } else { d[k] })
}

/// Metà della distanza fra due colori vicini di un formato, dove il colore vale `v`.
fn mezzo_passo(f: &Formato, v: f64) -> f64 {
    if *f == Formato::RGBA8_SRGB { lineare(curva(v) + 0.5 / 255.0) - v } else { 0.5 / 255.0 }
}

/// Quanto una mescolanza può ingrandire un errore di ciò che c'è sotto: di più se conta anche nei pesi.
fn quanto_cresce(u: &Uscita) -> f64 {
    let sotto = |p: Peso| matches!(p, Peso::Colore(Chi::Sotto) | Peso::MenoColore(Chi::Sotto) | Peso::Alfa(Chi::Sotto) | Peso::MenoAlfa(Chi::Sotto) | Peso::Satura);
    let pesi = matches!(u.miscela, Some(Miscela::Pesi(m)) if m.iter().any(|v| sotto(v.0) || sotto(v.1)));
    (1 + pesi as u32) as f64
}

/// Un campione e un triangolo per volta, nell'ordine in cui arrivano: prima il primo di tutti i pixel. E quanti passano, al meno e al
/// più, per ogni conto.
fn atteso(colpi: &[Colpo], [w, h]: [u32; 2], sfondo: [f64; 4], passi: u8, lisci: u8) -> (Vec<Px>, [[u32; 2]; 3]) {
    let nuovo = |n: u32| Px { colori: [sfondo; 2], z: [1.0; 2], piano: 1.0f64.to_bits(), stampo: stampo_prima(n % w, n / w % h), scarto: [0.0; 2], coperto: false, incerto: false };
    let mut fuori: Vec<Px> = (0..w * h << lisci).map(nuovo).collect();
    let (mut piani, mut conti) = (HashMap::new(), [[0; 2]; 3]);
    for c in colpi {
        let ([x, y, lx, ly], [a, b]) = (c.d.riquadro.dove, c.d.riquadro.limiti);
        let vista = [lx / 2.0, ly / 2.0, b - a, x + lx / 2.0, y + ly / 2.0, a];
        // Quanto è dentro la vista il centro di un pixel: fuori non si disegna.
        let lato = |p: u32, da: f32, lungo: f32| {
            let q = p as f64 + 0.5 - da as f64;
            q.min(lungo as f64 - q)
        };
        let dentro = |px: u32, py: u32| lato(px, x, lx).min(lato(py, y, ly));
        let forma = c.d.fila.forma();
        // Un vertice per volta: con quelli di prima, fino a dove la striscia riparte, può finire una figura.
        let (mut figure, mut da) = (Vec::new(), 0);
        for k in 0..c.d.vertici as usize {
            if c.indici.get(k) == Some(&!0) {
                da = k + 1;
                continue;
            }
            // Gli angoli che non ci sono non contano.
            figure.push(match (c.d.fila, k + 1 - da) {
                (Fila::Sciolti, n) if n % 3 == 0 => [k - 2, k - 1, k],
                (Fila::Striscia, n) if n > 2 && n % 2 == 1 => [k - 2, k - 1, k],
                (Fila::Striscia, n) if n > 2 => [k - 2, k, k - 1],
                (Fila::Ventaglio, n) if n > 2 => [k - 1, k, da],
                (Fila::Linee, n) if n % 2 == 0 => [k - 1, k, k],
                (Fila::Spezzata, n) if n > 1 => [k - 1, k, k],
                (Fila::Punti, _) => [k; 3],
                (Fila::LineeVicine, n) if n % 4 == 0 => [k - 2, k - 1, k],
                (Fila::SpezzataVicina, n) if n > 3 => [k - 2, k - 1, k],
                (Fila::ScioltiVicini, n) if n % 6 == 0 => [k - 5, k - 3, k - 1],
                (Fila::StrisciaVicina, n) if n > 5 && n % 4 == 2 => [k - 5, k - 3, k - 1],
                (Fila::StrisciaVicina, n) if n > 5 && n % 4 == 0 => [k - 5, k - 1, k - 3],
                _ => continue,
            });
            // Se comanda l'ultimo vertice di un triangolo si comincia da lui; di una linea l'ordine conta.
            if let (true, Forma::Triangoli, Some(f)) = (c.modo.ultimo, forma, figure.last_mut()) {
                let capo = (0..3).max_by_key(|i| f[*i]).unwrap();
                f.rotate_left(capo);
            }
        }
        // Quanta strada c'è prima di ogni linea di una striscia a tratti.
        let mut strada = 0.0;
        for (i, (t, quali)) in (0..c.d.istanze).flat_map(|i| figure.iter().enumerate().map(move |f| (i, f))) {
            let mut v = quali.map(|k| c.vertici[c.indici.get(k).map_or(k as u32, |i| *i).wrapping_add_signed(c.d.vertice) as usize]);
            v.iter_mut().filter(|_| c.prova.numera).for_each(|v| v[4] += (t & 3) as f32 * 0.125);
            let n = (c.d.prima_istanza * 4 + i) as f32;
            let posti = v.map(|v| [v[0] + c.passo[0] * (n * v[3]), v[1] + c.passo[1] * (n * v[3]), v[2], v[3]]);
            let (tri, intero) = (Tri::nuovo(&posti, vista), intero(&posti, vista));
            let contorno = forma == Forma::Triangoli && c.d.riempi != Forma::Triangoli;
            let gira = if contorno { intero.map_or(1.0, |i| i.0) } else { tri.gira() };
            // Linee e punti si vedono sempre davanti, i contorni senza area sempre da dietro.
            let gira = if forma != Forma::Triangoli { c.d.facce >> 2 } else if gira == 0.0 { c.d.facce >> 2 ^ 3 } else if gira > 0.0 { 1 } else { 2 };
            let di_taglio = contorno && intero.is_none();
            let vista_tutta = posti[0][3] > 0.0 && posti[1][3] > 0.0;
            let nuova = |prima: usize| t == 0 || c.indici.get(quali[0].wrapping_sub(prima)) == Some(&!0);
            let continua = c.d.fila == Fila::Spezzata && !nuova(1) || c.d.fila == Fila::SpezzataVicina && !nuova(2);
            let prima = if continua && vista_tutta { strada } else { 0.0 };
            let salto = [0, 1].map(|k| (posti[1][k] as f64 / posti[1][3] as f64 - posti[0][k] as f64 / posti[0][3] as f64) * vista[k] as f64);
            let lunga = if c.modo.linea.tipo == Tipo::Gradini { salto[0].abs().max(salto[1].abs()) } else { salto[0].hypot(salto[1]) };
            strada = if vista_tutta { prima + lunga } else { 0.0 };
            // Di chi è tutto fuori da una parte non si vede nemmeno il contorno.
            if contorno && [0, 1].iter().any(|c| [1.0, -1.0].iter().any(|s| posti.iter().all(|v| v[*c] * s > v[3]))) {
                continue;
            }
            if forma == Forma::Triangoli && !di_taglio && (tri.gira() == 0.0 && !contorno || c.d.facce & 3 & gira != 0) {
                continue;
            }
            let lati: &[[usize; 2]] = match (forma, c.d.riempi) {
                (Forma::Triangoli, Forma::Triangoli) => &[],
                (Forma::Triangoli, Forma::Linee) => &[[2, 0], [0, 1], [1, 2]],
                (Forma::Triangoli, _) => &[[0; 2], [1; 2], [2; 2]],
                (Forma::Linee, _) => &[[0, 1]],
                _ => &[[0; 2]],
            };
            let largo = |k: usize| if c.d.largo > 0.0 { c.d.largo } else { v[k][7].clamp(1.0, 1024.0) };
            let sottili = lati.iter().filter_map(|l| Some((l, Some(Sottile::nuovo(&posti, *l, largo(l[0]), vista, c.d.intera, if l[0] == l[1] { Tipo::Dritta } else { c.modo.linea.tipo })?))));
            let pezzi: Vec<_> = if lati.is_empty() { vec![(&[0; 2], None)] } else { sottili.collect() };
            for (lato, sottile) in pezzi {
                // Nessun numero positivo ha questi bit.
                let quanti = 1 << 63 | piani.len() as u64;
                // Lo stesso punto di due triangoli vicini ha la stessa profondità, se nessuno la sposta.
                let punto = sottile.is_some() && lato[0] == lato[1] && c.d.spinta == [0.0; 3];
                let chi = if punto { (&[0; 2], Forma::Punti, 0) } else { (lato, c.d.riempi, largo(lato[0]).to_bits()) };
                let suoi = if punto { [posti[lato[0]]; 3] } else { posti };
                let piano = *piani.entry((suoi.map(|p| p.map(f32::to_bits)), vista.map(f32::to_bits), c.d.spinta.map(f32::to_bits), chi)).or_insert(quanti);
                // Di quanto si sposta la profondità, e di quanto si può sbagliare.
                let ([passi_in_piu, inclinato, tetto], [z, zx, zy]) = (c.d.spinta.map(|v| v as f64), [(0, 0), (w, 0), (0, h)].map(|(x, y)| tri.punto(centro(x, y)).z));
                let massima = posti.iter().map(|p| if p[3] > 0.0 { (p[2] / p[3] * vista[2] + vista[5]).abs() } else { a.max(b) }).fold(0.0, f32::max);
                let passo = if passi > 0 { 0.5f64.powi(passi as i32) } else { f32::from_bits(massima.to_bits() & 0x7F80_0000) as f64 / 8_388_608.0 };
                let [scende, quanto] = if contorno { intero.unwrap_or_default().1 } else { [((zx - z) / w as f64).abs().max(((zy - z) / h as f64).abs()), 0.0] };
                let ([passi_in_piu, inclinato], quanto) = if forma == Forma::Triangoli { ([passi_in_piu, inclinato * scende], inclinato.abs() * quanto) } else { ([0.0; 2], 0.0) };
                let spinta = passi_in_piu * passo + inclinato;
                let spinta = if tetto > 0.0 { spinta.min(tetto) } else if tetto < 0.0 { spinta.max(tetto) } else { spinta };
                let stampo = c.d.stampo.map(|s| s[(c.d.facce >> 2 & gira == 0) as usize]);
                let [x0, y0, lx, ly] = c.d.riquadro.forbici;
                for (x, y) in (y0..(y0 + ly).min(h)).flat_map(|y| (x0..(x0 + lx).min(w)).map(move |x| (x, y))) {
                    let (punto, bordo) = (|qui| sottile.as_ref().map_or_else(|| tri.punto(qui), |s| s.punto(qui)), dentro(x, y));
                    // Una linea a gradini o sfumata prende tutto il pixel, o niente.
                    let interi = lato[0] != lato[1] && c.modo.linea.tipo != Tipo::Dritta;
                    let punti: Vec<_> = campioni(x, y, lisci).into_iter().map(|p| punto(if interi { centro(x, y) } else { p })).collect();
                    if punti.iter().all(|p| !p.dentro && !p.incerto) || bordo < -0.004 {
                        continue;
                    }
                    let coperti = (0..).zip(&punti).filter(|(_, p)| p.dentro).map(|(k, _)| 1 << k).sum::<u32>();
                    let quali_incerti = (c.prova.maschera || c.prova.coperto) && !c.modo.ogni && punti.iter().any(|p| p.incerto);
                    let si_disegna = |s: usize| c.modo.esclusi >> s & 1 == 0;
                    let (nel_centro, primo) = (punto(centro(x, y)), punti.iter().enumerate().find(|(s, p)| p.dentro && si_disegna(*s)).map(|p| p.1));
                    for (s, p) in punti.iter().enumerate().filter(|(s, p)| (p.dentro || p.incerto) && si_disegna(*s)) {
                        let px = &mut fuori[s * (w * h) as usize + (y * w + x) as usize];
                        let vicino = |a: f64, b: f32| (a - b as f64).abs() < p.vago;
                        let largo = p.vago * (2.0 + spinta.abs()) + quanto;
                        let [sotto, sopra] = [a.min(b), a.max(b)].map(|v| v as f64);
                        let taglia = !c.d.intera && sottile.is_none();
                        let al_limite = taglia && (vicino(p.z, a) || vicino(p.z, b));
                        if taglia && !al_limite && !(sotto..=sopra).contains(&p.z) {
                            continue;
                        }
                        // Un tratto dopo l'altro, e i buchi.
                        let passo = (c.d.tratti >> 16) as f64;
                        let acceso = |v: f64| c.d.tratti >> ((v / passo).floor() as u32 & 15) & 1 != 0;
                        let a_tratti = c.modo.linea.tratti && lato[0] != lato[1];
                        // Per il lungo: quanto ne copre una linea sfumata, tutto o niente le altre.
                        let quanta = |sposta: f64| {
                            let ([da, a, _], prima) = (p.copre, prima + sposta);
                            if !a_tratti {
                                return a - da;
                            }
                            if c.modo.linea.tipo != Tipo::Sfumata {
                                return acceso((p.strada + prima).max(0.0)) as u32 as f64;
                            }
                            // A pezzetti: ognuno sta tutto in un tratto, o tutto in un buco.
                            let (da, a) = ((da + prima).max(0.0), (a + prima).max(0.0));
                            let taglio = (((da / passo).floor() + 1.0) * passo).min(a);
                            [(da, taglio), (taglio, a)].map(|(da, a)| if a > da && acceso((da + a) / 2.0) { a - da } else { 0.0 }).iter().sum()
                        };
                        // La strada fatta si sa coi 256esimi di pixel di ogni linea prima.
                        let quanta = [0.0, -0.02, 0.03].map(quanta);
                        if a_tratti && quanta == [0.0; 3] {
                            continue;
                        }
                        let (copre, incerto) = (quanta[0] * p.copre[2], p.incerto || a_tratti && quanta.iter().any(|q| *q < 0.02));
                        // Dove si leggono i numeri: nel campione, se si colora uno per uno, se no nel centro o nel primo che c'è.
                        let dove = if c.modo.ogni { p } else if c.prova.coperto && coperti != (1 << punti.len()) - 1 { primo.unwrap_or(p) } else { &nel_centro };
                        let mut val: [f64; 4] = core::array::from_fn(|k| (0..3).map(|j| dove.pesi[j] * v[j][4 + c.prova.quale(k)] as f64).sum());
                        if c.prova.punti {
                            val[..2].copy_from_slice(&dove.nel_punto);
                        }
                        if c.prova.piatto {
                            let ultimo = c.modo.ultimo && forma == Forma::Linee;
                            val[1] = v[ultimo as usize][4 + c.prova.quale(1)] as f64;
                        }
                        if c.d.facce >> 2 & gira == 0 {
                            val[2] = c.tinta as f64;
                        }
                        // Le profondità scritte dal programma, e quelle ferme al limite, sono numeri precisi: il loro piano è il numero.
                        let (mut z, mut piano) = if c.prova.tardi { ([((x + 3 * y) & 7) as f64 * 0.125; 2], u64::MAX) } else { ([p.z + spinta - largo, p.z + spinta + largo], piano) };
                        if c.d.ferma {
                            z = z.map(|z| z.clamp(sotto, sopra));
                        }
                        z = z.map(|z| z.clamp(0.0, 1.0));
                        if z[0] == z[1] {
                            piano = z[0].to_bits();
                        }
                        let come = if piano == px.piano { 2 } else if z[0] + z[1] < px.z[0] + px.z[1] { 1 } else { 4 };
                        let fondo = c.d.passa & come != 0;
                        let (timbro, dopo) = stampo.map_or((true, px.stampo), |t| timbra(&t, px.stampo, fondo));
                        // Da quanta alfa in su il campione resta: un quadrato di 2×2 pixel ha quattro soglie, in quest'ordine.
                        let turno = [[0, 2], [3, 1]][(y & 1) as usize][(x & 1) as usize];
                        let soglia = (s as f64 + turno as f64 / 4.0 + 0.125) / punti.len() as f64;
                        let vicini = |a: f64, b: f64| (a - b).abs() < 1e-4 + 2.0 * dove.mossi;
                        px.incerto |= incerto || quali_incerti || di_taglio || bordo < 0.004 || al_limite || piano != px.piano && z[0] <= px.z[1] && px.z[0] <= z[1] || c.prova.scarta && vicini(val[0], 0.3) || c.modo.alfa && vicini(val[3], soglia);
                        let tiene = !c.prova.maschera || tiene(if c.modo.ogni { 1 << s } else { coperti & !(c.modo.esclusi as u32) }, x, y) >> s & 1 != 0;
                        let (passa, resta) = (fondo && timbro, (!c.prova.scarta || val[0] >= 0.3) && tiene && (!c.modo.alfa || val[3] > soglia));
                        if let Some(k) = c.conta {
                            conti[k][0] += (passa && (resta || c.prova.presto) && !px.incerto) as u32;
                            conti[k][1] += (passa && (resta || c.prova.presto) || px.incerto) as u32;
                        }
                        if resta || c.prova.presto {
                            px.stampo = dopo;
                            if passa && c.d.scrive {
                                (px.z, px.piano) = (z, piano);
                            }
                        }
                        if !passa || !resta {
                            continue;
                        }
                        let nel_pixel = if c.modo.ogni && !interi { campioni(x, y, lisci)[s][0] } else { centro(x, y)[0] } as f64 / 16.0;
                        let mut tre = [val, [val[3], val[0] * val[1], nel_pixel * 0.01, val[2] - val[0]], [val[1], val[2], val[3], val[0]]];
                        tre.iter_mut().for_each(|d| d[3] = if c.modo.piena { 1.0 } else { d[3] } * copre);
                        let mossi = 4.0 * dove.mossi + if c.modo.linea.tipo == Tipo::Sfumata { 0.02 + 0.04 * a_tratti as u32 as f64 } else { 0.0 };
                        for (((u, s), d), largo) in c.uscite.iter().zip(tre).zip(&mut px.colori).zip(&mut px.scarto) {
                            if let (Some(Miscela::Bit(casi)), true) = (u.miscela, u.formato != Formato::RGBA8_SRGB) {
                                // Dei bit non basta sapere quasi quali sono.
                                px.incerto |= casi % 15 != 0 && (bit(s, mossi + 1e-4).is_none() || bit(*d, *largo + 1e-4).is_none());
                                *largo = if u.maschera == 15 { 0.0 } else { *largo };
                                *d = mescola(u, [s, tre[2]], *d, c.d.fisso);
                                continue;
                            }
                            // Ciò che c'era può essere stato arrotondato, se è di un tratto prima.
                            let prima = *largo + d.iter().map(|v| mezzo_passo(&u.formato, *v)).fold(0.0, f64::max);
                            *largo = if u.miscela.is_some() || u.maschera != 15 { prima * quanto_cresce(u) } else { 0.0 } + mossi;
                            *d = mescola(u, [s, tre[2]], *d, c.d.fisso);
                        }
                        px.coperto = true;
                    }
                }
            }
        }
    }
    (fuori, conti)
}

const PESI: [Peso; 19] = [
    Peso::Zero, Peso::Uno, Peso::Satura,
    Peso::Colore(Chi::Nuovo), Peso::Colore(Chi::Secondo), Peso::Colore(Chi::Sotto), Peso::Colore(Chi::Fisso),
    Peso::MenoColore(Chi::Nuovo), Peso::MenoColore(Chi::Secondo), Peso::MenoColore(Chi::Sotto), Peso::MenoColore(Chi::Fisso),
    Peso::Alfa(Chi::Nuovo), Peso::Alfa(Chi::Secondo), Peso::Alfa(Chi::Sotto), Peso::Alfa(Chi::Fisso),
    Peso::MenoAlfa(Chi::Nuovo), Peso::MenoAlfa(Chi::Secondo), Peso::MenoAlfa(Chi::Sotto), Peso::MenoAlfa(Chi::Fisso),
];
const CONTI: [Conto; 5] = [Conto::Somma, Conto::Meno, Conto::Contro, Conto::Minimo, Conto::Massimo];
const FORMATI: [Formato; 3] = [Formato::RGBA8, Formato::BGRA8, Formato::RGBA8_SRGB];
const SFONDO: u32 = 0xB060_A020;
const IMMAGINE: u32 = 1 << 16;
/// Lo stampo prima di disegnare: quadrati da 0 a 3.
fn stampo_prima(x: u32, y: u32) -> u32 {
    (x >> 3 ^ y >> 4) & 3
}

fn colpo(s: &mut u64, [w, h]: [u32; 2], formati: &[Formato], lisci: u8) -> Colpo {
    let uno = |s: &mut u64, n: u32| casuale(s) % n == 0;
    let file = [Fila::Sciolti, Fila::Striscia, Fila::Ventaglio, Fila::Sciolti, Fila::Striscia, Fila::Ventaglio, Fila::Linee, Fila::Spezzata, Fila::Punti];
    let vicine = [Fila::LineeVicine, Fila::SpezzataVicina, Fila::ScioltiVicini, Fila::StrisciaVicina];
    let fila = if uno(s, 6) { vicine[casuale(s) as usize % 4] } else { file[casuale(s) as usize % file.len()] };
    let (larghi, riparte) = ([0, 1, 2, 4][casuale(s) as usize % 4], uno(s, 2));
    let ogni = if riparte && fila.lega() && larghi > 0 { 2 + casuale(s) % 12 } else { !0 };
    // Più di 64 indici, ogni tanto.
    let figure = 1 + casuale(s) % if ogni != !0 && uno(s, 4) { 200 } else { 12 };
    let mut servono = (0..).find(|n| fila.figure(*n, false) == figure).unwrap();
    // Un vertice in più può non bastare per un'altra figura.
    servono += casuale(s) % 2;
    let riempi = [Forma::Punti, Forma::Linee, Forma::Triangoli, Forma::Triangoli][casuale(s) as usize % 4];
    // Quanto è largo un punto lo può dire ogni vertice.
    let (punti, largo) = (fila == Fila::Punti, [1.0, 1.0, fra(s, 0.1, 3.0), fra(s, 1.0, 20.0)][casuale(s) as usize % 4]);
    let largo = if fila.forma() == Forma::Triangoli { largo.min(3.0) } else { largo };
    let largo = if uno(s, 2) && (punti || fila.forma() == Forma::Triangoli && riempi == Forma::Punti) { 0.0 } else { largo };
    let vertice = if larghi == 0 { casuale(s) % 4 } else { casuale(s) % 7 } as i32 - if larghi == 0 { 0 } else { 3 };
    let quanti = if larghi == 0 { servono + vertice as u32 } else { 4 + casuale(s) % 30 };
    let grande = [0.15, 0.6, 1.5][casuale(s) as usize % 3];
    let mut centro = [fra(s, -0.7, 0.7), fra(s, -0.7, 0.7), fra(s, 0.1, 0.9)];
    // Contorni appena fuori dalla vista, ogni tanto: per quanto larghi, non si devono vedere.
    let fuori = fila.forma() == Forma::Triangoli && riempi != Forma::Triangoli && uno(s, 4);
    let grande = if fuori { 0.03 } else { grande };
    if fuori {
        centro[casuale(s) as usize % 2] = [1.03, -1.03][casuale(s) as usize % 2];
    }
    let vertici = (0..quanti)
        .map(|_| {
            // Ogni tanto un vertice sta alle spalle di chi guarda.
            let w = match casuale(s) % 20 {
                0 => fra(s, -2.0, -0.2),
                1..=9 => fra(s, 0.3, 4.0),
                _ => 1.0,
            };
            let p = [centro[0] + fra(s, -grande, grande), centro[1] + fra(s, -grande, grande), centro[2] + fra(s, -0.2, 0.2), 1.0].map(|v| v * w);
            [p[0], p[1], p[2], p[3], fra(s, -0.1, 1.1), fra(s, -0.1, 1.1), fra(s, -0.1, 1.1), fra(s, 0.0, if largo > 0.0 { 1.0 } else { 9.0 })]
        })
        .collect();
    let primo = (-vertice).max(0) as u32;
    let mut indici: Vec<_> = (0..if larghi == 0 { 0 } else { servono }).map(|_| if uno(s, ogni) { !0 } else { primo + casuale(s) % (quanti - vertice.max(0) as u32 - primo) }).collect();
    // Ogni pezzo per conto suo: così lo può rifare un programma di geometria.
    let a_pezzi = larghi > 0 && (riparte && matches!(fila, Fila::Striscia | Fila::Spezzata) || punti) && uno(s, 2);
    if a_pezzi && !punti {
        indici.iter_mut().skip(PEZZO as usize - 1).step_by(PEZZO as usize).for_each(|i| *i = !0);
    }
    // Ogni tanto gli indici finiscono prima: quelli che mancano valgono zero.
    let ci_sono = if larghi > 0 && primo == 0 && !a_pezzi && uno(s, 4) { casuale(s) % servono } else { servono };
    indici.iter_mut().skip(ci_sono as usize).for_each(|i| *i = 0);
    let tardi = uno(s, 5);
    // Linee e punti sono due triangoli l'uno: chi vuol sapere quali campioni copre avrebbe solo quelli di metà.
    let intera = fila.forma() == Forma::Triangoli && riempi == Forma::Triangoli;
    let prova = Prova { scarta: uno(s, 4), tardi, presto: !tardi && uno(s, 4), gira: uno(s, 2), punti: uno(s, 2), maschera: intera && uno(s, 5), coperto: intera && uno(s, 4), piatto: uno(s, 4), numera: !a_pezzi, crea: None };
    let (tutto, orario) = (uno(s, 2), uno(s, 2));
    let stampo = |s: &mut u64| {
        let [guarda, scrive] = [(); 2].map(|_| [255, 255, 3, 1, 0x0F, 0][casuale(s) as usize % 6]);
        let passa = if uno(s, 3) { 7 } else { casuale(s) % 8 };
        // Ciò che non sta nei suoi 8 bit non conta.
        Stampo { passa, valore: casuale(s) % 4 | casuale(s) << 8, guarda, scrive, mosse: [(); 3].map(|_| if uno(s, 3) { 0 } else { casuale(s) % 8 }) }
    };
    let spinta = match casuale(s) % 6 {
        0 => [fra(s, -40.0, 40.0) * if uno(s, 2) { 1.0 } else { 4096.0 }, fra(s, -3.0, 3.0), [0.0, 0.01, -0.01][casuale(s) as usize % 3]],
        1 => [fra(s, -1e5, 1e5).round(), 0.0, 0.0],
        _ => [0.0; 3],
    };
    let uscite = formati
        .iter()
        .map(|f| {
            let voce = |s: &mut u64| (PESI[casuale(s) as usize % 19], PESI[casuale(s) as usize % 19], CONTI[casuale(s) as usize % 5]);
            let miscela = match casuale(s) % 4 {
                0 | 1 => None,
                2 if uno(s, 2) => Some(Miscela::Bit(casuale(s) % 16)),
                2 => Some(Miscela::VETRO),
                _ => Some(Miscela::Pesi([voce(s), voce(s)])),
            };
            Uscita { formato: *f, miscela, maschera: [15, 15, 7, casuale(s) as u8 & 15, 0][casuale(s) as usize % 5] }
        })
        .collect();
    Colpo {
        prova,
        uscite,
        d: Disegno {
            fila,
            riempi,
            largo,
            istanze: 1 + casuale(s) % 4,
            prima_istanza: casuale(s) % 2,
            vertice,
            indici: (larghi > 0).then_some([0, larghi, ci_sono]),
            riparte,
            riquadro: Riquadro {
                dove: if tutto { [0.0, 0.0, w as f32, h as f32] } else { [fra(s, 0.0, 20.0), fra(s, 0.0, 20.0), fra(s, 30.0, w as f32), fra(s, 30.0, h as f32)] },
                limiti: [[0.0, 1.0], [1.0, 0.0], [0.2, 0.7]][casuale(s) as usize % 3],
                forbici: if uno(s, 2) { [0, 0, w, h] } else { [casuale(s) % w, casuale(s) % h, casuale(s) % 80, casuale(s) % 80] },
            },
            facce: facce(uno(s, 4), uno(s, 4), orario),
            passa: if uno(s, 2) { 1 } else { 1 + casuale(s) % 7 },
            scrive: !uno(s, 4),
            spinta,
            ferma: uno(s, 4),
            intera: uno(s, 4),
            tratti: casuale(s) & 0xFFFF | [1, 1, 2, 5, 256][casuale(s) as usize % 5] << 16,
            stampo: uno(s, 2).then(|| [stampo(s), stampo(s)]),
            fisso: [(); 4].map(|_| fra(s, -0.2, 1.2)),
            ..disegno(servono, 0, [w, h])
        },
        passo: [fra(s, -0.3, 0.3), fra(s, -0.3, 0.3)],
        tinta: fra(s, 0.0, 1.0),
        vertici,
        indici,
        conta: [None, Some(casuale(s) as usize % 3)][casuale(s) as usize % 2],
        modo: Modo {
            lisci,
            ogni: uno(s, 4),
            alfa: uno(s, 6),
            esclusi: if uno(s, 6) { casuale(s) as u8 } else { 0 },
            piena: uno(s, 6),
            ultimo: uno(s, 3),
            linea: if fila.forma() == Forma::Linee || fila.forma() == Forma::Triangoli && riempi == Forma::Linee { Linea { tipo: [Tipo::Dritta, Tipo::Gradini, Tipo::Sfumata][casuale(s) as usize % 3], tratti: uno(s, 3) } } else { Linea::default() },
            ..Modo::default()
        },
    }
}

/// Lo stesso disegno, con le figure create da un programma di geometria.
fn con_geometria(c: &Colpo, s: &mut u64) -> Colpo {
    let (mut c, forma) = (c.clone(), c.d.fila.forma());
    let a_pezzi = match c.d.fila {
        Fila::Punti => c.d.indici.is_some(),
        Fila::Striscia | Fila::Spezzata => c.d.indici.is_some() && c.d.riparte && c.indici.iter().skip(PEZZO as usize - 1).step_by(PEZZO as usize).all(|i| *i == !0),
        _ => false,
    };
    // Una linea per volta non continua il tratteggio di quella prima.
    let continua = c.modo.linea.tratti && matches!(c.d.fila, Fila::Spezzata | Fila::SpezzataVicina);
    if continua && (c.prova.numera || !a_pezzi) {
        return c;
    }
    if c.prova.numera || !a_pezzi || !continua && casuale(s) % 4 == 0 {
        c.prova.crea = Some(Crea::Passa { entrano: c.d.fila.vertici(), giri: 1 + casuale(s) % 3, forma });
        return c;
    }
    // Da un punto un pezzo di striscia.
    c.prova.crea = Some(Crea::Striscia(forma));
    c.indici.iter_mut().filter(|i| **i != !0).for_each(|i| *i = i.wrapping_add_signed(c.d.vertice));
    c.indici.resize(c.indici.len().next_multiple_of(PEZZO as usize), !0);
    c.d = Disegno { fila: Fila::Punti, vertici: c.indici.len() as u32 / PEZZO, vertice: 0, indici: None, ..c.d };
    c
}

/// Se si vedono punti: loro, o gli angoli dei triangoli.
fn a_punti(d: &Disegno) -> bool {
    d.fila == Fila::Punti || d.fila.forma() == Forma::Triangoli && d.riempi == Forma::Punti
}
/// Quanto è grande ogni immagine, se non quanto la tela.
type Lati = [Option<[u32; 2]>; FOGLI];
/// Ciò che resta dopo aver disegnato.
#[derive(PartialEq)]
struct Fatto {
    colori: Vec<Vec<u32>>,
    fondo: Vec<u32>,
    stampo: Vec<u32>,
    conti: Vec<u32>,
}
/// Mette i dati dei disegni nella memoria dell'app, e li disegna. Di un'immagine che è più grande della tela, ciò che avanza resta com'era.
fn dipingi(b: &mut Banco, colpi: &mut [Colpo], [w, h]: [u32; 2], lati: Lati, uscite: usize, misure: Misure, passi: u8, lisci: u8) -> Fatto {
    // Ogni campione ha la sua immagine, una dopo l'altra.
    let foglio = |k: usize| {
        let [larga, alta] = lati[k].unwrap_or([w, h]);
        (larga, alta, larga.div_ceil(8).max(2) * alta.div_ceil(8) * 64)
    };
    let pixel = (0..FOGLI).map(|k| foglio(k).2).max().unwrap() << lisci;
    let [fondo, stampo, conti] = [2, 3, 4].map(|k| IMMAGINE + pixel * k);
    let mut da = 0;
    let mem = b.mem();
    for c in colpi.iter_mut() {
        c.d.costanti = da;
        let dati: Vec<u32> = c.passo.iter().chain([&c.tinta]).chain(c.vertici.iter().flatten()).map(|v| v.to_bits()).collect();
        mem[da as usize..][..dati.len()].copy_from_slice(&dati);
        da += dati.len() as u32;
        if let Some(Crea::Striscia(_)) = c.prova.crea {
            c.d.numero = da;
            mem[da as usize..][..c.indici.len()].copy_from_slice(&c.indici);
            da += c.indici.len() as u32;
        }
        if let Some([_, larghi, ci_sono]) = c.d.indici {
            // Non per forza dall'inizio di una parola.
            let byte = da * 4 + 4 - larghi;
            c.d.indici = Some([byte, larghi, ci_sono]);
            mem[da as usize..][..c.indici.len() + 2].fill(0);
            for (k, i) in c.indici.iter().enumerate() {
                let (b, i) = (byte + k as u32 * larghi, if (k as u32) < ci_sono { *i } else { !0 });
                mem[b as usize / 4] |= (i & !0 >> (32 - larghi * 8)) << (b % 4 * 8);
            }
            da += c.indici.len() as u32 + 2;
        }
    }
    assert!(da < IMMAGINE);
    let mut riempi = |da: u32, quante: u32, v: u32| mem[da as usize..][..quante as usize].fill(v);
    riempi(IMMAGINE, pixel * 2, SFONDO);
    riempi(fondo, pixel, 1.0f32.to_bits());
    riempi(conti, 3, 0);
    let (larga, _, uno) = foglio(FOGLI - 1);
    let largo = larga.div_ceil(8).max(2);
    (0..uno << lisci).for_each(|n| mem[(stampo + n) as usize] = stampo_prima(n / 64 % largo * 8 + n % 8, n % uno / 64 / largo * 8 + n / 8 % 8));
    let mut r = Registro::nuovo(Tela { larga: w, alta: h, lisci, colori: (0..uscite as u32).map(|k| IMMAGINE + pixel * k).collect(), fondo: Some(fondo), passi, stampo: Some(stampo), lati, ..Tela::default() }, misure);
    let mut programmi: Vec<(&Colpo, Programma)> = Vec::new();
    for c in colpi.iter() {
        let modo = |c: &Colpo| Modo { stampo: c.d.stampo.is_some(), passi, conta: c.conta.is_some(), forma: c.d.fila.forma(), vicini: c.d.fila.vertici() > 3, ..c.modo };
        let suo = programmi.iter().position(|(p, _)| (p.prova, &p.uscite, modo(p)) == (c.prova, &c.uscite, modo(c))).unwrap_or_else(|| {
            programmi.push((c, Programma::nuovo(&mut b.gpu, &c.prova, &c.uscite, modo(c)).unwrap()));
            programmi.len() - 1
        });
        r.conta(c.conta.map(|k| conti + k as u32));
        r.disegna(&programmi[suo].1, &c.d);
    }
    r.chiudi();
    b.manda(&r);
    programmi.into_iter().for_each(|p| p.1.libera(&mut b.gpu));
    let mut immagine = |k: usize, da: u32, prima: fn(u32, u32) -> u32| {
        let (larga, alta, uno) = foglio(k);
        let pixel = (0..1 << lisci).flat_map(|s| b.immagine(da + uno * s, larga, alta)).enumerate().map(|(n, v)| (n as u32 % larga, n as u32 / larga % alta, v));
        let (dentro, fuori): (Vec<_>, Vec<_>) = pixel.partition(|(x, y, _)| *x < w && *y < h);
        assert!(fuori.iter().all(|(x, y, v)| *v == prima(*x, *y)), "immagine {k}: scritta fuori dalla tela");
        dentro.into_iter().map(|p| p.2).collect::<Vec<u32>>()
    };
    let (fondo, stampo) = (immagine(FOGLI - 1, fondo, |_, _| 1.0f32.to_bits()), immagine(FOGLI - 1, stampo, stampo_prima));
    Fatto { colori: (0..uscite).map(|k| immagine(k, IMMAGINE + pixel * k as u32, |_, _| SFONDO)).collect(), fondo, stampo, conti: b.mem()[conti as usize..][..3].to_vec() }
}

/// Ogni modo di dare i vertici, ogni prova di profondità, ogni mescolanza, pixel buttati, in tratti piccoli e grandi.
#[test]
fn scene_a_caso() {
    let mut s = seme(0x0bad_cafe_1234_5678);
    let giri = giri(200);
    let [mut b, mut lento] = [true, false].map(|svelto| Banco::nuovo(1 << 20, 1 << 23, svelto));
    let (mut visti, mut incerti, mut lontano, mut passati, mut ignota) = (0, 0, 0, 0, 0.0);
    for giro in 0..giri {
        b.gpu.plain = giro % 7 < 2;
        let lati = [20 + casuale(&mut s) % 90, 20 + casuale(&mut s) % 90];
        let formati: Vec<Formato> = (0..1 + giro % 2).map(|_| FORMATI[casuale(&mut s) as usize % 3]).collect();
        let mut colpi: Vec<Colpo> = Vec::new();
        let lisci = [0, 2, 0, 1, 0, 3][giro % 6];
        for _ in 0..1 + casuale(&mut s) % 5 {
            let mut c = colpo(&mut s, lati, &formati, lisci);
            if let Some(p) = colpi.last_mut() {
                match casuale(&mut s) % 8 {
                    // Gli stessi triangoli una seconda volta: le profondità sono uguali.
                    0 | 1 => c = Colpo { prova: c.prova, uscite: c.uscite, d: Disegno { passa: c.d.passa, scrive: c.d.scrive, stampo: c.d.stampo, fisso: c.d.fisso, ..p.d.clone() }, ..p.clone() },
                    // Gli stessi triangoli, tutti opachi, che riscrivono solo una parte dei valori.
                    5 => {
                        let uscite = c.uscite.iter().map(|u| Uscita { miscela: None, ..*u }).collect();
                        c = Colpo { prova: Prova { scarta: false, tardi: false, maschera: false, ..c.prova }, uscite, d: Disegno { passa: 7, stampo: c.d.stampo, ..p.d.clone() }, ..p.clone() };
                    }
                    // Lo stesso programma con un altro colore fisso, o il contrario.
                    2 => {
                        p.uscite.iter_mut().for_each(|u| u.miscela = Some(Miscela::Pesi([(Peso::Colore(Chi::Fisso), Peso::MenoColore(Chi::Fisso), Conto::Somma); 2])));
                        c = Colpo { d: Disegno { fisso: c.d.fisso, passa: 7, ..p.d.clone() }, ..p.clone() };
                    }
                    3 => c.d.fisso = p.d.fisso,
                    // Un altro programma che scrive le stesse cose.
                    4 => (c.prova, c.uscite) = (Prova { gira: !p.prova.gira, ..p.prova }, p.uscite.clone()),
                    // Lo stesso disegno, contato altrove.
                    6 => {
                        p.conta = Some(casuale(&mut s) as usize % 3);
                        c = Colpo { conta: p.conta.map(|k| (k + 1) % 3), d: Disegno { passa: 7, ..p.d.clone() }, ..p.clone() };
                    }
                    _ => {}
                }
            }
            c.prova.punti &= a_punti(&c.d);
            let intera = c.d.fila.forma() == Forma::Triangoli && c.d.riempi == Forma::Triangoli;
            (c.prova.maschera, c.prova.coperto) = (c.prova.maschera && intera, c.prova.coperto && intera);
            colpi.push(c);
        }
        let misure = if giro % 3 == 0 { Misure::default() } else { Misure { triangoli: 1 + casuale(&mut s) % 40, angoli: 24 * (1 + casuale(&mut s) % 40), pezzi: casuale(&mut s) % 9 } };
        let passi = [0, 16, 0, 24][giro % 4];
        let fogli: Lati = core::array::from_fn(|_| (giro % 5 == 0 && casuale(&mut s) % 2 == 0).then(|| lati.map(|l| l + casuale(&mut s) % 30)));
        // Le stesse figure, anche create da un programma di geometria: gli stessi bit, se non si divide in tratti.
        let create = colpi.iter().map(|c| con_geometria(c, &mut s)).collect();
        let [avuto, altro] = [colpi.clone(), create].map(|mut colpi| {
            let avuto = dipingi(&mut b, &mut colpi, lati, fogli, formati.len(), misure, passi, lisci);
            // Un'operazione per volta, senza compilare: gli stessi bit.
            if giro % 25 == 0 {
                assert!(dipingi(&mut lento, &mut colpi, lati, fogli, formati.len(), misure, passi, lisci) == avuto, "giro {giro}: il compilatore disegna altro");
            }
            avuto
        });
        assert!(giro % 3 != 0 || avuto == altro, "giro {giro}: con un programma di geometria si disegna altro");
        let avuto = if giro % 2 == 0 { avuto } else { altro };
        let (px, conti) = atteso(&colpi, lati, [0.0; 4], passi, lisci);
        // Colonna, riga e campione.
        let dove = |n: usize| [n as u32 % lati[0], n as u32 / lati[0] % lati[1], n as u32 / (lati[0] * lati[1])];
        for (n, px) in px.iter().enumerate().filter(|(_, p)| !p.incerto) {
            let (z, qui) = (f32::from_bits(avuto.fondo[n]) as f64, dove(n));
            let mezzo = if passi > 0 { 0.5 / ultimo_passo(passi) as f64 + 1e-7 } else { 1e-7 };
            assert!(z >= px.z[0] - mezzo && z <= px.z[1] + mezzo, "giro {giro} pixel {qui:?}: profondità {z} fuori da {:?}", px.z);
            let k = (z * ultimo_passo(passi) as f64).round() as f32 / (1u32 << passi) as f32;
            assert!(passi == 0 || k + k / (1u32 << passi) as f32 == z as f32, "giro {giro} pixel {qui:?}: {z} non sta in {passi} bit");
            assert_eq!(avuto.stampo[n], px.stampo, "giro {giro} pixel {qui:?}: stampo");
        }
        assert!(avuto.conti.iter().zip(conti).all(|(c, [a, b])| (a..=b).contains(c)), "giro {giro}: {:?} pixel passati invece di {conti:?}", avuto.conti);
        passati += avuto.conti.iter().sum::<u32>();
        let prima = [visti, incerti];
        for (k, f) in formati.iter().enumerate() {
            let di = |w: u32| -> [f64; 4] { f.canali.map(|c| (w >> c.0 & 255) as f64) };
            let vero = |v: [f64; 4], e: f64| -> [f64; 4] { core::array::from_fn(|k| if k < 3 && *f == Formato::RGBA8_SRGB { curva(v[k] + e) } else { v[k] + e } * 255.0) };
            let sfondo: [f64; 4] = di(SFONDO).map(|v| v / 255.0);
            let sfondo = core::array::from_fn(|k| if k < 3 && *f == Formato::RGBA8_SRGB { lineare(sfondo[k]) } else { sfondo[k] });
            // Le due immagini hanno formati diversi: ognuna parte dal suo sfondo.
            for (n, (px, w)) in atteso(&colpi, lati, sfondo, passi, lisci).0.iter().zip(&avuto.colori[k]).enumerate() {
                visti += px.coperto as u32;
                incerti += px.incerto as u32;
                let (ha, vuole) = (di(*w), [-px.scarto[k], 0.0, px.scarto[k]].map(|e| vero(px.colori[k], e)));
                if !px.incerto {
                    // Mezzo passo, e il decimo che la curva di sRGB può sbagliare.
                    let mezzo = if *f == Formato::RGBA8_SRGB { 0.6 } else { 0.51 };
                    lontano += ha.iter().zip(&vuole[1]).any(|(a, b)| (a - b).abs() > mezzo) as u32;
                    let qui = dove(n);
                    let bene = (0..4).all(|c| ha[c] >= vuole[0][c] - 0.6 && ha[c] <= vuole[2][c] + 0.6);
                    assert!(bene, "giro {giro} immagine {k} pixel {qui:?}: {ha:?} fuori da {vuole:?}");
                }
            }
        }
        // Quanta parte della scena non si può giudicare: ogni scena conta uguale, anche se ha pochi pixel.
        let [visti, incerti] = [visti - prima[0], incerti - prima[1]];
        ignota += incerti as f32 / visti.max(incerti).max(1) as f32;
    }
    println!("{visti} pixel coperti, {incerti} incerti ({}% di una scena), {lontano} a più di mezzo passo, {passati} contati", ignota * 100.0 / giri as f32);
    assert!(visti > 300 * giri as u32 && ignota * 4.0 < giri as f32 && lontano * 20 < visti);
}

/// Dice di ogni pixel di un cubo dove cade sull'immagine, di quanto ci si sposta andando di lato e in giù, e quanto è rimpicciolita.
struct Dove(Lettura);
impl Fase for Dove {
    fn valori(&self) -> u32 {
        3
    }
    fn vertice<'a>(&self, v: &Vertice<'a>) -> ([F<'a>; 4], Vec<F<'a>>) {
        Cubo(self.0).vertice(v)
    }
    fn colore<'a>(&self, p: &Pixel<'a>) -> Tinta<'a> {
        let img = Vista::nota(p.g, p.mem, p.mem, p.costanti + 16, &Formato::RGBA8);
        let uv = |q: Punto<'a>| [p.valore(0, q), p.valore(1, q)];
        let qui = uv(p.qui);
        let [d, e] = p.accanto().map(|(q, verso)| (uv(q), verso)).map(|(q, verso)| [(q[0] - qui[0]) * verso, (q[1] - qui[1]) * verso]);
        let cambia = [d, e].map(|[u, v]| [u, v, p.g.k(0.0)]);
        let [_, lontana] = img.quale_livello(&Lettore::noto(self.0), &Domanda::nuova(p.g, qui, Some(Lontana::Cambia(cambia))));
        Tinta { colori: vec![[qui[0], qui[1], d[0], d[1]], [e[0], e[1], lontana, p.qui.q]], ..Default::default() }
    }
}

/// Immagini in prospettiva: dove cade ogni pixel, chi gli sta accanto, e il livello da leggere.
#[test]
fn in_prospettiva() {
    let mut b = Banco::nuovo(1 << 21, 1 << 23, true);
    let [w, h] = [320, 240];
    let come = Lettura { bordo: [Bordo::Ripete; 3], ..Lettura::default() };
    let uscita = Uscita::nuova(Formato { canali: [0, 32, 64, 96].map(|k| (k, 32)), numeri: Numeri::Float });
    let p = Programma::nuovo(&mut b.gpu, &Dove(come), &[uscita; 2], Modo::default()).unwrap();
    let (colori, fondo, passo) = ([1 << 19, 1 << 20], 1 << 18, w * h * 4);
    let mut s = seme(0x1357_2468_0f0f_a5a5);
    for giro in 0..12 {
        let m = matrice(fra(&mut s, -3.0, 3.0), fra(&mut s, -1.5, 1.5), fra(&mut s, 2.2, 9.0), w as f32 / h as f32);
        let mem = b.mem();
        mem[..16].copy_from_slice(&m.map(f32::to_bits));
        mem[16..CUBI as usize].copy_from_slice(&piana(1 << 16, [128, 64], 1, &Formato::RGBA8));
        mem[CUBI as usize] = 1;
        let v = cubo();
        v.iter().zip(&mut mem[CUBI as usize + 1..]).for_each(|(v, m)| *m = v.to_bits());
        colori.iter().for_each(|c| mem[*c as usize..][..passo as usize].fill(0));
        mem[fondo as usize..][..(w * h) as usize].fill(1.0f32.to_bits());
        let mut r = Registro::nuovo(Tela { larga: w, alta: h, colori: colori.to_vec(), fondo: Some(fondo), ..Tela::default() }, Misure::default());
        r.disegna(&p, &disegno(36, 0, [w, h]));
        r.chiudi();
        b.manda(&r);
        // Lo stesso, coi float a 64 bit: il triangolo più vicino, e i suoi pesi anche dove il pixel accanto ne esce.
        let vertici: Vec<([f32; 4], [f64; 2])> = v.chunks(6).map(|v| (core::array::from_fn(|r| m[r * 4] * v[0] + m[r * 4 + 1] * v[1] + m[r * 4 + 2] * v[2] + m[r * 4 + 3]), [v[3] as f64, v[4] as f64])).collect();
        let tri: Vec<_> = vertici.chunks(3).map(|v| (Tri::nuovo(&[v[0].0, v[1].0, v[2].0], [w as f32 / 2.0, h as f32 / 2.0, 1.0, w as f32 / 2.0, h as f32 / 2.0, 0.0]), [v[0].1, v[1].1, v[2].1])).collect();
        let mem = b.mem();
        let mut visti = 0;
        for (x, y) in (0..h).flat_map(|y| (0..w).map(move |x| (x, y))) {
            let posto = (((y / 8) * (w / 8) + x / 8) * 64 + y % 8 * 8 + x % 8) as usize;
            let avuto: [f64; 8] = core::array::from_fn(|k| f32::from_bits(mem[colori[k / 4] as usize + posto * 4 + k % 4]) as f64);
            let mut chi: Vec<_> = tri.iter().map(|t| (t.0.punto(centro(x, y)), t)).filter(|(p, _)| p.dentro).collect();
            chi.sort_by(|a, b| a.0.z.total_cmp(&b.0.z));
            let Some((_, (t, dove))) = chi.first() else {
                assert!(avuto == [0.0; 8], "giro {giro}: colore fuori dal cubo in {x} {y}");
                continue;
            };
            // Sullo spigolo due facce hanno la stessa profondità, e di taglio le distanze esplodono.
            if chi.get(1).is_some_and(|c| c.0.z - chi[0].0.z < 1e-4) {
                continue;
            }
            let uv = |x: u32, y: u32| -> [f64; 2] { let p = t.punto(centro(x, y)).pesi; core::array::from_fn(|k| (0..3).map(|j| p[j] * dove[j][k]).sum()) };
            let (qui, versi) = (uv(x, y), [x, y].map(|v| 1.0 - (v & 1) as f64 * 2.0));
            let [d, e] = [(uv(x ^ 1, y), versi[0]), (uv(x, y ^ 1), versi[1])].map(|(q, v)| [(q[0] - qui[0]) * v, (q[1] - qui[1]) * v]);
            let lungo = |d: [f64; 2]| (d[0] * 128.0).hypot(d[1] * 64.0);
            let vero = [qui[0], qui[1], d[0], d[1], e[0], e[1], lungo(d).max(lungo(e)).log2()];
            let largo = 2e-5 + lungo(d).max(lungo(e)) * 1e-5;
            assert!(avuto.iter().zip(vero).enumerate().all(|(k, (a, v))| (a - v).abs() < largo * if k == 6 { 100.0 } else { 1.0 }), "giro {giro} pixel {x} {y}: {avuto:?} invece di {vero:?}");
            visti += 1;
        }
        assert!(visti > 1000, "giro {giro}: solo {visti} pixel");
    }
}

/// Somma uno a ogni pixel che tocca.
struct Conta;
impl Fase for Conta {
    fn valori(&self) -> u32 {
        0
    }
    fn vertice<'a>(&self, v: &Vertice<'a>) -> ([F<'a>; 4], Vec<F<'a>>) {
        ([0, 1, 2, 3].map(|k| v.mem.at(v.costanti + v.indice * 4 + k).bits()), Vec::new())
    }
    fn colore<'a>(&self, p: &Pixel<'a>) -> Tinta<'a> {
        Tinta { colori: vec![[1.0, 0.0, 0.0, 0.0].map(|v: f32| p.g.k(v))], ..Default::default() }
    }
}

fn somma() -> Uscita {
    let voce = (Peso::Uno, Peso::Uno, Conto::Somma);
    Uscita { formato: Formato { canali: [(0, 32), (0, 0), (0, 0), (0, 0)], numeri: Numeri::Float }, miscela: Some(Miscela::Pesi([voce; 2])), maschera: 15 }
}
/// Quanti di questi triangoli toccano ogni campione, prima il primo di tutti i pixel. C'è un programma per quanti campioni ha un pixel.
fn una_volta(b: &mut Banco, p: &[Programma; 4], vertici: &[[f32; 4]], [w, h]: [u32; 2], lisci: u8) -> Vec<f32> {
    let (pixel, mem) = (w.div_ceil(8) * h.div_ceil(8) * 64, b.mem());
    vertici.iter().flatten().zip(mem.iter_mut()).for_each(|(v, m)| *m = v.to_bits());
    mem[IMMAGINE as usize..][..(pixel << lisci) as usize].fill(0);
    let mut r = Registro::nuovo(Tela { larga: w, alta: h, lisci, colori: vec![IMMAGINE], ..Tela::default() }, Misure::default());
    r.disegna(&p[lisci as usize], &disegno(vertici.len() as u32, 0, [w, h]));
    r.chiudi();
    b.manda(&r);
    (0..1 << lisci).flat_map(|s| b.immagine(IMMAGINE + pixel * s, w, h)).map(f32::from_bits).collect()
}
fn che_contano(b: &mut Banco) -> [Programma; 4] {
    [0, 1, 2, 3].map(|lisci| Programma::nuovo(&mut b.gpu, &Conta, &[somma()], Modo { lisci, ..Modo::default() }).unwrap())
}

/// Un colore dalle costanti, dove c'è anche, prima, quanti pixel ha colorato se li conta.
struct Timbro(bool);
impl Fase for Timbro {
    fn valori(&self) -> u32 {
        0
    }
    fn vertice<'a>(&self, v: &Vertice<'a>) -> ([F<'a>; 4], Vec<F<'a>>) {
        ([0, 1, 2, 3].map(|k| v.mem.at(v.costanti + 2 + v.indice * 4 + k).bits()), Vec::new())
    }
    fn colore<'a>(&self, p: &Pixel<'a>) -> Tinta<'a> {
        if self.0 {
            p.mem.atom(haiku_gpu::AtomOp::Add, p.costanti, 1);
        }
        Tinta { colori: vec![[p.mem.at(p.costanti + 1).bits(); 4]], ..Default::default() }
    }
    fn scrive(&self) -> bool {
        self.0
    }
}
/// Una scheda che non sa contare i blocchi li lancia tutti: quelli di troppo trovano i nomi della passata prima, e non devono farne niente.
#[test]
fn blocchi_di_troppo() {
    let mut b = Banco::nuovo(1 << 20, 1 << 22, true);
    b.gpu.plain = true;
    for conta in [false, true] {
        // Tutta la tela nel rosso, poi un quadrato in fondo nel verde.
        let (lato, mut r) = (64, Registro::nuovo(Tela { larga: 64, alta: 64, colori: vec![IMMAGINE], ..Tela::default() }, Misure::default()));
        b.mem()[IMMAGINE as usize..][..4096].fill(0);
        for (k, (maschera, da, tinta)) in [(1, -1.0f32, 1.0f32), (2, 0.5, 0.5)].into_iter().enumerate() {
            let costanti = k as u32 * 32;
            let angoli = [[da, da], [1.0, da], [1.0, 1.0], [da, da], [1.0, 1.0], [da, 1.0]].into_iter().flat_map(|[x, y]| [x, y, 0.5, 1.0]);
            let dati = [0.0, tinta].into_iter().chain(angoli).map(f32::to_bits);
            b.mem()[costanti as usize..].iter_mut().zip(dati).for_each(|(m, v)| *m = v);
            let p = Programma::nuovo(&mut b.gpu, &Timbro(conta), &[Uscita { formato: Formato::RGBA8, miscela: None, maschera }], Modo::default()).unwrap();
            r.disegna(&p, &disegno(6, costanti, [lato; 2]));
        }
        r.chiudi();
        b.manda(&r);
        let px = b.immagine(IMMAGINE, lato, lato);
        assert!((0..).zip(&px).all(|(n, v)| *v == if n % lato >= 48 && n / lato >= 48 { 0x80FF } else { 0xFF }));
        assert_eq!([b.mem()[0], b.mem()[32]], if conta { [4096, 256] } else { [0; 2] });
    }
}

/// Due triangoli per quadrato di una griglia con `n` nodi per riga, tagliato da una parte o dall'altra.
fn quadrati(s: &mut u64, nodi: &[[f32; 4]], n: usize) -> Vec<[f32; 4]> {
    let angoli = (0..nodi.len() - n).filter(|a| a % n != n - 1);
    angoli.flat_map(|a| if casuale(s) % 2 == 0 { [a, a + 1, a + n + 1, a, a + n + 1, a + n] } else { [a, a + 1, a + n, a + 1, a + n + 1, a + n] }.map(|k| nodi[k])).collect()
}

/// Un pavimento di triangoli che passa sotto e dietro a chi guarda: ogni campione ne tocca uno solo, senza fessure né doppioni.
#[test]
fn pavimenti() {
    let mut s = seme(0x4242_1111_9999_0007);
    let giri = giri(200);
    let mut b = Banco::nuovo(1 << 20, 1 << 22, true);
    let p = che_contano(&mut b);
    let (mut visti, mut storti) = (0, 0);
    for giro in 0..giri {
        let [w, h] = [128 + casuale(&mut s) % 128, 128 + casuale(&mut s) % 128];
        // Un piano a caso vicino a chi guarda, che sta nell'origine e guarda verso z.
        let mut asse = || [(); 3].map(|_| fra(&mut s, -1.0, 1.0) as f64);
        // Con due assi quasi uguali i triangoli sono fili: più sottili di un 256° di pixel si rovesciano, e si coprono davvero.
        let per = |a: [f64; 3], b: [f64; 3]| (0..3).map(|k| a[k] * b[k]).sum::<f64>();
        let (u, v) = std::iter::repeat_with(|| (asse(), asse())).find(|(u, v)| per(*u, *v).powi(2) < 0.95 * per(*u, *u) * per(*v, *v)).unwrap();
        let o = asse();
        // Dove la vista di un pixel tocca il piano, o + a·u + b·v = t·d: quanto è di taglio, e a, b, t.
        let det = |a: [f64; 3], b: [f64; 3], c: [f64; 3]| a[0] * (b[1] * c[2] - b[2] * c[1]) - b[0] * (a[1] * c[2] - a[2] * c[1]) + c[0] * (a[1] * b[2] - a[2] * b[1]);
        let vista = |x: f64, y: f64| [(x / w as f64 * 2.0 - 1.0) / 1.3, (y / h as f64 * 2.0 - 1.0) / 1.3, 1.0];
        let guarda = |x: f64, y: f64| {
            let (d, meno) = (vista(x, y).map(|v| -v), o.map(|v| -v));
            let giu = det(u, v, d);
            (giu.abs(), [det(meno, v, d), det(u, meno, d), det(u, v, meno)].map(|n| n / giu))
        };
        const LATO: usize = 7;
        let mut nodo = |i: usize, j: usize| {
            let sposta = |s: &mut u64, k: usize| if k == 0 || k == LATO { k as f64 } else { k as f64 + fra(s, -0.3, 0.3) as f64 };
            let (a, b) = (sposta(&mut s, i) * 6.0 - 21.0, sposta(&mut s, j) * 6.0 - 21.0);
            let mut q = [0, 1, 2].map(|k| o[k] + u[k] * a + v[k] * b);
            // Ogni tanto il vertice si mette proprio al centro del pixel più vicino: di tutti i triangoli intorno lo tiene uno solo.
            let [x, y] = [(0, w), (1, h)].map(|(k, lato)| ((q[k] * 1.3 / q[2] + 1.0) / 2.0 * lato as f64).floor() + 0.5);
            let (_, [a1, b1, t]) = guarda(x, y);
            if giro % 2 == 0 && t > 0.0 && a.abs().max(b.abs()) < 21.0 && (a - a1).abs().max((b - b1).abs()) < 1.0 {
                q = vista(x, y).map(|v| v * t);
            }
            [q[0] * 1.3, q[1] * 1.3, q[2] * 0.5, q[2]].map(|v| v as f32)
        };
        let nodi: Vec<[f32; 4]> = (0..=LATO).flat_map(|j| (0..=LATO).map(move |i| (i, j))).map(|(i, j)| nodo(i, j)).collect();
        let vertici = quadrati(&mut s, &nodi, LATO + 1);
        let lisci = (giro / 2 % 4) as u8;
        for (n, px) in una_volta(&mut b, &p, &vertici, [w, h], lisci).into_iter().enumerate() {
            let [x, y] = campioni(n as u32 % w, n as u32 / w % h, lisci)[n / (w * h) as usize].map(|v| v as f64 / 16.0);
            let (giu, [a, b, t]) = guarda(x, y);
            let bordo = 21.0 - a.abs().max(b.abs());
            // Vicino all'orizzonte, all'orlo o di taglio non si giura.
            if t.abs() < 0.05 || t.abs() > 1e3 || bordo.abs() < 0.3 || giu < 1e-3 {
                continue;
            }
            visti += 1;
            storti += (px != (t > 0.0 && bordo > 0.0) as u32 as f32) as u32;
        }
    }
    println!("{visti} campioni, {storti} con fessure o doppioni");
    assert!(storti * 1_000_000 < visti);
}

/// Un piano a quadretti coi lati dritti proprio sui centri dei pixel, piccoli o così grandi da non starci negli interi: ogni pixel è di
/// uno solo.
#[test]
fn quadretti() {
    let mut s = seme(0x2222_7777_0003_5151);
    let giri = giri(500);
    let mut b = Banco::nuovo(1 << 20, 1 << 22, true);
    let p = che_contano(&mut b);
    let lato = 128;
    for giro in 0..giri {
        let lontano = [10.0, 3000.0, 12_000.0, 100_000.0f32][giro % 4];
        let mut linee = || {
            let mut v: Vec<f32> = (0..5).map(|_| (casuale(&mut s) % 257) as f32 / 2.0).chain([-lontano, lontano + lato as f32]).collect();
            v.sort_by(f32::total_cmp);
            v
        };
        let (xs, ys) = (linee(), linee());
        let nodi: Vec<[f32; 4]> = ys.iter().flat_map(|y| xs.iter().map(move |x| [x / 64.0 - 1.0, y / 64.0 - 1.0, 0.5, 1.0])).map(|p| { let w = fra(&mut s, 0.5, 3.0); p.map(|v| v * w) }).collect();
        let n = xs.len();
        let vertici = quadrati(&mut s, &nodi, n);
        let px = una_volta(&mut b, &p, &vertici, [lato; 2], (giro / 4 % 4) as u8);
        let storti: Vec<_> = px.iter().enumerate().filter(|(_, v)| **v != 1.0).map(|(k, v)| (k as u32 % lato, k as u32 / lato, v)).collect();
        assert!(storti.is_empty(), "giro {giro}, {} campioni: {:?} fra {xs:?} e {ys:?}", storti.len(), &storti[..storti.len().min(5)]);
    }
}

/// Sette numeri per vertice: la posizione, e quanto è dentro a tre piani.
struct Tagliata;
impl Fase for Tagliata {
    fn valori(&self) -> u32 {
        3
    }
    fn vertice<'a>(&self, v: &Vertice<'a>) -> ([F<'a>; 4], Vec<F<'a>>) {
        let n = |k: u32| v.mem.at(v.costanti + v.indice * 7 + k).bits();
        ([0, 1, 2, 3].map(n), [4, 5, 6].map(n).to_vec())
    }
    fn colore<'a>(&self, p: &Pixel<'a>) -> Tinta<'a> {
        Conta.colore(p)
    }
    fn scarta(&self) -> bool {
        true
    }
    fn taglia<'a>(&self, p: &Pixel<'a>) -> Option<B<'a>> {
        Some(p.sotto_zero(0) | p.sotto_zero(1) | p.sotto_zero(2))
    }
}
/// Un quadrato tagliato da tre piani ha gli stessi pixel del triangolo coi lati su quei piani, anche se passano proprio sui centri.
#[test]
fn tagliati() {
    let mut s = seme(0x7A61_0000_1234_9999);
    let mut b = Banco::nuovo(1 << 20, 1 << 22, true);
    let (contano, tagliata) = (che_contano(&mut b), Programma::nuovo(&mut b.gpu, &Tagliata, &[somma()], Modo::default()).unwrap());
    const LATO: u32 = 40;
    for giro in 0..giri(500) {
        // Angoli su mezzi pixel.
        let mut mezzo = || (casuale(&mut s) % (2 * LATO + 1)) as f32 / 2.0;
        let t = [(); 3].map(|_| [mezzo(), mezzo()]);
        let oltre = |[a, b]: [[f32; 2]; 2], p: [f32; 2]| (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0]);
        let verso = oltre([t[0], t[1]], t[2]).signum();
        if verso == 0.0 {
            continue;
        }
        let clip = |p: [f32; 2]| [p[0] / LATO as f32 * 2.0 - 1.0, p[1] / LATO as f32 * 2.0 - 1.0, 0.5, 1.0];
        let intero = una_volta(&mut b, &contano, &t.map(clip), [LATO; 2], 0);
        let angoli = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]].map(|p: [f32; 2]| {
            let (p, w) = (p.map(|v| v * LATO as f32), fra(&mut s, 0.5, 3.0));
            let [x, y, z, _] = clip(p);
            let [d, e, f] = [[0, 1], [1, 2], [2, 0]].map(|l| oltre(l.map(|k| t[k]), p) * verso);
            [x, y, z, 1.0, d, e, f].map(|v| v * w)
        });
        let vertici = [0, 1, 2, 0, 2, 3].map(|k| angoli[k]);
        vertici.iter().flatten().zip(b.mem().iter_mut()).for_each(|(v, m)| *m = v.to_bits());
        b.mem()[IMMAGINE as usize..][..(LATO * LATO) as usize].fill(0);
        let mut r = Registro::nuovo(Tela { larga: LATO, alta: LATO, colori: vec![IMMAGINE], ..Tela::default() }, Misure::default());
        r.disegna(&tagliata, &disegno(6, 0, [LATO; 2]));
        r.chiudi();
        b.manda(&r);
        let tagli = b.immagine(IMMAGINE, LATO, LATO).into_iter().map(f32::from_bits);
        let diversi: Vec<_> = tagli.zip(intero).enumerate().filter(|(_, (a, b))| a != b).map(|(k, v)| (k as u32 % LATO, k as u32 / LATO, v)).collect();
        assert!(diversi.is_empty(), "giro {giro}, {t:?}: {} pixel, {:?}", diversi.len(), &diversi[..diversi.len().min(5)]);
    }
}
