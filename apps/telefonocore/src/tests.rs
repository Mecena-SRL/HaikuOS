use super::*;
use alloc::string::ToString;

/// Sabato 19 dicembre 2026, 13:27.
fn tel19() -> Telefono {
    let mut t = Telefono::new();
    t.now = minuti(2026, 12, 19, 13, 27);
    t.esempio();
    t.m = Metrics { w: 384, h: 560, ..Metrics::default() };
    t
}

fn arriva(t: &mut Telefono, num: &str) {
    t.ph.modem.push(Event::Ringing(num.into()));
    t.poll();
}

#[test]
fn date_e_tempi() {
    let d = minuti(2026, 12, 19, 0, 0) / 1440;
    assert_eq!(civil(d as i32), (2026, 12, 19));
    assert_eq!(civil(0), (2000, 1, 1));
    assert_eq!(giorno_txt(d, d), "oggi");
    assert_eq!(giorno_txt(d - 1, d), "ieri");
    assert_eq!(giorno_txt(d - 3, d), "mercoledì");
    assert_eq!(giorno_txt(d - 30, d), "19 novembre");
    assert_eq!((orologio(272), orologio(3723), durata(843)), ("04:32".into(), "1:02:03".into(), "14 min".into()));
}

#[test]
fn chiamate_coi_filtri_e_le_perse_di_fila() {
    let mut t = tel19();
    // Dalla più recente: Studio Ferri registrata, lo spam filtrato, le due perse in una riga.
    let nomi: Vec<String> = t.rows.iter().take(3).map(|&(j, n)| format!("{} {n}", t.nome(&t.log[j].num))).collect();
    assert_eq!(nomi, ["Studio Ferri 1", "Sospetto spam 1", "Studio Ferri 2"]);
    assert_eq!(t.dice(&t.log[t.rows[0].0]), "14 min · registrata");
    assert!(t.rows.iter().all(|r| t.log[r.0].esito != Esito::Fermata), "le fermate non stanno in Tutte");
    assert_eq!(t.perse(), 2);
    t.key(K_RIGHT);
    assert_eq!((t.filtro, t.rows.len(), t.rows[0].1), (1, 1, 2));
    t.menu(14);
    assert!(t.rows.len() >= 9, "Spam: le fermate e il sospetto spam");
    assert_eq!(t.fermate(), (8, 2));
    // Cerca mentre si scrive.
    t.menu(10);
    for c in "mam".chars() {
        t.key(c as u32);
    }
    assert_eq!(t.rows.len(), 1);
    assert!(t.finding);
}

#[test]
fn le_cifre_trovano_i_nomi_e_il_verde_chiama() {
    let mut t = tel19();
    for c in "448".chars() {
        t.key(c as u32);
    }
    assert_eq!(t.pagina, Pagina::Tastiera);
    assert_eq!(t.corrisponde("448").first().map(|c| c.name.as_str()), Some("Giulia Bianchi"));
    assert_eq!(t.corrisponde("3334").len(), 1, "anche dal numero");
    // Il verde a vuoto apre Chiamate.
    for _ in 0..3 {
        t.key(8);
    }
    t.verde();
    assert_eq!((t.pagina, t.cur.is_none()), (Pagina::Chiamate, true));
    for c in "3334821907".chars() {
        t.key(c as u32);
    }
    t.key(K_CTRL | 13);
    assert_eq!(t.ph.modem.dialed, ["3334821907"]);
    assert!(matches!(t.ph.call, CallState::Dialing(_)));
}

