use super::*;

fn typed(t: &mut Testo, s: &str) {
    for c in s.chars() {
        t.key(if c == '\n' { 13 } else { c as u32 });
    }
}
const fn ctrl(c: char) -> u32 {
    K_CTRL | c as u32
}

#[test]
fn testo_a_piu_righe_dal_sistema() {
    let (mut s, mut p) = (String::from("più è"), usize::MAX);
    for (k, dopo) in [
        (b'!' as u32, "più è!"),
        (K_SYS | SYS_TESTO | 3, "più è!"),
        (13, "più\n è!"),
        (8, "più è!"),
        (K_SYS | SYS_TESTO | SYS_VIA | 2, "p è!"),
        ('ò' as u32, "pò è!"),
        (K_SYS | SYS_TESTO | 99, "pò è!"),
        (K_PAROLA, "pò "),
        (K_TUTTO, ""),
        (8, ""),
    ] {
        assert!(scrivi(&mut s, &mut p, k));
        assert_eq!(s, dopo);
    }
    assert!(!scrivi(&mut s, &mut p, 27));
}

#[test]
fn le_lettere_di_fila_si_annullano_insieme() {
    let mut t = Testo::new("", "nota.txt");
    typed(&mut t, "ciao mondo");
    t.key(ctrl('z'));
    assert_eq!(t.text(), "ciao ");
    t.key(ctrl('z'));
    assert_eq!(t.text(), "");
    t.key(K_CTRL | K_SHIFT | 'Z' as u32);
    assert_eq!((t.text().as_str(), t.cur), ("ciao ", at(0, 5)));
    // Scrivere sopra la selezione la sostituisce.
    t.key(K_HOME | K_SHIFT);
    typed(&mut t, "x");
    assert_eq!(t.text(), "x");
}

#[test]
fn a_capo_tiene_il_rientro_e_home_va_al_primo_carattere() {
    let mut t = Testo::new("    let a = 1;", "a.rs");
    t.key(K_END);
    typed(&mut t, "\nb");
    assert_eq!(t.lines[1], "    b");
    t.key(K_HOME);
    assert_eq!(t.cur, at(1, 4));
    t.key(K_HOME);
    assert_eq!(t.cur, at(1, 0));
    // Tab sul blocco rientra tutte le righe, Maiusc+Tab le riporta.
    t.key(K_CTRL | 'a' as u32);
    t.key(9);
    assert_eq!(t.text(), "        let a = 1;\n        b");
    t.key(9 | K_SHIFT);
    t.key(9 | K_SHIFT);
    assert_eq!(t.text(), "let a = 1;\nb");
}

#[test]
fn cerca_sostituisci_e_vai_alla_riga() {
    let mut t = Testo::new("uno due\nDue tre\ndue", "n.txt");
    t.key(ctrl('f'));
    typed(&mut t, "due");
    assert_eq!((t.sel(), t.count()), (Some((at(0, 4), at(0, 7))), (1, 3)));
    t.key(K_F1 + 2);
    assert_eq!(t.count(), (2, 3));
    // Maiuscole e minuscole contano solo con Aa.
    t.key(K_MENU | 11);
    t.fields[1] = "2".into();
    t.focus = Some(1);
    t.key(13 | K_CTRL);
    assert_eq!(t.text(), "uno 2\n2 tre\n2");
    t.key(27);
    t.key(ctrl('z'));
    assert_eq!(t.text(), "uno due\nDue tre\ndue", "un solo passo");
    t.key(ctrl('g'));
    typed(&mut t, "3x\n");
    assert_eq!((t.cur, t.bar), (at(2, 0), Bar::None));
    // La parola scelta va nel campo tutta scelta: il primo tasto la sostituisce.
    t.key(K_RIGHT | K_SHIFT);
    t.key(ctrl('f'));
    assert_eq!(t.fields[0], "d");
    typed(&mut t, "tre");
    assert_eq!((t.fields[0].as_str(), t.count().1), ("tre", 1));
}

