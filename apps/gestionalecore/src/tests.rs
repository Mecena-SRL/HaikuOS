use super::*;
use alloc::string::ToString;

fn typ(g: &mut Gestionale, s: &str) {
    for c in s.chars() {
        g.key(match c {
            '\n' => 13,
            '\t' => 9,
            _ => c as u32,
        });
    }
}

#[test]
fn crea_tabella_campi_e_righe() {
    let mut g = Gestionale::new(Base::default());
    g.key(K_SYS | 1200 << 12 | 700);
    let mut o = Vec::new();
    // Rinomina la tabella, aggiunge un numero e una formula.
    g.menu(8);
    typ(&mut g, "\u{8}\u{8}\u{8}\u{8}\u{8}\u{8}\u{8}\u{8}\u{8}\u{8}Ordini\n");
    assert_eq!(g.base.tables[0].name, "Ordini");
    g.menu(2);
    typ(&mut g, "Prezzo\n2");
    g.menu(2);
    typ(&mut g, "Pezzi\n2");
    g.menu(2);
    typ(&mut g, "Totale\n7Prezzo * Pezzi\n");
    assert_eq!(g.base.tables[0].fields.len(), 4);
    // Due righe scritte con Tab e Invio.
    g.key(K_CTRL | 'n' as u32);
    typ(&mut g, "Tavoli\t1.200,5\t2\n");
    g.key(K_CTRL | 'n' as u32);
    typ(&mut g, "Sedie\tdieci\n");
    assert!(g.msg.contains("numero"));
    g.key(27);
    assert_eq!(g.base.value(0, 0, 3), Some(Val::Num(2401.0)));
    g.paint(&mut o);
    g.declare(&mut o);
    assert!(g.status().contains("2 righe"));
    // Annulla torna indietro di un passo.
    g.key(K_CTRL | 'z' as u32);
    assert_eq!(g.base.tables[0].title(1), "");
    g.key(K_CTRL | 'z' as u32);
    assert_eq!(g.base.tables[0].rows.len(), 1);
    // Collegamento: il cliente nuovo nasce nella tabella collegata.
    g.menu(2);
    typ(&mut g, "Cliente\n6Clienti\n");
    (g.sel, g.col) = (Some(0), 4);
    typ(&mut g, "Rossi Srl\n");
    let c = g.base.table("Clienti").unwrap();
    assert_eq!(g.base.tables[c].title(0), "Rossi Srl");
    assert_eq!(g.base.links_to(c, 0), [(0, 0)]);
    // Vista salvata a lavagna e ricerca.
    g.menu(4);
    typ(&mut g, "Per cliente\n");
    g.key(K_CTRL | 13);
    assert_eq!(g.view, Some(0));
    g.ask = Some((Ask::ViewRules(0), "group: Cliente\nas: board".to_string()));
    g.key(K_CTRL | 13);
    assert!(g.board());
    g.paint(&mut o);
    g.key(K_CTRL | 'f' as u32);
    typ(&mut g, "sedie\n");
    assert!(g.rows().is_empty() || g.rows().iter().all(|&r| g.base.tables[0].title(r).to_lowercase().contains("sedie")));
    // Telefono: elenco poi scheda.
    g.key(K_SYS | 380 << 12 | 640);
    g.find.clear();
    g.view = None;
    g.paint(&mut o);
    assert!(numero(-1234.5) == "-1.234,5" && numero(3.0) == "3");
}

#[test]
fn modelli_grafico_ed_esporta() {
    let mut g = Gestionale::new(Base::default());
    g.key(K_SYS | 1200 << 12 | 700);
    g.menu(13);
    typ(&mut g, "1");
    assert_eq!(g.base.tables[g.t].name, "Clienti");
    let f = g.base.table("Fatture").unwrap();
    g.open_table(f);
    g.key(K_CTRL | 'n' as u32);
    typ(&mut g, "F1\tRossi\t\t1000\n");
    g.menu(202);
    assert!(g.chart());
    let mut o = Vec::new();
    g.paint(&mut o);
    let sh = g.sheet();
    assert_eq!(sh[0][0], "Numero");
    assert!(sh[1].iter().any(|c| c == "1.220,00 €"), "{sh:?}");
    g.menu(15);
    assert_eq!(g.export, Some(0));
}

