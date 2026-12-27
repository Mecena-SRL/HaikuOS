//! Chi si vede in ogni pixel, contro un disegnatore scritto a parte con numeri interi a 64 bit.
mod carta;
#[path = "../../hgpu/tests/exec/mod.rs"]
mod exec;

use carta::{casuale, fra, Tri, P4};
use exec::Exec;
use h3d::programmi::*;
use haiku_gpu::{cpu, typed::Shader};

struct Disegno {
    v: Vec<[P4; 3]>,
    facce: u32,
    segni: u32,
    forbici: [u32; 4],
}

struct Scena {
    larga: u32,
    alta: u32,
    d: Vec<Disegno>,
}

struct Mano {
    prepara: Shader,
    vede: Shader,
    svelti: Option<[Exec; 2]>,
}
impl Mano {
    fn nuova(svelta: bool) -> Self {
        let (prepara, vede) = (triangoli(false), visibile(Modo::default()));
        let livello = exec::levels().last().unwrap();
        let svelti = svelta.then(|| [&prepara, &vede].map(|p| Exec::new(p.code().unwrap(), livello)));
        Mano { prepara, vede, svelti }
    }
    fn lancia(&self, quale: usize, params: &[u32], bufs: &mut [&mut [u32]], fili: u32) {
        match &self.svelti {
            Some(e) => e[quale].run(params, bufs, 0, fili).unwrap(),
            None => cpu::run_code([&self.prepara, &self.vede][quale].code().unwrap(), params, bufs, fili).unwrap(),
        }
    }

    /// Per ogni pixel il numero del triangolo che si vede, da 1, e la sua profondità.
    fn disegna(&self, s: &Scena) -> (Vec<u32>, Vec<f32>) {
        let (largo, alto) = (s.larga.div_ceil(8).max(2), s.alta.div_ceil(8));
        let riga = largo.div_ceil(8);
        let quanti: u32 = s.d.iter().map(|d| d.v.len() as u32).sum();
        let passo = 1 + 64 * quanti.div_ceil(FINESTRA);
        let mut disegni = vec![0u32; s.d.len() * DISEGNO as usize];
        let mut angoli = vec![0u32; quanti as usize * 12];
        let mut pronti = vec![0u32; (quanti * TRI) as usize];
        let mut maschere = vec![0u32; (riga * alto.div_ceil(8) * passo) as usize];
        let mut primo = 0;
        for (k, d) in s.d.iter().enumerate() {
            let p = &mut disegni[k * DISEGNO as usize..];
            let mut metti = |a: u32, v: &[u32]| p[a as usize..][..v.len()].copy_from_slice(v);
            metti(TRIANGOLI, &[d.v.len() as u32, 4, primo * 12, primo]);
            let (w, h) = (s.larga as f32 / 2.0, s.alta as f32 / 2.0);
            metti(VISTA, &[w, h, 1.0, w, h, 0.0, 0.0, 1.0].map(f32::to_bits));
            metti(FORBICI, &[d.forbici[0] | d.forbici[1] << 16, d.forbici[2].min(largo * 8 - 1) | d.forbici[3].min(alto * 8 - 1) << 16 | G]);
            metti(FACCE, &[d.facce, d.segni | k as u32, 1 << 16]);
            for (t, v) in d.v.iter().enumerate() {
                let a = (primo as usize + t) * 12;
                v.iter().flatten().zip(&mut angoli[a..a + 12]).for_each(|(v, a)| *a = v.to_bits());
            }
            self.lancia(0, &[k as u32 * DISEGNO, riga, passo], &mut [&mut disegni, &mut angoli, &mut pronti, &mut maschere], d.v.len() as u32);
            primo += d.v.len() as u32;
        }
        let n = (largo * alto * 64) as usize;
        let (mut chi, mut fondo) = (vec![0u32; n], vec![1.0f32.to_bits(); n]);
        let [m, sc] = inverso(largo);
        self.lancia(1, &[largo, m, sc, riga, passo, 0, !0, !0], &mut [&mut pronti, &mut maschere, &mut chi, &mut fondo], n as u32);
        let posto = |x: u32, y: u32| (((y / 8) * largo + x / 8) * 64 + y % 8 * 8 + x % 8) as usize;
        let tutti = || (0..s.alta).flat_map(|y| (0..s.larga).map(move |x| (x, y))).map(|(x, y)| posto(x, y));
        (tutti().map(|p| if chi[p] == 0 { 0 } else { (chi[p] & 0xFFFF) + 1 }).collect(), tutti().map(|p| f32::from_bits(fondo[p])).collect())
    }
}