#[test]
fn sostituisci_sta_sotto_il_titolo() {
    let mut t = Testo::new("uno due\ndue", "n.txt");
    t.resize(Metrics { w: 600, h: 400, lh: 20, fs: 13, adv64: 512, cells: false, dito: false });
    t.key(K_SYS | SYS_CERCA | 1);
    typed(&mut t, "due");
    t.key(ctrl('r'));
    // La parola da cercare c'è già: i tasti vanno a quella nuova, il testo scende sotto la riga.
    assert_eq!((t.focus, t.riga_h(), t.bar_h()), (Some(1), 40, 0));
    typed(&mut t, "2");
    let mut o = Vec::new();
    t.paint(&mut o);
    assert!(t.in_barra(39) && !t.in_barra(40));
    o.clear();
    t.declare_cerca(&mut o);
    assert_eq!(o[1], 2, "senza tasti, ma aperta");
    let r = t.btns.iter().find(|b| b.1 == 5).unwrap().0;
    t.click(r[0] + 2, r[1] + 2, false);
    assert_eq!((t.text().as_str(), t.count()), ("uno 2\ndue", (1, 1)));
    // Un clic nel testo conta dalla riga in giù; Esc chiude tutto.
    t.click(1, 40 + 4 + 20 + 5, false);
    assert_eq!((t.cur.row, t.focus, t.bar), (1, None, Bar::Replace));
    t.key(27);
    assert_eq!((t.riga_h(), t.bar), (0, Bar::None));
}

#[test]
fn commenti_e_colori_del_codice() {
    let mut t = Testo::new("let s = \"a\"; // ok\nfn f() {}", "m.rs");
    assert_eq!(t.lang, Lang::Rust);
    assert!(!t.wrap, "il codice non va a capo");
    let sp = spans_(Lang::Rust, &t.lines[0]);
    assert_eq!(sp, [(0, 3, Tint::Key), (8, 11, Tint::Str), (13, 18, Tint::Comment)]);
    t.key(ctrl('a'));
    t.key(ctrl('d'));
    assert_eq!(t.lines[1], "// fn f() {}");
    t.key(ctrl('d'));
    assert_eq!(t.lines[0], "let s = \"a\"; // ok");
    assert_eq!(spans_(Lang::Markdown, "# Titolo"), [(0, 8, Tint::Head)]);
    assert_eq!(Lang::of("Cargo.toml"), Lang::Conf);
}

#[test]
fn a_capo_automatico_e_frecce_sui_pezzi() {
    assert_eq!(wrap_at("aaa bbb ccc", 8), [0, 8]);
    let mut t = Testo::new("aaa bbb ccc", "n.txt");
    t.resize(Metrics { w: 8 * 8 + t.x0() + 8, ..t.m });
    assert_eq!(t.cols(), 8);
    t.key(K_DOWN);
    assert_eq!(t.cur, at(0, 8), "giù va al pezzo sotto");
    t.key(K_MENU | 21);
    assert!(!t.wrap);
}

#[test]
fn disegno_misure_e_clic() {
    let mut t = Testo::new("alfa\nbeta", "n.txt");
    t.key(K_SYS | 400 << 12 | 300);
    t.key(K_SYS | SYS_FONT | 512 << 12 | 20 << 6 | 13);
    assert_eq!((t.m.w, t.m.h, t.m.adv64, t.m.lh, t.m.fs), (400, 300, 512, 20, 13));
    // Clic sulla seconda riga dopo «be», poi Maiusc+clic estende.
    let x0 = t.x0();
    t.key(K_CLICK | ((x0 + 16) as u32) << 12 | 4 + 20 + 5);
    assert_eq!(t.cur, at(1, 2));
    t.key(K_CLICK | K_SHIFT | (x0 as u32) << 12 | 5);
    assert_eq!(t.sel(), Some((at(0, 0), at(1, 2))));
    let mut o = Vec::new();
    t.paint(&mut o);
    let has = |s: &str| o.windows(s.len()).any(|w| w == s.as_bytes());
    assert!(has("alfa") && has("beta") && has("2"));
    t.declare(&mut o);
    assert_eq!(o[0], 6);
    assert!(o.windows(8).any(|w| w == b"Modifica"));
    // Un testo enorme non esce dallo spazio dei comandi.
    let big = "fn x() { let y = \"zzz\"; } // commento lungo\n".repeat(400);
    let mut t = Testo::new(&big, "b.rs");
    t.key(K_SYS | 4000 << 12 | 4000);
    t.paint(&mut o);
    assert!(o.len() <= draw::MAX_PAINT);
}