#[test]
fn costruisci() {
    let mut g = Gestionale::new(Base::default());
    g.menu(17);
    for c in "registro clienti con fatture e scadenze".chars() {
        g.key(c as u32);
    }
    g.key(13);
    assert_eq!(g.ask.as_ref().map(|a| &a.0), Some(&Ask::Confirm));
    g.key(13);
    assert!(g.base.table("Fatture").is_some() && g.ask.is_none() && g.can_undo());
}

#[test]
fn schermate_dei_programmi() {
    for (_, _, src) in haiku_archivio::piano::PROGRAMMI {
        let mut g = Gestionale::new(Base::parse(src));
        for k in 0..g.base.screens.len() {
            g.screen = Some(k);
            let mut o = Vec::new();
            g.paint(&mut o);
            assert!(!o.is_empty());
        }
    }
}

#[test]
fn chat_e_prova() {
    let mut g = Gestionale::new(Base::parse(haiku_archivio::piano::PROGRAMMI[2].2));
    g.today = "2026-12-21".into();
    g.screen = Some(0);
    for c in "Ci vediamo alle 8".chars() {
        g.key(c as u32);
    }
    g.key(13);
    let m = g.base.table("Messaggi").unwrap();
    let r = g.base.tables[m].rows.last().unwrap();
    assert_eq!((r.cells[0].as_str(), r.cells[1].as_str(), r.cells[3].as_str()), ("Ci vediamo alle 8", "1", "2026-12-21"));
    let mut g = Gestionale::new(Base::parse(haiku_archivio::piano::PROGRAMMI[0].2));
    g.today = "2026-12-21".into();
    assert_eq!(g.rule_test(0), "«Avvisami» oggi scatterebbe 1 volta: N. 1 · Rossi Srl.");
    // Le regole scattano: l'avviso del giorno, e «Pagata» spuntata porta lo Stato a Pagata.
    assert_eq!(g.avvisi(), vec![String::from("Fattura 1 di Rossi Srl scade il 28/12/2026")]);
    g.open_table(g.base.table("Fatture").unwrap());
    (g.sel, g.col) = (Some(0), 8);
    g.key(13);
    assert_eq!(g.base.tables[g.t].rows[0].cells[4], "Pagata");
    assert!(g.msg.contains("Stato = Pagata") && g.base.filo.last().unwrap().1.contains("«Pagata»"));
    // Dalla scheda della fattura: «+ Nuova riga» nelle Righe, già collegata, si scrive subito.
    let mut o = Vec::new();
    g.m.w = 1280;
    g.paint(&mut o);
    let ct = g.base.table("Righe").unwrap();
    assert!(g.hits.iter().any(|h| h.1 == Hit::NewChild(ct)));
    g.click_hit(Hit::NewChild(ct));
    assert_eq!((g.t, g.edit.as_deref()), (ct, Some("")));
    let r = g.sel.unwrap();
    assert_eq!(g.base.tables[ct].rows[r].cells[1], "1");
    // La fattura per lo SDI: la scrivania la scrive nei Documenti.
    g.open_table(g.base.table("Fatture").unwrap());
    g.sel = Some(0);
    g.menu(18);
    assert_eq!(g.export, Some(2));
    // Numerazione per anno: la prima fattura del 2027 è la 1, il giorno è oggi.
    let f = g.base.table("Fatture").unwrap();
    let n = g.base.add_row_oggi(f, "2027-01-02");
    assert_eq!((g.base.tables[f].rows[n].cells[0].as_str(), g.base.tables[f].rows[n].cells[2].as_str()), ("1", "2027-01-02"));
    let n = g.base.add_row_oggi(f, "2026-12-21");
    assert_eq!(g.base.tables[f].rows[n].cells[0], "3");
}

