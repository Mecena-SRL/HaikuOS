//! Gli effetti di sistema, misurati da fuori: quello che promettono è quello che fanno.
use prisma::audio::fx::{gate_learn, Fx, Hear, Measures, Time, EFFECTS};
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

struct Count;
thread_local!(static ALLOCS: Cell<usize> = const { Cell::new(0) });
unsafe impl GlobalAlloc for Count {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        let _ = ALLOCS.try_with(|c| c.set(c.get() + 1));
        System.alloc(l)
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        System.dealloc(p, l)
    }
}
#[global_allocator]
static A: Count = Count;

const RATE: f32 = 48_000.0;

fn fx(id: &str, set: &[(&str, f32)]) -> Fx {
    let info = prisma::audio::fx::find(id).unwrap();
    let mut f = Fx::new(info, RATE);
    f.even = false;
    let all: Vec<_> = set.iter().map(|(k, v)| (info.index(k).unwrap_or_else(|| panic!("{id}: manca {k}")), *v)).collect();
    f.load(&all);
    f
}

/// Solo l'effetto, senza il suono diretto.
fn wet(id: &str, set: &[(&str, f32)]) -> Fx {
    let mut f = fx(id, set);
    f.mix = 1.0;
    run(&mut f, &[0.0; 960]);
    f
}

fn sine(hz: f32, amp: f32, n: usize) -> Vec<f32> {
    (0..n).map(|i| amp * (std::f64::consts::TAU * hz as f64 * i as f64 / RATE as f64).sin() as f32).collect()
}

fn noise(amp: f32, n: usize, seed: u32) -> Vec<f32> {
    let mut s = seed | 1;
    (0..n)
        .map(|_| {
            s ^= s << 13;
            s ^= s >> 17;
            s ^= s << 5;
            amp * (s as f32 / u32::MAX as f32 * 2.0 - 1.0)
        })
        .collect()
}

fn run2(f: &mut Fx, l: &[f32], r: &[f32], side: Option<&[f32]>) -> (Vec<f32>, Vec<f32>) {
    let (mut l, mut r) = (l.to_vec(), r.to_vec());
    for (i, (l, r)) in l.chunks_mut(480).zip(r.chunks_mut(480)).enumerate() {
        let s = side.map(|s| &s[i * 480..i * 480 + l.len()]);
        f.process(l, r, s.map(|s| [s, s]), Time::default());
    }
    (l, r)
}

fn run(f: &mut Fx, x: &[f32]) -> Vec<f32> {
    run2(f, x, x, None).0
}

fn rms_db(x: &[f32]) -> f32 {
    10.0 * (x.iter().map(|x| x * x).sum::<f32>() / x.len() as f32).max(1e-20).log10()
}

/// Ampiezza in dB di una sola frequenza (finestra di Hann).
fn tone_db(x: &[f32], hz: f32) -> f32 {
    let (mut c, mut s, tau) = (0f64, 0f64, std::f64::consts::TAU);
    for (i, v) in x.iter().enumerate() {
        let h = 1.0 - (tau * i as f64 / x.len() as f64).cos();
        let a = tau * hz as f64 * i as f64 / RATE as f64;
        (c, s) = (c + *v as f64 * a.cos() * h, s + *v as f64 * a.sin() * h);
    }
    (20.0 * (2.0 * c.hypot(s) / x.len() as f64).max(1e-10).log10()) as f32
}

fn near(what: &str, x: f32, want: f32, by: f32) {
    assert!((x - want).abs() <= by, "{what}: {x} invece di {want}");
}

/// Un modo vivace per ogni effetto, più uno per ogni variante che cambia il giro del suono.
fn lively() -> Vec<Fx> {
    vec![
        fx("equalizzatore", &[("0.acceso", 1.0), ("0.quanto", 9.0), ("1.acceso", 1.0), ("1.forma", 3.0), ("1.dove", 90.0), ("1.pende", 2.0)]),
        fx("equalizzatore", &[("0.acceso", 1.0), ("0.quanto", 12.0), ("0.quando", 2.0), ("2.acceso", 1.0), ("2.quanto", -6.0), ("2.quando", 1.0), ("2.parte", 2.0)]),
        fx("compressore", &[("soglia", -30.0), ("rapporto", 4.0), ("prima", 3.0), ("bassi", 90.0), ("insieme", 50.0)]),
        fx("compressore", &[("bande", 1.0), ("0.soglia", -40.0), ("2.soglia", -40.0), ("2.rapporto", 6.0), ("prima", 1.0)]),
        fx("limitatore", &[("spinta", 12.0)]),
        fx("limitatore", &[("spinta", 12.0), ("insieme", 0.0), ("bit", 2.0), ("precisione", 1.0)]),
        fx("porta", &[("apre", -12.0), ("chiude", -18.0), ("prima", 2.0)]),
        fx("porta", &[("modo", 2.0), ("apre", -12.0)]),
        fx("eco", &[("ms", 90.0), ("a_tempo", 1.0), ("torna", 60.0)]),
        fx("eco", &[("carattere", 2.0), ("va", 1.0), ("scioglie", 40.0), ("ogni", 1.0), ("parte", 6.0)]),
        fx("riverbero", &[]),
        fx("riverbero", &[("tipo", 3.0), ("taglia", 100.0)]),
        fx("movimento", &[("bassi", 100.0)]),
        fx("movimento", &[("moto", 5.0), ("da", 1.0), ("hz", 6.0)]),
        fx("larghezza", &[("largo", 150.0), ("bassi", 120.0), ("da_una", 1.0)]),
        fx("saturazione", &[("spinta", 18.0), ("da", 150.0), ("oscilla", 30.0), ("soffio", 20.0)]),
        fx("saturazione", &[("tipo", 3.0), ("spinta", 18.0), ("precisione", 1.0)]),
        fx("transitori", &[("attacco", 60.0), ("coda", -40.0), ("da", 100.0)]),
        fx("sibilanti", &[]),
        fx("ampli", &[("testa", 3.0), ("secondo", 3.0), ("stanza", 20.0), ("fruscio", 1.0)]),
        fx("ampli", &[("testa", 0.0)]),
        fx("intonazione", &[("sposta", 3.0)]),
        fx("pulizia", &[("ronzio", 50.0), ("stanza", 50.0), ("colpetti", 50.0), ("vento", 50.0), ("pari", 1.0)]),
    ]
}

#[test]
fn spento_e_differenza() {
    let x = noise(0.5, 24_000, 7);
    for mut f in lively() {
        let (id, d) = (f.info.id, f.delay());
        // Chi divide il suono in bande ruota la fase anche a quello spento: cambia la forma, non il volume.
        let bands = f.values()[1] > 20.0 && id == "saturazione" || id == "compressore" && f.values()[1] > 0.5;
        f.on = false;
        run(&mut f, &x[..4800]);
        let y = run(&mut f, &x[4800..]);
        if !bands {
            let e = (d..y.len()).map(|i| (y[i] - x[4800 + i - d]).abs()).fold(0.0, f32::max);
            assert!(e < 1e-6, "{id}: spento cambia il suono di {e}");
        }
        near(id, rms_db(&y[d..]), rms_db(&x[4800..x.len() - d]), 0.1);
        // Prima più la Differenza fa Dopo.
        let mut all = [Hear::After, Hear::Before, Hear::Delta].map(|h| {
            let mut f = lively().into_iter().find(|g| g.info.id == id && g.values() == f.values()).unwrap();
            f.hear = h;
            run(&mut f, &x)[4800..].to_vec()
        });
        let after = std::mem::take(&mut all[0]);
        let e = after.iter().zip(&all[1]).zip(&all[2]).map(|((a, b), c)| (a - b - c).abs()).fold(0.0, f32::max);
        assert!(e < 1e-5, "{id}: la differenza sbaglia di {e}");
    }
}

