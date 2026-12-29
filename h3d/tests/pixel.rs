//! Chi si vede in ogni pixel, contro un disegnatore scritto a parte con numeri interi a 64 bit.
mod carta;
#[path = "../../hgpu/tests/exec/mod.rs"]
mod exec;

use carta::{campioni, casuale, fra, giri, seme, Tri, P4};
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
    lisci: u8,
    programmi: [Shader; 3],
    svelti: Option<[Exec; 3]>,
    /// Quanti pezzi di elenco ci sono: se non bastano si vedono gli stessi triangoli.
    pezzi: u32,
}
impl Mano {
    fn nuova(svelta: bool, lisci: u8) -> Self {
        let programmi = [triangoli(None, lisci > 0, false), affina(lisci > 0), visibile(Modo { lisci, ..Modo::default() })];
        let livello = exec::levels().last().unwrap();
        let svelti = svelta.then(|| programmi.each_ref().map(|p| Exec::new(p.code().unwrap(), livello)));
        Mano { lisci, programmi, svelti, pezzi: 4096 }
    }
    fn lancia(&self, quale: usize, params: &[u32], bufs: &mut [&mut [u32]], fili: u32) {
        match &self.svelti {
            Some(e) => e[quale].run(params, bufs, 0, fili).unwrap(),
            None => cpu::run_code(self.programmi[quale].code().unwrap(), params, bufs, fili).unwrap(),
        }
    }

    /// Per ogni campione, prima il primo di tutti i pixel, il numero del triangolo che si vede, da 1.
    fn disegna(&self, s: &Scena) -> Vec<u32> {
        let (largo, alto) = (s.larga.div_ceil(8).max(2), s.alta.div_ceil(8));
        let riga = largo.div_ceil(8);
        let quanti: u32 = s.d.iter().map(|d| d.v.len() as u32).sum();
        let passo = 1 + quanti.div_ceil(32);
        // Prima quanto sono grandi le immagini, tutte uguali.
        let mut disegni = vec![largo | alto << 16; FOGLI];
        disegni.resize(FOGLI + s.d.len() * DISEGNO as usize, 0);
        let mut angoli = vec![0u32; quanti as usize * 12];
        let mut pronti = vec![0u32; (quanti * TRI) as usize];
        // Una passata sola: quanti pezzi si prendono, il conto delle tessere e quello dei blocchi, un bit per tessera, le maschere, la fila
        // delle tessere, quella dei blocchi, gli elenchi.
        let tessere = riga * alto.div_ceil(8);
        let (conto, conto_blocchi, segnate) = (1, 4, 7);
        let base = segnate + tessere.div_ceil(32);
        let fila = base + tessere * passo;
        let blocchi = fila + tessere;
        let primo_pezzo = (blocchi + tessere * 2 * BLOCCO).div_ceil(PEZZO);
        let mut maschere = vec![0u32; ((primo_pezzo + self.pezzi) * PEZZO) as usize];
        let mut primo = 0;
        for (k, d) in s.d.iter().enumerate() {
            let dove = FOGLI + k * DISEGNO as usize;
            let p = &mut disegni[dove..];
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
            self.lancia(0, &[dove as u32, riga, passo, 0, base, conto, segnate, fila], &mut [&mut disegni, &mut angoli, &mut pronti, &mut maschere], d.v.len() as u32);
            primo += d.v.len() as u32;
        }
        let (n, quanti) = ((tessere * 4096) as usize, 1 << self.lisci);
        let (mut chi, mut fondo) = (vec![0u32; n * quanti], vec![1.0f32.to_bits(); ((largo * alto * 64) as usize) * quanti]);
        let (mut legge, quante) = (maschere.clone(), maschere[conto as usize]);
        self.lancia(1, &[base, riga, passo, conto, fila, conto_blocchi, blocchi, 0, primo, primo_pezzo, self.pezzi], &mut [&mut pronti, &mut legge, &mut maschere], tessere * BLOCCO);
        assert!(quante == 0 || maschere[0] >= quante);
        // Più blocchi di quelli contati: gli altri non fanno niente.
        self.lancia(2, &[base, riga, passo, conto_blocchi, blocchi, 0, primo, 0, !0, !0, n as u32, FOGLI as u32], &mut [&mut pronti, &mut maschere, &mut chi, &mut fondo, &mut disegni], n as u32);
        // In che posto della fila sta ogni blocco, se c'è.
        let mut posti = vec![None; (largo * 8 * alto) as usize];
        (0..maschere[conto_blocchi as usize]).for_each(|k| {
            let b = maschere[(blocchi + 2 * k) as usize];
            assert!(posti[((b >> 16) / 8 * largo + (b & 0xFFFF) / 8) as usize].replace(k).is_none());
        });
        let posto = |x: u32, y: u32| posti[(y / 8 * largo + x / 8) as usize].map(|k: u32| (k * 64 + y % 8 * 8 + x % 8) as usize);
        // Il bit alto: gli altri campioni non vedono lo stesso triangolo, e sono scritti anche loro.
        let nome = |p: usize, k: usize| if chi[p] >> 31 != 0 { chi[p + k * n] & !(1 << 31) } else { chi[p] };
        let tutti = (0..quanti).flat_map(|k| (0..s.alta).flat_map(move |y| (0..s.larga).map(move |x| (k, posto(x, y)))));
        tutti.map(|(k, p)| p.map_or(0, |p| nome(p, k))).map(|c| if c == 0 { 0 } else { (c & 0xFFFF) + 1 }).collect()
    }
}

