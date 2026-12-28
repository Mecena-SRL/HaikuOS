use super::*;

fn book(cells: &[(&str, &str)]) -> Book {
    let mut b = Book::new();
    for (a, v) in cells {
        let r = formula::lex(a).unwrap();
        let formula::Tok::Ref(r) = &r[0].0 else { panic!() };
        b.enter(0, r.a.row.unwrap(), r.a.col.unwrap(), v, false);
    }
    b.commit();
    b
}

fn at(b: &Book, r: u32, c: u16) -> String {
    b.shown(0, r, c, false)
}

#[test]
fn formule_e_funzioni() {
    let b = book(&[("A1", "10"), ("A2", "20"), ("A3", "testo"), ("B1", "=sum(a1:a3)*2"), ("B2", "=AVERAGE(A:A)"), ("B3", "=IF(A1>5,\"sì\",\"no\")"),
        ("C1", "=VLOOKUP(20,A1:B2,2,FALSE)"), ("C2", "=SUMIF(A1:A3,\">10\")"), ("C3", "=-2^2+50%"), ("D1", "=1/0"), ("D2", "=D1+1"), ("D3", "=ROUND(1.005,2)"),
        ("E1", "=\"a\"&A1"), ("E2", "=DATE(2026,12,28)"), ("E3", "=NOPE(1)")]);
    let got: Vec<String> = [(0, 1), (1, 1), (2, 1), (0, 2), (1, 2), (2, 2), (0, 3), (1, 3), (2, 3), (0, 4), (1, 4), (2, 4)].iter().map(|&(r, c)| at(&b, r, c)).collect();
    assert_eq!(got, ["60", "15", "sì", "15", "20", "4.5", "#DIV/0!", "#DIV/0!", "1.01", "a10", "2026-12-28", "#NAME?"]);
}

#[test]
fn italiano_e_formati() {
    let mut b = Book::new();
    b.enter(0, 0, 0, "1.234,50", true);
    b.enter(0, 1, 0, "22%", true);
    b.enter(0, 2, 0, "=somma(a1;a2;1,5)", true);
    b.enter(0, 3, 0, "3/12/2026", true);
    b.enter(0, 4, 0, "€ 7", true);
    b.enter(0, 5, 0, "007", true);
    assert_eq!(b.input(0, 2, 0), "=SUM(A1,A2,1.5)");
    assert_eq!(b.local(0, 2, 0, true), "=SOMMA(A1;A2;1,5)");
    assert_eq!(b.shown(0, 0, 0, true), "1.234,50");
    assert_eq!(b.shown(0, 1, 0, true), "22%");
    assert_eq!(b.local(0, 1, 0, true), "22%");
    assert_eq!(b.shown(0, 3, 0, true), "03/12/2026");
    assert_eq!(b.shown(0, 4, 0, true), "7 €");
    assert_eq!(b.shown(0, 5, 0, true), "007");
}

#[test]
fn cicli_e_catene_lunghe() {
    let mut b = book(&[("A1", "=B1"), ("B1", "=A1")]);
    assert_eq!(at(&b, 0, 0), "#CIRC!");
    b.set(0, 0, 2, "1");
    for r in 1..100_000 {
        b.set(0, r, 2, &format!("=C{r}+1"));
    }
    assert_eq!(at(&b, 99_999, 2), "100000");
}

#[test]
fn righe_fogli_e_annulla() {
    let mut b = book(&[("A1", "1"), ("A2", "2"), ("A3", "=SUM(A1:A2)")]);
    b.splice(0, true, 1, 1);
    assert_eq!((b.input(0, 3, 0), at(&b, 3, 0)), ("=SUM(A1:A3)", "3".into()));
    b.splice(0, true, 0, -1);
    assert_eq!(b.input(0, 2, 0), "=SUM(A1:A2)");
    let s = b.add_sheet(0, None);
    b.enter(s, 0, 0, "=Foglio1!A3*10", false);
    b.commit();
    assert_eq!(b.value(s, 0, 0), Value::Num(20.0));
    assert!(b.rename_sheet(0, "Spese 2026"));
    assert_eq!(b.input(s, 0, 0), "='Spese 2026'!A3*10");
    b.undo(false);
    b.undo(false);
    assert_eq!((b.sheets[0].name.as_str(), b.input(s, 0, 0)), ("Foglio1", ""));
    b.undo(true);
    assert_eq!(b.value(s, 0, 0), Value::Num(20.0));
}

