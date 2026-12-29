use haiku_pdf::Doc;

/// Protetto, si apre solo con la password e dentro c'è lo stesso testo.
#[test]
fn password() {
    let mut f = b"%PDF-1.7\n1 0 obj<</Type/Catalog/Pages 2 0 R>>endobj\n2 0 obj<</Type/Pages/Kids[3 0 R]/Count 1>>endobj\n3 0 obj<</Type/Page/Parent 2 0 R/MediaBox[0 0 200 200]/Resources<</Font<</F 4 0 R>>>>/Contents 5 0 R>>endobj\n4 0 obj<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>endobj\n".to_vec();
    f.extend(b"5 0 obj<</Length 32>>stream\nBT /F 20 Tf 20 100 Td (Ciao) Tj ET\nendstream endobj\ntrailer<</Root 1 0 R>>\n%%EOF");
    let out = Doc::open(f, "").unwrap().protect("segreta", [7; 32]).unwrap();
    assert!(!out.windows(4).any(|w| w == b"Ciao"));
    assert!(Doc::open(out.clone(), "altra").is_err());
    let d = Doc::open(out.clone(), "segreta").unwrap();
    assert!(d.letters(0).0.contains("Ciao"));
    if let Ok(path) = std::env::var("PDF_OUT") {
        std::fs::write(path, out).unwrap();
    }
}