/// Officina: schermata nuova, elementi posati per nome, il dietro si fa da sé, una domanda, il Filo.
#[test]
fn officina() {
    let mut g = Gestionale::new(Base::default());
    g.officina = true;
    g.today = "2026-12-21".into();
    let typed = |g: &mut Gestionale, s: &str| {
        for c in s.chars() {
            g.key(c as u32);
        }
        g.key(13);
    };
    g.click_hit(Hit::NewScreen);
    typed(&mut g, "Nuova fattura");
    for (k, n) in [(0, "Cliente"), (0, "Scadenza"), (3, "Saldata"), (7, "Righe: Descrizione, Quantità, Prezzo"), (6, "Totale")] {
        g.click_hit(Hit::Element(k));
        typed(&mut g, n);
    }
    let f = g.base.table("Fatture").unwrap();
    let kind = |g: &Gestionale, n: &str| g.base.tables[f].fields[g.base.tables[f].field(n).unwrap()].kind.clone();
    assert_eq!(kind(&g, "Scadenza"), Kind::Date);
    assert_eq!(kind(&g, "Saldata"), Kind::Bool);
    assert_eq!(kind(&g, "Totale"), Kind::Rollup("Righe.Importo".into()));
    assert_eq!(g.domande.len(), 1);
    g.click_hit(Hit::Answer(1));
    assert_eq!(kind(&g, "Cliente"), Kind::Link("Clienti".into()));
    assert!(g.base.filo.iter().any(|x| x.1.starts_with("deciso")) && g.base.filo.len() > 5);
    let mut o = Vec::new();
    g.paint(&mut o);
    assert_eq!(officina::tabella_della("Scheda cliente"), "Clienti");
    // Sposta Totale in cima (frecce), poi trascina Cliente sul primo posto; Canc toglie dal davanti.
    g.click_hit(Hit::Piece(4));
    g.key(haiku_testo::K_UP);
    let form = |g: &Gestionale| officina::form_of(&g.base.screens[0].1).unwrap().1;
    assert_eq!(form(&g)[3], "Totale");
    let r = g.hits.iter().find(|h| matches!(h.1, Hit::Piece(0))).unwrap().0;
    g.click_hit(Hit::Piece(1));
    assert!(g.drop_at(r[0] + 2, r[1] + 2));
    assert_eq!(form(&g)[0], "Scadenza");
    g.key(haiku_testo::K_DEL);
    assert_eq!(form(&g).len(), 4);
    assert!(g.base.tables[f].field("Scadenza").is_some());
    g.menu(33);
    typed(&mut g, "manca la numerazione");
    assert_eq!(g.base.filo.last().unwrap().1, "nota: manca la numerazione");
    g.screen = None;
    g.resume();
    assert_eq!(g.screen, Some(0));
    g.menu(34);
    g.paint(&mut o);
    assert!(g.map && g.hits.iter().any(|h| matches!(h.1, Hit::Map)));
    let b = Base::parse(haiku_archivio::piano::PROGRAMMI[0].2);
    let f = b.table("Fatture").unwrap();
    assert!(officina::tables_in(&b, &b.rules[0].1).contains(&f));
    assert!(!officina::tables_in(&b, &b.screens[0].1).is_empty());
}

