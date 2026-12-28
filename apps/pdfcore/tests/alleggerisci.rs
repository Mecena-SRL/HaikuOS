use haiku_pdf::Doc;

/// Una pagina con una foto JPEG grande: dopo è più piccola e si legge ancora.
#[test]
fn foto_ricompressa() {
    let mut img = prisma::Image::new(2400, 1800);
    img.px.iter_mut().enumerate().for_each(|(i, p)| *p = 0xFF00_0000 | (i as u32).wrapping_mul(2_654_435_761) >> 12);
    let jpg = prisma::image::jpeg::encode(&img, 95).unwrap();
    let mut f = b"%PDF-1.7\n1 0 obj<</Type/Catalog/Pages 2 0 R>>endobj\n2 0 obj<</Type/Pages/Kids[3 0 R]/Count 1>>endobj\n3 0 obj<</Type/Page/Parent 2 0 R/MediaBox[0 0 600 450]/Resources<</XObject<</I 4 0 R>>>>/Contents 5 0 R>>endobj\n".to_vec();
    f.extend(format!("4 0 obj<</Type/XObject/Subtype/Image/Width 2400/Height 1800/ColorSpace/DeviceRGB/BitsPerComponent 8/Filter/DCTDecode/Length {}>>stream\n", jpg.len()).bytes());
    f.extend(&jpg);
    f.extend(b"\nendstream endobj\n5 0 obj<</Length 24>>stream\nq 600 0 0 450 0 0 cm /I Do\nendstream endobj\ntrailer<</Root 1 0 R>>\n%%EOF");
    let n = f.len();
    let small = Doc::open(f, "").unwrap().shrink().unwrap();
    assert!(small.len() < n / 2, "{n} -> {}", small.len());
    assert_eq!(Doc::open(small, "").unwrap().pages(), 1);
}