/// Lo stesso, un pixel e un triangolo per volta: chi si vede, a che profondità, e se è un pixel su cui non si può giurare.
fn atteso(s: &Scena) -> Vec<(u32, f64, bool)> {
    let mut fuori = vec![(0, 1.0, false); (s.larga * s.alta) as usize];
    let (w, h) = (s.larga as f32 / 2.0, s.alta as f32 / 2.0);
    let tutti = s.d.iter().flat_map(|d| d.v.iter().map(move |v| (d, v)));
    for (numero, (d, v)) in (1..).zip(tutti) {
        let t = Tri::nuovo(v, [w, h, 1.0, w, h, 0.0]);
        if t.gira() == 0.0 || d.facce & if t.gira() > 0.0 { 1 } else { 2 } != 0 {
            continue;
        }
        for (x, y) in (d.forbici[1]..=d.forbici[3].min(s.alta - 1)).flat_map(|y| (d.forbici[0]..=d.forbici[2].min(s.larga - 1)).map(move |x| (x, y))) {
            let p = t.punto(x, y);
            let incerto = p.incerto || p.dentro && (p.z.abs() < 1e-5 || (p.z - 1.0).abs() < 1e-5);
            let c = &mut fuori[(y * s.larga + x) as usize];
            c.2 |= (p.dentro || incerto) && (p.z - c.1).abs() < 2e-5 || incerto && p.z < c.1 + 1e-4;
            let come = if p.z < c.1 { 1 } else if p.z == c.1 { 2 } else { 4 };
            if p.dentro && (0.0..=1.0).contains(&p.z) && d.segni >> PASSA & come != 0 {
                c.0 = numero;
                if d.segni & SCRIVE != 0 {
                    c.1 = p.z;
                }
            }
        }
    }
    fuori
}

fn controlla(m: &Mano, s: &Scena, nome: &str) -> usize {
    let (chi, _) = m.disegna(s);
    let vero = atteso(s);
    let mut incerti = 0;
    for (n, (a, b)) in chi.iter().zip(&vero).enumerate() {
        incerti += b.2 as usize;
        assert!(*a == b.0 || b.2, "{nome}: pixel {} {}, si vede {a} invece di {} (z {})", n as u32 % s.larga, n as u32 / s.larga, b.0, b.1);
    }
    assert!(incerti * 50 < vero.len(), "{nome}: {incerti} pixel incerti");
    vero.iter().filter(|v| v.0 != 0).count()
}

const TUTTO: [u32; 4] = [0, 0, 0x7FFF, 0x7FFF];
const OPACO: u32 = 1 << PASSA | SCRIVE;

