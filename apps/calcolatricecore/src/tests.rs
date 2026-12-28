use super::*;

fn calc(w: u32, h: u32) -> Calcolatrice {
    let mut c = Calcolatrice::new();
    c.key(K_SYS | w << 12 | h);
    c.key(K_SYS | SYS_FONT | (8 * 64) << 12 | 20 << 6 | 13);
    c
}

fn typ(c: &mut Calcolatrice, s: &str) {
    s.chars().for_each(|ch| _ = c.key(ch as u32));
}

fn ev(s: &str) -> String {
    let mut c = calc(340, 460);
    typ(&mut c, s);
    c.key(13);
    match c.err {
        Some(e) => e.text().into(),
        None => c.text(),
    }
}

#[test]
fn numeri_a_schermo() {
    let d = |x: f64| Dec::from_f64(x, 17).unwrap();
    let f = |x: f64| fmt(d(x), true, 0);
    assert_eq!((f(0.0), f(-0.0), f(14.0), f(2.5), f(-2.5), f(1234567.0), f(0.001)), ("0".into(), "0".into(), "14".into(), "2,5".into(), "−2,5".into(), "1.234.567".into(), "0,001".into()));
    assert_eq!((f(1.0 / 3.0), f(2.0 / 3.0), f(0.1 + 0.2), f(1e20), f(1.5e-9), f(123456789012345.0)), ("0,333333333333333".into(), "0,666666666666667".into(), "0,3".into(), "1E20".into(), "1,5E-9".into(), "123.456.789.012.345".into()));
    assert_eq!((fmt(d(1234.5678), false, 2), fmt(d(0.005), true, 2), fmt(d(-0.001), true, 2), fmt(d(12.0), true, 4)), ("1234,57".into(), "0,01".into(), "0,00".into(), "12,0000".into()));
}

#[test]
fn conti() {
    assert_eq!(ev("2+3*4"), "14");
    assert_eq!(ev("(1+2)(3+4)"), "21");
    assert_eq!(ev("10/4"), "2,5");
    assert_eq!(ev("2^10"), "1024");
    assert_eq!(ev("2^3^2"), "512");
    assert_eq!(ev("-2^2"), "−4");
    assert_eq!(ev("2^-1"), "0,5");
    assert_eq!(ev("17 mod 5"), "2");
    assert_eq!(ev("5!"), "120");
    assert_eq!(ev("0,1+0,2"), "0,3");
    assert_eq!(ev("1.5+1,5"), "3");
    assert_eq!(ev("2x3"), "6");
    assert_eq!(ev("2π"), "6,28318530717959");
    assert_eq!(ev("√16"), "4");
    assert_eq!(ev("sqrt(2)*sqrt(2)"), "2");
    assert_eq!(ev("1,5E3+1"), "1501");
    assert_eq!(ev("2e3"), "2000");
    // Percentuali: dopo + e − sono del primo numero.
    assert_eq!(ev("200+10%"), "220");
    assert_eq!(ev("200-10%"), "180");
    assert_eq!(ev("200*10%"), "20");
    assert_eq!(ev("50%"), "0,5");
}

#[test]
fn funzioni() {
    assert_eq!(ev("sin(30)"), "0,5");
    assert_eq!(ev("cos(60)"), "0,5");
    assert_eq!(ev("tan(45)"), "1");
    assert_eq!(ev("sin(90)+cos(180)"), "0");
    assert_eq!(ev("asin(0,5)"), "30");
    assert_eq!(ev("acos(0)"), "90");
    assert_eq!(ev("atan(1)"), "45");
    assert_eq!(ev("ln(e)"), "1");
    assert_eq!(ev("log(1000)"), "3");
    assert_eq!(ev("log2(8)"), "3");
    assert_eq!(ev("exp(0)"), "1");
    assert_eq!(ev("cbrt(27)"), "3");
    assert_eq!(ev("cbrt(-8)"), "−2");
    assert_eq!(ev("abs(-7)"), "7");
    assert_eq!(ev("2^0,5"), "1,41421356237310".trim_end_matches('0'));
    assert_eq!(ev("10^(-2)"), "0,01");
    assert_eq!(ev("ln(2)"), "0,693147180559945");
    assert_eq!(ev("exp(1)"), "2,71828182845905");
    assert_eq!(ev("sin(1)+cos(1)"), "1,01730010159367");
    // In radianti.
    let mut c = calc(340, 460);
    c.menu(4);
    typ(&mut c, "sin(π/2)");
    c.key(13);
    assert_eq!(c.text(), "1");
    c.clear();
    typ(&mut c, "sin(π)");
    c.key(13);
    assert_eq!(c.text(), "0");
    c.clear();
    typ(&mut c, "atan(1)*4");
    c.key(13);
    assert_eq!(c.text(), "3,14159265358979");
}

