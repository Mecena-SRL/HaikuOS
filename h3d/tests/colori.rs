//! Dai vertici ai colori: scene intere su una scheda finta, contro un disegnatore scritto a parte.
mod banco;
mod carta;
mod scene;

use banco::Banco;
use carta::{casuale, fra, Tri};
use h3d::formati::{Formato, Numeri};
use h3d::immagini::{Bordo, Domanda, Lettore, Lettura, Lontana, Vista};
use h3d::miscela::{Chi, Conto, Miscela, Peso, Uscita};
use h3d::programmi::*;
use h3d::quadro::*;
use scene::*;
use std::collections::HashMap;

/// Posizione e quattro numeri per vertice, e un passo di cui si sposta ogni istanza. Costanti: il passo (2), una tinta, i vertici.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct Prova {
    scarta: bool,
    tardi: bool,
    /// Rosso e verde si scambiano: un programma diverso che fa le stesse cose.
    gira: bool,
}
impl Prova {
    /// Da che numero viene ogni colore. Dietro, il blu è la tinta.
    fn quale(&self, k: usize) -> usize {
        if self.gira && k < 2 { 1 - k } else { k }
    }
}
impl Fase for Prova {
    fn valori(&self) -> u32 {
        4
    }
    fn vertice<'a>(&self, v: &Vertice<'a>) -> ([F<'a>; 4], Vec<F<'a>>) {
        let dato = |k: u32| v.mem.at(v.costanti + 3 + v.indice * 8 + k).bits::<f32>();
        let n = v.istanza.f() * dato(3);
        let passo = |k: u32| v.mem.at(v.costanti + k).bits::<f32>() * n;
        ([dato(0) + passo(0), dato(1) + passo(1), dato(2), dato(3)], [4, 5, 6, 7].map(dato).to_vec())
    }
    fn colore<'a>(&self, p: &Pixel<'a>) -> Tinta<'a> {
        let mut c = [0, 1, 2, 3].map(|k| p.valore(self.quale(k) as u32, p.qui));
        c[2] = p.davanti.sel(c[2], p.mem.at(p.costanti + 2).bits());
        Tinta {
            colori: vec![c, [c[3], c[0] * c[1], p.x.f() * 0.01, c[2] - c[0]]],
            scarta: self.scarta.then(|| c[0].lt(0.3)),
            fondo: self.tardi.then(|| ((p.x + p.y * 3) & 7).f() * 0.125),
        }
    }
    fn scarta(&self) -> bool {
        self.scarta
    }
    fn tardi(&self) -> bool {
        self.tardi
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
    /// La faccia davanti è quella che gira in senso orario?
    orario: bool,
    vertici: Vec<[f32; 8]>,
    indici: Vec<u32>,
}

/// Un pixel come dovrebbe venire.
#[derive(Clone)]
struct Px {
    colori: [[f64; 4]; 2],
    z: f64,
    /// Da che piano viene la profondità: due uguali danno la stessa.
    piano: usize,
    /// Di quanto può essere lontano, perché fra un tratto e l'altro i colori si arrotondano; e se non ci si può giurare.
    scarto: [f64; 2],
    coperto: bool,
    incerto: bool,
}

