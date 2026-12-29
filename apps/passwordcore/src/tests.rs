use super::*;

fn app() -> Portachiavi {
    let mut p = Portachiavi::new(&[3; 32]);
    p.m = Metrics { w: 1000, h: 640, ..Metrics::default() };
    p.set_now(1_766_000_000);
    p
}

fn typ(p: &mut Portachiavi, s: &str) {
    s.chars().for_each(|c| _ = p.key(c as u32));
}

#[test]
fn nuova_voce_copia_con_conferma() {
    let mut p = app();
    p.key(K_CTRL | 'n' as u32);
    let pw = p.ed.as_ref().unwrap().f[3].1.clone();
    assert_eq!(pw.len(), 20);
    typ(&mut p, "Poste");
    p.key(9);
    typ(&mut p, "https://www.poste.it/x");
    p.key(9);
    typ(&mut p, "ivan");
    p.key(9);
    p.key(9);
    typ(&mut p, "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ");
    assert_eq!(p.key(13), Some(true));
    let it = p.cur().unwrap();
    assert_eq!((text(it, Field::Site), text(it, Field::Secret)), ("www.poste.it", pw.as_str()));
    assert!(text(it, Field::Totp).starts_with("otpauth://totp/"));
    // Invio chiede, Invio copia
    p.key(13);
    assert_eq!((p.ask, p.copy.is_none()), (Some(Ask::Copy), true));
    p.key(13);
    assert_eq!(p.copy.take(), Some(pw));
    p.key(K_CTRL | K_SHIFT | 'c' as u32);
    assert_eq!(p.copy.take().map(|c| c.len()), Some(6));
    let mut o = Vec::new();
    p.paint(&mut o);
    p.declare(&mut o);
    assert_eq!((p.count(Drawer::All), p.status().as_str()), (1, "Codice copiato"));
    // Manda con Messaggi: chiede Conferma, poi la voce (senza cronologia) è pronta per la busta.
    p.menu(12);
    assert_eq!((p.ask, p.share.is_none()), (Some(Ask::Share), true));
    p.key(13);
    let v = haiku_password::vault::decode(&p.share.take().unwrap()).unwrap();
    // Trapelata: dall'elenco del dispositivo o dal controllo in rete.
    assert_eq!(p.troubles()[0], Trouble::None);
    p.leaked.push(p.items[0].id);
    assert_eq!((p.troubles()[0], p.leak_checks()[0].1.len()), (Trouble::Leaked, 5));
    assert_eq!(text(&v[0], Field::Site), "www.poste.it");
}

#[test]
fn salute_cassetti_cerca_elimina() {
    let mut p = app();
    p.import("name,url,username,password\nA,https://a.it,u,123456\nB,https://b.it,u,Zx9-kkqprt-Mmnb2-wq\nC,https://c.it,u,Zx9-kkqprt-Mmnb2-wq\n");
    assert_eq!(p.items.len(), 3);
    assert_eq!(p.health(), (0, 3));
    p.key(K_ALT | '1' as u32);
    assert_eq!(p.view.len(), 3);
    p.key(K_ALT | '6' as u32);
    assert!(p.view.is_empty());
    p.key(K_ALT | '2' as u32);
    typ(&mut p, "b.i");
    assert_eq!(p.view.len(), 1);
    p.key(27);
    p.key(K_DEL);
    p.key(13);
    assert_eq!(p.count(Drawer::All), 2);
    p.key(K_CTRL | 'z' as u32);
    assert_eq!(p.count(Drawer::All), 3);
    // codici da Google Authenticator in un testo
    p.import("otpauth://totp/GitHub:ivan?secret=GEZDGNBVGY3TQOJQ&issuer=GitHub");
    assert_eq!(p.count(Drawer::Codes), 1);
}

#[test]
fn si_chiude_da_sola() {
    let mut p = app();
    p.key(K_CTRL | 'n' as u32);
    p.key(13);
    p.set_now(p.now + LOCK_S);
    assert!(p.locked && p.ed.is_none());
    let mut o = Vec::new();
    p.paint(&mut o);
    // Invio chiede di aprire: la password la controlla il sistema. Intanto il menu è muto.
    p.key(13);
    assert!(p.locked && p.wants_unlock);
    assert_eq!((p.menu(9), p.menu(5), p.export.is_none()), (None, None, true));
    p.unlock();
    assert!(!p.locked);
    // Esportare in chiaro chiede Conferma.
    p.menu(9);
    assert_eq!((p.ask, p.export.is_none()), (Some(Ask::Export), true));
    p.key(13);
    assert!(p.export.is_some());
    assert_eq!(draw::spaced("04718362"), "0471 8362");
    assert_eq!(draw::spaced("482913"), "482 913");
}

#[test]
fn keepass_avanti_e_indietro() {
    let mut p = app();
    p.import("name,url,username,password\nA,https://a.it,u,s3greta-finta\n");
    p.menu(14);
    typ(&mut p, "corta");
    p.key(13);
    assert!(p.kx.is_some() && p.export.is_none());
    typ(&mut p, "-e-lunga");
    p.key(13);
    let (nome, file) = p.export.take().unwrap();
    assert_eq!((nome, p.kx.is_none()), ("Password.kdbx", true));
    let mut q = app();
    q.open_kdbx(file);
    let mut o = Vec::new();
    q.paint(&mut o);
    typ(&mut q, "sbagliata");
    q.key(13);
    assert!(q.kx.is_some() && q.items.is_empty());
    typ(&mut q, "corta-e-lunga");
    assert_eq!(q.key(13), Some(true));
    assert_eq!(text(&q.items[0], Field::Secret), "s3greta-finta");
}
