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
    b.filo.push(("2026-12-21 23:40".into(), "fatto: aggiunto «Scadenza» (data)".into()));
    let c = Base::parse(&b.write());
    assert_eq!(c, b);
    assert_eq!(c.rules[0].1, "when Scadenza within 7d\tnotify me");
}

#[test]
fn piano_da_frase() {
    use haiku_archivio::piano::*;
    let mut b = Base::default();
    let v = proponi("Un registro clienti con le fatture e le scadenze. Se una fattura sta per scadere, avvisami.", &b);
    assert_eq!(v, vec![Pezzo::Programma(0)]);
    applica(&mut b, &v);
    assert!(b.table("Fatture").is_some() && b.screens.len() == 2 && b.rules.len() == 2);
    // Le tabelle che ci sono già non si riproponi; un campo nuovo sì.
    let v = proponi("Aggiungi alle fatture un campo Note", &b);
    assert_eq!(v, vec![Pezzo::Campo { tabella: "Fatture".into(), nome: "Note".into(), kind: Kind::Text }]);
    applica(&mut b, &v);
    assert!(b.tables[b.table("Fatture").unwrap()].field("Note").is_some());
    assert!(proponi("boh", &b).is_empty());
}

/// Ogni programma pronto si legge, si riscrive uguale, e i suoi conti tornano.
#[test]
fn programmi_pronti() {
    use haiku_archivio::piano::*;
    for (n, _, src) in PROGRAMMI {
        let b = Base::parse(src);
        assert!(!b.tables.is_empty() && !b.modules.is_empty(), "{n}");
        assert_eq!(Base::parse(&b.write()), b, "{n}");
        for (ti, t) in b.tables.iter().enumerate() {
            for r in &t.rows {
                assert_eq!(r.cells.len(), t.fields.len(), "{n}: {}", t.name);
            }
            for f in &t.fields {
                if let Kind::Link(o) = &f.kind {
                    assert!(b.table(o).is_some(), "{n}: {} → {o}", t.name);
                }
            }
            for (vn, src) in &t.views {
                let _ = b.view(ti, src);
                assert!(!vn.is_empty());
            }
        }
    }
    // Fatture: imponibile dalle righe, IVA e totale per formula, numero progressivo.
    let mut b = Base::parse(PROGRAMMI[0].2);
    let f = b.table("Fatture").unwrap();
    let tot = b.tables[f].field("Totale").unwrap();
    assert_eq!(b.value(f, 0, tot), Some(Val::Num(1464.0)));
    let r = b.add_row(f);
    assert_eq!(b.tables[f].rows[r].cells[0], "3");
    // Sceneggiatura: quante scene ha ogni personaggio.
    let b = Base::parse(PROGRAMMI[1].2);
    let p = b.table("Personaggi").unwrap();
    assert_eq!(b.value(p, 0, 2), Some(Val::Num(2.0)));
    // Un programma su un archivio che ha già Clienti: la tabella si unisce, non si duplica.
    let mut b = Base::default();
    let c = b.add_table("Clienti");
    b.add_field(c, "Città", Kind::Text);
    let v = proponi("fatture e scadenze", &b);
    applica(&mut b, &v);
    assert!(b.table("Clienti 2").is_none() && b.tables[c].field("Partita IVA").is_some() && b.tables[c].field("Città").is_some());
    assert!(b.tables[b.table("Fatture").unwrap()].rows.is_empty());
    for (frase, i) in [("voglio scrivere una sceneggiatura", 1), ("una chat come whatsapp", 2), ("gestire le prenotazioni della sala", 5)] {
        assert_eq!(proponi(frase, &Base::default()), vec![Pezzo::Programma(i)], "{frase}");
    }
}

#[test]
fn prova_delle_regole() {
    use haiku_archivio::{piano::PROGRAMMI, regole::*};
    assert_eq!(giorni(20270101) - giorni(20261231), 1);
    assert_eq!(giorni(20240301) - giorni(20240228), 2);
    let b = Base::parse(PROGRAMMI[0].2);
    // Fattura 1 scade il 28/12, non pagata: a una settimana scatta, il giorno dopo la scadenza no.
    assert_eq!(prova(&b, &b.rules[0].1, "2026-12-21"), Some(vec![(1, 0)]));
    assert_eq!(prova(&b, &b.rules[0].1, "2026-12-29"), Some(vec![]));
    assert_eq!(prova(&b, &b.rules[1].1, "2026-12-21"), None);
    let b = Base::parse(PROGRAMMI[6].2);
    assert_eq!(prova(&b, &b.rules[0].1, "2027-01-15").map(|v| v.len()), Some(1));
    // Scattano davvero: l'avviso col testo riempito, «Pagata» diventa vera e lo Stato cambia da sé.
    let fmt = |v: &haiku_md::Val| match v {
        haiku_md::Val::Bool(x) => String::from(if *x { "true" } else { "false" }),
        haiku_md::Val::Num(n) => format!("{n}"),
        haiku_md::Val::Text(t) => t.clone(),
        haiku_md::Val::List(l) => l.join(", "),
        haiku_md::Val::Date(d) => format!("{}", d % 100),
    };
    let mut b = Base::parse(PROGRAMMI[0].2);
    assert_eq!(avvisi(&b, "2026-12-21", &fmt), vec![String::from("Fattura 1 di Rossi Srl scade il 28")]);
    let (t, k) = (b.table("Fatture").unwrap(), 8);
    b.set(t, 0, k, "sì").unwrap();
    assert_eq!(dopo(&mut b, t, 0, k, "", &fmt), vec![String::from("regola «Pagata»: Stato = Pagata")]);
    assert_eq!(b.tables[t].rows[0].cells[4], "Pagata");
    assert!(dopo(&mut b, t, 0, k, "sì", &fmt).is_empty());
    let mut c = Base::parse(PROGRAMMI[2].2);
    let m = c.table("Messaggi").unwrap();
    let r = c.add_row(m);
    let got = nuova(&mut c, m, r, &fmt);
    assert_eq!(got.len(), 1);
}