#[test]
fn eq_curva_vera_come_quella_analogica() {
    // La campana digitale di sempre a 16 kHz si stringe; qui deve restare quella analogica fino a 20 kHz.
    for (hz, gain, wide) in [(100.0f32, 12.0f32, 1.0f32), (1000.0, -9.0, 2.0), (16_000.0, 12.0, 1.0)] {
        let mut f = fx("equalizzatore", &[("0.acceso", 1.0), ("0.dove", hz), ("0.quanto", gain), ("0.largo", wide)]);
        let q = 1.0 / ((wide / 2.0).exp2() - (-wide / 2.0).exp2());
        let a = 10f32.powf(gain / 40.0);
        for p in [20.0f32, 60.0, 100.0, 300.0, 1000.0, 2500.0, 6000.0, 12_000.0, 16_000.0, 19_000.0] {
            let w = p / hz;
            let (m, n) = ((1.0 - w * w).powi(2), (w / q).powi(2));
            let want = 10.0 * ((m + n * a * a) / (m + n / (a * a))).log10();
            near(&format!("campana {hz} a {p}"), f.curve(None, p), want, 0.8);
            f.reset();
            let y = run(&mut f, &sine(p, 0.1, 48_000));
            near(&format!("misura {hz} a {p}"), tone_db(&y[24_000..], p) + 20.0, f.curve(None, p), 0.05);
        }
    }
    let f = fx("equalizzatore", &[("0.acceso", 1.0), ("0.forma", 3.0), ("0.dove", 200.0), ("0.pende", 2.0), ("1.acceso", 1.0), ("1.forma", 4.0), ("1.dove", 5000.0), ("1.pende", 1.0)]);
    near("taglia sotto, al taglio", f.curve(None, 200.0), -3.0, 0.1);
    near("taglia sotto, un'ottava giù", f.curve(None, 100.0), -48.2, 0.5);
    near("taglia sopra, un'ottava su", f.curve(None, 10_000.0), -24.1, 0.7);
    for (shape, low, high) in [(1.0, 6.0, 0.0), (2.0, 0.0, 6.0)] {
        let f = fx("equalizzatore", &[("0.acceso", 1.0), ("0.forma", shape), ("0.quanto", 6.0), ("0.largo", 2.0)]);
        near("mensola in basso", f.curve(None, 20.0), low, 0.1);
        near("mensola a metà", f.curve(None, 1000.0), 3.0, 0.1);
        near("mensola in alto", f.curve(None, 18_000.0), high, 0.1);
    }
}

#[test]
fn eq_solo_se_forte_e_dove() {
    let at = |amp: f32| {
        let mut f = fx("equalizzatore", &[("0.acceso", 1.0), ("0.dove", 3000.0), ("0.quanto", -9.0), ("0.quando", 1.0), ("0.soglia", -30.0)]);
        tone_db(&run(&mut f, &sine(3000.0, amp, 48_000))[24_000..], 3000.0) - 20.0 * amp.log10()
    };
    near("piano", at(0.01), 0.0, 0.05);
    near("forte", at(0.3), -9.0, 0.1);
    let (l, r) = (sine(1000.0, 0.2, 48_000), sine(1000.0, -0.2, 48_000));
    for (place, mid, side) in [(1.0, 6.0, 0.0), (2.0, 0.0, 6.0)] {
        let set = [("0.acceso", 1.0), ("0.quanto", 6.0), ("0.parte", place)];
        let y = run2(&mut fx("equalizzatore", &set), &l, &l, None).0;
        near("centro", tone_db(&y[24_000..], 1000.0) + 13.98, mid, 0.05);
        let y = run2(&mut fx("equalizzatore", &set), &l, &r, None).0;
        near("lati", tone_db(&y[24_000..], 1000.0) + 13.98, side, 0.05);
    }
}

#[test]
fn eq_solo_dove_fischia() {
    // Una riga acuta sopra il rumore scende; il rumore resta com'era.
    let n = noise(0.05, 96_000, 3);
    let x: Vec<f32> = n.iter().zip(sine(3150.0, 0.2, 96_000)).map(|(a, b)| a + b).collect();
    let set = [("0.acceso", 1.0), ("0.dove", 3000.0), ("0.quanto", 18.0), ("0.largo", 2.0), ("0.quando", 2.0)];
    let mut f = fx("equalizzatore", &set);
    let d = f.delay();
    let y = run(&mut f, &x);
    let cut = tone_db(&y[48_000..], 3150.0) - tone_db(&x[48_000..], 3150.0);
    assert!(cut < -12.0 && cut > -20.0, "il fischio cambia di {cut} dB");
    let y = run(&mut fx("equalizzatore", &set), &n);
    let e: Vec<f32> = (48_000..90_000).map(|i| y[i] - n[i - d]).collect();
    let left = rms_db(&e) - rms_db(&n);
    assert!(left < -20.0, "il rumore cambia di {left} dB");
}

#[test]
fn compressore_curva_e_tempi() {
    // Dodici dB sopra la soglia, quattro a uno: ne restano tre.
    let level = |set: &[(&str, f32)], amp: f32| {
        let mut f = fx("compressore", set);
        let y = run(&mut f, &sine(1000.0, amp, 96_000));
        near("la curva disegnata", tone_db(&y[72_000..], 1000.0), f.curve(None, 20.0 * amp.log10()), 0.3);
        tone_db(&y[72_000..], 1000.0)
    };
    let base = [("soglia", -18.0), ("rapporto", 4.0), ("piega", 0.0), ("attacco", 1.0), ("ritorno", 400.0)];
    near("sopra", level(&base, 0.501), -15.0, 0.2);
    near("sotto", level(&base, 0.0501), -26.0, 0.05);
    near("mai più di", level(&[&base[..], &[("mai", 5.0)]].concat(), 0.501), -11.0, 0.2);
    near("recupera", level(&[&base[..], &[("recupera", 4.0)]].concat(), 0.501), -11.0, 0.2);
    near("anche il piano", level(&[&base[..], &[("piano", 1.0)]].concat(), 0.0501), -20.0, 0.3);
    for kind in 1..6 {
        near("ogni carattere, stessa soglia", level(&[&base[..], &[("carattere", kind as f32)]].concat(), 0.501), -15.0, 1.6);
    }
    // I tempi: due terzi della strada nel tempo chiesto.
    let mut f = fx("compressore", &[("soglia", -40.0), ("rapporto", 20.0), ("piega", 0.0), ("attacco", 20.0), ("ritorno", 200.0)]);
    let mut g = Vec::new();
    for i in 0..1000 {
        let amp = if i < 500 { 1.0 } else { 0.0 };
        let mut b = [[amp; 48]; 2];
        let [l, r] = &mut b;
        f.process(l, r, None, Time::default());
        g.push(-f.gain(0));
    }
    let full = g[499];
    near("tutto", full, 38.0, 0.2);
    near("attacco, ms", g.iter().position(|x| *x > full * 0.632).unwrap() as f32, 20.0, 1.5);
    near("ritorno, ms", (g[500..].iter().position(|x| *x < full * 0.368).unwrap()) as f32, 200.0, 22.0);
}

#[test]
fn compressore_bande_e_altra_traccia() {
    // Quattro bande che non fanno niente ridanno ogni altezza col suo volume.
    let mut f = fx("compressore", &[("bande", 1.0), ("0.rapporto", 1.0), ("1.rapporto", 1.0), ("2.rapporto", 1.0), ("3.rapporto", 1.0)]);
    for hz in [40.0, 120.0, 300.0, 700.0, 2000.0, 5000.0, 15_000.0] {
        let y = run(&mut f, &sine(hz, 0.5, 48_000));
        near(&format!("somma delle bande a {hz}"), tone_db(&y[24_000..], hz), -6.02, 0.05);
    }
    // Solo la banda dei bassi stringe, gli acuti non se ne accorgono.
    let x: Vec<f32> = sine(30.0, 0.5, 96_000).iter().zip(sine(3000.0, 0.05, 96_000)).map(|(a, b)| a + b).collect();
    let y = run(&mut fx("compressore", &[("bande", 1.0), ("0.soglia", -30.0), ("0.rapporto", 10.0), ("0.ritorno", 500.0)]), &x);
    near("acuti", tone_db(&y[48_000..], 3000.0), -26.0, 0.3);
    near("bassi", tone_db(&y[48_000..], 30.0), -27.6, 1.0);
    let y = run(&mut fx("compressore", &[("bande", 1.0), ("2.sola", 1.0)]), &x);
    assert!(tone_db(&y[48_000..], 30.0) < -80.0);
    // La cassa di un'altra traccia abbassa un suono che da solo non passerebbe la soglia.
    let (pad, kick) = (sine(400.0, 0.05, 48_000), sine(60.0, 0.9, 48_000));
    let y = run2(&mut fx("compressore", &[("soglia", -20.0), ("rapporto", 20.0)]), &pad, &pad, Some(&kick)).0;
    assert!(tone_db(&y[24_000..], 400.0) < -40.0);
}