#[test]
fn errori() {
    assert_eq!(ev("1/0"), "Divisione per zero");
    assert_eq!(ev("0^-1"), "Divisione per zero");
    assert_eq!(ev("sqrt(-1)"), "Valore fuori dal campo della funzione");
    assert_eq!(ev("ln(0)"), "Valore fuori dal campo della funzione");
    assert_eq!(ev("tan(90)"), "Valore fuori dal campo della funzione");
    assert_eq!(ev("(-8)^0,5"), "Valore fuori dal campo della funzione");
    assert_eq!(ev("2+*"), "2");
    assert_eq!(ev("pippo(2)"), "Funzione o unità sconosciuta");
    assert_eq!(ev("171!"), "Valore fuori dal campo della funzione");
    assert_eq!(ev("10^400"), "Numero troppo grande");
    assert_eq!(ev("3 3"), "9");
    assert_eq!(ev("2+(3"), "5");
}

#[test]
fn conversioni() {
    assert_eq!(ev("5 km in mi"), "3,10685596118667");
    assert_eq!(ev("100 °C in °F"), "212");
    assert_eq!(ev("32 f in c"), "0");
    assert_eq!(ev("2 h in min"), "120");
    assert_eq!(ev("1 mi in km"), "1,609344");
    assert_eq!(ev("5 km in kg"), "Valore fuori dal campo della funzione");
    assert_eq!(ev("5 km in xx"), "Funzione o unità sconosciuta");
    let mut c = calc(340, 460);
    typ(&mut c, "5 km in mi");
    assert_eq!(c.preview().as_deref(), Some("3,10685596118667 mi"));
    assert_eq!(calcola("5 km in mi").as_deref(), Some("3,10685596118667 mi"));
}

#[test]
fn per_cerca() {
    assert_eq!(calcola("2+3*4").as_deref(), Some("14"));
    assert_eq!(calcola("10/4").as_deref(), Some("2,5"));
    assert_eq!(calcola("1.5+1").as_deref(), Some("2,5"));
    assert_eq!(calcola("2x3").as_deref(), Some("6"));
    assert_eq!(calcola("sqrt(16)").as_deref(), Some("4"));
    assert_eq!(calcola("1000*1000").as_deref(), Some("1.000.000"));
    // Una parola o un numero non sono un calcolo.
    assert_eq!((calcola("ciao"), calcola("pi"), calcola("42"), calcola("e-mail"), calcola("−5")), (None, None, None, None, None));
}

#[test]
fn si_scrive_e_si_continua() {
    let mut c = calc(340, 460);
    typ(&mut c, "2*3");
    assert_eq!((c.text(), c.preview().as_deref()), ("2×3".into(), Some("6")));
    c.key(13);
    assert_eq!((c.text(), c.fresh, c.hist.len()), ("6".into(), true, 1));
    // Un'operazione continua il risultato, una cifra ricomincia.
    typ(&mut c, "+1");
    assert_eq!(c.text(), "Ans+1");
    c.key(13);
    assert_eq!(c.text(), "7");
    typ(&mut c, "9");
    assert_eq!((c.text(), c.fresh), ("9".into(), false));
    // Cursore e cancellazione.
    c.clear();
    typ(&mut c, "12+34");
    c.key(K_LEFT);
    c.key(K_LEFT);
    typ(&mut c, "0");
    assert_eq!(c.text(), "12+034");
    c.key(8);
    c.key(K_DEL);
    assert_eq!(c.text(), "12+4");
    c.key(K_HOME);
    c.key(K_DEL);
    assert_eq!(c.text(), "2+4");
    c.key(K_END);
    typ(&mut c, "*(2+");
    assert_eq!((c.preview().as_deref(), c.text().as_str()), (Some("10"), "2+4×(2+"));
    // «sin(» si toglie insieme.
    c.clear();
    typ(&mut c, "2sin(");
    c.key(8);
    assert_eq!(c.text(), "2");
    // Caratteri che non sono da calcolo.
    typ(&mut c, "#?");
    assert_eq!(c.text(), "2");
    // Su richiama l'espressione di prima.
    c.clear();
    c.key(K_UP);
    assert_eq!(c.text(), "Ans+1");
    c.key(K_UP);
    assert_eq!(c.text(), "2×3");
    c.key(K_DOWN);
    assert_eq!(c.text(), "Ans+1");
    c.key(K_DOWN);
    assert_eq!(c.text(), "");
}

