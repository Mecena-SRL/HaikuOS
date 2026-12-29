//! Il suono del film: ogni pezzo al suo punto, col suo volume. Si chiede un tratto alla volta, da qualunque istante e a
//! qualunque velocità.
use alloc::{vec, vec::Vec};
use haiku_moviola::{
    film::{Film, Id, Pezzo, Ripresa, Serie},
    tempo::{Tempo, SECONDO},
};
use libm::{ceil, floor, round};

/// Campioni al secondo che escono dal programma.
pub const HZ: u32 = 48000;
/// Un campione, in tacche.
pub const PASSO: Tempo = SECONDO / HZ as Tempo;

/// Chi dà il suono di una ripresa per un pezzo: riempie il vettore di campioni interlacciati e dice (frequenza, canali).
pub type Leggi<'a> = dyn FnMut(Id, Id, &mut dyn FnMut(u32, usize) -> (i64, usize), &mut Vec<f32>) -> Option<(u32, usize)> + 'a;

/// Un seno finestrato, a 256 passi per campione, per leggere fra un campione e l'altro.
pub struct Nucleo(Vec<f32>);

/// Campioni che guarda da ogni lato.
const LATO: usize = 12;

impl Default for Nucleo {
    fn default() -> Self {
        let n = LATO * 256;
        Nucleo((0..=n + 1).map(|i| {
            let x = i as f32 / 256.0;
            let s = if i == 0 { 1.0 } else { libm::sinf(core::f32::consts::PI * x) / (core::f32::consts::PI * x) };
            // Blackman
            let w = i as f32 / n as f32 * core::f32::consts::PI;
            s * (0.42 + 0.5 * libm::cosf(w) + 0.08 * libm::cosf(2.0 * w)) * (i < n) as u8 as f32
        }).collect())
    }
}

impl Nucleo {
    fn a(&self, x: f32) -> f32 {
        let p = x.abs() * 256.0;
        let i = p as usize;
        if i >= LATO * 256 { 0.0 } else { self.0[i] + (self.0[i + 1] - self.0[i]) * (p - i as f32) }
    }
}

#[derive(Default)]
pub struct Mescola {
    nucleo: Nucleo,
    grezzi: Vec<f32>,
}

/// I canali di una ripresa nei due d'uscita: quanto va a sinistra e a destra di ognuno.
fn canali(p: &Pezzo, n: usize) -> Vec<[f32; 2]> {
    let scelti: Vec<usize> = p.canali.split(',').filter_map(|c| c.trim().parse::<usize>().ok()).filter(|c| (1..=n).contains(c)).map(|c| c - 1).collect();
    let mut v = vec![[0.0; 2]; n];
    const M: f32 = core::f32::consts::FRAC_1_SQRT_2;
    match (scelti.len(), n) {
        (0, 2) => (v[0], v[1]) = ([1.0, 0.0], [0.0, 1.0]),
        // Sinistra, destra, centro, bassi, dietro a sinistra e a destra.
        (0, 6) => v = vec![[1.0, 0.0], [0.0, 1.0], [M, M], [0.0; 2], [M, 0.0], [0.0, M]],
        (0, _) => v.fill([1.0; 2]),
        (2, _) => (v[scelti[0]], v[scelti[1]]) = ([1.0, 0.0], [0.0, 1.0]),
        _ => scelti.iter().for_each(|&c| v[c] = [1.0; 2]),
    }
    v
}