#[test]
fn triangoli_a_caso() {
    let (lento, svelto) = (Mano::nuova(false), Mano::nuova(true));
    let mut s = 0x1234_5678_9abc_def1;
    let giri = std::env::var("GIRI").map_or(60, |g| g.parse().unwrap());
    let mut pieni = 0;
    for giro in 0..giri {
        let (larga, alta) = (17 + casuale(&mut s) % 180, 9 + casuale(&mut s) % 150);
        let misura = [0.02, 0.1, 0.5, 2.0][giro % 4];
        let d = (0..1 + casuale(&mut s) % 3)
            .map(|_| {
                let v = (0..1 + casuale(&mut s) % 40)
                    .map(|_| {
                        let c = [fra(&mut s, -1.1, 1.1), fra(&mut s, -1.1, 1.1), fra(&mut s, 0.05, 0.95)];
                        [(); 3].map(|_| {
                            let w = if giro % 3 == 0 { 1.0 } else { fra(&mut s, 0.2, 5.0) };
                            let mut p = [c[0] + fra(&mut s, -misura, misura), c[1] + fra(&mut s, -misura, misura), c[2] + fra(&mut s, -0.2, 0.2), 1.0];
                            // Ogni tanto su mezzi pixel: tanti lati passano proprio per i centri.
                            if giro % 5 == 0 {
                                (p[0], p[1]) = ((p[0] * larga as f32).round() / larga as f32, (p[1] * alta as f32).round() / alta as f32);
                            }
                            p.map(|v| v * w)
                        })
                    })
                    .collect();
                let forbici = if casuale(&mut s) % 3 == 0 { [casuale(&mut s) % larga, casuale(&mut s) % alta, casuale(&mut s) % larga, casuale(&mut s) % alta] } else { TUTTO };
                let taglio = if forbici == TUTTO { 0 } else { TAGLIO };
                Disegno { v, facce: facce(casuale(&mut s) % 5 == 0, casuale(&mut s) % 2 == 0, casuale(&mut s) % 2 == 0), segni: (1 + casuale(&mut s) % 7) << PASSA | casuale(&mut s) % 2 * SCRIVE | taglio, forbici }
            })
            .collect();
        let scena = Scena { larga, alta, d };
        pieni += controlla(&svelto, &scena, &format!("giro {giro}"));
        if giro % 10 == 0 {
            assert_eq!(lento.disegna(&scena).0, svelto.disegna(&scena).0);
        }
    }
    println!("{} pixel coperti", pieni);
}

/// Più triangoli di quanti ne stiano in una finestra della maschera, tutti sulle stesse tessere.
#[test]
fn a_migliaia() {
    let (lento, svelto) = (Mano::nuova(false), Mano::nuova(true));
    let mut s = 0x0f1e_2d3c_4b5a_6978;
    for quanti in [1500, 2049, 5000, 9000] {
        let d = [(quanti / 3, 0.5), (quanti - quanti / 3, 1.0)].map(|(n, in_piu)| {
            let mut punto = |c: [f32; 3], misura: f32| [c[0] + fra(&mut s, -misura, misura), c[1] + fra(&mut s, -misura, misura), c[2], 1.0];
            let v = (0..n).map(|k| {
                // Profondità tutte diverse, in disordine.
                let c = punto([0.0, 0.0, ((k * 7919 % n) as f32 + in_piu) / 8192.0], 0.9);
                [(); 3].map(|_| punto([c[0], c[1], c[2]], if k % 50 == 0 { 0.8 } else { 0.05 }))
            });
            Disegno { v: v.collect(), facce: facce(false, false, false), segni: OPACO, forbici: TUTTO }
        });
        let scena = Scena { larga: 75, alta: 70, d: d.into() };
        assert!(controlla(&svelto, &scena, &format!("{quanti} triangoli")) > 4000);
        if quanti == 5000 {
            assert_eq!(lento.disegna(&scena).0, svelto.disegna(&scena).0);
        }
    }
}

/// Vertici alle spalle di chi guarda, vicinissimi, lontanissimi, ed enormi.
#[test]
fn intorno_all_occhio() {
    let svelto = Mano::nuova(true);
    let mut s = 0x9876_5432_1fed_cba1;
    let giri = std::env::var("GIRI").map_or(100, |g| g.parse().unwrap());
    let mut pieni = 0;
    for giro in 0..giri {
        let (larga, alta) = (32 + casuale(&mut s) % 100, 32 + casuale(&mut s) % 100);
        let v = (0..1 + casuale(&mut s) % 12)
            .map(|_| {
                [(); 3].map(|_| {
                    // Un punto nello spazio, a mezzo metro da chi guarda fino a dieci davanti o dietro; proiezione da 90 gradi.
                    let (x, y, z) = (fra(&mut s, -6.0, 6.0), fra(&mut s, -6.0, 6.0), fra(&mut s, -4.0, 10.0));
                    let (vicino, lontano) = (0.5, 20.0);
                    let k = if giro % 5 == 0 { 40.0 } else { 1.0 };
                    [x * k, y * k, (z - vicino) * lontano / (lontano - vicino), z]
                })
            })
            .collect();
        let d = vec![Disegno { v, facce: facce(false, giro % 2 == 0, false), segni: OPACO, forbici: TUTTO }];
        pieni += controlla(&svelto, &Scena { larga, alta, d }, &format!("giro {giro}"));
    }
    println!("{} pixel coperti", pieni);
}
