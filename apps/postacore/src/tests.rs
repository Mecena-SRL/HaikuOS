use super::*;

fn ready() -> Posta {
    let mut p = Posta::new();
    p.key(K_SYS | 900 << 12 | 520);
    p.key(K_SYS | SYS_FONT | 512 << 12 | 20 << 6 | 13);
    p.paint(&mut Vec::new());
    p
}

#[test]
fn discussioni_dalla_piu_recente() {
    let p = ready();
    let rows = p.rows();
    let subj: Vec<&str> = rows.iter().map(|r| p.msgs[r.0].subj.as_str()).collect();
    assert_eq!(subj[..3], ["Riunione di lunedì", "Re: Riunione di lunedì", "Re: Riunione di lunedì"]);
    assert_eq!(rows.iter().filter(|r| r.1).count(), 2);
    assert_eq!(thread("Re: R: Fwd: prova"), "prova");
    assert_eq!(when(stamp(2026, 12, 14, 8, 40), p.now, false), "08:40");
    assert_eq!(when(stamp(2026, 12, 13, 8, 40), p.now, false), "13 dic");
}

#[test]
fn rispondi_a_tutti_e_metti_in_uscita() {
    let mut p = ready();
    p.key(K_DOWN);
    let i = p.open.unwrap();
    assert_eq!(p.msgs[i].flags & READ, READ);
    p.key('a' as u32);
    let c = p.compose.as_ref().unwrap();
    assert_eq!(c.f[0], "Giulia Rossi <giulia@esempio.it>, Marco Bianchi <marco@esempio.it>");
    assert_eq!(c.f[1], "Re: Riunione di lunedì");
    assert!(c.f[2].contains("> lunedì alle 10"));
    p.key('o' as u32);
    p.key('k' as u32);
    assert_eq!(p.key(K_CTRL | 13), Some(true));
    assert!(p.compose.is_none());
    let sent = p.msgs.last().unwrap();
    assert_eq!((sent.folder, sent.from.as_str()), (USCITA, ME));
    assert!(sent.body.ends_with("\nok"));
}

#[test]
fn bozze_cestino_e_cerca() {
    let mut p = ready();
    // Esc tiene nelle Bozze, Invio la riprende.
    p.key(K_CTRL | 'n' as u32);
    for c in "ciao".chars() {
        p.key(c as u32);
    }
    assert_eq!(p.key(27), Some(true));
    assert_eq!(p.msgs.last().unwrap().folder, BOZZE);
    p.key(K_ALT | '3' as u32);
    p.key(K_DOWN);
    p.key(13);
    assert_eq!(p.compose.as_ref().unwrap().f[0], "ciao");
    p.key(27);
    // Canc nel Cestino, Ctrl+Z lo riporta.
    p.key(K_ALT | '1' as u32);
    p.key(K_DOWN);
    let i = p.open.unwrap();
    p.key(K_DEL);
    assert_eq!(p.msgs[i].folder, CESTINO);
    p.key(K_CTRL | 'z' as u32);
    assert_eq!((p.msgs[i].folder, p.open), (ARRIVO, Some(i)));
    // Cerca veloce: solo quello che dice «biblioteca».
    p.key(K_CTRL | 'f' as u32);
    for c in "bibl".chars() {
        p.key(c as u32);
    }
    assert_eq!(p.rows().len(), 1);
    // Salvate e riprese uguali.
    let mut q = Posta::new();
    q.load(&p.save());
    assert_eq!(q.msgs, p.msgs);
}

#[test]
fn stretto_un_foglio_alla_volta() {
    let mut p = ready();
    p.key(K_SYS | 470 << 12 | 200);
    p.paint(&mut Vec::new());
    p.key(13);
    assert!(p.open.is_some() && !p.page);
    p.key(13);
    assert!(p.page, "il messaggio a tutta pagina");
    p.key(27);
    assert!(!p.page);
    // Le cartelle si aprono sopra l'elenco; sceglierne una le chiude.
    p.key(haiku_testo::K_F1 + 8);
    p.paint(&mut Vec::new());
    let r = p.hits.iter().find(|h| h.1 == Hit::Folder(BOZZE)).unwrap().0;
    p.key(K_CLICK | (r[0] as u32 + 9) << 12 | (r[1] as u32 + 9));
    assert!(p.folder == BOZZE && p.posti().sopra(&p.m).is_none());
    let mut o = Vec::new();
    p.paint(&mut o);
    p.declare(&mut o);
    assert_eq!(o[0], 6);
}

