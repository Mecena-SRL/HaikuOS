//! Il modellino di prova (`tools/llm-prova.py`) dal file alla risposta, su processore e schede.
mod banco;

use banco::*;
use haiku_llm::gguf::File;
use haiku_llm::sample::Sample;
use haiku_llm::talk::{Event, Talk};
use haiku_llm::tok::Tok;
use haiku_llm::Error;

const DATA: &[u8] = include_bytes!("prova.gguf");
const ASK: &str = "Il file system";

fn open() -> File {
    File::open(&mut &DATA[..]).unwrap()
}

fn answer(host: &mut Banco, ask: &str, words: usize) -> String {
    let mut f = open();
    let tok = Tok::new(&mut f).unwrap();
    let mut m = load(host, &f, DATA, 256).unwrap();
    if host.has_card() {
        m.all_gpu();
    }
    let mut t = Talk::new(&f, tok, m, 1);
    t.sample = Sample::sure();
    t.reset("");
    t.ask(ask).unwrap();
    let mut out = String::new();
    while t.counts().0 < words {
        match t.step(host) {
            Event::Text(s) => out += &s,
            Event::Busy => {}
            Event::End => break,
        }
    }
    t.close(host);
    out
}

/// Le stesse parole di llama.cpp, scelte sempre tra le più probabili.
#[test]
fn stessa_risposta_di_llama_cpp() {
    let mut h = Banco::new();
    let got = answer(&mut h, ASK, 32);
    println!("{ASK}{got}");
    assert_eq!(got, include_str!("prova.txt"));
    // E senza AVX2, su un core solo.
    (h.avx2, h.cores) = (false, 1);
    assert_eq!(answer(&mut h, ASK, 32), got);
}

/// La scheda dà le stesse parole, anche quando non ha posto per tutti i pesi.
#[test]
fn sulla_scheda() {
    let want = answer(&mut Banco::new(), ASK, 12);
    for room in [16 << 20, 300 << 10] {
        let mut h = Banco::card(room);
        assert_eq!(answer(&mut h, ASK, 12), want);
        println!("{room}: {} {:?}", h.jobs, h.stats());
        assert!(h.jobs > 29 * 12 && h.stats().local > h.stats().ram / 2, "{} {:?}", h.jobs, h.stats());
    }
}

/// Una lettura lunga a lotti e una parola alla volta portano agli stessi voti.
#[test]
fn lotti() {
    let mut f = open();
    let tok = Tok::new(&mut f).unwrap();
    let mut t = vec![];
    tok.encode("Il disco tiene due copie del sistema: se la nuova non parte, al prossimo avvio torna quella di prima senza chiedere niente.", true, &mut t);
    let mut h = Banco::new();
    let mut m = load(&mut h, &f, DATA, 256).unwrap();
    let mut one = vec![];
    t.iter().for_each(|&t| one = read(&mut h, &mut m, &[t]));
    m.rewind(5);
    let all = read(&mut h, &mut m, &t[5..]);
    assert!(one.iter().zip(&all).all(|(a, b)| (a - b).abs() < 1e-3));
    m.close(&mut h);
}

/// Una conversazione più lunga della memoria va avanti: si perdono solo le battute vecchie.
#[test]
fn dimentica_e_va_avanti() {
    let mut f = open();
    let tok = Tok::new(&mut f).unwrap();
    let mut h = Banco::new();
    let m = load(&mut h, &f, DATA, 96).unwrap();
    let mut t = Talk::new(&f, tok, m, 7);
    t.reset("");
    for _ in 0..20 {
        t.ask(" La rete parte da sola e la scrivania la mostra.").unwrap();
        let mut n = 0;
        while t.step(&mut h) != Event::End && n < 400 {
            n += 1;
            if t.counts().0 >= 20 {
                t.stop();
            }
        }
        assert!(t.model().pos().0 <= 96);
    }
    // Senza fermarla, una risposta si chiude da sola quando la memoria è piena.
    t.ask("Il").unwrap();
    assert!((0..5000).any(|_| t.step(&mut h) == Event::End));
    assert_eq!(t.ask(&"parola ".repeat(200)), Err(Error::Full));
    t.close(&mut h);
}

#[test]
fn poca_memoria() {
    let f = open();
    // Pesi sì, discorso no: si riprova con meno parole, poi si rinuncia e si rende tutto.
    let mut h = Banco::new();
    let all = load(&mut h, &f, DATA, 256).unwrap();
    let bytes = all.bytes();
    all.close(&mut h);
    h.left = bytes + 4096;
    assert_eq!(load(&mut h, &f, DATA, 256).err(), Some(Error::NoSpace));
    assert_eq!(h.left, bytes + 4096);
}

/// File tagliati o rovinati: mai un panico, mai memoria a caso.
#[test]
fn file_rovinati() {
    let mut rng = 1u32;
    let mut next = move || {
        rng ^= rng << 13;
        rng ^= rng >> 17;
        rng ^= rng << 5;
        rng as usize
    };
    let head = 40_000.min(DATA.len());
    let mut h = Banco::new();
    let mut opened = 0;
    for k in 0..1500 {
        let mut d = DATA.to_vec();
        if k % 5 == 0 {
            d.truncate(next() % DATA.len());
        }
        for _ in 0..1 + next() % 4 {
            // Le descrizioni stanno in cima, le dimensioni dei pesi poco prima dei pesi.
            let at = if next() % 2 == 0 { next() % 1200 } else { next() % head };
            if let Some(b) = d.get_mut(at) {
                *b = next() as u8;
            }
        }
        let Ok(mut f) = File::open(&mut &d[..]) else { continue };
        let tok = Tok::new(&mut f);
        h.left = 64 << 20;
        let Ok(mut m) = load(&mut h, &f, &d, 64) else { continue };
        opened += 1;
        m.feed(&[1]).unwrap();
        while m.pos().1 > 0 {
            m.step(&mut h);
        }
        m.close(&mut h);
        if let Ok(t) = tok {
            t.encode("Prova di testo è così.", true, &mut vec![]);
        }
    }
    assert!(opened > 100, "{opened}");
}
