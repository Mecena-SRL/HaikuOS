use prisma::face::detect;
use prisma::image;

fn load(name: &str) -> prisma::Image {
    let b = std::fs::read(format!("{}/tests/data/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap();
    image::decode(&b).unwrap()
}

#[test]
fn trova_il_volto_nella_foto() {
    let img = load("volto.jpg");
    let faces = detect(&img, 3);
    println!("{faces:?}");
    assert!(!faces.is_empty(), "nessun volto trovato");
    // L'astronauta ha il volto in alto a sinistra al centro (circa x 190-260, y 30-130 su 512).
    assert!(faces.iter().any(|f| f.x > 120 && f.x < 330 && f.y < 170 && f.size > 40 && f.size < 200), "{faces:?}");
}

#[test]
fn nessun_volto_dove_non_ce_ne() {
    assert!(detect(&load("senza-volti.jpg"), 3).is_empty());
}