/// Come Movie Magic e come Word: la striscia per giorni di ripresa, e si scrive davvero nella pagina e nel copione.
#[test]
fn produzione_e_pagina() {
    use haiku_archivio::piano::PROGRAMMI;
    let mut g = Gestionale::new(Base::parse(PROGRAMMI[7].2));
    g.m.w = 1280;
    g.m.h = 900;
    g.screen = Some(0);
    let mut o = Vec::new();
    g.paint(&mut o);
    let s = g.base.table("Scene").unwrap();
    assert_eq!(g.hits.iter().filter(|h| matches!(h.1, Hit::Strip(t, _) if t == s)).count(), 5);
    assert_eq!(g.base.tables[g.base.table("Giorni").unwrap()].rows.len(), 2);
    // Copione: si scrive in fondo all'ultima scena; un Annulla toglie tutta la frase.
    g.screen = Some(2);
    for c in "\nMARTA\nBuongiorno.".chars() {
        g.key(if c == '\n' { 13 } else { c as u32 });
    }
    assert!(g.base.tables[s].rows[4].cells[g.base.tables[s].field("Testo").unwrap()].ends_with("tardi.\nMARTA\nBuongiorno."));
    g.menu(10);
    assert!(g.base.tables[s].rows[4].cells[5].ends_with("tardi."));
    // Lettere: la pagina del documento.
    let mut g = Gestionale::new(Base::parse(PROGRAMMI[3].2));
    g.screen = Some(0);
    for c in " Cordiali saluti".chars() {
        g.key(c as u32);
    }
    assert!(g.base.tables[0].rows[0].cells[5].ends_with("gennaio. Cordiali saluti"));
    g.paint(&mut o);
}

/// Cruscotti: pezzi affiancati, numeri, andamento, composizione, obiettivo; in Officina si fanno a parole.
#[test]
fn cruscotti() {
    let mut g = Gestionale::new(Base::parse(haiku_archivio::piano::PROGRAMMI[0].2));
    assert_eq!(g.calc("sum(Totale) where Pagata = false"), 2074.0);
    assert_eq!(g.calc("count Fatture"), 2.0);
    g.officina = true;
    (g.m.w, g.m.h) = (1280, 2000);
    g.new_screen("Cruscotto vendite");
    assert!(g.dash());
    for (k, f) in [(0, "Da incassare: Totale dove Pagata = false"), (4, "Obiettivo: Totale 5000"), (2, "Totale per mese"), (1, "Per cliente: Totale per Cliente"), (3, "Per stato: Totale per Stato"), (6, "Migliori: Clienti per Fatturato"), (5, "Fatture"), (7, "Come va")] {
        g.add_element(k, f);
    }
    let src = g.base.screens.last().unwrap().1.clone();
    assert_eq!(src.split('\t').count(), 8, "{src}");
    assert!(src.contains("tile Da incassare|sum(Totale) where Pagata = false") && src.contains("half gauge Obiettivo|sum(Totale) of 5000"));
    assert!(src.contains("half trend Totale by Data") && src.contains("half chart Per cliente|Totale") && src.contains("table Fatture"));
    let f = g.base.table("Fatture").unwrap();
    assert!(g.base.tables[f].views.iter().any(|v| v.0 == "Per cliente" && v.1.starts_with("group: Cliente")));
    let mut o = Vec::new();
    g.paint(&mut o);
    assert_eq!(g.hits.iter().filter(|h| matches!(h.1, Hit::Piece(_))).count(), 8);
    // Si spostano come gli elementi di una scheda.
    g.piece = Some(7);
    g.key(haiku_testo::K_UP);
    assert!(g.base.screens.last().unwrap().1.split('\t').nth(6).unwrap().starts_with("text"));
    g.add_element(0, "niente di niente");
    assert!(g.base.filo.last().unwrap().1.starts_with("non trovo"));
}