#[test]
fn la_barra_si_usa_col_mouse() {
    let mut t = Testo::new("a b a", "n.txt");
    t.key(ctrl('r'));
    typed(&mut t, "a");
    let mut o = Vec::new();
    t.paint(&mut o);
    // «Tutti» è l'ultimo pulsante della seconda riga.
    let r = t.btns.iter().find(|b| b.1 == 6).unwrap().0;
    t.fields[1] = "x".into();
    assert_eq!(t.key(K_CLICK | ((r[0] + 2) as u32) << 12 | (r[1] + 2) as u32), Some(true));
    assert_eq!(t.key(K_CTRL | 'k' as u32), None, "Ctrl+K resta al sistema");
    assert_eq!(t.text(), "x b x");
}

/// L'indice riconosce titoli, funzioni e tipi; il clic su una riga porta lì, trascinando dalla barra non si sceglie.
#[test]
fn indice_e_trovati_nella_barra_laterale() {
    let v = |l, s: &str| syntax::voce(l, s).map(|(g, t)| (g, String::from(t)));
    let f = |t: &str| Some((syntax::FUNZIONE, String::from(t)));
    let ty = |t: &str| Some((syntax::TIPO, String::from(t)));
    assert_eq!(v(Lang::Markdown, "## Le righe"), Some((2, "Le righe".into())));
    assert_eq!((v(Lang::Markdown, "#tag"), v(Lang::Plain, "fn x()")), (None, None));
    assert_eq!((v(Lang::Rust, "    pub(crate) const fn alza(&self) {"), v(Lang::Rust, "impl<T> Lato<T> {"), v(Lang::Rust, "impl Side for () {")), (f("alza"), ty("Lato<T>"), ty("Side for ()")));
    assert_eq!((v(Lang::Rust, "pub struct Lato<T> {"), v(Lang::Rust, "let fn_ = 3;"), v(Lang::Python, "    async def leggi(a):")), (ty("Lato"), None, f("leggi")));
    assert_eq!((v(Lang::C, "static int somma(int a) {"), v(Lang::C, "    if (a) {"), v(Lang::C, "struct pezzo {"), v(Lang::C, "struct pezzo p;")), (f("somma"), None, ty("pezzo"), None));
    assert_eq!((v(Lang::Shell, "pulisci() {"), v(Lang::Shell, "function vai {"), v(Lang::Json, "{")), (f("pulisci"), f("vai"), None));

    let mut t = Testo::new("struct A;\nfn uno() {}\nfn due() {}\nuno();\n", "a.rs");
    t.key(K_SYS | 900 << 12 | 600);
    let mut o = Vec::new();
    t.paint(&mut o);
    assert!(t.voci.is_empty() && t.sx() == 0, "chiusa finché non la si apre");
    assert_eq!(t.key(K_F1 + 8), Some(false));
    t.paint(&mut o);
    assert!(t.sx() > 0 && t.voci.len() == 3);
    let clic = |r: [i32; 4], k: u32| K_CLICK | k | ((r[0] + 9) as u32) << 12 | (r[1] + 9) as u32;
    let due = t.voci[2].0;
    assert_eq!(t.key(clic(due, 0)), Some(false));
    assert_eq!(t.key(clic([due[0], 400, 0, 0], K_SHIFT)), Some(false));
    assert_eq!((t.cur, t.sel()), (at(2, 0), None));
    // La sezione si piega dal titolo: due sezioni, le righe della prima spariscono.
    let sotto = |t: &Testo| t.voci.iter().filter(|v| v.0[3] > 0).count();
    t.key(clic([t.voci[0].0[0], t.voci[0].0[1] - 20, 0, 0], 0));
    t.paint(&mut o);
    assert_eq!(sotto(&t), 2);
    // Cercando la barra passa ai punti trovati, e il clic sceglie quello.
    t.key(ctrl('f'));
    typed(&mut t, "uno");
    t.paint(&mut o);
    assert_eq!((t.posti.pagina, t.voci.len()), (1, 2));
    t.key(clic(t.voci[1].0, 0));
    assert_eq!((t.sel(), t.on_hit()), (Some((at(3, 0), at(3, 3))), true));
}

