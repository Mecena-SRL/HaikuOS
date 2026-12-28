//! PDF rovinati apposta: l'app può dire di no, ma non cadere né fermarsi.
use haiku_pdf::Doc;

fn prova(d: Vec<u8>) {
    if let Ok(doc) = Doc::open(d, "") {
        for k in 0..doc.pages().min(3) {
            doc.render(k, 0.5, 0, 0, 200, 200);
            doc.links(k);
        }
        doc.outline();
    }
}

#[test]
fn byte_a_caso() {
    let files: Vec<Vec<u8>> = match std::env::var("PDF_DIR") {
        Ok(dir) => std::fs::read_dir(dir).unwrap().flatten().filter(|e| e.path().extension().is_some_and(|x| x == "pdf")).map(|e| std::fs::read(e.path()).unwrap()).collect(),
        Err(_) => vec![include_bytes!("../../../office/tests/fixtures/sample.pdf").to_vec()],
    };
    let mut x = 0x1234_5678u64;
    let mut rnd = |n: usize| {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        (x % n.max(1) as u64) as usize
    };
    let giri: usize = std::env::var("GIRI").ok().and_then(|g| g.parse().ok()).unwrap_or(200);
    for i in 0..giri {
        let mut d = files[i % files.len()].clone();
        for _ in 0..1 + rnd(12) {
            let at = rnd(d.len());
            match rnd(4) {
                0 => d[at] = rnd(256) as u8,
                1 => d[at] = b'0' + rnd(10) as u8,
                2 => d.truncate(at.max(16)),
                _ => {
                    let from = rnd(d.len());
                    let piece = d[from..(from + rnd(40)).min(d.len())].to_vec();
                    d.splice(at..at, piece);
                }
            }
        }
        let t = std::time::Instant::now();
        let keep = d.clone();
        if std::panic::catch_unwind(|| prova(d)).is_err() {
            std::fs::write("/tmp/pdf-caduto.pdf", keep).unwrap();
            panic!("caduto al giro {i} (/tmp/pdf-caduto.pdf)");
        }
        if t.elapsed().as_secs() > 5 {
            std::fs::write("/tmp/pdf-lento.pdf", keep).unwrap();
            panic!("lento al giro {i}: {:?}", t.elapsed());
        }
    }
}