/// Filtri a gettone: le parole in testa coi due punti restringono l'elenco, il resto si cerca come sempre.
#[test]
fn filtri_della_ricerca() {
    let mut p = Posta::new();
    let n = |p: &mut Posta, q: &str| {
        p.find = Some(q.into());
        p.rows().len()
    };
    let tutti = n(&mut p, "");
    let nuovi = n(&mut p, "non:letti ");
    assert!(nuovi > 0 && nuovi < tutti);
    // Senza lo spazio è ancora una parola che si sta scrivendo.
    assert_eq!(n(&mut p, "non:letti"), 0);
    let di_giulia = n(&mut p, "da:Giulia\u{a0}Rossi ");
    assert!(di_giulia > 0 && n(&mut p, "da:Giulia\u{a0}Rossi non:letti ") <= di_giulia);
    // Chi scrive la parola in corso viene prima; il conto è quello che il filtro lascia.
    n(&mut p, "non:letti giu");
    let f = p.filtri().into_iter().find(|f| f.2.starts_with("da:")).unwrap();
    assert_eq!((f.2.as_str(), f.1), ("da:Giulia Rossi", n(&mut p, "non:letti da:Giulia\u{a0}Rossi ")));
}

#[test]
fn cc_e_ccn() {
    let mut p = ready();
    p.key(K_CTRL | 'n' as u32);
    p.key(K_CTRL | 'b' as u32);
    "cc@x.it".chars().for_each(|c| _ = p.key(c as u32));
    p.key(9);
    "ccn@x.it, ".chars().for_each(|c| _ = p.key(c as u32));
    p.key(K_CTRL | 13);
    let s = p.save();
    p.load(&s);
    let m = p.msgs.iter().find(|m| m.folder == USCITA).unwrap();
    assert_eq!((m.to.as_str(), m.cc.as_str(), m.ccn.as_str()), ("", "cc@x.it", "ccn@x.it"));
}

#[test]
fn firma() {
    let mut p = ready();
    p.firma = "Ivo".into();
    p.key(K_CTRL | 'n' as u32);
    p.key(27);
    assert!(p.msgs.iter().all(|m| m.folder != BOZZE), "solo la firma: niente bozza");
    p.key(K_DOWN);
    p.key('r' as u32);
    p.key('x' as u32);
    assert!(p.compose.as_ref().unwrap().f[2].ends_with("x\n\n-- \nIvo"));
    let s = p.save();
    p.firma.clear();
    p.load(&s);
    assert_eq!(p.firma, "Ivo");
}

#[test]
fn due_account() {
    let conto = |a: &str| Conto { indirizzo: a.into(), segreto: "s".into(), imap: "i".into(), smtp: "s".into() };
    let mut p = ready();
    p.msgs.truncate(1);
    p.cambia(conto("a@x.it"), Some("Anna".into()), "");
    p.msgs.push(Msg { uid: 1, subj: "di a".into(), ..Msg::default() });
    let file_a = p.save();
    p.altro_conto();
    "b@x.it".chars().for_each(|c| _ = p.key(c as u32));
    p.key(9);
    p.key('p' as u32);
    p.key(13);
    let (c, firma) = p.cambio.take().unwrap();
    p.cambia(c, firma, "");
    assert!(p.msgs.is_empty() && p.firma.is_empty());
    p.cambia(conto("a@x.it"), None, &file_a);
    assert_eq!((p.msgs.len(), p.msgs[0].subj.as_str(), p.firma.as_str()), (1, "di a", "Anna"));
}

#[test]
fn salva_solo_i_testi_recenti() {
    let mut p = ready();
    p.msgs = (0..100u32).map(|k| Msg { t: k, uid: k + 1, pronto: true, body: "x".repeat(10_000), ..Msg::default() }).collect();
    let s = p.save();
    assert!(s.len() < 600_000);
    p.load(&s);
    assert!(p.msgs.iter().any(|m| m.t == 99 && m.pronto) && p.msgs.iter().any(|m| m.t == 0 && !m.pronto && m.body.is_empty()));
}

#[test]
fn file_da_fuori_apre_un_messaggio() {
    let mut p = Posta::new();
    p.allega("a.txt", [1, 2].into());
    assert_eq!(p.compose.as_ref().map(|c| c.att.len()), Some(1));
}