/// Lo stesso, un campione e un triangolo per volta: chi si vede, a che profondità, e se è un punto su cui non si può giurare.
fn atteso(s: &Scena, lisci: u8) -> Vec<(u32, f64, bool)> {
    let uno = (s.larga * s.alta) as usize;
    let mut fuori = vec![(0, 1.0, false); uno << lisci];
    let (w, h) = (s.larga as f32 / 2.0, s.alta as f32 / 2.0);
    let tutti = s.d.iter().flat_map(|d| d.v.iter().map(move |v| (d, v)));
    for (numero, (d, v)) in (1..).zip(tutti) {
        let t = Tri::nuovo(v, [w, h, 1.0, w, h, 0.0]);
        if t.gira() == 0.0 || d.facce & if t.gira() > 0.0 { 1 } else { 2 } != 0 {
            continue;
        }
        for (x, y) in (d.forbici[1]..=d.forbici[3].min(s.alta - 1)).flat_map(|y| (d.forbici[0]..=d.forbici[2].min(s.larga - 1)).map(move |x| (x, y))) {
            for (k, qui) in campioni(x, y, lisci).into_iter().enumerate() {
                let p = t.punto(qui);
                let incerto = p.incerto || p.dentro && (p.z.abs() < 1e-5 || (p.z - 1.0).abs() < 1e-5);
                let c = &mut fuori[k * uno + (y * s.larga + x) as usize];
                let come = if p.z < c.1 { 1 } else if p.z == c.1 { 2 } else { 4 };
                let passa = d.segni >> PASSA & come != 0;
                c.2 |= p.dentro && (p.z - c.1).abs() < 3e-6 || incerto && (passa || (p.z - c.1).abs() < 1e-4);
                if p.dentro && (0.0..=1.0).contains(&p.z) && passa {
                    c.0 = numero;
                    if d.segni & SCRIVE != 0 {
                        c.1 = p.z;
                    }
                }
            }
        }
    }
    fuori
}

/// Quanti campioni sono coperti.
fn controlla(m: &Mano, s: &Scena, nome: &str) -> usize {
    let (chi, vero, uno) = (m.disegna(s), atteso(s, m.lisci), s.larga * s.alta);
    let mut incerti = 0;
    for (n, (a, b)) in (0..).zip(chi.iter().zip(&vero)) {
        incerti += b.2 as usize;
        assert!(*a == b.0 || b.2, "{nome}: campione {} del pixel {} {}, si vede {a} invece di {} (z {})", n / uno, n % uno % s.larga, n % uno / s.larga, b.0, b.1);
    }
    assert!(incerti * 50 < vero.len(), "{nome}: {incerti} campioni incerti");
    vero.iter().filter(|v| v.0 != 0).count()
}

const TUTTO: [u32; 4] = [0, 0, 0x7FFF, 0x7FFF];
const OPACO: u32 = 1 << PASSA | SCRIVE;