impl Mescola {
    /// Somma a `out` (sinistra e destra alternati, a 48 kHz) il suono di `serie` da `t`, andando avanti di `passo` a ogni
    /// campione: con `PASSO` va com'è, col doppio va al doppio, sotto zero va all'indietro.
    #[allow(clippy::too_many_arguments)]
    pub fn somma(&mut self, film: &Film, serie: Id, camera: Id, t: Tempo, passo: Tempo, out: &mut [f32], leggi: &mut Leggi, livelli: &mut dyn FnMut(Id, [f32; 2])) {
        let n = (out.len() / 2) as i64;
        if passo == 0 || n == 0 {
            return;
        }
        let ultimo = t + passo * (n - 1);
        for s in film.tratti(serie, camera, "a", t.min(ultimo), t.max(ultimo) + 1) {
            let Some(p) = film.get::<Pezzo>(s.pezzo) else { continue };
            // I campioni d'uscita che cadono nel pezzo.
            let su = |x: Tempo| (x as i128 + passo.abs() as i128 - 1).div_euclid(passo.abs() as i128) as i64;
            let (a, b) = if passo > 0 { (su(s.da - t), su(s.a - t)) } else { (su(t - s.a + 1), su(t - s.da + 1)) };
            let (a, b) = (a.clamp(0, n), b.clamp(0, n));
            if a >= b {
                continue;
            }
            let (ta, tb) = (t + a * passo, t + b * passo);
            let tratto = &mut out[2 * a as usize..2 * b as usize];
            let k = (b - a) as usize;
            if film.get::<Ripresa>(p.fonte).is_none() {
                if film.get::<Serie>(p.fonte).is_some() && p.fonte != serie {
                    // Una sequenza dentro l'altra: prima il suo suono, poi il volume del pezzo.
                    let (qa, qb) = (p.quando(ta), p.quando(tb));
                    let mut suo = vec![0.0; 2 * k];
                    self.somma(film, p.fonte, p.camera, qa, (qb - qa) / k as i64, &mut suo, leggi, &mut |_, _| {});
                    volume(film, s.pezzo, ta, passo, &suo, tratto, livelli);
                }
                continue;
            }
            let (mut x0, mut dx, mut da) = (0.0f64, 1.0f64, 0i64);
            let mut quali = |hz: u32, _: usize| {
                let pos = |t: Tempo| p.quando(t) as f64 / SECONDO as f64 * hz as f64;
                (x0, dx) = (pos(ta), (pos(tb) - pos(ta)) / k as f64);
                if (dx - 1.0).abs() < 1e-6 {
                    // Com'è: campione per campione.
                    (x0, dx, da) = (round(x0), 1.0, round(x0) as i64);
                    return (da, k);
                }
                let (lo, hi) = (x0.min(x0 + dx * k as f64), x0.max(x0 + dx * k as f64));
                let lato = LATO as f64 * dx.abs().max(1.0) + 1.0;
                da = floor(lo - lato) as i64;
                (da, (ceil(hi + lato) as i64 - da) as usize)
            };
            let mut grezzi = core::mem::take(&mut self.grezzi);
            if let Some((_, ch)) = leggi(p.fonte, s.pezzo, &mut quali, &mut grezzi) {
                let va = canali(p, ch);
                let mut suo = vec![0.0f32; 2 * k];
                if dx == 1.0 && x0 == da as f64 {
                    for (o, i) in suo.chunks_exact_mut(2).zip(grezzi.chunks_exact(ch)) {
                        for (v, g) in i.iter().zip(&va) {
                            (o[0], o[1]) = (o[0] + v * g[0], o[1] + v * g[1]);
                        }
                    }
                } else {
                    // Andando più in fretta il filtro si allarga, se no gli acuti rientrano come fischi.
                    let largo = dx.abs().max(1.0) as f32;
                    let presi = (LATO as f32 * largo) as i64;
                    for (i, o) in suo.chunks_exact_mut(2).enumerate() {
                        let x = x0 + dx * i as f64 - da as f64;
                        let (c, f) = (floor(x) as i64, (x - floor(x)) as f32);
                        for j in 1 - presi..=presi {
                            let Some(s) = grezzi.get((c + j).max(0) as usize * ch..).and_then(|s| s.get(..ch)) else { break };
                            let w = self.nucleo.a((j as f32 - f) / largo) / largo;
                            for (v, g) in s.iter().zip(&va) {
                                (o[0], o[1]) = (o[0] + v * g[0] * w, o[1] + v * g[1] * w);
                            }
                        }
                    }
                }
                volume(film, s.pezzo, ta, passo, &suo, tratto, livelli);
            }
            self.grezzi = grezzi;
        }
    }
}

