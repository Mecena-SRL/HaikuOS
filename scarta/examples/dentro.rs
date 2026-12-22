//! Elenca cosa c'è in un programma di installazione, o lo tira fuori: `dentro FILE [CARTELLA]`.
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let b = std::fs::read(&a[1]).unwrap();
    let t = std::time::Instant::now();
    let d = match haiku_scarta::apri(&b, 1 << 30) {
        Ok(d) => d,
        Err(e) => return println!("no: {e}"),
    };
    println!("«{}» {} in {} ms, {} file, {} byte", d.nome, d.versione, t.elapsed().as_millis(), d.file.len(), d.file.iter().map(|f| f.1.len()).sum::<usize>());
    d.menu.iter().for_each(|m| println!("menu «{}» → {}", m.0, m.1));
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