/// Officina: dalla schermata «Nuova fattura» il dietro si fa da sé.
#[test]
fn deduce_il_dietro() {
    use haiku_archivio::deduci::*;
    let mut b = Base::default();
    let (fatto, dom) = deduci(&mut b, "Fatture", &["Numero", "Cliente", "Data", "Scadenza", "Pagata", "Note", "Righe[Descrizione, Quantità, Prezzo]", "Totale"]);
    let f = b.table("Fatture").unwrap();
    let k = |b: &Base, n: &str| b.tables[f].fields[b.tables[f].field(n).unwrap()].kind.clone();
    assert_eq!((k(&b, "Numero"), k(&b, "Data"), k(&b, "Pagata"), k(&b, "Note")), (Kind::Serial, Kind::Date, Kind::Bool, Kind::Long));
    assert_eq!(k(&b, "Totale"), Kind::Rollup("Righe.Importo".into()));
    let r = b.table("Righe").unwrap();
    assert!(b.tables[r].fields.iter().any(|x| x.kind == Kind::Link("Fatture".into())));
    assert_eq!(b.tables[r].fields[b.tables[r].field("Importo").unwrap()].kind, Kind::Formula("Quantità * Prezzo".into()));
    // Una sola domanda: Cliente.
    assert_eq!(dom.len(), 1);
    assert!(fatto.iter().any(|x| x.contains("Scadenza")));
    // «Da un elenco»: nasce Clienti e il campo ci si collega; la prossima schermata con «Cliente» non chiede più.
    let row = b.add_row(f);
    b.set(f, row, b.tables[f].field("Cliente").unwrap(), "Rossi Srl").unwrap();
    rispondi(&mut b, &dom[0], 1).unwrap();
    assert_eq!(k(&b, "Cliente"), Kind::Link("Clienti".into()));
    assert_eq!(b.tables[b.table("Clienti").unwrap()].title(0), "Rossi Srl");
    let (_, dom) = deduci(&mut b, "Solleciti", &["Cliente", "Data"]);
    assert!(dom.is_empty());
    assert_eq!(tipo(&b, "Solleciti", "Fattura").0, Kind::Link("Fatture".into()));
    assert_eq!((tipo(&b, "X", "Saldata").0, tipo(&b, "X", "Data incasso").0, tipo(&b, "X", "Ore lavorate").0), (Kind::Bool, Kind::Date, Kind::Num));
}

/// Fattura elettronica: l'XML FatturaPA dalla fattura 1, e la lista di quel che manca (i dati dell'azienda).
#[test]
fn fattura_elettronica() {
    let mut b = Base::parse(haiku_archivio::piano::PROGRAMMI[0].2);
    let f = b.table("Fatture").unwrap();
    let (nome, xml, mancano) = haiku_archivio::sdi::fattura(&b, f, 0);
    assert!(mancano.iter().any(|m| m.contains("Partita IVA o codice fiscale della tua azienda")));
    assert!(!mancano.iter().any(|m| m.contains("cliente")), "{mancano:?}");
    assert_eq!(nome, "IT_00001.xml");
    assert!(xml.contains("<CodiceDestinatario>M5UXCR1</CodiceDestinatario>") && xml.contains("<ImportoTotaleDocumento>1464.00</ImportoTotaleDocumento>"));
    assert!(xml.contains("<PrezzoTotale>1200.00</PrezzoTotale><AliquotaIVA>22.00</AliquotaIVA>"));
    let a = b.table("Azienda").unwrap();
    for (k, v) in [(1, "09876543210"), (4, "Via Verdi 2"), (5, "10121"), (6, "Torino"), (7, "TO")] {
        b.set(a, 0, k, v).unwrap();
    }
    let (nome, _, mancano) = haiku_archivio::sdi::fattura(&b, f, 0);
    assert_eq!((nome.as_str(), mancano.len()), ("IT09876543210_00001.xml", 0), "{mancano:?}");
    std::fs::write(std::env::temp_dir().join("fattura.xml"), haiku_archivio::sdi::fattura(&b, f, 0).1).unwrap();
}

#[test]
fn come_movie_magic() {
    use haiku_archivio::piano::*;
    let v = proponi("voglio un programma come movie magic per il piano di lavorazione", &Base::default());
    assert_eq!(v, vec![Pezzo::Programma(7)]);
    let mut b = Base::default();
    applica(&mut b, &v);
    let g = b.table("Giorni").unwrap();
    assert_eq!(b.value(g, 0, 3), Some(haiku_md::Val::Num(2.25)));
}

