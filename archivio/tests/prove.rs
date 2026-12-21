use haiku_archivio::*;
use haiku_md::Val;

#[test]
fn archivio() {
    let mut b = Base::default();
    let c = b.add_table("Clienti");
    b.add_field(c, "Città", Kind::Choice(vec!["Roma".into()]));
    let o = b.add_table("Ordini");
    b.add_field(o, "Cliente", Kind::Link("Clienti".into()));
    b.add_field(o, "Prezzo", Kind::Num);
    b.add_field(o, "Quantità", Kind::Num);
    b.add_field(o, "Totale", Kind::Formula("Prezzo * Quantità".into()));
    b.add_field(o, "Consegna", Kind::Date);
    b.add_field(o, "Pagato", Kind::Bool);
    for (n, cl, p, q, d) in [("Tavoli", "Rossi Srl", "1.200,50", "2", "20/12/2026"), ("Sedie", "Bianchi", "80", "10", "2027-01-05")] {
        let r = b.add_row(o);
        b.set(o, r, 0, n).unwrap();
        b.set(o, r, 1, cl).unwrap();
        b.set(o, r, 2, p).unwrap();
        b.set(o, r, 3, q).unwrap();
        b.set(o, r, 5, d).unwrap();
    }
    assert_eq!(b.set(o, 0, 2, "tanti"), Err(Bad::NotNumber));
    assert_eq!(b.set(o, 0, 4, "1"), Err(Bad::Formula));
    b.set(o, 0, 6, "sì").unwrap();
    // I clienti nuovi sono nati scrivendo il collegamento.
    assert_eq!(b.tables[c].rows.len(), 2);
    b.set(c, 1, 1, "Milano").unwrap();
    assert_eq!(b.tables[c].fields[1].kind, Kind::Choice(vec!["Roma".into(), "Milano".into()]));
    assert_eq!(b.value(o, 0, 4), Some(Val::Num(2401.0)));
    assert_eq!(b.value(o, 0, 1), Some(Val::List(vec!["Rossi Srl".into()])));
    assert_eq!(b.tables[o].rows[0].cells[5], "2026-12-20");
    // Vista: formula, filtro, ordine, totali.
    let (v, g) = b.view(o, "where: Pagato = false\nsort: -Totale\ncalc: sum(Totale)");
    assert_eq!(g[0].1, vec![1]);
    assert_eq!(v.totals(&b.cells(o), &g[0].1)[0].2, Val::Num(800.0));
    assert_eq!(b.links_to(c, 1), vec![(o, 1)]);
    // Andata e ritorno dal file, anche con tabulazioni e a capo nelle celle.
    b.set(o, 1, 0, "Sedie\tda\ngiardino").unwrap();
    b.tables[o].views.push(("Da pagare".into(), "where: Pagato = false\nsort: Consegna".into()));
    let s = b.write();
    assert_eq!(Base::parse(&s), b, "{s}");
    // Togliere un cliente toglie i collegamenti.
    b.remove_row(c, 0);
    assert_eq!(b.value(o, 0, 1), None);
    let r = b.add_row(c);
    assert_eq!(b.tables[c].rows[r].id, 3);
}

#[test]
fn modelli_e_import() {
    let mut b = Base::default();
    b.add_table("Clienti");
    for (_, m) in MODELLI {
        let t = Base::parse(m).tables;
        assert!(t.len() == 2 && t.iter().all(|t| !t.fields.is_empty()), "{m}");
        b.add_tables(t);
    }
    // «Clienti» c'era: il modello diventa «Clienti 2» e le Fatture lo seguono.
    let f = b.table("Fatture").unwrap();
    assert_eq!(b.tables[f].fields[1].kind, Kind::Link("Clienti 2".into()));
    let r = b.add_row(f);
    b.set(f, r, 3, "1000").unwrap();
    assert_eq!(b.value(f, r, 5), Some(Val::Num(1220.0)));
    assert_eq!(b.tables[f].views[0].1, "where: Pagata = false\nsort: Scadenza\ncalc: sum(Totale)");
    let rows: Vec<Vec<String>> = [["Nome", "Prezzo", "Arrivo", "Note"], ["Vite", "0,10", "01/02/2027", "x"], ["Dado", "1.200", "", ""]].iter().map(|r| r.iter().map(|s| s.to_string()).collect()).collect();
    let t = from_rows("Ferramenta", &rows);
    assert_eq!(t.fields.iter().map(|f| f.kind.clone()).collect::<Vec<_>>(), [Kind::Text, Kind::Num, Kind::Date, Kind::Text]);
    assert_eq!(t.rows[1].cells, ["Dado", "1200", "", ""]);
}

#[test]
fn schermate_e_regole() {
    let mut b = Base::default();
    b.add_table("Fatture");
    b.screens.push(("Cruscotto".into(), "tile Da incassare|sum(Totale)\tlist Da incassare".into()));
    b.rules.push(("Avvisami".into(), "when Scadenza within 7d\tnotify me".into()));
    let c = Base::parse(&b.write());
    assert_eq!(c, b);
    assert_eq!(c.rules[0].1, "when Scadenza within 7d\tnotify me");
}

#[test]
fn piano_da_frase() {
    use haiku_archivio::piano::*;
    let mut b = Base::default();
    let v = proponi("Un registro clienti con le fatture e le scadenze. Se una fattura sta per scadere, avvisami.", &b);
    assert_eq!(v.len(), 3);
    assert_eq!(v[0], Pezzo::Modello(0));
    applica(&mut b, &v);
    assert!(b.table("Fatture").is_some() && b.screens.len() == 1 && b.rules.len() == 1);
    // Le tabelle che ci sono già non si riproponi; un campo nuovo sì.
    let v = proponi("Aggiungi alle fatture un campo Note", &b);
    assert_eq!(v, vec![Pezzo::Campo { tabella: "Fatture".into(), nome: "Note".into(), kind: Kind::Text }]);
    applica(&mut b, &v);
    assert!(b.tables[b.table("Fatture").unwrap()].field("Note").is_some());
    assert!(proponi("boh", &b).is_empty());
}