/// Picco fra i campioni con un filtro lungo, sedici punti per campione: non è quello dell'effetto.
fn true_peak(x: &[f32]) -> f32 {
    let mut top = 0f64;
    for i in 64..x.len() - 64 {
        if x[i].abs() < 0.3 {
            continue;
        }
        for p in 0..16 {
            let f = p as f64 / 16.0;
            let y: f64 = (-48i32..=48)
                .map(|k| {
                    let t = f - k as f64;
                    let w = 0.5 + 0.5 * (std::f64::consts::PI * t / 49.0).cos();
                    let s = if t.abs() < 1e-9 { 1.0 } else { (std::f64::consts::PI * t).sin() / (std::f64::consts::PI * t) };
                    x[(i as i32 + k) as usize] as f64 * s * w
                })
                .sum();
            top = top.max(y.abs());
        }
    }
    20.0 * top.log10() as f32
}

#[test]
fn limitatore_tiene_il_tetto() {
    let n = 48_000;
    // Rumore fino a 20 kHz, il caso peggiore: fra i campioni sfugge meno di un decimo di dB.
    let wide = noise(1.0, n + 128, 11);
    let fir: Vec<f32> = (-64i32..=64).map(|k| { let (t, c) = (k as f32, 20_000.0 / 24_000.0); let s = if k == 0 { c } else { (std::f32::consts::PI * c * t).sin() / (std::f32::consts::PI * t) }; s * (0.5 + 0.5 * (std::f32::consts::PI * t / 65.0).cos()) }).collect();
    let wide: Vec<f32> = (0..n).map(|i| fir.iter().zip(&wide[i..]).map(|(a, b)| a * b).sum()).collect();
    let burst: Vec<f32> = wide.iter().enumerate().map(|(i, x)| if i / 1200 % 3 == 0 { *x } else { x * 0.1 }).collect();
    // Un quarto della frequenza con la fase a metà: i campioni dicono 3 dB meno del vero.
    let sly: Vec<f32> = (0..n).map(|i| 0.9 * (std::f64::consts::FRAC_PI_2 * i as f64 + std::f64::consts::FRAC_PI_4).sin() as f32).collect();
    let mix: Vec<f32> = sine(55.0, 0.6, n).iter().zip(sine(997.0, 0.4, n)).zip(&burst).map(|((a, b), c)| a + b + c * 0.3).collect();
    for (name, x) in [("scoppi", &burst), ("furbo", &sly), ("misto", &mix)] {
        for kind in 0..3 {
            let mut f = fx("limitatore", &[("spinta", 9.0), ("tetto", -1.0), ("carattere", kind as f32)]);
            let y = run(&mut f, x);
            let p = true_peak(&y);
            assert!(p < if name == "scoppi" { -0.9 } else { -1.0 }, "{name}, carattere {kind}: picco vero {p}");
            assert!(p > -1.6, "{name}, carattere {kind}: toglie troppo, {p}");
        }
    }
    // Sotto il tetto non tocca niente.
    let quiet = noise(0.3, n, 5);
    let mut f = fx("limitatore", &[]);
    let d = f.delay();
    let y = run(&mut f, &quiet);
    assert!((d..n).all(|i| (y[i] - quiet[i - d]).abs() < 1e-6));
    // I bit finali: tutto cade sulla griglia, e un suono più piccolo di un gradino resta udibile.
    let y = run(&mut fx("limitatore", &[("bit", 2.0)]), &sine(1000.0, 0.4 / 32_768.0, 96_000));
    assert!(y.iter().all(|x| (x * 32_768.0).fract() == 0.0));
    near("sotto il gradino", tone_db(&y, 1000.0), -98.3, 1.0);
}

#[test]
fn porta_apre_chiude_e_fa_posto() {
    // Colpi ogni mezzo secondo con un fondo piano in mezzo.
    let x: Vec<f32> = noise(1.0, 96_000, 9).iter().enumerate().map(|(i, x)| x * if i % 24_000 < 2400 { 0.5 } else { 0.01 }).collect();
    let mut f = fx("porta", &[("apre", -20.0), ("chiude", -30.0), ("resta", 20.0), ("chiude_in", 50.0), ("lascia", -40.0)]);
    let (mut y, mut hits) = (x.clone(), Vec::new());
    for (i, y) in y.chunks_mut(1000).enumerate() {
        let mut r = y.to_vec();
        f.process(y, &mut r, None, Time::default());
        hits.extend(f.hits.iter().map(|h| i * 1000 + h.0));
    }
    assert_eq!(hits.len(), 4, "{hits:?}");
    assert!(hits.iter().all(|h| h % 24_000 < 40), "{hits:?}");
    near("aperta", rms_db(&y[48_200..50_000]) - rms_db(&x[48_200..50_000]), 0.0, 0.05);
    near("chiusa", rms_db(&y[60_000..70_000]) - rms_db(&x[60_000..70_000]), -40.0, 0.2);
    // Fa posto: il contrario, ascoltando un'altra traccia.
    let bass = sine(80.0, 0.3, 96_000);
    let y = run2(&mut fx("porta", &[("modo", 2.0), ("apre", -20.0), ("chiude", -30.0), ("resta", 0.0), ("lascia", -12.0), ("apre_in", 5.0), ("chiude_in", 80.0)]), &bass, &bass, Some(&x)).0;
    near("si fa da parte", rms_db(&y[48_600..50_400]) - rms_db(&bass), -12.0, 0.3);
    near("torna", rms_db(&y[66_000..71_400]) - rms_db(&bass), 0.0, 0.1);
    // Piano piano: due a uno, dieci dB sotto la soglia ne perde altri dieci.
    let y = run(&mut fx("porta", &[("modo", 1.0), ("apre", -20.0), ("chiude", -20.0), ("resta", 0.0), ("lascia", -60.0)]), &sine(2000.0, 0.0316, 96_000));
    near("piano piano", tone_db(&y[48_000..], 2000.0), -40.0, 0.6);
    // Le soglie imparate separano i colpi dal fondo.
    let got = gate_learn(&x, &x, RATE).unwrap();
    assert!(got[0].1 < -7.0 && got[0].1 > -38.0 && got[1].1 > -39.0, "{got:?}");
    assert!(gate_learn(&bass, &bass, RATE).is_none_or(|g| g[0].1 < -10.0));
}

#[test]
fn volume_pari() {
    // Dieci dB in più ingannano: con «a volume pari» il Prima si sente forte quanto il Dopo.
    let x = noise(0.1, 480_000, 21);
    let mut f = fx("compressore", &[("soglia", 0.0), ("recupera", 10.0)]);
    f.even = true;
    let after = run(&mut f, &x);
    f.hear = Hear::Before;
    let before = run(&mut f, &x);
    near("pari", rms_db(&before[96_000..]), rms_db(&after[96_000..]), 0.5);
}

#[test]
fn robusti_e_senza_memoria_nuova() {
    let mut s = 0x1234_5678u32;
    let mut dice = || {
        s ^= s << 13;
        s ^= s >> 17;
        s ^= s << 5;
        s as f32 / u32::MAX as f32
    };
    for info in EFFECTS {
        for rate in [44_100.0, 48_000.0, 192_000.0] {
            let mut f = Fx::new(info, rate);
            for round in 0..40 {
                let all: Vec<_> = (0..info.len()).map(|i| (i, info.param(i).min + (info.param(i).max - info.param(i).min) * if round % 4 == 0 { dice().round() } else { dice() })).map(|(i, v)| (i, if info.param(i).pick.is_empty() { v } else { v.round() })).collect();
                f.load(&all);
                f.mix = dice();
                let amp = [0.0, 1e-6, 0.5, 8.0][round % 4];
                let (mut l, mut r) = (noise(amp, 1500, round as u32 + 1), noise(amp, 1500, round as u32 + 99));
                let before = ALLOCS.with(|c| c.get());
                f.process(&mut l, &mut r, None, Time::default());
                assert_eq!(ALLOCS.with(|c| c.get()), before, "{}: alloca mentre suona", info.id);
                let top = l.iter().chain(&r).fold(0f32, |m, x| if x.is_finite() { m.max(x.abs()) } else { f32::INFINITY });
                assert!(top < 1e6, "{} a {rate}, giro {round}: {top}", info.id);
            }
        }
        // Dopo il suono, il silenzio torna silenzio.
        let mut f = Fx::new(info, RATE);
        run(&mut f, &noise(1.0, 9600, 3));
        let wait = if info.adds { 480_000 } else { 48_000 };
        run(&mut f, &vec![0.0; wait]);
        assert!(rms_db(&run(&mut f, &vec![0.0; 48_000])) < -100.0, "{}", info.id);
    }
}

