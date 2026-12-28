extern crate std;
use super::*;
use crate::audio::Stream;
use crate::video::Movie;

fn reader(b: &[u8]) -> impl FnMut(u64, &mut [u8]) -> usize + '_ {
    container::from_slice(b)
}

/// Tutti i fotogrammi da qui in poi, coi loro istanti.
fn shots(p: &mut Pictures, read: &mut ReadAt) -> Vec<(u64, Shot)> {
    let mut v = Vec::new();
    loop {
        match p.step(read) {
            Step::Shot(ms, s) => v.push((ms, s)),
            Step::More => {}
            Step::End => return v,
        }
    }
}

/// I filmati di prova di ogni codec e contenitore.
fn files() -> Vec<(std::string::String, Vec<u8>)> {
    let dir = |d: &str| std::fs::read_dir(d).unwrap().map(|e| e.unwrap().path());
    let mut v: Vec<_> = dir("tests/data").chain(dir("../web/testdata/video")).collect();
    v.sort();
    let film = |p: &std::path::PathBuf| p.extension().is_some_and(|e| ["mp4", "mov", "mkv", "webm", "avi", "ts", "ivf", "y4m"].iter().any(|x| e == *x));
    v.retain(|p| film(p) && !p.to_string_lossy().contains("bomba"));
    v.into_iter().map(|p| (p.file_name().unwrap().to_string_lossy().into_owned(), std::fs::read(&p).unwrap())).collect()
}

/// `f` su ogni filmato, su più processori.
fn each(f: impl Fn(&str, &[u8]) + Sync) {
    let (v, i) = (files(), core::sync::atomic::AtomicUsize::new(0));
    std::thread::scope(|s| {
        for _ in 0..4 {
            s.spawn(|| {
                while let Some((n, b)) = v.get(i.fetch_add(1, core::sync::atomic::Ordering::Relaxed)) {
                    f(n, b);
                }
            });
        }
    });
}

#[test]
fn stessi_fotogrammi_di_movie() {
    let seen = core::sync::atomic::AtomicUsize::new(0);
    each(|nome, b| {
        let Ok(mut m) = Movie::open(b) else { return };
        seen.fetch_add(1, core::sync::atomic::Ordering::Relaxed);
        let mut read = reader(b);
        let mut f = Film::open(b.len() as u64, &mut read).unwrap();
        let p = f.pictures.as_mut().unwrap();
        let v = shots(p, &mut read);
        if v.is_empty() {
            // Pacchetti finti, per le prove dei contenitori.
            assert!(m.frame(m.ms).is_none(), "{nome}: niente immagini");
            return;
        }
        assert!(v.windows(2).all(|w| w[0].0 <= w[1].0), "{nome}: in ordine {:?}", v.iter().map(|x| x.0).collect::<Vec<_>>());
        for (ms, s) in &v {
            m.seek(*ms, usize::MAX);
            assert!(m.shot.as_ref().unwrap().frame() == s.frame(), "{nome}: fotogramma a {ms} ms");
        }
        let shown = (0..m.frames()).filter(|&i| i == 0 || m.frame_ms(i) != m.frame_ms(i - 1)).count();
        assert!(v.len() <= m.frames() && v.len() + 3 >= shown, "{nome}: {} fotogrammi su {shown}", v.len());
        // Salti avanti, indietro e fuori: si vede lo stesso fotogramma.
        let end = m.ms;
        for ms in [end / 2, 0, end * 3 / 4, end / 3, end / 3 + 1, end + 5000, 1] {
            let p = f.pictures.as_mut().unwrap();
            p.seek(ms, &mut read);
            let got = loop {
                match p.step(&mut read) {
                    Step::Shot(at, s) => break (at, s),
                    Step::More => assert!(p.seeking()),
                    Step::End => panic!("{nome}: niente a {ms} ms"),
                }
            };
            m.seek(ms, usize::MAX);
            assert!(m.shot.as_ref().unwrap().frame() == got.1.frame(), "{nome}: salto a {ms} ms, visto {}", got.0);
            let rest = shots(p, &mut read);
            assert_eq!(rest.len(), v.iter().filter(|x| x.0 > got.0).count(), "{nome}: quanti dopo {ms} ms");
        }
    });
    assert!(seen.into_inner() > 50);
}