#[test]
fn triangoli_a_caso() {
    let [lenti, svelti] = [false, true].map(|svelta| [0, 1, 2, 3].map(|lisci| Mano::nuova(svelta, lisci)));
    let mut s = seme(0x1234_5678_9abc_def1);
    let giri = giri(60);
    let mut pieni = 0;
    for giro in 0..giri {
        let (lento, svelto) = (&lenti[giro / 2 % 4], &svelti[giro / 2 % 4]);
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
        pieni += controlla(svelto, &scena, &format!("giro {giro}"));
        if giro % 22 == 0 {
            assert_eq!(lento.disegna(&scena), svelto.disegna(&scena));
        }
    }
    println!("{} campioni coperti", pieni);
}

/// Più triangoli di quanti ne stiano in una finestra della maschera, tutti sulle stesse tessere.
#[test]
fn a_migliaia() {
    let (lento, svelto) = (Mano::nuova(false, 0), Mano::nuova(true, 0));
    let mut s = seme(0x0f1e_2d3c_4b5a_6978);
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
        let coperti = controlla(&svelto, &scena, &format!("{quanti} triangoli"));
        assert!(coperti > 3000, "{quanti} triangoli ne coprono solo {coperti}");
        // Senza elenchi, o con pochi: si vedono gli stessi.
        for pezzi in [0, 5] {
            assert_eq!(svelto.disegna(&scena), Mano { pezzi, ..Mano::nuova(true, 0) }.disegna(&scena));
        }
        if quanti == 2049 {
            assert_eq!(lento.disegna(&scena), svelto.disegna(&scena));
        }
    }
}

/// Vertici alle spalle di chi guarda, vicinissimi, lontanissimi, ed enormi.
#[test]
fn intorno_all_occhio() {
    let svelti = [0, 2].map(|lisci| Mano::nuova(true, lisci));
    let mut s = seme(0x9876_5432_1fed_cba1);
    let giri = giri(100);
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
        pieni += controlla(&svelti[giro / 2 % 2], &Scena { larga, alta, d }, &format!("giro {giro}"));
    }
    println!("{} campioni coperti", pieni);
}

/// Un vertice a migliaia di pixel da qui, molto più vicino di dove si comincia a vedere: la profondità non ne perde niente.
#[test]
fn da_lontano() {
    let scene: [(u8, [u32; 2], [[P4; 3]; 2]); 3] = [
        (2, [82, 36], [
            [[2.43653, -3.3601282, -0.10885532, 0.39386606], [-2.15729, -1.0106659, 0.0068312427, 0.50666046], [0.82645893, 5.158984, 6.0643973, 6.4127874]],
            [[1.9093614, 4.073701, -0.48111305, 0.030914783], [-1.2045779, -5.0172577, 6.2896357, 6.632395], [-2.7353628, -5.722408, 2.8008442, 3.230823]],
        ]),
        (2, [72, 90], [
            [[0.3487296, 5.8498516, -0.47541642, 0.036468983], [5.2393684, -0.11636543, 8.539394, 8.82591], [2.319707, -5.932433, 6.16146, 6.5074234]],
            [[-4.450904, 4.9667196, 2.6323533, 3.0665445], [5.9414053, -3.2830396, 4.7817636, 5.162219], [-5.7363243, -2.6540627, -0.052326888, 0.44898129]],
        ]),
        (0, [123, 63], [
            [[-2.284184, -3.863859, 8.5234, 8.810315], [-5.2620735, 4.0350657, -1.2874154, -0.75522995], [0.9559169, 1.6416574, 3.1132863, 3.5354543]],
            [[-2.776379, 0.7299609, -0.49009615, 0.022156239], [1.9798579, 4.7074385, 3.0951009, 3.5177236], [-0.47287703, 1.8866558, 2.8242884, 3.2536812]],
        ]),
    ];
    for (lisci, [larga, alta], v) in scene {
        let d = vec![Disegno { v: v.into(), facce: facce(false, false, false), segni: OPACO, forbici: TUTTO }];
        assert!(controlla(&Mano::nuova(true, lisci), &Scena { larga, alta, d }, "da lontano") > 1000);
    }
}