/// Somma `suo` a `out` col volume del pezzo, che cambia senza scatti; dice quanto forte è uscito.
fn volume(film: &Film, id: Id, t: Tempo, passo: Tempo, suo: &[f32], out: &mut [f32], livelli: &mut dyn FnMut(Id, [f32; 2])) {
    const N: usize = 128;
    let mut picco = [0f32; 2];
    let mut prima = film.forza(id, t);
    // Mai un campione più in là: dopo l'ultimo il pezzo non c'è, e un passaggio è già finito.
    let ultimo = suo.len() / 2 - 1;
    for (b, (s, o)) in suo.chunks(2 * N).zip(out.chunks_mut(2 * N)).enumerate() {
        let fine = ((b + 1) * N).min(ultimo);
        let dopo = film.forza(id, t + passo * fine as i64);
        let largo = (fine - b * N).max(1) as f32;
        for (i, (s, o)) in s.chunks_exact(2).zip(o.chunks_exact_mut(2)).enumerate() {
            let u = i as f32 / largo;
            for c in 0..2 {
                let v = s[c] * (prima[c] + (dopo[c] - prima[c]) * u);
                o[c] += v;
                picco[c] = picco[c].max(v.abs());
            }
        }
        prima = dopo;
    }
    livelli(id, picco);
}

#[cfg(test)]
mod tests {
    use super::*;
    use haiku_moviola::{
        film::{Campo, Passaggio},
        valori::{Mappa, Valori},
    };

    /// Una ripresa finta: a ogni secondo `f(secondo)` a sinistra e il suo contrario a destra.
    fn finto(hz: u32, f: impl Fn(f64) -> f32) -> impl FnMut(Id, Id, &mut dyn FnMut(u32, usize) -> (i64, usize), &mut Vec<f32>) -> Option<(u32, usize)> {
        move |_, _, quali, out| {
            let (da, n) = quali(hz, 2);
            out.clear();
            out.extend((0..n as i64).flat_map(|i| { let v = f((da + i) as f64 / hz as f64); [v, -v] }));
            Some((hz, 2))
        }
    }
    fn film(p: Pezzo) -> (Film, Id, Id) {
        let mut film = Film::nuovo("Prova", Serie::default());
        let s = film.titolo().serie;
        let a = film.tracce(s)[1].0;
        let r = film.metti(Ripresa { lunga: 20 * SECONDO, ..Default::default() });
        let p = film.metti(Pezzo { traccia: a, lungo: 4 * SECONDO, fonte: r, da: SECONDO, ..p });
        (film, s, p)
    }
    fn senti(film: &Film, s: Id, t: Tempo, passo: Tempo, n: usize, leggi: &mut Leggi) -> Vec<f32> {
        let mut out = vec![0.0; 2 * n];
        Mescola::default().somma(film, s, 0, t, passo, &mut out, leggi, &mut |_, _| {});
        out
    }
    fn seno(t: f64) -> f32 {
        libm::sin(t * 440.0 * core::f64::consts::TAU) as f32 * 0.5
    }