fn curva(c: f64) -> f64 {
    if c < 0.0031308 { c * 12.92 } else { c.powf(1.0 / 2.4) * 1.055 - 0.055 }
}
fn lineare(c: f64) -> f64 {
    if c < 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
}
fn mescola(u: &Uscita, s: [f64; 4], d: [f64; 4], f: [f32; 4]) -> [f64; 4] {
    let v = match u.miscela {
        None => s,
        Some(m) => {
            let (s, f) = (s.map(|v| v.clamp(0.0, 1.0)), f.map(|v| (v as f64).clamp(0.0, 1.0)));
            core::array::from_fn(|k| {
                let (a, b, conto) = m.0[(k == 3) as usize];
                let di = |c| match c {
                    Chi::Nuovo => s,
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
    let pesi = u.miscela.is_some_and(|m| m.0.iter().any(|v| sotto(v.0) || sotto(v.1)));
    (1 + pesi as u32) as f64
}

/// Un pixel e un triangolo per volta, nell'ordine in cui arrivano.
fn atteso(colpi: &[Colpo], [w, h]: [u32; 2], sfondo: [f64; 4]) -> Vec<Px> {
    let mut fuori = vec![Px { colori: [sfondo; 2], z: 1.0, piano: usize::MAX, scarto: [0.0; 2], coperto: false, incerto: false }; (w * h) as usize];
    let mut piani = HashMap::new();
    for c in colpi {
        let ([x, y, lx, ly], [a, b]) = (c.d.vista, c.d.limiti);
        let vista = [lx / 2.0, ly / 2.0, b - a, x + lx / 2.0, y + ly / 2.0, a];
        // Quanto è dentro la vista il centro di un pixel: fuori non si disegna.
        let lato = |p: u32, da: f32, lungo: f32| {
            let q = p as f64 + 0.5 - da as f64;
            q.min(lungo as f64 - q)
        };
        let dentro = |px: u32, py: u32| lato(px, x, lx).min(lato(py, y, ly));
        for (i, t) in (0..c.d.istanze).flat_map(|i| (0..c.d.triangoli).map(move |t| (i, t))) {
            let quali = match c.d.fila {
                Fila::Sciolti => [3 * t, 3 * t + 1, 3 * t + 2],
                Fila::Striscia if t % 2 == 1 => [t, t + 2, t + 1],
                Fila::Striscia => [t, t + 1, t + 2],
                Fila::Ventaglio => [t + 1, t + 2, 0],
            };
            let v = quali.map(|k| &c.vertici[if c.d.indici.is_some() { c.indici[k as usize] } else { k }.wrapping_add_signed(c.d.vertice) as usize]);
            let n = (c.d.prima_istanza + i) as f32;
            let posti = v.map(|v| [v[0] + c.passo[0] * (n * v[3]), v[1] + c.passo[1] * (n * v[3]), v[2], v[3]]);
            let tri = Tri::nuovo(&posti, vista);
            if tri.gira() == 0.0 || c.d.facce & if tri.gira() > 0.0 { 1 } else { 2 } != 0 {
                continue;
            }
            let quanti = piani.len();
            let piano = *piani.entry((posti.map(|p| p.map(f32::to_bits)), vista.map(f32::to_bits))).or_insert(quanti);
            let [x0, y0, lx, ly] = c.d.forbici;
            for (x, y) in (y0..(y0 + ly).min(h)).flat_map(|y| (x0..(x0 + lx).min(w)).map(move |x| (x, y))) {
                let (p, bordo) = (tri.punto(x, y), dentro(x, y));
                if !p.dentro && !p.incerto || bordo < -0.004 {
                    continue;
                }
                let px = &mut fuori[(y * w + x) as usize];
                let vicino = |a: f64, b: f32| (a - b as f64).abs() < 1e-5;
                let (sotto, sopra) = (a.min(b), a.max(b));
                if !vicino(p.z, a) && !vicino(p.z, b) && !(sotto as f64..=sopra as f64).contains(&p.z) {
                    continue;
                }
                let mut val: [f64; 4] = core::array::from_fn(|k| (0..3).map(|j| p.pesi[j] * v[j][4 + c.prova.quale(k)] as f64).sum());
                if (tri.gira() > 0.0) != c.orario {
                    val[2] = c.tinta as f64;
                }
                let (z, piano) = if c.prova.tardi { (((x + 3 * y) & 7) as f64 * 0.125, 1 << 30 | (x + 3 * y) as usize & 7) } else { (p.z, piano) };
                let come = if piano == px.piano { 2 } else if z < px.z { 1 } else { 4 };
                let incerto = p.incerto || bordo < 0.004 || vicino(p.z, a) || vicino(p.z, b) || piano != px.piano && (z - px.z).abs() < 2e-5 || c.prova.scarta && (val[0] - 0.3).abs() < 1e-4;
                px.incerto |= incerto;
                if c.d.passa & come == 0 || c.prova.scarta && val[0] < 0.3 {
                    continue;
                }
                if c.d.scrive {
                    (px.z, px.piano) = (z, piano);
                }
                let due = [val, [val[3], val[0] * val[1], x as f64 * 0.01, val[2] - val[0]]];
                for (((u, s), d), largo) in c.uscite.iter().zip(due).zip(&mut px.colori).zip(&mut px.scarto) {
                    // Ciò che c'era può essere stato arrotondato, se è di un tratto prima.
                    let prima = *largo + d.iter().map(|v| mezzo_passo(&u.formato, *v)).fold(0.0, f64::max);
                    *largo = if u.miscela.is_some() || u.maschera != 15 { prima * quanto_cresce(u) } else { 0.0 };
                    *d = mescola(u, s, *d, c.d.fisso);
                }
                px.coperto = true;
            }
        }
    }
    fuori
}

const PESI: [Peso; 15] = [
    Peso::Zero, Peso::Uno, Peso::Satura,
    Peso::Colore(Chi::Nuovo), Peso::Colore(Chi::Sotto), Peso::Colore(Chi::Fisso),
    Peso::MenoColore(Chi::Nuovo), Peso::MenoColore(Chi::Sotto), Peso::MenoColore(Chi::Fisso),
    Peso::Alfa(Chi::Nuovo), Peso::Alfa(Chi::Sotto), Peso::Alfa(Chi::Fisso),
    Peso::MenoAlfa(Chi::Nuovo), Peso::MenoAlfa(Chi::Sotto), Peso::MenoAlfa(Chi::Fisso),
];
const CONTI: [Conto; 5] = [Conto::Somma, Conto::Meno, Conto::Contro, Conto::Minimo, Conto::Massimo];
const FORMATI: [Formato; 3] = [Formato::RGBA8, Formato::BGRA8, Formato::RGBA8_SRGB];
const SFONDO: u32 = 0xB060_A020;
const IMMAGINE: u32 = 1 << 16;

fn colpo(s: &mut u64, [w, h]: [u32; 2], formati: &[Formato]) -> Colpo {
    let uno = |s: &mut u64, n: u32| casuale(s) % n == 0;
    let (triangoli, fila) = (1 + casuale(s) % 12, [Fila::Sciolti, Fila::Striscia, Fila::Ventaglio][casuale(s) as usize % 3]);
    let servono = if fila == Fila::Sciolti { triangoli * 3 } else { triangoli + 2 };
    let larghi = [0, 1, 2, 4][casuale(s) as usize % 4];
    let vertice = if larghi == 0 { casuale(s) % 4 } else { casuale(s) % 7 } as i32 - if larghi == 0 { 0 } else { 3 };
    let quanti = if larghi == 0 { servono + vertice as u32 } else { 4 + casuale(s) % 30 };
    let grande = [0.15, 0.6, 1.5][casuale(s) as usize % 3];
    let centro = [fra(s, -0.7, 0.7), fra(s, -0.7, 0.7), fra(s, 0.1, 0.9)];
    let vertici = (0..quanti)
        .map(|_| {
            let w = if uno(s, 2) { 1.0 } else { fra(s, 0.3, 4.0) };
            let p = [centro[0] + fra(s, -grande, grande), centro[1] + fra(s, -grande, grande), centro[2] + fra(s, -0.2, 0.2), 1.0].map(|v| v * w);
            [p[0], p[1], p[2], p[3], fra(s, -0.1, 1.1), fra(s, -0.1, 1.1), fra(s, -0.1, 1.1), fra(s, 0.0, 1.0)]
        })
        .collect();
    let primo = (-vertice).max(0) as u32;
    let indici = (0..if larghi == 0 { 0 } else { servono }).map(|_| primo + casuale(s) % (quanti - vertice.max(0) as u32 - primo)).collect();
    let (prova, tutto, orario) = (Prova { scarta: uno(s, 4), tardi: uno(s, 5), gira: uno(s, 2) }, uno(s, 2), uno(s, 2));
    let uscite = formati
        .iter()
        .map(|f| {
            let voce = |s: &mut u64| (PESI[casuale(s) as usize % 15], PESI[casuale(s) as usize % 15], CONTI[casuale(s) as usize % 5]);
            let miscela = match casuale(s) % 4 {
                0 | 1 => None,
                2 => Some(Miscela::VETRO),
                _ => Some(Miscela([voce(s), voce(s)])),
            };
            Uscita { formato: *f, miscela, maschera: [15, 15, 7, casuale(s) as u8 & 15, 0][casuale(s) as usize % 5] }
        })
        .collect();
    Colpo {
        prova,
        uscite,
        d: Disegno {
            fila,
            istanze: 1 + casuale(s) % 4,
            prima_istanza: casuale(s) % 2,
            vertice,
            indici: (larghi > 0).then_some((0, larghi)),
            vista: if tutto { [0.0, 0.0, w as f32, h as f32] } else { [fra(s, 0.0, 20.0), fra(s, 0.0, 20.0), fra(s, 30.0, w as f32), fra(s, 30.0, h as f32)] },
            limiti: [[0.0, 1.0], [1.0, 0.0], [0.2, 0.7]][casuale(s) as usize % 3],
            forbici: if uno(s, 2) { [0, 0, w, h] } else { [casuale(s) % w, casuale(s) % h, casuale(s) % 80, casuale(s) % 80] },
            facce: facce(uno(s, 4), uno(s, 4), orario),
            passa: if uno(s, 2) { 1 } else { 1 + casuale(s) % 7 },
            scrive: !uno(s, 4),
            fisso: [(); 4].map(|_| fra(s, -0.2, 1.2)),
            ..disegno(triangoli, 0, [w, h])
        },
        passo: [fra(s, -0.3, 0.3), fra(s, -0.3, 0.3)],
        tinta: fra(s, 0.0, 1.0),
        orario,
        vertici,
        indici,
    }
}

/// Mette i dati dei disegni nella memoria dell'app, li disegna e ridà le due immagini.
fn dipingi(b: &mut Banco, colpi: &mut [Colpo], [w, h]: [u32; 2], uscite: usize, misure: Misure) -> Vec<Vec<u32>> {
    let pixel = w.div_ceil(8).max(2) * h.div_ceil(8) * 64;
    let fondo = IMMAGINE + pixel * 2;
    let mut da = 0;
    let mem = b.mem();
    for c in colpi.iter_mut() {
        c.d.costanti = da;
        let dati: Vec<u32> = c.passo.iter().chain([&c.tinta]).chain(c.vertici.iter().flatten()).map(|v| v.to_bits()).collect();
        mem[da as usize..][..dati.len()].copy_from_slice(&dati);
        da += dati.len() as u32;
        if let Some((_, larghi)) = c.d.indici {
            // Non per forza dall'inizio di una parola.
            let byte = da * 4 + 4 - larghi;
            c.d.indici = Some((byte, larghi));
            mem[da as usize..][..c.indici.len() + 2].fill(0);
            for (k, i) in c.indici.iter().enumerate() {
                let b = byte + k as u32 * larghi;
                mem[b as usize / 4] |= i << (b % 4 * 8);
            }
            da += c.indici.len() as u32 + 2;
        }
    }
    assert!(da < IMMAGINE);
    mem[IMMAGINE as usize..][..pixel as usize * 2].fill(SFONDO);
    mem[fondo as usize..][..pixel as usize].fill(1.0f32.to_bits());
    let mut r = Registro::nuovo(Tela { larga: w, alta: h, colori: (0..uscite as u32).map(|k| IMMAGINE + pixel * k).collect(), fondo: Some(fondo) }, misure);
    let mut programmi: Vec<(&Colpo, Programma)> = Vec::new();
    for c in colpi.iter() {
        let suo = programmi.iter().position(|(p, _)| (p.prova, &p.uscite) == (c.prova, &c.uscite)).unwrap_or_else(|| {
            programmi.push((c, Programma::nuovo(&mut b.gpu, &c.prova, &c.uscite).unwrap()));
            programmi.len() - 1
        });
        r.disegna(&programmi[suo].1, &c.d);
    }
    r.chiudi();
    b.manda(&r);
    programmi.into_iter().for_each(|p| p.1.libera(&mut b.gpu));
    (0..uscite as u32).map(|k| b.immagine(IMMAGINE + pixel * k, w, h)).collect()
}

/// Ogni modo di dare i vertici, ogni prova di profondità, ogni mescolanza, pixel buttati, in tratti piccoli e grandi.
#[test]
fn scene_a_caso() {
    let mut s = 0x0bad_cafe_1234_5678;
    let giri = std::env::var("GIRI").map_or(200, |g| g.parse().unwrap());
    let [mut b, mut lento] = [true, false].map(|svelto| Banco::nuovo(1 << 18, 1 << 23, svelto));
    let (mut visti, mut incerti, mut lontano) = (0, 0, 0);
    for giro in 0..giri {
        let lati = [20 + casuale(&mut s) % 90, 20 + casuale(&mut s) % 90];
        let formati: Vec<Formato> = (0..1 + giro % 2).map(|_| FORMATI[casuale(&mut s) as usize % 3]).collect();
        let mut colpi: Vec<Colpo> = Vec::new();
        for _ in 0..1 + casuale(&mut s) % 5 {
            let mut c = colpo(&mut s, lati, &formati);
            if let Some(p) = colpi.last_mut() {
                match casuale(&mut s) % 7 {
                    // Gli stessi triangoli una seconda volta: le profondità sono uguali.
                    0 | 1 => c = Colpo { prova: c.prova, uscite: c.uscite, d: Disegno { passa: c.d.passa, scrive: c.d.scrive, fisso: c.d.fisso, ..p.d.clone() }, ..p.clone() },
                    // Gli stessi triangoli, tutti opachi, che riscrivono solo una parte dei valori.
                    5 => {
                        let uscite = c.uscite.iter().map(|u| Uscita { miscela: None, ..*u }).collect();
                        c = Colpo { prova: Prova { scarta: false, tardi: false, ..c.prova }, uscite, d: Disegno { passa: 7, ..p.d.clone() }, ..p.clone() };
                    }
                    // Lo stesso programma con un altro colore fisso, o il contrario.
                    2 => {
                        p.uscite.iter_mut().for_each(|u| u.miscela = Some(Miscela([(Peso::Colore(Chi::Fisso), Peso::MenoColore(Chi::Fisso), Conto::Somma); 2])));
                        c = Colpo { d: Disegno { fisso: c.d.fisso, passa: 7, ..p.d.clone() }, ..p.clone() };
                    }
                    3 => c.d.fisso = p.d.fisso,
                    // Un altro programma che scrive le stesse cose.
                    4 => (c.prova, c.uscite) = (Prova { gira: !p.prova.gira, ..p.prova }, p.uscite.clone()),
                    _ => {}
                }
            }
            colpi.push(c);
        }
        let misure = if giro % 3 == 0 { Misure::default() } else { Misure { triangoli: 1 + casuale(&mut s) % 40, angoli: 24 * (1 + casuale(&mut s) % 40) } };
        let avuto = dipingi(&mut b, &mut colpi, lati, formati.len(), misure);
        // Un'operazione per volta, senza compilare: gli stessi bit.
        if giro % 20 == 0 {
            assert!(dipingi(&mut lento, &mut colpi, lati, formati.len(), misure) == avuto, "giro {giro}: il compilatore disegna altro");
        }
        for (k, f) in formati.iter().enumerate() {
            let di = |w: u32| -> [f64; 4] { f.canali.map(|c| (w >> c.0 & 255) as f64) };
            let vero = |v: [f64; 4], e: f64| -> [f64; 4] { core::array::from_fn(|k| if k < 3 && *f == Formato::RGBA8_SRGB { curva(v[k] + e) } else { v[k] + e } * 255.0) };
            let sfondo: [f64; 4] = di(SFONDO).map(|v| v / 255.0);
            let sfondo = core::array::from_fn(|k| if k < 3 && *f == Formato::RGBA8_SRGB { lineare(sfondo[k]) } else { sfondo[k] });
            // Le due immagini hanno formati diversi: ognuna parte dal suo sfondo.
            for (n, (px, w)) in atteso(&colpi, lati, sfondo).iter().zip(&avuto[k]).enumerate() {
                visti += px.coperto as u32;
                incerti += px.incerto as u32;
                let (ha, vuole) = (di(*w), [-px.scarto[k], 0.0, px.scarto[k]].map(|e| vero(px.colori[k], e)));
                if !px.incerto {
                    // Mezzo passo, e il decimo che la curva di sRGB può sbagliare.
                    let mezzo = if *f == Formato::RGBA8_SRGB { 0.6 } else { 0.51 };
                    lontano += ha.iter().zip(&vuole[1]).any(|(a, b)| (a - b).abs() > mezzo) as u32;
                    let qui = [n as u32 % lati[0], n as u32 / lati[0]];
                    let bene = (0..4).all(|c| ha[c] >= vuole[0][c] - 0.6 && ha[c] <= vuole[2][c] + 0.6);
                    assert!(bene, "giro {giro} immagine {k} pixel {qui:?}: {ha:?} fuori da {vuole:?}");
                }
            }
        }
    }
    println!("{visti} pixel coperti, {incerti} incerti, {lontano} a più di mezzo passo");
    assert!(visti > 300 * giri as u32 && incerti * 20 < visti && lontano * 20 < visti);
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
    let p = Programma::nuovo(&mut b.gpu, &Dove(come), &[uscita; 2]).unwrap();
    let (colori, fondo, passo) = ([1 << 19, 1 << 20], 1 << 18, w * h * 4);
    let mut s = 0x1357_2468_0f0f_a5a5;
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
        let mut r = Registro::nuovo(Tela { larga: w, alta: h, colori: colori.to_vec(), fondo: Some(fondo) }, Misure::default());
        r.disegna(&p, &disegno(12, 0, [w, h]));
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
            let mut chi: Vec<_> = tri.iter().map(|t| (t.0.punto(x, y), t)).filter(|(p, _)| p.dentro).collect();
            chi.sort_by(|a, b| a.0.z.total_cmp(&b.0.z));
            let Some((_, (t, dove))) = chi.first() else {
                assert!(avuto == [0.0; 8], "giro {giro}: colore fuori dal cubo in {x} {y}");
                continue;
            };
            // Sullo spigolo due facce hanno la stessa profondità, e di taglio le distanze esplodono.
            if chi.get(1).is_some_and(|c| c.0.z - chi[0].0.z < 1e-4) {
                continue;
            }
            let uv = |x: u32, y: u32| -> [f64; 2] { let p = t.punto(x, y).pesi; core::array::from_fn(|k| (0..3).map(|j| p[j] * dove[j][k]).sum()) };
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
    Uscita { formato: Formato { canali: [(0, 32), (0, 0), (0, 0), (0, 0)], numeri: Numeri::Float }, miscela: Some(Miscela([voce; 2])), maschera: 15 }
}
/// Quanti di questi triangoli toccano ogni pixel.
fn una_volta(b: &mut Banco, p: &Programma, vertici: &[[f32; 4]], [w, h]: [u32; 2]) -> Vec<f32> {
    let (pixel, mem) = (w.div_ceil(8) * h.div_ceil(8) * 64, b.mem());
    vertici.iter().flatten().zip(mem.iter_mut()).for_each(|(v, m)| *m = v.to_bits());
    mem[IMMAGINE as usize..][..pixel as usize].fill(0);
    let mut r = Registro::nuovo(Tela { larga: w, alta: h, colori: vec![IMMAGINE], fondo: None }, Misure::default());
    r.disegna(p, &disegno(vertici.len() as u32 / 3, 0, [w, h]));
    r.chiudi();
    b.manda(&r);
    b.immagine(IMMAGINE, w, h).into_iter().map(f32::from_bits).collect()
}

/// Due triangoli per quadrato di una griglia con `n` nodi per riga, tagliato da una parte o dall'altra.
fn quadrati(s: &mut u64, nodi: &[[f32; 4]], n: usize) -> Vec<[f32; 4]> {
    let angoli = (0..nodi.len() - n).filter(|a| a % n != n - 1);
    angoli.flat_map(|a| if casuale(s) % 2 == 0 { [a, a + 1, a + n + 1, a, a + n + 1, a + n] } else { [a, a + 1, a + n, a + 1, a + n + 1, a + n] }.map(|k| nodi[k])).collect()
}

/// Un pavimento di triangoli che passa sotto e dietro a chi guarda: ogni pixel ne tocca uno solo, senza fessure né doppioni.
#[test]
fn pavimenti() {
    let mut s = 0x4242_1111_9999_0007;
    let giri = std::env::var("GIRI").map_or(200, |g| g.parse().unwrap());
    let mut b = Banco::nuovo(1 << 18, 1 << 22, true);
    let p = Programma::nuovo(&mut b.gpu, &Conta, &[somma()]).unwrap();
    let (mut visti, mut storti) = (0, 0);
    for giro in 0..giri {
        let [w, h] = [128 + casuale(&mut s) % 128, 128 + casuale(&mut s) % 128];
        // Un piano a caso vicino a chi guarda, che sta nell'origine e guarda verso z.
        let mut asse = || [(); 3].map(|_| fra(&mut s, -1.0, 1.0) as f64);
        let (u, v, o) = (asse(), asse(), asse());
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
        for (n, px) in una_volta(&mut b, &p, &vertici, [w, h]).into_iter().enumerate() {
            let (giu, [a, b, t]) = guarda((n as u32 % w) as f64 + 0.5, (n as u32 / w) as f64 + 0.5);
            let bordo = 21.0 - a.abs().max(b.abs());
            // Vicino all'orizzonte, all'orlo o di taglio non si giura.
            if t.abs() < 0.05 || t.abs() > 1e3 || bordo.abs() < 0.3 || giu < 1e-3 {
                continue;
            }
            visti += 1;
            storti += (px != (t > 0.0 && bordo > 0.0) as u32 as f32) as u32;
        }
    }
    println!("{visti} pixel, {storti} con fessure o doppioni");
    assert!(storti * 1_000_000 < visti);
}

/// Un piano a quadretti coi lati dritti proprio sui centri dei pixel, piccoli o così grandi da non starci negli interi: ogni pixel è di
/// uno solo.
#[test]
fn quadretti() {
    let mut s = 0x2222_7777_0003_5151;
    let giri = std::env::var("GIRI").map_or(500, |g| g.parse().unwrap());
    let mut b = Banco::nuovo(1 << 18, 1 << 22, true);
    let p = Programma::nuovo(&mut b.gpu, &Conta, &[somma()]).unwrap();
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
        let px = una_volta(&mut b, &p, &vertici, [lato; 2]);
        let storti: Vec<_> = px.iter().enumerate().filter(|(_, v)| **v != 1.0).map(|(k, v)| (k as u32 % lato, k as u32 / lato, v)).collect();
        assert!(storti.is_empty(), "giro {giro}, {} pixel: {:?} fra {xs:?} e {ys:?}", storti.len(), &storti[..storti.len().min(5)]);
    }
}