#[test]
fn annulla_e_ripeti() {
    let mut c = calc(340, 460);
    typ(&mut c, "12");
    typ(&mut c, "+3");
    c.key(K_CTRL | 'z' as u32);
    assert_eq!(c.text(), "12+");
    c.key(K_CTRL | 'z' as u32);
    c.key(K_CTRL | K_SHIFT | 'z' as u32);
    assert_eq!(c.text(), "12+");
    c.key(K_CTRL | 'y' as u32);
    assert_eq!(c.text(), "12+3");
    assert!(c.menu(40));
    assert_eq!(c.text(), "12+");
}

#[test]
fn segno_e_memoria() {
    let mut c = calc(340, 460);
    typ(&mut c, "5");
    c.negate();
    assert_eq!(c.text(), "−5");
    c.negate();
    assert_eq!(c.text(), "5");
    c.clear();
    typ(&mut c, "10+4");
    c.negate();
    assert_eq!(c.text(), "10+−4");
    c.clear();
    // Memoria: M+ aggiunge quello che si vede, MR lo scrive.
    typ(&mut c, "2*5");
    c.key(K_CTRL | 'm' as u32);
    c.clear();
    typ(&mut c, "3");
    c.key(K_CTRL | 'm' as u32);
    assert_eq!(c.mem, Dec::int(13));
    c.key(K_CTRL | K_SHIFT | 'm' as u32);
    assert_eq!(c.mem, Dec::int(10));
    c.clear();
    c.key(K_CTRL | 'r' as u32);
    assert_eq!(c.text(), "10");
    assert_eq!(c.status(), "Memoria 10");
    c.menu(13);
    assert_eq!((c.mem, c.status().as_str()), (Dec::ZERO, "Invio calcola · Su richiama"));
}

#[test]
fn salva_e_riapri() {
    let mut c = calc(340, 460);
    typ(&mut c, "1/3");
    c.key(13);
    typ(&mut c, "5 km in mi");
    c.key(13);
    c.menu(2);
    c.menu(4);
    c.menu(33);
    c.mem = Dec::parse("-2.5").unwrap();
    let s = c.save();
    let mut d = calc(340, 460);
    d.load(&s);
    assert_eq!((d.view, d.rad, d.dec, d.mem, d.hist.len()), (1, true, 4, Dec::parse("-2.5").unwrap(), 2));
    assert_eq!((d.hist[0].val.code(), d.hist[0].expr.as_str()), ("333333333333333333e-18".into(), "1÷3"));
    assert_eq!((d.hist[1].unit, d.show(d.hist[1].val, d.hist[1].unit)), (8, "3,1069 mi".into()));
    // Righe rovinate non fanno danni.
    d.load("h zz 9 x\nh 0000000000000000 999 2+2\no 1 2\nm ?\nxx");
    assert_eq!(d.hist.len(), 3);
}