/// Cruscotto vivo: un clic su un gruppo filtra tutti i pezzi; le strisce si trascinano da un giorno all'altro.
#[test]
fn filtri_e_strisce() {
    use haiku_archivio::piano::PROGRAMMI;
    let mut g = Gestionale::new(Base::parse(PROGRAMMI[0].2));
    (g.m.w, g.m.h) = (1280, 2000);
    g.screen = Some(0);
    let mut o = Vec::new();
    g.paint(&mut o);
    let f = g.base.table("Fatture").unwrap();
    let hit = g.hits.iter().find(|h| h.1 == Hit::Filter(f, "Cliente".into(), "Rossi Srl".into())).cloned().unwrap();
    g.click_hit(hit.1.clone());
    assert_eq!(g.calc("sum(Totale)"), 1464.0);
    g.paint(&mut o);
    assert!(g.hits.iter().any(|h| h.1 == Hit::Unfilter));
    g.click_hit(Hit::Unfilter);
    assert_eq!(g.calc("sum(Totale)"), 2074.0);
    // Striscia della scena 5 (da fissare) lasciata sul giorno 1; poi la 4 sulla striscia della 2 (giorno 2).
    let mut g = Gestionale::new(Base::parse(PROGRAMMI[7].2));
    (g.m.w, g.m.h) = (1280, 2000);
    g.screen = Some(0);
    g.paint(&mut o);
    let at = |g: &Gestionale, h: Hit| g.hits.iter().find(|x| x.1 == h).map(|x| (x.0[0] + 4, x.0[1] + 4)).unwrap();
    let s = g.base.table("Scene").unwrap();
    let k = g.base.tables[s].field("Giorno di ripresa").unwrap();
    g.click_hit(Hit::Strip(s, 4));
    let (x, y) = at(&g, Hit::Day(1));
    assert!(g.drop_at(x, y));
    assert_eq!(g.base.tables[s].rows[4].cells[k], "1");
    g.paint(&mut o);
    g.click_hit(Hit::Strip(s, 3));
    let (x, y) = at(&g, Hit::Strip(s, 1));
    assert!(g.drop_at(x, y));
    assert_eq!(g.base.tables[s].rows[3].cells[k], "2");
    assert!(g.base.filo.last().unwrap().1.starts_with("spostata «INT. CUCINA - GIORNO» in Giorno 2"));
    // Lasciata dov'era: si apre la scena.
    g.paint(&mut o);
    g.click_hit(Hit::Strip(s, 0));
    let (x, y) = at(&g, Hit::Strip(s, 0));
    g.drop_at(x, y);
    assert_eq!((g.t, g.sel), (s, Some(0)));
}

/// Un elenco lungo scorre fin dove c'è qualcosa, i clic seguono, e la riga scelta coi tasti resta in vista.
#[test]
fn elenco_lungo() {
    for w in [1000, 360] {
        let mut g = Gestionale::new(Base::default());
        for _ in g.base.tables[0].rows.len()..40 {
            g.base.add_row_oggi(0, "");
        }
        g.key(K_SYS | w << 12 | 500);
        let viste = |g: &mut Gestionale| {
            g.paint(&mut Vec::new());
            g.hits.iter().filter_map(|h| match h.1 {
                Hit::Cell(r, 0) if h.0[3] > 0 => Some(r),
                _ => None,
            }).collect::<Vec<_>>()
        };
        let prima = viste(&mut g);
        assert!(prima[0] == 0 && prima.len() < 30);
        for _ in 0..200 {
            g.key(K_SYS | SYS_WHEEL | (w - 10) << 12 | (-3i8) as u8 as u32);
        }
        assert_eq!(viste(&mut g).last(), Some(&39));
        assert!(g.hits.iter().any(|h| h.1 == Hit::NewRow && h.0[3] > 0), "in fondo c'è «Nuova riga»");
        g.key(K_UP);
        assert!(viste(&mut g).contains(&g.sel.unwrap()));
    }
}