/// Solo le altezze attorno a una frequenza.
fn band(y: &[f32], hz: f32) -> Vec<f32> {
    run(&mut fx("equalizzatore", &[("0.acceso", 1.0), ("0.forma", 3.0), ("0.dove", hz / 1.3), ("0.pende", 2.0), ("1.acceso", 1.0), ("1.forma", 4.0), ("1.dove", hz * 1.3), ("1.pende", 2.0)]), y)
}

/// Quanto ci mette la coda a scendere di 60 dB, attorno a una frequenza (integrale di Schroeder).
fn decay(y: &[f32], hz: f32) -> f32 {
    let mut e: Vec<f64> = band(y, hz).iter().map(|x| (*x as f64).powi(2)).collect();
    for i in (0..e.len() - 1).rev() {
        e[i] += e[i + 1];
    }
    let at = |d: f64| e.iter().position(|x| *x < e[0] * 10f64.powf(d / 10.0)).unwrap_or(e.len()) as f32 / RATE;
    2.0 * (at(-35.0) - at(-5.0))
}

#[test]
fn riverbero_dura_quanto_dice() {
    for kind in 0..4 {
        for (vol, dura) in [(40.0, 0.5), (640.0, 2.2), (10_000.0, 5.0)] {
            let set = [("tipo", kind as f32), ("grande", vol), ("dura", dura), ("bassi", 150.0), ("acuti", 50.0), ("muri", 1.0)];
            let mut f = wet("riverbero", &set);
            let mut x = vec![0.0; (dura * 1.5 * RATE) as usize];
            x[0] = 1.0;
            let y = run(&mut f, &x);
            let name = format!("tipo {kind}, {vol} m³, {dura} s");
            near(&format!("{name}: dura"), decay(&y, 1000.0) / dura, 1.0, 0.16);
            near(&format!("{name}: forza"), rms_db(&band(&y, 1000.0)) - rms_db(&band(&x, 1000.0)), 0.0, 4.0);
            if kind < 3 {
                near(&format!("{name}: bassi"), decay(&y, 80.0) / dura, 1.6, 0.35);
                near(&format!("{name}: acuti"), decay(&y, 8000.0) / dura, 0.5, 0.25);
                // Passato il tempo dei primi rimbalzi la coda è fitta come un fruscio: niente colpetti separati (curtosi 3).
                let from = (vol.sqrt() * 0.002f32).max(0.05);
                let t = &y[(from * RATE) as usize..((from + 0.08) * RATE) as usize];
                let (m2, m4) = t.iter().fold((0.0, 0.0), |(a, b), x| (a + x * x, b + x * x * x * x));
                let k = m4 * t.len() as f32 / (m2 * m2);
                println!("{name}: fitta {k:.1}");
                assert!(k < 6.0, "{name}: coda rada, {k}");
            }
        }
    }
    // Congelato resta com'è.
    let mut f = wet("riverbero", &[]);
    run(&mut f, &noise(0.3, 48_000, 5));
    f.set(f.info.index("congela").unwrap(), 1.0);
    let a = rms_db(&run(&mut f, &noise(0.3, 48_000, 6))[24_000..]);
    run(&mut f, &vec![0.0; 960_000]);
    near("dopo venti secondi", rms_db(&run(&mut f, &vec![0.0; 24_000])), a, 1.0);
}

#[test]
fn riverbero_di_un_luogo_vero() {
    // La convoluzione a pezzi è quella fatta a mano, dal primo campione all'ultimo.
    let (a, b) = (noise(1.0, 9000, 31), noise(1.0, 9000, 32));
    let fade = |x: &[f32]| x.iter().enumerate().map(|(i, x)| x * (-(i as f32) / 2500.0).exp()).collect::<Vec<f32>>();
    let (a, b) = (fade(&a), fade(&b));
    let g = 1.0 / (a.iter().chain(&b).map(|x| x * x).sum::<f32>() * 0.5).sqrt();
    let mut f = wet("riverbero", &[("tipo", 4.0), ("dopo", 0.0)]);
    f.sound(&a, &b);
    let (l, r) = (noise(0.3, 14_400, 1), noise(0.3, 14_400, 2));
    let (y, z) = run2(&mut f, &l, &r, None);
    for t in [0usize, 100, 255, 256, 700, 4095, 4096, 5000, 9100, 14_000] {
        let by_hand = |x: &[f32], h: &[f32]| (0..=t.min(h.len() - 1)).map(|k| h[k] * x[t - k]).sum::<f32>() * g;
        near(&format!("sinistra a {t}"), y[t], by_hand(&l, &a), 1e-4);
        near(&format!("destra a {t}"), z[t], by_hand(&r, &b), 1e-4);
    }
}

#[test]
fn eco_sulla_griglia() {
    let hit = |set: &[(&str, f32)]| {
        let mut f = wet("eco", &[&[("carattere", 2.0), ("torna", 50.0), ("oscilla", 0.0), ("bassi", 20.0), ("acuti", 20_000.0)][..], set].concat());
        let mut x = vec![0.0; 96_000];
        x[0] = 1.0;
        run2(&mut f, &x, &x, None)
    };
    let top = |x: &[f32], at: usize| x[at - 40..at + 40].iter().fold(0f32, |m, x| m.max(x.abs()));
    // Tre sedicesimi a 120: 375 ms.
    let (l, _) = hit(&[]);
    let a = top(&l, 18_000);
    assert!(a > 0.6 && top(&l, 12_000) < 1e-4);
    near("la seconda è metà", top(&l, 36_000) / a, 0.5, 0.12);
    let (l, r) = hit(&[("va", 1.0), ("dondola", 60.0)]);
    assert!(top(&l, 21_600) > 0.6 && top(&r, 21_600) < 0.01, "la prima a sinistra, in ritardo");
    assert!(top(&r, 36_000) > 0.25 && top(&l, 36_000) < 0.01, "la seconda a destra, sulla griglia");
    // Al contrario: chi entra per ultimo esce per primo.
    let mut f = wet("eco", &[("carattere", 3.0), ("torna", 0.0), ("bassi", 20.0), ("acuti", 20_000.0)]);
    let ramp: Vec<f32> = sine(500.0, 1.0, 90_000).iter().enumerate().map(|(i, x)| x * (i % 18_000) as f32 / 18_000.0).collect();
    let y = run(&mut f, &ramp);
    let (early, late) = (rms_db(&y[73_000..77_000]), rms_db(&y[83_000..87_000]));
    assert!(early > late + 6.0, "al contrario: {early} poi {late}");
    // Tenuto, gira e non si spegne.
    let mut f = wet("eco", &[("carattere", 2.0), ("oscilla", 0.0)]);
    run(&mut f, &noise(0.2, 48_000, 4));
    f.set(f.info.index("tieni").unwrap(), 1.0);
    let a = rms_db(&run(&mut f, &vec![0.0; 72_000])[36_000..]);
    run(&mut f, &vec![0.0; 480_000]);
    near("tenuto", rms_db(&run(&mut f, &vec![0.0; 36_000])), a, 1.0);
}