#[test]
fn ordina_e_sposta() {
    let mut b = book(&[("A1", "b"), ("B1", "2"), ("C1", "=B1*2"), ("A2", "a"), ("B2", "1"), ("C2", "=B2*2")]);
    b.sort(0, (0, 0, 5, 5), 1, false);
    assert_eq!((b.input(0, 0, 0), b.input(0, 0, 2), at(&b, 1, 2)), ("a", "=B1*2", "4".into()));
    assert_eq!(formula::shift("=A1+$B$2+C$3+SUM(A:A)", 1, 1), "=B2+$B$2+D$3+SUM(B:B)");
    assert_eq!(formula::shift("=A1", -1, 0), "=#REF!");
}

#[test]
fn file_andata_e_ritorno() {
    let mut b = book(&[("A1", "1234,5"), ("B1", "=A1*2"), ("A2", "testo <&> \"q\""), ("A3", "=CONCAT(A1,\"x\")")]);
    b.put(0, 4, 0, "0.5", Style { fmt: Fmt::new(Kind::Percent, 1, false), bold: true, fill: 0x01FF_EE00, align: Align::Center, ..Style::default() });
    b.put(0, 5, 0, "007", Style { fmt: Fmt::new(Kind::Text, 0, false), ..Style::default() });
    let s = b.add_sheet(0, None);
    b.enter(s, 0, 0, "=Foglio1!B1+1", false);
    b.width(s, 1, Some(5000));
    b.commit();
    for name in ["x.xlsx", "x.ods"] {
        let r = file::read(name, &file::write(&b, name).unwrap()).unwrap();
        for k in 0..2 {
            assert_eq!(r.sheets[k].name, b.sheets[k].name, "{name}");
            for (&(row, col), c) in &b.sheets[k].cells {
                assert_eq!(r.input(k, row, col), &*c.input, "{name} {row} {col}");
                assert_eq!(r.style(k, row, col), c.style, "{name} {row} {col}");
                assert_eq!(r.shown(k, row, col, true), b.shown(k, row, col, true), "{name}");
            }
        }
        assert!(r.sheets[1].widths[&1].abs_diff(5000) < 64, "{name}");
    }
    assert!(!file::fits_csv(&b));
    let csv = file::read("a.csv", b"a;b;=A1\n1;\"x;y\"").unwrap();
    assert_eq!((csv.input(0, 0, 2), csv.input(0, 1, 1)), ("=A1", "x;y"));
}

#[test]
fn commenti_seguono_le_celle_e_vanno_in_ods() {
    let mut b = book(&[("A1", "b"), ("A2", "a")]);
    let v = vec![Voce { chi: "Anna".into(), quando: 527_115, testo: "Da <chi>?\ndue".into() }];
    b.set_note(0, 0, 0, v.clone());
    b.set_note(0, 4, 4, v.clone());
    b.commit();
    b.sort(0, (0, 0, 1, 0), 0, false);
    assert_eq!(b.note(0, 1, 0), v);
    b.splice(0, true, 0, 1);
    assert_eq!(b.note(0, 2, 0), v);
    b.set(0, 2, 0, "");
    assert_eq!(b.note(0, 2, 0), v);
    b.commit();
    assert!(!file::fits_csv(&b));
    let r = file::read("x.ods", &file::write(&b, "x.ods").unwrap()).unwrap();
    assert_eq!(r.note(0, 5, 4)[0].testo, "Da <chi>?due".replace("?d", "?\nd"));
    assert_eq!((r.note(0, 2, 0)[0].chi.as_str(), r.note(0, 2, 0)[0].quando), ("Anna", 527_115));
}

#[test]
fn i_grafici_vanno_in_excel_e_seguono_le_righe() {
    let mut b = Book::new();
    for (r, row) in [["Voce", "Costo"], ["Ricerca", "1500"], ["Riprese", "10000"]].iter().enumerate() {
        for (c, t) in row.iter().enumerate() {
            b.set(0, r as u32, c as u16, t);
        }
    }
    let g = crate::Grafico { tipo: crate::Tipo::Barre, area: (0, 0, 2, 1), titolo: "Spese & co".into(), pos: (1, 3), misura: (390, 230) };
    b.set_grafici(0, alloc::vec![g.clone()]);
    b.commit();
    let d = b.serie(0, g.area, true);
    assert_eq!((d.categorie.join(","), d.serie[0].0.as_str(), d.serie[0].1.clone()), ("Ricerca,Riprese".into(), "Costo", alloc::vec![1500.0, 10000.0]));
    let data = crate::file::write(&b, "x.xlsx").unwrap();
    let back = crate::file::read("x.xlsx", &data).unwrap();
    assert_eq!(back.sheets[0].grafici, alloc::vec![g.clone()]);
    b.splice(0, true, 0, 2);
    assert_eq!((b.sheets[0].grafici[0].area, b.sheets[0].grafici[0].pos), ((2, 0, 4, 1), (3, 3)));
    b.undo(false);
    b.undo(false);
    assert!(b.sheets[0].grafici.is_empty());
}