#[test]
fn chiamata_registrata_con_avviso_e_in_breve() {
    let mut t = tel19();
    t.chiama("0287345521");
    t.ph.modem.push(Event::Connected);
    t.tick(10, t.now);
    assert_eq!(t.cur.as_ref().unwrap().su, Some(10));
    t.key(K_CTRL | 'r' as u32);
    assert_eq!(t.cur.as_ref().unwrap().righe[0].t, AVVISO, "l'avviso parte di serie");
    t.voce(false, "Le propongo domani alle 9:30 in studio.");
    t.voce(true, "Va bene, grazie.");
    t.tick(130, t.now + 2);
    t.key(K_CTRL | 13);
    let c = t.log.last().unwrap().clone();
    assert_eq!((c.esito, c.dur, c.reg, c.righe.len()), (Esito::Fatta, 120, true, 3));
    assert_eq!(in_breve(&c), ["Le propongo domani alle 9:30 in studio"]);
    t.sel = Some(t.log.len() - 1);
    t.promemoria();
    let domani = (t.now / 1440 + 1) * 1440 + 9 * 60 + 30;
    assert_eq!(t.avvisi, [(domani * 60, "Studio Ferri: Le propongo domani alle 9:30 in studio".to_string())]);
    // La registrazione d'esempio: tre punti, il primo col promemoria di martedì.
    let g = t.log.iter().find(|c| c.dur == 843).unwrap();
    assert_eq!(in_breve(g).len(), 3);
    assert_eq!(quando(&in_breve(g)[0], t.now).map(|m| m % 1440), Some(600));
}

#[test]
fn senza_registrare_la_trascrizione_non_resta() {
    let mut t = tel19();
    t.chiama("3471125590");
    t.ph.modem.push(Event::Connected);
    t.tick(1, t.now);
    t.voce(false, "Ciao, a che ora arrivi?");
    assert_eq!(t.cur.as_ref().unwrap().righe.len(), 1, "dal vivo sì");
    t.ph.modem.push(Event::Ended);
    t.tick(61, t.now + 1);
    let c = t.log.last().unwrap();
    assert_eq!((c.esito, c.dur, c.righe.len()), (Esito::Fatta, 60, 0));
}

#[test]
fn bloccati_e_spam_non_squillano_gli_sconosciuti_li_filtra_l_assistente() {
    let mut t = tel19();
    let n = t.log.len();
    arriva(&mut t, "+39 02 12345678");
    assert_eq!((t.cur.is_none(), t.log.len(), t.log[n].esito), (true, n + 1, Esito::Fermata));
    arriva(&mut t, "0645217788");
    assert_eq!(t.log.last().unwrap().nota, "spam");
    // Sconosciuto: risponde l'assistente, poi chi chiama parla e chiude.
    arriva(&mut t, "3290001122");
    let c = t.cur.as_ref().unwrap();
    assert!(c.filtro && c.righe[0].t == SALUTO);
    t.voce(false, "Buongiorno, sono il corriere, il pacco è al portone.");
    t.ph.modem.push(Event::Ended);
    t.tick(20, t.now);
    let c = t.log.last().unwrap();
    assert_eq!(c.esito, Esito::Filtrata);
    assert!(c.nota.starts_with("«Buongiorno, sono il corriere"), "{}", c.nota);
    // Un contatto squilla davvero; dopo 30 secondi è persa.
    arriva(&mut t, "3471125590");
    assert!(matches!(t.ph.call, CallState::Ringing(_)) && !t.cur.as_ref().unwrap().filtro);
    t.tick(50, t.now);
    assert_eq!(t.log.last().unwrap().esito, Esito::Persa);
    // Filtro: Rifiuta e blocca.
    arriva(&mut t, "3290001122");
    t.termina(true);
    assert!(t.bloccato("329 000 1122"));
}

#[test]
fn rispondere_a_una_chiamata_filtrata_e_il_menu_vocale() {
    let mut t = tel19();
    arriva(&mut t, "800905117");
    t.verde();
    let c = t.cur.as_ref().unwrap();
    assert!(!c.filtro && c.su.is_some());
    t.voce(false, "Per conto e carte premi 1, per mutui e prestiti premi 2. Per parlare con un operatore prema 9.");
    let ivr = &t.cur.as_ref().unwrap().ivr;
    assert_eq!(ivr.iter().map(|(k, s)| format!("{k} {s}")).collect::<Vec<_>>(), ["1 Conto e carte", "2 Mutui e prestiti", "9 Parlare con un operatore"]);
    // Aspetta per me: la prima voce vera riporta in linea.
    t.comando(5);
    t.voce(false, "Buonasera, sono Anna, come posso aiutarla?");
    assert!(!t.cur.as_ref().unwrap().aspetta);
    assert!(t.note.contains("persona"));
}

#[test]
fn si_salva_e_si_ricarica() {
    let mut t = tel19();
    t.interr(0);
    let s = t.save();
    let mut u = Telefono::new();
    u.load(&s);
    assert_eq!((u.log.clone(), u.bloccati.clone(), u.spam.clone(), u.filtra), (t.log.clone(), t.bloccati.clone(), t.spam.clone(), false));
}

