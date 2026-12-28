//! Elenca cosa c'è in un programma di installazione, o lo tira fuori: `dentro FILE [CARTELLA]`.
use haiku_scarta::mac::Cosa;

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let b = std::fs::read(&a[1]).unwrap();
    let t = std::time::Instant::now();
    if haiku_scarta::mac::riconosci(&b) {
        let d = match haiku_scarta::mac::apri(&b, 2 << 30) {
            Ok(d) => d,
            Err(e) => return println!("no: {e}"),
        };
        println!("«{}» {} in {} ms, {} cose", d.nome, d.versione, t.elapsed().as_millis(), d.roba.len());
        for (p, c) in &d.roba {
            match (c, a.get(2)) {
                (Cosa::File { byte, .. }, Some(c)) => {
                    let p = std::path::Path::new(c).join(p);
                    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
                    std::fs::write(p, byte).unwrap();
                }
                (Cosa::File { byte, segni }, _) => println!("{:9} {} {p}", byte.len(), if segni & 1 != 0 { 'x' } else { ' ' }),
                (Cosa::Link(l), _) => println!("{:>9}   {p} -> {l}", "link"),
            }
        }
        match haiku_scarta::mac::app::programma(d) {
            Ok(p) => println!("app «{}» {} apre {} finestre {} icona {:?} comandi {:?}, {} file, {} byte", p.nome, p.versione, p.prog, p.finestre, p.icona.map(|i| i.len()), p.comandi, p.roba.len(), p.roba.iter().map(|r| if let Cosa::File { byte, .. } = &r.1 { byte.len() } else { 0 }).sum::<usize>()),
            Err(e) => println!("app no: {e}"),
        }
        return;
    }
    let d = match haiku_scarta::apri(&b, 3 << 30) {
        Ok(d) => d,
        Err(e) => return println!("no: {e}"),
    };
    println!("«{}» {} in {} ms, {} file, {} byte", d.nome, d.versione, t.elapsed().as_millis(), d.file.len(), d.file.iter().map(|f| f.1.len()).sum::<usize>());
    d.menu.iter().for_each(|m| println!("menu {m}"));
    for (p, b) in &d.file {
        if let Some(c) = a.get(2) {
            let p = std::path::Path::new(c).join(p);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, b).unwrap();
        } else {
            println!("{:9} {p}", b.len());
        }
    }
}