#[test]
fn a_capo_su_misura() {
    let m = Metrics::default();
    // «i» stretta, «W» larga, l'accento non conta.
    assert!(m.largo("iiii", 13) < m.largo("WW", 13) && m.largo("perché", 13) == m.largo("perche", 13));
    let s = "Ci vediamo alle dieci davanti al cinema, porto io lo schermo";
    let v = m.a_capo(s, 120, 13);
    assert!(v.len() > 2 && v.iter().all(|r| m.largo(r, 13) <= 121), "{v:?}");
    assert_eq!(v.join(" "), s);
    // Una parola più lunga della riga si spezza senza perdere lettere, e un a capo resta.
    let v = m.a_capo("una parolalunghissimaquì\n\nfine", 60, 13);
    assert_eq!((v.concat(), v[v.len() - 2]), ("unaparolalunghissimaquìfine".into(), ""));
    assert_eq!(m.a_capo("", 60, 13), [""]);
}

#[test]
fn gli_sbagli_si_segnano_e_si_correggono() {
    use crate::rivedi::{parentesi, prosa};
    let v = |l: &str| prosa(l).into_iter().map(|n| (l.chars().skip(n.da).take(n.a - n.da).collect::<String>(), n.giusto.unwrap())).collect::<Vec<_>>();
    let s = |a: &str, b: &str| (String::from(a), String::from(b));
    assert_eq!(v("Perchè dici che qual'è un pò strano?"), [s("Perchè", "Perché"), s("qual'è", "qual è"), s("pò", "po'")]);
    assert_eq!(v("E' il il caffè ,dopo  cena,forse"), [s("E'", "È"), s(" il", ""), s(" ,", ", "), s("  ", " "), s(",", ", ")]);
    assert_eq!(v("Piano piano, l'altro né la città; poiché 3,5 e a@b.it,c http://x.it/a,b un po' `perchè`"), []);
    assert_eq!(v("ciao , bello ."), [s(" ,", ","), s(" .", ".")]);
    assert_eq!(v("Perche la CITTA' e piu cara, pero sara cosi"), [s("Perche", "Perché"), s("CITTA'", "CITTÀ"), s("piu", "più"), s("cosi", "così")]);
    // Scrivendo la parola non è ancora sbagliata; Alt+Invio corregge l'ultima e il cursore non si sposta.
    let mut t = Testo::new("", "a.txt");
    t.rivede = true;
    "Non so perchè".chars().for_each(|c| _ = t.key(c as u32));
    assert!(t.sbagli(0).is_empty());
    t.key(' ' as u32);
    assert_eq!(t.sbagli(0).len(), 1);
    assert_eq!(t.key(K_ALT | 13), Some(true));
    assert_eq!((t.lines[0].as_str(), t.cur.col), ("Non so perché ", 14));
    assert_eq!(t.key(K_ALT | 13), None);
    t.key(K_CTRL | 'z' as u32);
    assert_eq!(t.lines[0], "Non so perchè ");
    // Le parentesi del codice: non quelle nelle stringhe e nei commenti.
    let p = |s: &str, l| parentesi(&s.split('\n').map(String::from).collect::<Vec<_>>(), l).map(|(r, n)| (r, n.da, n.giusto));
    assert_eq!(p("fn a<'a>(x: &'a str) { // (\n  let c = '('; /* [\n ( */ \"}\\\"\"; }", Lang::Rust), None);
    assert_eq!(p("{\"a\": [1, 2}", Lang::Json), Some((0, 11, Some(String::from("]")))));
    assert_eq!(p("a = b.replace(/[(]/g, '');\n)", Lang::C), Some((1, 0, Some(String::new()))));
    assert_eq!(p("f(\n[1]", Lang::C), Some((0, 1, None)));
}