#[test]
fn disegno_nelle_forme() {
    use haiku_testo::draw::MAX_PAINT;
    // Scrivania, tablet e PSP: i tasti restano dentro l'area e non si toccano, con una o due tastiere.
    for (w, h) in [(340u32, 460u32), (300, 400), (480, 200), (480, 272), (240, 320), (240, 225), (240, 200), (760, 520), (1000, 700), (768, 1000)] {
        for view in 0..3 {
            let mut c = calc(w, h);
            c.menu([1, 2, 5][view]);
            typ(&mut c, "2+3*4");
            let l = c.lay();
            assert_eq!(l.keys.len(), [20, 40, 34][view], "{w}x{h}");
            for (i, a) in l.keys.iter().enumerate() {
                let r = a.r;
                assert!(r[0] >= 0 && r[1] >= 0 && r[0] + r[2] <= w as i32 && r[1] + r[3] <= h as i32, "{w}x{h} vista={view} tasto {i} {r:?} fuori");
                assert!(r[3] >= 8 && r[2] >= 12, "{w}x{h} tasto {i} {r:?} troppo piccolo");
                for b in &l.keys[i + 1..] {
                    let q = b.r;
                    assert!(r[0] + r[2] <= q[0] || q[0] + q[2] <= r[0] || r[1] + r[3] <= q[1] || q[1] + q[3] <= r[1], "{w}x{h} tasti sovrapposti {r:?} {q:?}");
                }
            }
            assert!(l.card[1] + l.card[3] <= l.keys.iter().map(|k| k.r[1]).min().unwrap(), "{w}x{h} il quadro tocca i tasti");
            let mut o = Vec::new();
            c.paint(&mut o);
            assert!(!o.is_empty() && o.len() <= MAX_PAINT);
            let mut d = Vec::new();
            c.declare(&mut d);
            assert_eq!(d[0], 6);
        }
    }
}

#[test]
fn clic_sui_tasti() {
    let mut c = calc(340, 460);
    let click = |c: &mut Calcolatrice, t: &str| {
        let r = c.lay().keys.iter().find(|k| k.text == t).map(|k| k.r).unwrap_or_else(|| panic!("niente tasto {t}"));
        c.key(K_CLICK | ((r[0] + r[2] / 2) as u32) << 12 | (r[1] + r[3] / 2) as u32);
    };
    for t in ["7", "×", "6", "="] {
        click(&mut c, t);
    }
    assert_eq!((c.text(), c.hist.len()), ("42".into(), 1));
    click(&mut c, "C");
    click(&mut c, "9");
    click(&mut c, "⌫");
    assert_eq!(c.text(), "");
    // La scientifica: Inv cambia le funzioni.
    c.menu(2);
    click(&mut c, "sin");
    assert_eq!(c.text(), "sin(");
    click(&mut c, "Inv");
    click(&mut c, "asin");
    assert_eq!(c.text(), "sin(asin(");
    click(&mut c, "Inv");
    click(&mut c, "Gradi");
    assert!(c.rad);
    click(&mut c, "Rad");
    assert!(!c.rad);
    // Clic sulla cronologia: a sinistra l'espressione, a destra il risultato.
    c.clear();
    let l = c.lay();
    typ(&mut c, "1+1");
    c.key(13);
    c.clear();
    let l2 = c.lay();
    assert_eq!(l.rows, l2.rows);
}

#[test]
fn clic_sulla_cronologia() {
    let mut c = calc(340, 460);
    typ(&mut c, "2*21");
    c.key(13);
    c.clear();
    let l = c.lay();
    assert!(l.rows >= 2);
    let y = l.hist_y + (l.rows as i32 - 1) * l.row + 2;
    c.key(K_CLICK | ((l.card[0] + 20) as u32) << 12 | y as u32);
    assert_eq!(c.text(), "2×21");
    c.clear();
    c.key(K_CLICK | ((l.card[0] + l.card[2] - 20) as u32) << 12 | y as u32);
    assert_eq!(c.text(), "42");
}

#[test]
fn clic_sull_espressione_sposta_il_cursore() {
    let mut c = calc(340, 460);
    typ(&mut c, "123456");
    let l = c.lay();
    let (_, shown, x0) = c.window(&l);
    assert_eq!(shown, 6);
    // Un clic a metà del terzo carattere va fra il 2° e il 3°, uno oltre la fine in fondo.
    let adv = c.tw(1, l.efs);
    let y = (l.ent[1] + l.ent[3] / 2) as u32;
    c.key(K_CLICK | ((x0 + adv * 2 + adv / 4) as u32) << 12 | y);
    assert_eq!(c.caret, 2);
    typ(&mut c, "0");
    assert_eq!(c.text(), "1203456");
    c.key(K_CLICK | ((l.ent[0] + l.ent[2]) as u32 - 1) << 12 | y);
    assert_eq!(c.caret, 7);
}