#[test]
fn movimento_a_tempo() {
    // Un tremolo di un quarto a 120: due giri al secondo, e il punto più basso cade dove dice il brano.
    let mut f = fx("movimento", &[("moto", 3.0), ("ogni", 1.0), ("profondo", 100.0), ("largo", 0.0)]);
    let mut y = vec![1.0f32; 192_000];
    let mut r = y.clone();
    for (i, (l, r)) in y.chunks_mut(480).zip(r.chunks_mut(480)).enumerate() {
        let beat = 0.4 + i as f64 * 480.0 / 24_000.0;
        f.process(l, r, None, Time { bpm: 120.0, beat, rolling: true });
    }
    let low = (120_000..144_000).min_by(|a, b| y[*a].total_cmp(&y[*b])).unwrap();
    // Il minimo è a un quarto di giro: battuta 0,25.
    near("fase", ((low as f32 / 24_000.0 + 0.4) - 0.25 + 0.5).fract(), 0.5, 0.02);
    assert!(y[low].abs() < 0.01 && y[low + 12_000] > 0.99);
    // Il giro non cambia il volume totale; il vibrato arriva a un semitono.
    let x = noise(0.3, 96_000, 8);
    let (l, r) = run2(&mut fx("movimento", &[("moto", 6.0), ("profondo", 100.0), ("da", 1.0), ("hz", 2.0)]), &x, &x, None);
    let e = |x: &[f32]| x.iter().map(|x| x * x).sum::<f32>();
    near("giro", (e(&l) + e(&r)) / (2.0 * e(&x)), 1.0, 0.02);
    let y = run(&mut fx("movimento", &[("moto", 4.0), ("profondo", 100.0), ("da", 1.0), ("hz", 5.0)]), &sine(1000.0, 0.5, 96_000));
    let zero: Vec<f32> = (48_000..95_999).filter(|i| y[*i] <= 0.0 && y[i + 1] > 0.0).map(|i| i as f32 + y[i] / (y[i] - y[i + 1])).collect();
    let high = zero.windows(2).map(|w| 12.0 * (48.0 / (w[1] - w[0])).log2()).fold(0f32, f32::max);
    near("semitoni", high, 1.0, 0.1);
    // Ogni moto lascia fermi i bassi se glielo si chiede, e nessuno alza il volume di più di 3 dB.
    for kind in 0..8 {
        let set = [("moto", kind as f32), ("da", 1.0), ("hz", 3.0), ("profondo", 100.0), ("bassi", 300.0)];
        let y = run(&mut fx("movimento", &set), &sine(40.0, 0.5, 96_000));
        near(&format!("bassi col moto {kind}"), tone_db(&y[48_000..], 40.0), -6.0, 1.0);
        let g = rms_db(&run(&mut fx("movimento", &set[..4]), &x)) - rms_db(&x);
        assert!(g < 3.0 && g > if kind == 7 { -14.0 } else { -8.0 }, "moto {kind}: {g} dB");
    }
}

#[test]
fn larghezza_e_una_cassa_sola() {
    let (l, r) = (noise(0.3, 96_000, 1), noise(0.3, 96_000, 2));
    let sum = |l: &[f32], r: &[f32]| l.iter().zip(r).map(|(l, r)| (l + r) * 0.5).collect::<Vec<f32>>();
    let gap = |a: &[f32], b: &[f32]| a.iter().zip(b).map(|(a, b)| (a - b).abs()).fold(0f32, f32::max);
    // Allargare, o fare due lati da uno, non cambia che cosa sente chi ha una cassa sola.
    for set in [&[("largo", 180.0)][..], &[("da_una", 1.0), ("bassi", 150.0)]] {
        let (a, b) = run2(&mut fx("larghezza", set), &l, &r, None);
        assert!(gap(&sum(&a, &b)[9600..], &sum(&l, &r)[9600..]) < 1e-5);
    }
    let (a, b) = run2(&mut fx("larghezza", &[("largo", 0.0)]), &l, &r, None);
    assert!(gap(&a[9600..], &b[9600..]) < 1e-6);
    let (a, b) = run2(&mut fx("larghezza", &[("da_una", 1.0)]), &l, &l, None);
    let side: Vec<f32> = a.iter().zip(&b).map(|(a, b)| (a - b) * 0.5).collect();
    near("lati nati dal centro", rms_db(&side[9600..]) - rms_db(&l), -4.4, 0.3);
    // Girare tutto di 45 gradi porta il centro da una parte sola.
    let (a, b) = run2(&mut fx("larghezza", &[("gira", 45.0)]), &l, &l, None);
    assert!(rms_db(&a[9600..]) < -80.0 && rms_db(&b[9600..]) > rms_db(&l) + 2.9);
    // I bassi stanno al centro.
    let (x, y) = (sine(40.0, 0.5, 96_000), sine(40.0, -0.5, 96_000));
    let (a, _) = run2(&mut fx("larghezza", &[("bassi", 160.0)]), &x, &y, None);
    assert!(rms_db(&a[48_000..]) < -50.0);
}

#[test]
fn saturazione_scalda_e_non_stona() {
    let set = |kind: usize, push: f32| [("tipo", kind as f32), ("spinta", push)];
    for kind in 0..4 {
        for push in [0.0, 6.0, 18.0, 36.0] {
            // Quanto si spinge non cambia quanto è forte.
            let y = run(&mut fx("saturazione", &set(kind, push)), &sine(500.0, 0.25, 48_000));
            near(&format!("tipo {kind}, spinta {push}: forza"), rms_db(&y[24_000..]) + 15.05, 0.0, if kind == 3 { 4.5 } else { 1.5 });
        }
        // La quinta armonica di 7100 Hz tornerebbe giù a 12500: lì non deve esserci niente.
        let y = run(&mut fx("saturazione", &set(kind, 24.0)), &sine(7100.0, 0.5, 48_000));
        let bad = tone_db(&y[24_000..], 12_500.0) - tone_db(&y[24_000..], 7100.0);
        assert!(bad < -72.0, "tipo {kind}: nota fuori posto a {bad} dB");
    }
    let second = |kind| {
        let y = run(&mut fx("saturazione", &set(kind, 12.0)), &sine(500.0, 0.5, 48_000));
        tone_db(&y[24_000..], 1000.0) - tone_db(&y[24_000..], 500.0)
    };
    assert!(second(1) > -30.0 && second(0) < -80.0, "valvola {}, nastro {}", second(1), second(0));
    // Piano e senza spinta passa com'è, a ogni altezza.
    for hz in [50.0, 300.0, 2000.0, 9000.0, 18_000.0] {
        let y = run(&mut fx("saturazione", &set(0, 0.0)), &sine(hz, 0.01, 48_000));
        near(&format!("intatto a {hz}"), tone_db(&y[24_000..], hz), -40.0, 0.25);
    }
    // Sotto la nota scelta i bassi non si toccano.
    let y = run(&mut fx("saturazione", &[("tipo", 2.0), ("spinta", 30.0), ("da", 600.0)]), &sine(50.0, 0.7, 96_000));
    assert!(tone_db(&y[48_000..], 150.0) < tone_db(&y[48_000..], 50.0) - 26.0);
}

#[test]
fn transitori_e_sibilanti() {
    // Colpi che sfumano, uno forte e uno piano.
    let hits: Vec<f32> = sine(180.0, 1.0, 96_000).iter().zip(noise(1.0, 96_000, 2)).enumerate().map(|(i, (a, b))| (0.7 * a + 0.3 * b) * (-((i % 48_000) as f32) / 6000.0).exp() * if i < 48_000 { 0.5 } else { 0.05 }).collect();
    let gain = |set: &[(&str, f32)], a: usize, b: usize| {
        let y = run(&mut fx("transitori", &[&[("piano", 100.0), ("zero", 1.0)][..], set].concat()), &hits);
        rms_db(&y[a..b]) - rms_db(&hits[a..b])
    };
    let hard = [("attacco", 100.0)];
    let (loud, soft, late) = (gain(&hard, 48, 480), gain(&hard, 48_048, 48_480), gain(&hard, 9600, 14_400));
    assert!(loud > 5.0 && (loud - soft).abs() < 1.0, "colpo forte {loud}, piano {soft}");
    near("la coda resta", late, 0.0, 0.5);
    let dry = [("coda", -100.0)];
    assert!(gain(&dry, 9600, 14_400) < -6.0, "coda {}", gain(&dry, 9600, 14_400));
    near("il colpo resta", gain(&dry, 48, 480), 0.0, 0.7);
    let y = run(&mut fx("transitori", &[("attacco", 100.0), ("coda", 100.0)]), &sine(300.0, 0.3, 48_000));
    near("una nota tenuta non cambia", tone_db(&y[24_000..], 300.0), -10.46, 0.3);

    // Una vocale e una esse, forti e piano.
    let vowel: Vec<f32> = (1..20).fold(vec![0.0; 48_000], |v, k| v.iter().zip(sine(200.0 * k as f32, 0.3 / (k * k) as f32, 48_000)).map(|(a, b)| a + b).collect());
    let ess = band(&noise(0.5, 48_000, 6), 7000.0);
    for (what, x, want, by) in [("vocale", &vowel, 0.0, 0.1), ("esse", &ess, -8.0, 0.8)] {
        for amp in [1.0, 0.15] {
            let x: Vec<f32> = x.iter().map(|x| x * amp).collect();
            for all in [0.0, 1.0] {
                let y = run(&mut fx("sibilanti", &[("abbassa", all)]), &x);
                near(&format!("{what} a {amp}, modo {all}"), rms_db(&y[24_000..]) - rms_db(&x[24_000..]), if all == 0.0 { want * 0.78 } else { want }, by);
            }
        }
    }
}