/// L'altra metà di un foglio diviso ha scritto: qui arriva come una modifica, il cursore resta alla sua parola.
#[test]
fn riprende_dall_altra_meta() {
    let n = |s: &str| Testo::new(s, "n.txt");
    let mut t = n("uno\ndue\ntre\nquattro");
    t.cur = at(3, 4);
    for (nuovo, cur) in [("uno\nDUE\ntre\nquattro", at(3, 4)), ("zero\nuno\nDUE\ntre\nquattro", at(4, 4)), ("zero\nuno\nquattro", at(2, 4)), ("zero\nuno\nquattro\nfine", at(2, 4)), ("zero\nuno\nqu", at(2, 2)), ("zero", at(0, 2)), ("", at(0, 0)), ("a\nb", at(0, 0))] {
        t.riprendi(&n(nuovo), None);
        assert_eq!((t.text().as_str(), t.cur), (nuovo, cur));
    }
    // Uguale: niente da annullare in più; e si annulla un passo per volta fino a com'era.
    t.riprendi(&n("a\nb"), None);
    (0..8).for_each(|_| t.undo());
    assert_eq!((t.text().as_str(), t.cur, t.can_undo()), ("uno\ndue\ntre\nquattro", at(3, 4), false));
    // Intanto si è scritto anche qui: restano le due cose, se non sono sulla stessa riga.
    let base = n("uno\ndue\ntre\nquattro");
    for (mio, suo, poi) in [
        ("uno\ndue\ntre\nQUATTRO", "UNO\nuno e mezzo\ndue\ntre\nquattro", "UNO\nuno e mezzo\ndue\ntre\nQUATTRO"),
        ("UNO\nuno e mezzo\ndue\ntre\nquattro", "uno\ndue\ntre\nQUATTRO", "UNO\nuno e mezzo\ndue\ntre\nQUATTRO"),
        ("uno\ndue\nmio\nquattro", "uno\ndue\nsuo\nquattro", "uno\ndue\nmio\nquattro"),
        ("in testa\nuno\ndue\ntre\nquattro", "altro", "in testa\nuno\ndue\ntre\nquattro"),
    ] {
        let mut t = n(mio);
        t.riprendi(&n(suo), Some(&base));
        assert_eq!(t.text(), poi);
    }
}

/// Un testo di codice largo abbastanza, con le misure di un foglio.
fn codice(t: &str, nome: &str) -> Testo {
    let mut t = Testo::new(t, nome);
    t.resize(Metrics { w: 600, h: 400, ..Metrics::default() });
    t
}