#[test]
fn stesso_suono_di_stream() {
    let seen = core::sync::atomic::AtomicUsize::new(0);
    each(|nome, b| {
        let Some(mut s) = container::demux(b).ok().and_then(|mut d| Stream::track(&mut d)) else { return };
        seen.fetch_add(1, core::sync::atomic::Ordering::Relaxed);
        let ch = s.channels as usize;
        let mut want: Vec<i32> = Vec::new();
        while let Some(x) = s.next_q31() {
            want.extend_from_slice(x);
        }
        let mut read = reader(b);
        let mut f = Film::open(b.len() as u64, &mut read).unwrap();
        let a = f.sound.as_mut().unwrap();
        assert_eq!((a.rate(), a.channels()), (s.rate, s.channels), "{nome}");
        let mut got = Vec::new();
        while a.next(&mut read, &mut got) {}
        let rate = s.rate as usize;
        assert!((got.len() / ch).abs_diff(want.len() / ch) <= rate / 7, "{nome}: {} contro {}", got.len() / ch, want.len() / ch);
        // Uguale, a meno di un tempo arrotondato dal contenitore.
        let near = |g: &[i32], at: usize| {
            let ms = 2 * rate / 1000 + 2;
            (at.saturating_sub(ms)..=at + ms).map(|k| g.iter().zip(want.get(k * ch..).unwrap_or(&[])).skip(ch * 1000).take(4000).map(|(a, b)| a.abs_diff(*b) >> 16).max().unwrap_or(9999)).min().unwrap()
        };
        assert!(near(&got, 0) <= 1, "{nome}: suono diverso di {}", near(&got, 0));
        let ms = (want.len() / ch) as u64 * 500 / rate as u64;
        a.seek(ms, &mut read);
        assert!(a.ms().abs_diff(ms) <= 1);
        let mut half = Vec::new();
        while a.next(&mut read, &mut half) {}
        // Un decoder che ripartendo non è identico lo è anche col lettore di sempre.
        let at = ms as usize * rate / 1000;
        s.seek(at as u64);
        let same: Vec<i32> = core::iter::from_fn(|| s.next_q31().map(|x| x.to_vec())).flatten().collect();
        let (e, e2) = (near(&half, at), near(&same, at));
        assert!(e <= e2 + 1500, "{nome}: dopo il salto diverso di {e}, l'altro di {e2}");
    });
    assert!(seen.into_inner() > 15);
}

/// L'MP3 di un filmato passa a pacchetti: gli stessi campioni del file da solo.
#[test]
fn mp3_a_pacchetti() {
    let p = crate::audio::tone(44_100, 2, 60_000);
    let mut e = crate::audio::mp3::Mp3Encoder::new(44_100, 192, 60_000).unwrap();
    let mut b = e.head();
    e.push(&p.data.iter().map(|&x| x as f32 / 32768.0).collect::<Vec<_>>(), &mut b);
    e.finish(&mut b);
    let mut s = Stream::open(&b[..]).unwrap();
    let mut want = Vec::new();
    while let Some(x) = s.next_q31() {
        want.extend_from_slice(x);
    }
    let at = b.windows(2).position(|w| w[0] == 0xFF && w[1] & 0xE0 == 0xE0).unwrap();
    let mut got = Vec::new();
    packets(&Track { codec: container::Codec::Mp3, ..Default::default() }, &b[at..]).unwrap().decode(&b[at..], &mut got).unwrap();
    // Il file da solo toglie il ritardo del codificatore: si cerca dove combaciano.
    let ok = (0..3000).any(|k| got.len() >= k * 2 + 40_000 && got[k * 2..][..40_000] == want[..40_000]);
    assert!(ok, "campioni diversi: {} e {}", got.len(), want.len());
}

/// Un file lungo si legge a pezzi: pochi byte per arrivare a metà.
#[test]
fn un_salto_legge_poco() {
    let b = include_bytes!("../../../web/testdata/video/barra.webm");
    let mut read = 0;
    let mut r = |o: u64, d: &mut [u8]| {
        read += d.len();
        container::from_slice(b)(o, d)
    };
    let mut f = Film::open(b.len() as u64, &mut r).unwrap();
    let ms = f.ms / 2;
    let p = f.pictures.as_mut().unwrap();
    p.seek(ms, &mut r);
    while let Step::More = p.step(&mut r) {}
    assert!(read < 2 * b.len(), "{read} byte letti di {}", b.len());
}

/// File tronchi o rovinati: si fermano, senza guai.
#[test]
fn rovinati() {
    each(|nome, b| {
        for k in 1..24 {
            let mut c = b[..b.len() * k / 24].to_vec();
            if k % 2 == 0 {
                let n = c.len();
                (0..40).for_each(|i| c[(i * 7919 + k * 104_729) % n] ^= 0x55);
            }
            let mut read = reader(&c);
            let Ok(mut f) = Film::open(c.len() as u64, &mut read) else { continue };
            if let Some(p) = &mut f.pictures {
                p.seek(f.ms / 2, &mut read);
                for _ in 0..12 {
                    if let Step::End = p.step(&mut read) {
                        break;
                    }
                }
            }
            if let Some(s) = &mut f.sound {
                let mut out = Vec::new();
                s.seek(f.ms / 3, &mut read);
                for _ in 0..12 {
                    if !s.next(&mut read, &mut out) {
                        break;
                    }
                }
                assert!(out.len() < 1 << 24, "{nome}");
            }
        }
    });
}

/// Un WebM senza indice dei salti: si cerca il cluster dalle intestazioni, e il fotogramma è lo stesso.
#[test]
fn senza_indice() {
    let b = include_bytes!("../../../web/testdata/video/barra.webm");
    let mut c = b.to_vec();
    let mut n = 0;
    for i in 0..c.len() - 4 {
        if c[i..i + 4] == [0x1C, 0x53, 0xBB, 0x6B] {
            c[i + 3] = 0x6A;
            n += 1;
        }
    }
    assert!(n > 0, "l'indice c'era");
    let see = |b: &[u8], ms| {
        let mut read = reader(b);
        let mut f = Film::open(b.len() as u64, &mut read).unwrap();
        let p = f.pictures.as_mut().unwrap();
        p.seek(ms, &mut read);
        loop {
            if let Step::Shot(at, s) = p.step(&mut read) {
                return (at, s.frame());
            }
        }
    };
    for ms in [0, 5000, 12_345, 18_900] {
        assert!(see(b, ms) == see(&c, ms), "a {ms} ms");
    }
}