#[test]
fn funzioni_di_ogni_giorno() {
    let mut b = Book::new();
    for (r, row) in [["Anna", "Nord", "10"], ["Bruno", "Sud", "20"], ["Carla", "Nord", "30"]].iter().enumerate() {
        for (c, t) in row.iter().enumerate() {
            b.set(0, r as u32, c as u16, t);
        }
    }
    let mut vale = |f: &str| {
        b.set(0, 9, 0, f);
        b.shown(0, 9, 0, false)
    };
    for (f, v) in [
        ("=SUMIFS(C1:C3,B1:B3,\"nord\",C1:C3,\">10\")", "30"),
        ("=COUNTIFS(B1:B3,\"Nord\")", "2"),
        ("=MAXIFS(C1:C3,B1:B3,\"Nord\")", "30"),
        ("=XLOOKUP(\"Bruno\",A1:A3,C1:C3)", "20"),
        ("=XLOOKUP(\"Zoe\",A1:A3,C1:C3,\"no\")", "no"),
        ("=IFS(C1>100,1,C1>5,2)", "2"),
        ("=TEXTJOIN(\", \",TRUE,A1:A3)", "Anna, Bruno, Carla"),
        ("=TEXT(DATE(2026,12,28),\"gg/mm/aaaa\")", "28/12/2026"),
        ("=EOMONTH(DATE(2026,1,15),1)-DATE(2026,2,28)", "0"),
        ("=DATEDIF(DATE(2000,5,10),DATE(2026,5,9),\"Y\")", "25"),
        ("=NETWORKDAYS(DATE(2026,12,28),DATE(2027,1,3))", "5"),
        ("=SUBTOTAL(9,C1:C3)", "60"),
        ("=SEARCH(\"r*o\",\"Bruno\")", "2"),
        ("=PROPER(\"mario ROSSI\")", "Mario Rossi"),
        ("=CEILING(11,5)+FLOOR(11,5)+TRUNC(2.9)+ROW(B7)", "34"),
    ] {
        assert_eq!(vale(f), v, "{f}");
    }
}

#[test]
fn filtri_unite_e_colori() {
    use crate::{Extra, Filtro, Regola};
    let mut b = Book::new();
    for (r, t) in ["Zona", "Nord", "Sud", "Nord"].iter().enumerate() {
        b.set(0, r as u32, 0, t);
        if r > 0 { b.set(0, r as u32, 1, &alloc::format!("{}", r as i32 * 10 - 15)); }
    }
    let mut e = Extra { filtro: Some(Filtro { area: (0, 0, 3, 1), tieni: Default::default() }), unite: alloc::vec![(5, 0, 5, 2)], regole: alloc::vec![((1, 1, 3, 1), Regola::Negativi), ((1, 1, 3, 1), Regola::Barre)], ..Extra::default() };
    e.filtro.as_mut().unwrap().tieni.insert(0, ["Nord".into()].into());
    b.filtra(0, &mut e, true);
    assert_eq!(e.hidden.iter().copied().collect::<alloc::vec::Vec<_>>(), [2]);
    b.set_extra(0, e.clone());
    b.commit();
    assert_eq!(b.valori(0, 0, true), ["Nord", "Sud"]);
    let q = b.condizioni(0);
    assert_eq!((b.tinta(0, 1, 1, &q).fondo, b.tinta(0, 3, 1, &q).barra), (Some(0xFFC7CE), Some(1000)));
    let back = crate::file::read("x.xlsx", &crate::file::write(&b, "x.xlsx").unwrap()).unwrap();
    assert_eq!(back.sheets[0].extra, e);
    b.splice(0, true, 0, 1);
    assert_eq!((b.sheets[0].extra.unite[0], b.sheets[0].extra.filtro.as_ref().unwrap().area), ((6, 0, 6, 2), (1, 0, 4, 1)));
}

#[test]
fn il_carattere_va_e_torna() {
    let mut b = Book::new();
    let font = font_id(&mut b.fonts, "Comic Neue");
    b.put(0, 0, 0, "a", Style { font, ..Style::default() });
    for nome in ["a.xlsx", "a.ods"] {
        let l = file::read(nome, &file::write(&b, nome).unwrap()).unwrap();
        assert_eq!(l.font_name(l.style(0, 0, 0).font), Some("Comic Neue"), "{nome}");
    }
}