#[test]
fn le_parti_si_piegano() {
    let src = "fn a() {\n    uno();\n\n    if x {\n        due();\n        tre();\n    }\n}\n\nfn b(\n    x: u8,\n    y: u8,\n) {\n    q\n}\nlet z;";
    let mut t = codice(src, "a.rs");
    // La parentesi che chiude è della parte; una parte di una riga sola non si piega.
    assert_eq!([0, 1, 3, 9, 12, 15].map(|r| t.parte(r)), [Some(7), None, Some(3), Some(2), Some(2), None]);
    assert_eq!(codice("fn b(\n    x,\n    y,\n) {\n    q\n}", "a.rs").parte(0), Some(2));
    // Le frecce saltano quel che non si vede, in su e in giù, e di lato.
    assert!(t.piega(3) && t.piega(0));
    t.key(K_DOWN);
    assert_eq!(t.cur, at(8, 0));
    t.key(K_LEFT);
    assert_eq!(t.cur, at(0, 8));
    t.key(K_RIGHT);
    assert_eq!(t.cur, at(8, 0));
    // Scrivendo sopra le pieghe vanno giù con le loro righe; dentro, si aprono.
    t.key(K_CTRL | K_HOME);
    t.key(13);
    t.key(K_UP);
    assert_eq!(t.pieghe, [(1, 7), (4, 3)]);
    t.key(K_CTRL | 'z' as u32);
    assert_eq!(t.pieghe, [(0, 7), (3, 3)]);
    // Cancellare alla fine della prima riga unisce solo la seconda.
    t.key(K_END);
    t.key(K_DEL);
    assert!(t.lines[0] == "fn a() {    uno();" && t.pieghe == [(2, 3)] && t.lines.len() == 15);
    t.key(K_CTRL | 'z' as u32);
    // Un posto cercato si apre da solo.
    t.piega(0);
    t.menu(10);
    "tre".chars().for_each(|c| _ = t.key(c as u32));
    assert!(t.pieghe.is_empty() && t.cur.row == 5, "{:?} {:?}", t.pieghe, t.cur);
    // Tutto, e una parte sola che contiene le altre resta aperta.
    t.key(27);
    t.menu(23);
    assert_eq!(t.pieghe, [(0, 7), (9, 2), (12, 2)]);
    t.menu(23);
    assert!(t.pieghe.is_empty());
    let mut m = codice("# Tutto\n\n## Uno\na\nb\n\n## Due\nc\nd\n### Tre\ne\nf", "a.md");
    m.menu(23);
    assert_eq!(m.pieghe, [(2, 2), (6, 5)]);
    // Ctrl+Maiusc+P dentro una parte la piega, e il cursore resta in vista.
    m.menu(23);
    m.go(at(10, 0), false);
    m.key(K_CTRL | K_SHIFT | 'P' as u32);
    assert!(m.pieghe == [(9, 2)] && m.cur == at(9, 7));
}

#[test]
fn il_margine_del_codice() {
    let mut t = codice("fn a() {\n    uno();\n    due();\n}\nfine", "a.rs");
    let mut o = Vec::new();
    t.paint(&mut o);
    assert!(t.pieghe.is_empty());
    let g = t.sx() + t.gutter();
    t.click(g - 4, 6, false);
    assert_eq!(t.pieghe, [(0, 3)]);
    // La seconda riga che si vede è «fine»; sotto non c'è niente da piegare.
    t.click(g + 40, 6 + t.m.lh, false);
    assert_eq!(t.cur.row, 4);
    t.click(g - 4, 6 + 5 * t.m.lh, false);
    t.paint(&mut o);
    let (c, r) = t.capsule[0];
    assert_eq!(r, 0);
    t.click(c[0] + 3, c[1] + 3, false);
    assert!(t.pieghe.is_empty());
}

#[test]
fn si_vede_ciò_che_è_cambiato() {
    let era = "a\nb\nc\nd\ne";
    let mut t = codice(era, "a.rs");
    assert!(t.cambi().is_empty());
    t.segna(era.into());
    let prova = |t: &mut Testo, a: Pos, b: Pos, s: &str, pezzo: [usize; 4]| {
        t.replace_range(a, b, s);
        assert_eq!(t.cambi(), [pezzo]);
        t.go(at(pezzo[2].min(t.lines.len() - 1), 0), false);
        assert_eq!(t.menu(7), Some(true));
        assert_eq!(t.text(), era);
        assert!(t.cambi().is_empty() && t.menu(7).is_none());
    };
    prova(&mut t, at(1, 0), at(1, 1), "B\nB2", [1, 2, 1, 3]);
    prova(&mut t, at(1, 0), at(3, 0), "", [1, 3, 1, 1]);
    prova(&mut t, at(2, 0), at(2, 0), "x\ny\n", [2, 2, 2, 4]);
    prova(&mut t, at(4, 1), at(4, 1), "\nf", [5, 5, 5, 6]);
    prova(&mut t, at(2, 1), at(4, 1), "", [3, 5, 3, 3]);
    prova(&mut t, at(0, 0), at(1, 0), "", [0, 1, 0, 0]);
    // Sigillato, si ricomincia da qui.
    t.type_str("nuovo");
    t.key(K_SYS | SYS_CODICE | SIGILLATO);
    assert!(t.cambi().is_empty());
    // Un documento nato vuoto è tutto nuovo: niente segni.
    let mut n = codice("", "b.rs");
    n.segna(String::new());
    n.type_str("a\nb");
    assert!(n.cambi().is_empty());
}