#[test]
fn ampli_dai_componenti() {
    // I toni contro il circuito risolto a parte, nodo per nodo.
    let bare = |bass: f32, mid: f32, treble: f32| fx("ampli", &[("testa", 1.0), ("cassa", 5.0), ("bassi", bass), ("medi", mid), ("alti", treble)]);
    for (knobs, want) in [((5.0, 5.0, 5.0), TONE_A), ((8.0, 2.0, 9.0), TONE_B)] {
        let f = bare(knobs.0, knobs.1, knobs.2);
        for (hz, db) in want {
            near(&format!("toni {knobs:?} a {hz}"), f.curve(None, hz), db, 0.05);
        }
    }
    // Il suono piccolo segue la curva disegnata; ogni testata esce a un volume sensato e sporca di più se spinta.
    for head in 0..5 {
        let at = |gain: f32, amp: f32| {
            let mut f = fx("ampli", &[("testa", head as f32), ("guadagno", gain)]);
            run(&mut f, &sine(220.0, amp, 48_000))[24_000..].to_vec()
        };
        let y = at(5.0, 0.2);
        assert!(rms_db(&y) > -30.0 && rms_db(&y) < -8.0, "testata {head}: {}", rms_db(&y));
        let dirt = |y: &[f32]| (2..12).map(|k| 10f32.powf(tone_db(y, 220.0 * k as f32) / 10.0)).sum::<f32>().sqrt() / 10f32.powf(tone_db(y, 220.0) / 20.0);
        let (clean, dirty) = (dirt(&at(0.0, 0.05)), dirt(&at(10.0, 0.3)));
        println!("testata {head}: {:.1} dB, sporco da {clean:.3} a {dirty:.3}", rms_db(&y));
        assert!(dirty > 2.0 * clean && dirty > 0.1, "testata {head}: {clean} {dirty}");
    }
    // A corde ferme il fruscio sparisce.
    let hum = noise(0.0005, 96_000, 4);
    let quiet = |on: f32| rms_db(&run(&mut fx("ampli", &[("testa", 3.0), ("fruscio", on)]), &hum)[48_000..]);
    assert!(quiet(1.0) < quiet(0.0) - 25.0, "{} {}", quiet(0.0), quiet(1.0));
}

#[test]
fn misure_giuste() {
    let mut m = Measures::new(RATE);
    let x = sine(1000.0, 0.1, 480_000);
    m.push(&x, &x);
    near("LUFS", m.loud.integrated(), -20.0, 0.1);
    near("picco", m.peak(), -20.0, 0.05);
    near("fase", m.phase(), 1.0, 0.001);
    let mut bars = [0.0; 96];
    m.tone(&mut bars);
    let at = (96.0 * (1000f32 / 20.0).log(1000.0)) as usize;
    near("tono", bars[at], -20.0, 0.7);
    assert!(bars[at - 8] < -80.0 && bars[at + 8] < -80.0);
    let y: Vec<f32> = x.iter().map(|x| -x).collect();
    m.push(&x, &y);
    near("fase opposta", m.phase(), -1.0, 0.001);
    // Quanto sta ai lati: niente se i due canali sono uguali, metà se uno tace, tutto se sono opposti.
    let zero = vec![0.0; x.len()];
    for (r, side) in [(&x, 0.0), (&zero, 0.5), (&y, 1.0)] {
        let mut m = Measures::new(RATE);
        m.push(&x, r);
        let mut b = [(0.0, 0.0); 96];
        m.bands(&mut b);
        near("ai lati", b[at].1 / b[at].0, side, 0.001);
    }
    // L'accordatore, dalla corda più grave del basso a un do acuto, con molte armoniche e un po' di rumore.
    for (hz, key) in [(30.87f32, 23), (41.2, 28), (82.41, 40), (110.0, 45), (329.63, 64), (440.0, 69), (1046.5, 84)] {
        for cents in [0.0f32, 23.0, -31.0] {
            let f = hz * (cents / 1200.0).exp2();
            let x = (1..6).fold(noise(0.01, 16_384, 3), |v, k| v.iter().zip(sine(f * k as f32, [0.1, 0.2, 0.15, 0.05, 0.05][k - 1], 16_384)).map(|(a, b)| a + b).collect());
            let mut m = Measures::new(RATE);
            m.push(&x, &x);
            let (_, note, off) = m.note(440.0).unwrap_or_else(|| panic!("{f} Hz: nessuna nota"));
            assert_eq!(note, key, "{f} Hz");
            near(&format!("{f} Hz, centesimi"), off, cents, 1.5);
        }
    }
    let mut m = Measures::new(RATE);
    let n = noise(0.3, 16_384, 1);
    m.push(&n, &n);
    assert!(m.note(440.0).is_none(), "il rumore non è una nota");
}

/// Una voce finta: armoniche sotto tre gobbe fisse (la bocca), alla nota data istante per istante.
fn voice(n: usize, note: impl Fn(f32) -> f32) -> Vec<f32> {
    let mut phase = 0f64;
    (0..n)
        .map(|i| {
            let hz = 440.0 * ((note(i as f32 / RATE) - 69.0) / 12.0).exp2();
            phase += hz as f64 / RATE as f64;
            let mouth = |f: f32| [(700.0f32, 130.0f32, 1.0f32), (1220.0, 180.0, 0.6), (2600.0, 260.0, 0.3)].iter().map(|(c, w, g)| g / (1.0 + ((f - c) / w).powi(2))).sum::<f32>() + 0.02;
            (1..40).take_while(|k| *k as f32 * hz < 8000.0).map(|k| mouth(k as f32 * hz) * (std::f64::consts::TAU * (phase * k as f64).fract()).sin() as f32).sum::<f32>() * 0.15
        })
        .collect()
}

/// La nota di un pezzo di suono, con l'accordatore.
fn note_at(y: &[f32], at: usize) -> f32 {
    let mut m = Measures::new(RATE);
    m.push(&y[at - 8192..at], &y[at - 8192..at]);
    m.note(440.0).map_or(0.0, |n| n.1 as f32 + n.2 / 100.0)
}

#[test]
fn intonazione_al_suo_posto() {
    // Una nota calante di 40 centesimi, poi una crescente: escono giuste.
    let x = voice(144_000, |t| if t < 1.5 { 57.0 - 0.4 } else { 60.0 + 0.35 });
    let mut f = fx("intonazione", &[]);
    let d = f.delay();
    let y = run(&mut f, &x);
    println!("ritardo {:.1} ms; {:.2} {:.2}", d as f32 / 48.0, note_at(&y, 60_000), note_at(&y, 140_000));
    near("la", note_at(&y, 60_000), 57.0, 0.03);
    near("do", note_at(&y, 140_000), 60.0, 0.03);
    near("la forza resta", rms_db(&y[20_000..]), rms_db(&x[20_000 - d..144_000 - d]), 0.7);
    // Il timbro è della bocca, non della nota: spostando di cinque semitoni le gobbe restano dove sono.
    let x = voice(96_000, |_| 50.0);
    let bump = |x: &[f32], hz: f32| rms_db(&band(&x[30_000..], hz)) - rms_db(&x[30_000..]);
    for (follow, still) in [(0.0, true), (1.0, false)] {
        let y = run(&mut fx("intonazione", &[("sposta", 7.0), ("timbro", follow)]), &x);
        near("spostata", note_at(&y, 90_000), 57.0, 0.05);
        let moved = (bump(&y, 700.0) - bump(&x, 700.0)).abs().max((bump(&y, 2600.0) - bump(&x, 2600.0)).abs());
        println!("timbro {follow}: {moved:.1} dB");
        assert!((moved < 3.0) == still, "timbro {follow}: {moved}");
    }
    // Il vibrato resta, o si spegne; fuori scala va alla nota più vicina della scala.
    let x = voice(144_000, |t| 61.2 + 0.4 * (std::f32::consts::TAU * 5.5 * t).sin());
    let swing = |set: &[(&str, f32)]| {
        let mut f = fx("intonazione", set);
        let mut y = x.clone();
        let mut r = y.clone();
        let mut span = [f32::MAX, f32::MIN];
        for (i, (l, r)) in y.chunks_mut(480).zip(r.chunks_mut(480)).enumerate() {
            f.process(l, r, None, Time::default());
            if i > 150 {
                span = [span[0].min(f.gain(1)), span[1].max(f.gain(1))];
            }
        }
        span
    };
    let natural = swing(&[("scala", 1.0)]);
    println!("vibrato {natural:?}");
    near("col vibrato", natural[1] - natural[0], 0.8, 0.12);
    near("sulla scala di do", (natural[1] + natural[0]) * 0.5, 62.0, 0.12);
    let robot = swing(&[("modo", 2.0), ("scala", 1.0)]);
    assert!(robot[1] - robot[0] < 0.02 && (robot[0] - 62.0).abs() < 0.02, "{robot:?}");
    // Senza una nota (consonanti, respiri) il suono passa identico.
    let n = noise(0.2, 96_000, 12);
    let mut f = fx("intonazione", &[]);
    let d = f.delay();
    let y = run(&mut f, &n);
    let e = (48_000..96_000).map(|i| (y[i] - n[i - d]).abs()).fold(0.0, f32::max);
    assert!(e < 1e-4, "il respiro cambia di {e}");
}