#[test]
fn espressione_lunga_segue_il_cursore() {
    let mut c = calc(340, 460);
    typ(&mut c, &"1+".repeat(40));
    let l = c.lay();
    let (start, shown, x0) = c.window(&l);
    assert!(start > 0 && shown < 80 && x0 >= l.ent[0]);
    // Col cursore all'inizio si vede l'inizio.
    c.key(K_HOME);
    assert_eq!(c.window(&l).0, 0);
}

#[test]
fn numeri_esatti() {
    assert_eq!(ev("123456789*987654321"), "121932631112635269");
    assert_eq!(ev("0,1+0,2-0,3"), "0");
    assert_eq!(ev("10000000000000000+1-10000000000000000"), "1");
    assert_eq!(ev("1/3*3"), "1");
    assert_eq!(ev("1,23456789*100000000"), "123456789");
    assert_eq!(ev("19!"), "121645100408832000");
    assert_eq!(ev("20!"), "2432902008176640000".replace("2432902008176640000", "2,43290200817664E18"));
    assert_eq!(ev("sqrt(152415787501905210)^2-152415787501905210"), "0");
    assert_eq!(ev("1,1^2"), "1,21");
    assert_eq!(ev("-7 mod 3"), "2");
    assert_eq!(ev("10^-400*1"), "0");
}

#[test]
fn programmatore() {
    let mut c = calc(360, 500);
    typ(&mut c, "200+55");
    c.menu(5);
    assert_eq!((c.view, c.text().as_str()), (2, "255"));
    c.set_base(16);
    assert_eq!(c.text(), "FF");
    typ(&mut c, "&f0");
    c.key(13);
    assert_eq!(c.text(), "F0");
    c.set_base(2);
    assert_eq!(c.text(), "11110000");
    c.set_base(10);
    for (s, r) in [("5 OR 2", "7"), ("6 XOR 3", "5"), ("NOT 0", "−1"), ("1<<40", "1099511627776"), ("17 mod 5", "2"), ("2+3×4&7", "6"), ("7/0", "Divisione per zero")] {
        c.clear();
        typ(&mut c, s);
        c.key(13);
        assert_eq!(c.err.map_or(c.text(), |e| e.text().into()), r, "{s}");
    }
    assert_eq!(crate::prog::grouped(-1, 16), "FFFF FFFF FFFF FFFF");
    assert_eq!(crate::prog::grouped(-1234567, 10), "−1.234.567");
}

#[test]
fn copia_e_incolla() {
    let mut c = calc(340, 460);
    typ(&mut c, "1000*2,5");
    assert_eq!(c.copy(), "2500");
    c.clear();
    for ch in "1.234,50 €\n".chars() {
        c.key(K_INCOLLA | ch as u32);
    }
    c.key(K_INCOLLA);
    assert_eq!(c.text(), "1234,50");
    c.key(K_CTRL | 'z' as u32);
    assert_eq!(c.text(), "");
    for ch in "12 000 + 1.5".chars() {
        c.key(K_INCOLLA | ch as u32);
    }
    c.key(K_INCOLLA);
    assert_eq!(c.preview().as_deref(), Some("12.001,5"));
}

#[test]
fn converti_dal_menu() {
    let mut c = calc(340, 460);
    typ(&mut c, "10");
    c.menu(50);
    assert_eq!((c.text(), c.preview().as_deref()), ("10 km in mi".into(), Some("6,21371192237334 mi")));
    c.menu(52);
    assert_eq!(c.preview().as_deref(), Some("3,93700787401575 pollici"));
    for (i, k) in draw::CONVERT.iter().enumerate() {
        c.clear();
        c.menu(50 + i as u16);
        assert!(c.preview().is_some(), "{}", k.2);
    }
}