/// I punti di sosta seguono le loro righe; il programma parte con F5 e il sistema dice dov'è.
#[test]
fn punti_di_sosta() {
    let mut t = Testo::new("let a = 1;\nlet b = 2;\n\nlet c = 3;\n", "prova.js");
    let m = Metrics { w: 400, h: 200, ..Metrics::default() };
    t.resize(m);
    let mut o = Vec::new();
    t.paint(&mut o);
    // Sul numero della seconda riga, poi Ctrl+B sulla quarta.
    let y = |r: i32| 4 + r * m.lh + 2;
    t.click(4, y(1), false);
    assert_eq!((t.soste.clone(), t.cur), (vec![1], at(0, 0)));
    t.go(at(3, 0), false);
    t.key(K_CTRL | 'b' as u32);
    assert_eq!(t.soste, [1, 3]);
    // Una riga in più in cima, una in meno in mezzo.
    t.go(at(0, 0), false);
    t.key(13);
    assert_eq!(t.soste, [2, 4]);
    t.replace_range(at(3, 0), at(4, 0), "");
    assert_eq!(t.soste, [2, 3]);
    t.replace_range(at(1, 0), at(3, 0), "");
    assert_eq!(t.soste, [1]);
    // Il conto delle partenze, le righe da 1, e il messaggio di ritorno.
    assert_eq!(t.key(K_F1 + 4), Some(false));
    t.declare(&mut o);
    assert!(o.windows(5).any(|w| w == [21, 1, 1, 2, 0]));
    t.key(K_SYS | SYS_CODICE | FERMO | 2);
    assert_eq!((t.fermo, t.cur.row), (Some((1, false)), 1));
    t.key(K_SYS | SYS_CODICE | ERRORE | 1);
    assert_eq!(t.fermo, Some((0, true)));
    t.key('x' as u32);
    assert_eq!(t.fermo, None);
    t.key(K_MENU | 42);
    assert!(t.soste.is_empty());
    // Un testo qualunque non si esegue.
    let mut t = Testo::new("a\nb", "a.txt");
    assert_eq!(t.key(K_F1 + 4), None);
}

#[test]
fn codifiche_e_fine_riga_tornano_uguali() {
    use crate::forma::{Codifica, MAX_FILE};
    for (b, cod, crlf) in [
        (&b"citt\xc3\xa0\r\nqui\r\n"[..], Codifica::Utf8, true),
        (b"\xef\xbb\xbfuno\ndue", Codifica::Utf8Bom, false),
        (b"citt\xe0 \x80 \x93s\xec\x94 \x81", Codifica::Windows, false),
        (b"\xff\xfea\0\r\0\n\0\xe0\0", Codifica::Utf16Le, true),
        (b"\xfe\xff\0a\0b", Codifica::Utf16Be, false),
    ] {
        let mut t = Testo::apri(b.to_vec(), "a.txt");
        assert!(!t.muto);
        assert_eq!((t.forma.cod, t.forma.crlf), (cod, crlf));
        assert_eq!(t.bytes(), b);
    }
    // Una lettera che Windows-1252 non ha: si salva in UTF-8, senza perderla.
    let mut t = Testo::apri(b"citt\xe0".to_vec(), "a.txt");
    t.key('→' as u32);
    assert_eq!(t.bytes(), "→città".as_bytes());
    // Binario e troppo grande: non si aprono e non si scrivono.
    for b in [b"\x7fELF\0\0".to_vec(), alloc::vec![b'a'; MAX_FILE + 1]] {
        let mut t = Testo::apri(b, "a.txt");
        let prima = t.text();
        t.key('x' as u32);
        assert!(t.muto && t.text() == prima);
    }
}