/// Una voce che parla e tace: mezzo secondo sì, mezzo no, con la nota che si muove.
fn talk(n: usize) -> Vec<f32> {
    let x = voice(n, |t| 48.0 + 2.0 * (3.0 * t).sin() + 0.3 * (31.0 * t).sin());
    x.iter().enumerate().map(|(i, x)| x * (1.0 - ((i % 48_000) as f32 / 12_000.0 - 1.0).abs().powi(4)).max(0.0)).collect()
}

/// La voce del lettore di schermo, fatta con pezzi di parlato: respira, cambia nota e ha consonanti vere.
fn reader() -> Vec<f32> {
    use prisma::audio::resample::{resample, Quality};
    let say = haiku_voce::di("Sessantasei scatole di sassi stanno sotto lo scaffale. Buonasera a tutti, questa è una prova.");
    let p = resample(&prisma::Pcm { rate: haiku_voce::RATE, channels: 1, data: say }, RATE as u32, Quality::Best).unwrap();
    p.data.iter().map(|x| *x as f32 / 32_768.0).collect()
}

#[test]
fn una_voce_che_parla() {
    let one = reader();
    let v = one.repeat(3);
    // Ronzio a una frequenza un po' storta, che la voce copre quasi sempre.
    let hum: Vec<f32> = (0..v.len()).map(|i| [(1.0, 0.02), (3.0, 0.012), (5.0, 0.006)].iter().map(|(h, a)| a * (std::f32::consts::TAU * ((i as f64 * 49.93 * *h as f64 / RATE as f64).fract() as f32) + h).sin()).sum()).collect();
    let x = add(&v, &hum);
    let from = one.len();
    let under = |y: &[f32], d: usize| rms_db(&v[from..v.len() - d]) - rms_db(&(from..v.len() - d).map(|i| y[i + d] - v[i]).collect::<Vec<f32>>());
    let mut f = fx("pulizia", &[("fruscio", 0.0), ("ronzio", 100.0)]);
    let d = f.delay();
    let (was, now, own) = (under(&x, 0), under(&run(&mut f, &x), d), under(&run(&mut fx("pulizia", &[("fruscio", 0.0), ("ronzio", 100.0)]), &v), d));
    println!("ronzio sotto la voce: da {was:.1} a {now:.1} dB; voce senza ronzio intatta entro {own:.1} dB");
    assert!(now > was + 12.0 && own > 25.0);
    // La nota va dove si chiede, in tutta la frase, e la voce non si spegne.
    let note = |x: &[f32], at: usize| {
        let s = &x[at..at + 3200];
        let like = |k: usize| (0..2400).map(|i| s[i] * s[i + k]).sum::<f32>() / ((0..2400).map(|i| s[i] * s[i]).sum::<f32>() * (0..2400).map(|i| s[i + k] * s[i + k]).sum::<f32>()).sqrt().max(1e-9);
        let a: Vec<f32> = (0..700).map(like).collect();
        let tips: Vec<usize> = (45..699).filter(|&k| a[k] > 0.5 && a[k] > a[k - 1] && a[k] >= a[k + 1]).collect();
        let top = tips.iter().fold(0f32, |m, &k| m.max(a[k]));
        tips.into_iter().find(|&k| a[k] > 0.88 * top).filter(|_| rms_db(s) > -38.0).map(|k| 12.0 * (RATE / k as f32).log2())
    };
    for by in [-7.0, 7.0, 12.0] {
        let mut f = fx("intonazione", &[("sposta", by), ("quanto", 0.0)]);
        let d = f.delay();
        let y = run(&mut f, &[&one[..], &vec![0.0; 4800]].concat());
        let mut moved: Vec<f32> = (0..one.len() - 4000).step_by(1200).filter_map(|t| Some(note(&y, t + d)? - note(&one, t)?)).collect();
        moved.sort_by(f32::total_cmp);
        let (low, mid, high) = (moved[moved.len() / 7], moved[moved.len() / 2], moved[moved.len() * 6 / 7]);
        let level = rms_db(&y[d..d + one.len()]) - rms_db(&one);
        println!("sposta {by}: {mid:.2} (fra {low:.2} e {high:.2}), volume {level:.1} dB");
        assert!((mid - by).abs() < 0.1 && (low - by).abs() < 0.5 && (high - by).abs() < 0.5 && level > -3.5);
    }
    // Le esse scendono, il resto della frase no.
    let y = run(&mut fx("sibilanti", &[("quanto", 14.0)]), &one);
    let d = fx("sibilanti", &[]).delay();
    let top = band(&one, 6500.0);
    let hiss = band(&y, 6500.0);
    let (mut ess, mut rest) = (Vec::new(), Vec::new());
    for t in (0..one.len() - 4800).step_by(960) {
        let (h, all) = (rms_db(&top[t..t + 960]), rms_db(&one[t..t + 960]));
        if all > -35.0 {
            let cut = rms_db(&hiss[t + d..t + d + 960]) - h;
            if h > all - 6.0 { ess.push(cut) } else if h < all - 20.0 { rest.push(rms_db(&y[t + d..t + d + 960]) - all) }
        }
    }
    let mean = |v: &[f32]| v.iter().sum::<f32>() / v.len().max(1) as f32;
    println!("esse: {} pezzi, {:.1} dB; vocali: {} pezzi, {:.2} dB", ess.len(), mean(&ess), rest.len(), mean(&rest));
    assert!(ess.len() > 8 && mean(&ess) < -6.0 && rest.len() > 100 && mean(&rest) > -0.2);
}

fn add(a: &[f32], b: &[f32]) -> Vec<f32> {
    a.iter().zip(b).map(|(a, b)| a + b).collect()
}

/// Quanto di `y` non è `x` ritardato di `d`, in dB sotto `x`.
fn error_db(y: &[f32], x: &[f32], d: usize) -> f32 {
    let e: Vec<f32> = (48_000..y.len()).map(|i| y[i] - x[i - d]).collect();
    rms_db(&e) - rms_db(&x[48_000..])
}