#[test]
fn campi_tabelle_ordine_e_calendario() {
    let mut g = Gestionale::new(Base::parse("table Clienti\nfield Nome\ttext\nrow 1\tRossi\ntable Fatture\nfield Nome\ttext\nfield Cliente\tlink Clienti\nfield Importo\ttext\nfield Data\tdate\nfield Doppio\tformula Importo * 2\nview Care\twhere: Importo > 10\nrow 1\tB\t1\t20\t2026-12-03\nrow 2\tA\t1\tboh\t\n"));
    g.key(K_SYS | 1200 << 12 | 700);
    g.today = "2026-12-29".into();
    g.open_table(1);
    // Testo → numero: quel che non è un numero si svuota e lo si dice.
    g.col = 2;
    g.menu(21);
    typ(&mut g, "2");
    assert_eq!(g.base.tables[1].fields[2].kind, Kind::Num);
    assert!(g.msg.starts_with("1 valori"));
    // Rinominare aggiorna formule e viste.
    g.menu(7);
    typ(&mut g, "\u{8}\u{8}\u{8}\u{8}\u{8}\u{8}\u{8}Totale\n");
    assert_eq!(g.base.tables[1].fields[4].kind, Kind::Formula("Totale * 2".into()));
    assert_eq!(g.base.tables[1].views[0].1, "where: Totale > 10");
    // Ordine al volo, filtro e duplica.
    g.click_hit(Hit::Head(0));
    assert_eq!(g.rows(), [1, 0]);
    (g.sel, g.col) = (Some(0), 0);
    g.menu(28);
    assert_eq!(g.rows(), [0]);
    g.menu(19);
    assert_eq!(g.base.tables[1].rows.len(), 3);
    g.menu(29);
    // Calendario: si fa da sé la vista, due tocchi su un giorno creano la riga.
    g.menu(53);
    assert_eq!(g.calendar(), Some(3));
    let mut o = Vec::new();
    g.paint(&mut o);
    g.click_hit(Hit::Date(20261224));
    g.click_hit(Hit::Date(20261224));
    assert_eq!(g.base.tables[1].rows[3].cells[3], "2026-12-24");
    // Togliere la tabella collegata: restano i nomi.
    g.open_table(0);
    g.menu(20);
    g.paint(&mut o);
    g.key(13);
    assert_eq!(g.base.tables.len(), 1);
    assert_eq!(g.base.tables[0].rows[0].cells[1], "Rossi");
    assert_eq!(g.base.tables[0].fields[1].kind, Kind::Text);
}

#[test]
fn euro_copia_incolla_e_allegati() {
    let mut g = Gestionale::new(Base::parse("table Spese\nfield Voce\ttext\nfield Prezzo\tmoney\nfield Pezzi\tnum\nfield Totale\tformula Prezzo * Pezzi\nfield Carte\tfile\nrow 1\tAffitto\t1200\t2\t\n"));
    g.key(K_SYS | 1200 << 12 | 700);
    assert_eq!(g.text(0, 0, 1), "1.200,00 €");
    assert_eq!(g.text(0, 0, 3), "2.400,00 €");
    assert!(!g.base.is_money(0, 2));
    // Da Griglia: due righe a schede, dalla cella sotto l'ultima riga.
    g.paste("Voce\tPrezzo\tPezzi\nLuce\t€ 85,50\t1\nAcqua\tboh\t3\n");
    assert_eq!(g.base.tables[0].rows.len(), 3);
    assert_eq!(g.base.tables[0].rows[1].cells[1], "85.5");
    assert!(g.msg.starts_with("1 valori"));
    g.key(K_CTRL | 'a' as u32);
    let all = g.copy_text();
    assert!(all.starts_with("Voce\tPrezzo\tPezzi\tTotale\tCarte\nAffitto\t1.200,00 €\t2"), "{all}");
    // Due celle con Maiusc e le frecce, poi un valore solo le riempie.
    (g.sel, g.col, g.anchor) = (Some(0), 2, None);
    g.key(K_SHIFT | K_DOWN);
    assert_eq!(g.copy_text(), "2\n1");
    g.paste("7");
    assert_eq!((g.base.tables[0].rows[0].cells[2].as_str(), g.base.tables[0].rows[1].cells[2].as_str()), ("7", "7"));
    // Allegati: scelta dall'elenco, poi si apre e si stacca.
    (g.sel, g.col, g.anchor) = (Some(0), 4, None);
    g.files = alloc::vec!["Documents/contratto.pdf".to_string()];
    g.key(13);
    assert!(g.want_files);
    let mut o = Vec::new();
    g.paint(&mut o);
    g.click_hit(Hit::Toggle("Documents/contratto.pdf".into()));
    g.key(13);
    assert_eq!(g.text(0, 0, 4), "contratto.pdf");
    g.paint(&mut o);
    g.click_hit(Hit::Detach("Documents/contratto.pdf".into()));
    assert_eq!(g.base.tables[0].rows[0].cells[4], "");
}