    /// A 48 kHz esce campione per campione; a 44,1, più in fretta o all'indietro esce la stessa onda, letta altrove.
    #[test]
    fn la_stessa_onda() {
        let (f, s, _) = film(Pezzo::default());
        let com_e = senti(&f, s, 0, PASSO, 4800, &mut finto(HZ, seno));
        assert!(com_e.chunks(2).enumerate().all(|(i, v)| v[0] == seno(1.0 + i as f64 / HZ as f64) && v[1] == -v[0]));
        for (hz, t, passo) in [(44_100, 0, PASSO), (HZ, SECONDO, 2 * PASSO), (HZ, 2 * SECONDO, -PASSO), (44_100, 2 * SECONDO, -3 * PASSO), (96_000, 0, PASSO)] {
            let v = senti(&f, s, t, passo, 4800, &mut finto(hz, seno));
            for (i, v) in v.chunks(2).enumerate() {
                let dove = 1.0 + (t + passo * i as i64) as f64 / SECONDO as f64;
                assert!((v[0] - seno(dove)).abs() < 3e-3, "{hz} Hz, passo {}: campione {i}, {} invece di {}", passo / PASSO, v[0], seno(dove));
            }
        }
        // A pezzi si sente come tutto insieme.
        let (mut a, b) = (senti(&f, s, 0, PASSO, 2000, &mut finto(44_100, seno)), senti(&f, s, 0, PASSO, 4000, &mut finto(44_100, seno)));
        a.extend(senti(&f, s, 2000 * PASSO, PASSO, 2000, &mut finto(44_100, seno)));
        assert!(a.iter().zip(&b).all(|(a, b)| (a - b).abs() < 1e-4));
    }

    /// Fuori dal pezzo è silenzio, anche in mezzo a un tratto; un pezzo a metà velocità si legge a metà.
    #[test]
    fn i_bordi_e_la_velocita() {
        let (f, s, _) = film(Pezzo { a: SECONDO, velocita: Mappa::costante(1, 2), ..Default::default() });
        let v = senti(&f, s, SECONDO - 100 * PASSO, PASSO, 200, &mut finto(HZ, |t| t as f32));
        assert!(v[..200].iter().all(|&x| x == 0.0));
        // `da` conta il tempo del pezzo: a metà velocità un secondo è mezzo secondo della ripresa.
        assert!(v[200..].chunks(2).enumerate().all(|(i, v)| (v[0] - (0.5 + i as f32 / 96_000.0)).abs() < 1e-3));
        let v = senti(&f, s, 5 * SECONDO + 100 * PASSO, -PASSO, 200, &mut finto(HZ, |_| 1.0));
        assert!(v[..200].iter().all(|&x| x == 0.0) && v[204..].chunks(2).all(|v| (v[0] - 1.0).abs() < 1e-3));
    }

    /// Volume, passaggio, e una sequenza dentro l'altra.
    #[test]
    fn i_volumi() {
        let (mut f, s, uno) = film(Pezzo { valori: Valori::leggi("vol -20").unwrap(), ..Default::default() });
        let mut uni = finto(HZ, |_| 1.0);
        assert!(senti(&f, s, SECONDO, PASSO, 300, &mut uni).chunks(2).all(|v| (v[0] - 0.1).abs() < 1e-5));
        // Una sequenza messa in un'altra: il volume del pezzo si somma a quello dentro.
        let fuori = f.metti(Serie::default());
        let a = f.metti(haiku_moviola::film::Traccia { serie: fuori, specie: "a".into(), ..Default::default() });
        f.metti(Pezzo { traccia: a, lungo: 4 * SECONDO, fonte: s, valori: Valori::leggi("vol -20").unwrap(), ..Default::default() });
        assert!(senti(&f, fuori, SECONDO, PASSO, 300, &mut uni).chunks(2).all(|v| (v[0] - 0.01).abs() < 1e-6));
        // In un passaggio due suoni uguali non calano mai, e non scattano.
        f.cambia::<Pezzo>(uno).unwrap().valori = Valori::default();
        let p = f.get::<Pezzo>(uno).unwrap();
        let due = Pezzo { traccia: p.traccia, a: p.fine(), da: 10 * SECONDO, lungo: SECONDO, fonte: p.fonte, ..Default::default() };
        let due = f.metti(due);
        f.metti(Passaggio { esce: uno, entra: due, avanti: SECONDO / 2, dopo: SECONDO / 2, ..Default::default() });
        let v = senti(&f, s, 3 * SECONDO, PASSO, 96_000, &mut uni);
        assert!(v.chunks(2).all(|v| v[0] > 0.999 && v[0] < 1.415) && v.windows(3).step_by(2).all(|w| (w[2] - w[0]).abs() < 1e-3));
    }
}