#[test]
fn pulizia_toglie_lo_sporco_e_non_la_voce() {
    let n = 240_000;
    let v = talk(n);
    let only = |set: &[(&str, f32)]| fx("pulizia", &[&[("fruscio", 0.0)][..], set].concat());
    // Le pause, dove si sente solo lo sporco.
    let rest = |y: &[f32], d: usize| rms_db(&(1..5).flat_map(|s| y[s * 48_000 + 30_000 + d..s * 48_000 + 44_000 + d].to_vec()).collect::<Vec<f32>>());
    // Fruscio, imparato da solo o da un pezzo scelto.
    let hiss = noise(0.02, n, 77);
    let x = add(&v, &hiss);
    for taught in [false, true] {
        let mut f = fx("pulizia", &[("fruscio", 70.0)]);
        if taught {
            let s = noise(0.02, 48_000, 5);
            f.sound(&s, &s);
        }
        let d = f.delay();
        let y = run(&mut f, &x);
        let (gone, before, after) = (rest(&x, 0) - rest(&y, d.min(3000)), error_db(&x, &v, 0), error_db(&y, &v, d));
        println!("fruscio, imparato {taught}: nelle pause -{gone:.1} dB, voce contro sporco da {:.1} a {:.1}", -before, -after);
        assert!(gone > 14.0 && after < before - 4.0);
    }
    // Una voce già pulita resta com'è.
    let mut f = fx("pulizia", &[]);
    let d = f.delay();
    let own = error_db(&run(&mut f, &v), &v, d);
    println!("voce pulita: cambia di {own:.1} dB");
    assert!(own < -20.0);
    // Ronzio a 60 Hz con le armoniche, trovato da solo.
    let hum = (1..8).fold(vec![0.0; n], |s, k| add(&s, &sine(60.0 * k as f32, 0.03 / k as f32, n)));
    let mut f = only(&[("ronzio", 100.0)]);
    let y = run(&mut f, &add(&v, &hum));
    near("corrente", f.gain(1), 60.0, 0.02);
    let gone = rest(&add(&v, &hum), 0) - rest(&y, 2048);
    println!("ronzio: -{gone:.1} dB");
    assert!(gone > 20.0);
    // La stanza si asciuga.
    let mut r = fx("riverbero", &[("tipo", 0.0), ("dura", 0.6), ("grande", 60.0)]);
    r.mix = 0.4;
    let wet = run(&mut r, &v);
    let y = run(&mut only(&[("stanza", 100.0)]), &wet);
    let gone = rest(&wet, 0) - rest(&y, 2048);
    println!("stanza: -{gone:.1} dB");
    assert!(gone > 8.0);
    // Colpetti: il pezzo rifatto somiglia a quello che c'era.
    let mut x = v.clone();
    for k in 0..60 {
        let at = 48_000 + k * 3100 + (k * 977) % 1500;
        for i in 0..5 {
            x[at + i] += [0.4, -0.5, 0.3, 0.2, -0.1][i];
        }
    }
    let mut f = only(&[("colpetti", 60.0)]);
    let d = f.delay();
    let y = run(&mut f, &x);
    let (before, after) = (error_db(&x, &v, 0), error_db(&y, &v, d));
    println!("colpetti: errore da {before:.1} a {after:.1} dB");
    assert!(after < before - 20.0);
    // In qualunque punto dell'onda cada, anche appena prima di un colpo di voce, e senza toccare l'inizio di una parola.
    let short = |x: &[f32]| {
        let mut f = only(&[("colpetti", 60.0)]);
        let d = f.delay();
        (run(&mut f, x), d)
    };
    let worst = |y: &[f32], d: usize| (d..y.len()).map(|i| (y[i] - v[i - d]).abs()).fold(0f32, f32::max);
    let (y, d) = short(&v[..18_000]);
    let own = worst(&y, d);
    let all: Vec<f32> = (0..350)
        .step_by(5)
        .map(|off| {
            let mut x = v[..18_000].to_vec();
            (0..5).for_each(|i| x[13_000 + off + i] += [0.4, -0.5, 0.3, 0.2, -0.1][i]);
            let (y, d) = short(&x);
            worst(&y, d)
        })
        .collect();
    let bad = all.iter().filter(|e| **e > 0.05).count();
    println!("colpetti in {} posti: {bad} riparati male, il peggiore {:.3}; voce sola {own:.3}", all.len(), all.iter().fold(0f32, |a, b| a.max(*b)));
    // Restano solo quelli caduti proprio sopra il colpo di voce, che nessun vicino può raccontare.
    assert!(own < 0.01 && bad <= 2);
    // Vento: raffiche basse giù, voce intatta quando non soffia.
    let wind: Vec<f32> = run(&mut fx("equalizzatore", &[("0.acceso", 1.0), ("0.forma", 4.0), ("0.dove", 60.0), ("0.pende", 1.0)]), &noise(1.0, n, 9));
    let x = add(&v, &wind);
    let y = run(&mut only(&[("vento", 100.0)]), &x);
    let gone = rest(&x, 0) - rest(&y, 2048);
    let mut f = only(&[("vento", 100.0)]);
    let d = f.delay();
    let own = error_db(&run(&mut f, &v), &v, d);
    println!("vento: -{gone:.1} dB, voce {own:.1}");
    assert!(gone > 15.0 && own < -25.0);
    // Voce sempre uguale: chi parla piano e chi parla forte escono pari.
    let level = |amp: f32| {
        let x: Vec<f32> = [&v[..], &v, &v].concat().iter().map(|x| x * amp).collect();
        let y = run(&mut only(&[("pari", 1.0), ("lufs", -20.0)]), &x);
        let mut m = Measures::new(RATE);
        m.push(&y[480_000..], &y[480_000..]);
        m.loud.integrated()
    };
    let (low, high) = (level(0.4), level(1.6));
    println!("pari: {low:.1} e {high:.1} LUFS");
    near("piano", low, -20.0, 2.0);
    near("forte", high, low, 0.7);
}

/// Il circuito della testata «Crema» risolto nodo per nodo: Hz e dB, rispetto a 800 Hz con tutto a metà.
const TONE_A: [(f32, f32); 5] = [(60.0, 6.02), (200.0, 5.22), (500.0, 1.05), (2000.0, 3.52), (8000.0, 7.01)];
const TONE_B: [(f32, f32); 5] = [(60.0, 9.66), (200.0, 5.54), (500.0, -3.27), (2000.0, 6.11), (8000.0, 10.46)];

/// `cargo test --release --test fx -- --ignored --nocapture`: quanto tempo prende ogni effetto.
#[test]
#[ignore]
fn quanto_costa() {
    let x = noise(0.5, 480_000, 7);
    for mut f in lively() {
        let t = std::time::Instant::now();
        run(&mut f, &x);
        println!("{:14} {:.2}% di un processore, ritardo {:.2} ms", f.info.id, t.elapsed().as_secs_f32() * 10.0, f.delay() as f32 / RATE * 1000.0);
    }
}

/// Ogni manopola girata mentre suona: niente scrocchi e niente memoria nuova.
#[test]
fn si_gira_mentre_suona() {
    use prisma::audio::dsp::Effect;
    let (n, from) = (36_000, 14_400);
    let x = add(&sine(110.0, 0.2, n), &sine(220.0, 0.15, n));
    let mut worst = (-200.0, String::new());
    for mut f in lively() {
        let base: Vec<(usize, f32)> = f.values().iter().copied().enumerate().collect();
        let mut hand = Fx::new(f.info, RATE);
        for i in 0..f.info.params.len() + f.info.each.len() {
            let p = f.info.param(i);
            let to = if p.pick.is_empty() { p.min + (p.max - p.min) * 0.7 } else { (base[i].1 + 1.0) % p.pick.len() as f32 };
            (f.reset(), f.load(&base), hand.load(&base));
            let shape = f.knobs().unwrap().shape;
            let (mut y, mut same) = (x.clone(), true);
            for (b, c) in y.chunks_mut(256).enumerate() {
                if b * 256 >= from && b % 3 == 0 && b * 256 < from + 12_000 {
                    let k = if p.pick.is_empty() { (b * 256 - from) as f32 / 11_500.0 } else { 1.0 };
                    hand.set(i, base[i].1 + (to - base[i].1) * k.min(1.0));
                    same &= hand.knobs().unwrap().shape == shape;
                }
                if !same {
                    break; // qui il motore del brano mette un effetto nuovo
                }
                let (mut r, was) = (c.to_vec(), ALLOCS.with(|c| c.get()));
                f.turn(&hand.knobs().unwrap());
                Effect::process(&mut f, c, &mut r);
                assert_eq!(ALLOCS.with(|c| c.get()), was, "{} {}: alloca", f.info.id, p.id);
            }
            if same {
                assert_eq!(f.values()[i], hand.values()[i]);
                // Il suono è tutto sotto i 300 Hz: sopra i 9000 ci sono solo gli scrocchi.
                let h = run(&mut fx("equalizzatore", &[("0.acceso", 1.0), ("0.forma", 3.0), ("0.dove", 9000.0), ("0.pende", 4.0)]), &y);
                let top = |a: usize, b: usize| 20.0 * h[a..b].iter().fold(1e-9f32, |m, v| m.max(v.abs())).log10();
                let (still, moving) = (top(9600, from).max(top(30_000, 35_000)), top(from, from + 14_000));
                if moving > worst.0 && moving > still + 6.0 {
                    worst = (moving, format!("{} {}", f.info.id, p.id));
                }
            }
        }
    }
    println!("lo scrocchio più forte: {:.0} dB, {}", worst.0, worst.1);
    assert!(worst.0 < -40.0, "{worst:?}");
}
