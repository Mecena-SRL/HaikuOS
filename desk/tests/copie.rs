//! Una copia lunga da un volume non ferma la scrivania: un pezzo per giro, con l'avanzamento nella barra.
use haiku_desk::input::{Event, Key, Mods};
use haiku_desk::Desk;

#[test]
fn la_copia_lunga_arriva_un_pezzo_per_giro() {
    let mut d = Desk::new(1280, 800, 256);
    d.tick(1000);
    d.event(Event::Key(Key::Enter, Mods::NONE));
    d.fs.fetch = Some(|h| if h == 9 { Err("La chiavetta non risponde") } else { Ok(vec![b'a'; 600 << 10]) });
    let v = d.fs.mount("CHIAVE", false, 0);
    let foto = d.fs.add_remote(v, "cose", None, 0, 0);
    for h in 0..6 {
        d.fs.add_remote(foto, &format!("{h}.txt"), Some(h), 600 << 10, 0);
    }
    let c = d.fs.copy_to(foto, d.fs.docs, 0).unwrap();
    let arrivati = |d: &Desk| (0..6).filter(|h| d.fs.lookup(c, &format!("{h}.txt")).is_some_and(|f| !d.fs.is_remote(f))).count();
    assert_eq!((arrivati(&d), d.fs.arrivi.fila.len()), (1, 5), "il primo subito, gli altri in coda");
    d.tick(d.now + 300);
    assert_eq!(arrivati(&d), 3, "due per giro");
    for _ in 0..3 {
        d.tick(d.now + 300);
    }
    assert_eq!((arrivati(&d), d.fs.arrivi.fila.len()), (6, 0));
    let f = d.fs.lookup(c, "5.txt").unwrap();
    assert_eq!(d.fs.testo(f).len(), 600 << 10);
    // Uno che non si legge non lascia mezzi file, e Ferma toglie ciò che non è arrivato.
    d.fs.add_remote(v, "rotto", Some(9), 2 << 20, 0);
    d.fs.add_remote(v, "altro", Some(1), 2 << 20, 0);
    let (r, a) = (d.fs.lookup(v, "rotto").unwrap(), d.fs.lookup(v, "altro").unwrap());
    let r = d.fs.copy_to(r, d.fs.docs, 0).unwrap();
    let a = d.fs.copy_to(a, d.fs.docs, 0).unwrap();
    d.tick(d.now + 300);
    assert!(!d.fs.exists(r) && d.fs.exists(a));
    // Tolta mentre è in coda: la coda la dimentica.
    let b = d.fs.lookup(v, "altro").unwrap();
    let b = d.fs.copy_to(b, d.fs.pictures, 0).unwrap();
    d.fs.remove(b);
    assert!(!d.fs.arrivi.fila.contains(&b));
    d.fs.arrivi_ferma();
    assert!(!d.fs.exists(a));
}

#[test]
fn lo_zip_grosso_esce_un_pezzo_per_giro() {
    use haiku_desk::archivi::{comprimi, estrai_a_pezzi};
    let mut d = Desk::new(1280, 800, 256);
    d.tick(1000);
    let cosa = d.fs.mkdir(d.fs.docs, "cosa", 0);
    for h in 0..6 {
        d.fs.add(cosa, &format!("{h}.txt"), haiku_desk::fs::Kind::Text("a".repeat(600 << 10)), 600 << 10, 0);
    }
    let z = comprimi(&mut d.fs, &[cosa], 0).unwrap();
    let out = estrai_a_pezzi(&mut d.fs, z, 0).unwrap();
    let pieni = |d: &Desk| (0..6).filter(|h| d.fs.lookup(out, &format!("{h}.txt")).is_some_and(|f| d.fs.testo(f).len() == 600 << 10)).count();
    assert_eq!((pieni(&d), d.fs.arrivi.fila.len()), (0, 6));
    d.tick(d.now + 300);
    assert_eq!(pieni(&d), 2, "due per giro");
    d.fs.arrivi_ferma();
    assert_eq!((pieni(&d), d.fs.arrivi.fila.len()), (2, 0), "Ferma tiene ciò che è uscito");
    assert!(d.fs.lookup(out, "5.txt").is_none());
}