#[test]
fn si_disegna_in_ogni_forma_e_si_tocca() {
    for (w, h) in [(240, 296), (384, 560), (960, 560), (1280, 740)] {
        let mut t = tel19();
        t.m = Metrics { w, h, ..Metrics::default() };
        let mut o = Vec::new();
        for p in [Pagina::Chiamate, Pagina::Tastiera, Pagina::Protezione, Pagina::Bloccati] {
            t.pagina = p;
            t.paint(&mut o);
            assert!(!o.is_empty() && o.len() < haiku_testo::draw::MAX_PAINT, "{w}x{h} {p:?}");
        }
        t.sel = Some(t.rows[0].0);
        t.pagina = Pagina::Scheda;
        t.paint(&mut o);
        t.chiama("3471125590");
        t.paint(&mut o);
        t.declare(&mut o);
        assert!(o.len() < 4096);
    }
    // Telefono: «Tastiera» apre le tessere, un tocco compone, Chiama verde chiama.
    let mut t = tel19();
    let mut o = Vec::new();
    t.paint(&mut o);
    let at = |t: &Telefono, h: Hit| t.hits.iter().find(|x| x.1 == h).map(|x| K_CLICK | ((x.0[0] + 4) as u32) << 12 | (x.0[1] + 4) as u32).unwrap();
    t.key(at(&t, Hit::Fab));
    t.paint(&mut o);
    assert_eq!(t.pagina, Pagina::Tastiera);
    for c in ['3', '4', '7'] {
        t.key(at(&t, Hit::Cifra(c)));
        t.paint(&mut o);
    }
    assert_eq!(t.ph.dial_buf, "347");
    t.key(at(&t, Hit::Trovato(0)));
    assert_eq!(t.ph.modem.dialed, ["3471125590"], "la prima corrispondenza è Mamma");
    t.paint(&mut o);
    t.key(at(&t, Hit::Cmd(3)));
    assert!(t.cur.as_ref().unwrap().reg);
    t.paint(&mut o);
    t.key(at(&t, Hit::Termina));
    assert!(t.cur.is_none());
}

#[test]
fn senza_linea_niente_chiamate_finte_e_la_vecchia_cronologia_si_butta() {
    let mut t = tel19();
    let v1 = t.save().replacen("telefono 2", "telefono 1", 1) + "b 333999\n";
    let mut n = Telefono::new();
    n.ph.modem.online = false;
    n.load(&v1);
    assert!(n.log.is_empty() && n.spam.is_empty());
    n.chiama("3334821907");
    assert!(n.cur.is_none());
    assert_eq!(n.status(), SENZA_LINEA);
    t.load("");
    // Cercando si trova anche chi non si è mai chiamato.
    for c in "elena".chars() {
        t.key(c as u32);
    }
    assert!(t.rows.is_empty());
    assert_eq!(t.in_rubrica(), [("Elena Conti", "3482219034")]);
    t.key(13);
    assert_eq!(t.cur.as_ref().map(|c| c.num.as_str()), Some("3482219034"));
}

#[test]
fn senza_motore_della_voce_niente_funzioni_finte_e_la_linea_si_collega() {
    let mut t = Telefono::new();
    t.m = Metrics { w: 384, h: 640, ..Metrics::default() };
    arriva(&mut t, "3290001122");
    assert!(t.cur.as_ref().is_some_and(|c| !c.filtro), "nessun assistente");
    t.rispondi();
    t.comando(3);
    assert!(!t.cur.as_ref().unwrap().reg, "niente registrazione finta");
    assert_eq!(t.ph.modem.acts, [Act::Rispondi]);
    t.termina(false);
    t.ph.modem.online = false;
    t.menu(43);
    for c in "sip.it\tada\tpw\r".chars() {
        t.key(c as u32);
    }
    assert!(t.collega);
    assert_eq!(t.conto, ["sip.it", "ada", "pw"].map(String::from));
}

#[test]
fn un_nome_al_posto_del_numero_resta_scritto_com_e() {
    assert_eq!(tel("~trama:ee420"), "~trama:ee420");
    assert!(!stesso("~trama:ee420", "420"));
}