#[test]
fn comandi_di_kate_sulle_righe() {
    let mut t = Testo::new("uno due\nb\na", "a.txt");
    let c = |ch: char| K_CTRL | ch as u32;
    let s = K_SHIFT;
    t.go(at(0, 5), false);
    t.menu(8);
    assert_eq!(t.sel(), Some((at(0, 4), at(0, 7))));
    t.key(c('u'));
    assert_eq!(t.lines[0], "uno DUE");
    t.key(K_DOWN | K_CTRL | s);
    assert_eq!(t.lines, ["b", "uno DUE", "a"]);
    t.key(c('d') | s);
    assert_eq!(t.lines, ["b", "uno DUE", "uno DUE", "a"]);
    t.key(c('k') | s);
    assert_eq!(t.lines, ["b", "uno DUE", "a"]);
    t.key(c('a'));
    t.menu(45);
    assert_eq!(t.lines, ["a", "b", "uno DUE"]);
    t.go(at(0, 0), false);
    t.key(c('j'));
    assert_eq!(t.text(), "a b\nuno DUE");
    t.intere = true;
    t.fields[0] = "un".into();
    assert_eq!(t.hits(1), []);
}

#[test]
fn tab_e_caratteri_larghi_stanno_in_colonna() {
    use crate::col::{col_at, vcol};
    assert_eq!((vcol("a\tb", 2), vcol("中a", 1)), (4, 2));
    assert_eq!((col_at("a\tb", 4), col_at("a\tb", 2), col_at("中a", 2)), (2, 1, 1));
    let mut t = Testo::new("\tx\n\t中y", "a.txt");
    t.go(at(0, 2), false);
    t.key(K_DOWN);
    assert_eq!(t.cur, at(1, 1));
}

#[test]
fn parentesi_compagne_e_rientro() {
    let mut t = Testo::new("fn a() {", "a.rs");
    t.go(at(0, 8), false);
    t.key(13);
    assert_eq!(t.lines[1], "    ");
    t.key('}' as u32);
    assert_eq!(t.coppia(), Some([at(1, 4), at(0, 7)]));
}

fn spans_(l: Lang, s: &str) -> Vec<(usize, usize, Tint)> {
    spans(l, s, &mut Default::default())
}

#[test]
fn commenti_e_stringhe_su_piu_righe_e_barra_di_scorrimento() {
    let mut t = Testo::new("let a = 1; /* uno\ndue \" tre\n*/ let b = 2;", "a.rs");
    assert_eq!([t.aperto(1), t.aperto(2)], [Aperto::Commento; 2]);
    let mut a = Aperto::Commento;
    assert_eq!(spans(Lang::Rust, "*/ let b", &mut a)[..2], [(0, 2, Tint::Comment), (3, 6, Tint::Key)]);
    assert_eq!(a, Aperto::No);
    let mut t = Testo::new(&"x\n".repeat(500), "a.txt");
    t.resize(Metrics { w: 400, h: 300, ..Default::default() });
    t.click(395, 290, false);
    assert!(t.top.0 > 400 && t.cur == at(0, 0));
    t.click(395, 2, true);
    assert_eq!(t.top.0, 0);
}

#[test]
fn un_file_rientrato_col_tab_resta_col_tab() {
    let mut t = Testo::new("a:\n\tb", "Makefile");
    t.go(at(1, 2), false);
    t.key(13);
    t.key(9);
    assert_eq!(t.lines[2], "\t\t");
}
