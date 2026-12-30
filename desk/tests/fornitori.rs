use haiku_desk::fornitori::{aggiungi, Fornitore, Richiesta};
use haiku_desk::fs::{Fs, Kind};

#[test]
fn il_primo_che_conosce_il_file_risponde_e_si_ferma() {
    static mut FERMATI: u32 = 0;
    aggiungi(Fornitore {
        avvia: |n, _| n.ends_with(".dwg").then_some(7),
        prendi: |_| Some(b"non e' un'immagine".to_vec()),
        // SAFETY: una prova sola, un thread.
        lascia: |id| unsafe { FERMATI = id },
    });
    let mut fs = Fs::default();
    let docs = fs.docs;
    let mut file = |n: &str| fs.add(docs, n, Kind::Office(b"x".to_vec()), 1, 0);
    let (nota, casa) = (file("nota.txt"), file("casa.dwg"));
    assert!(Richiesta::nuova(&mut fs, nota).is_none());
    let mut r = Richiesta::nuova(&mut fs, casa).unwrap();
    // Risposta che non è un'immagine: niente anteprima, senza guasti.
    assert!(r.pronta(&mut fs).is_some_and(|b| b.is_none()));
    drop(r);
    // SAFETY: come sopra.
    assert_eq!(unsafe { *core::ptr::addr_of!(FERMATI) }, 7);
}

/// I file che si portano dentro la loro immagine: due punti, rosso a sinistra e blu a destra.
#[test]
fn immagine_gia_dentro_il_file() {
    use haiku_desk::incluse::dentro;
    let png = prisma::image::png::encode_schermo(2, 1, &[0xFFFF_0000, 0xFF00_00FF]);
    let le = |n: usize| (n as u32).to_le_bytes().to_vec();
    let be = |n: usize| (n as u32).to_be_bytes().to_vec();
    let vero = |b: &[u8], che: &str| {
        let i = dentro(b).unwrap_or_else(|| panic!("{che}"));
        assert_eq!((i.w, i.h, &i.px[..]), (2, 1, &[0xFFFF_0000, 0xFF00_00FF][..]), "{che}");
        // Tagliato o rovinato in un punto qualsiasi non fa cadere niente.
        for k in 0..b.len() {
            dentro(&b[..k]);
            let mut r = b.to_vec();
            r[k] ^= 0xFF;
            dentro(&r);
        }
    };
    // Photoshop: una risorsa col nome, poi la 1036.
    let mut r = [&b"8BIM\x04\x00\x03abc"[..], &be(3), b"xyz\0", b"8BIM\x04\x0C\0\0", &be(28 + png.len()), &[0; 28], &png].concat();
    r.resize(r.len() + (png.len() & 1), 0);
    vero(&[&b"8BPS\0\x01"[..], &[0; 20], &be(0), &be(r.len()), &r].concat(), "psd");
    // AutoCAD: con una PNG, e con una BMP senza capo.
    let segno = [0x1F, 0x25, 0x6D, 7, 0xD4, 0x36, 0x28, 0x28, 0x9D, 0x57, 0xCA, 0x3F, 0x9D, 0x44, 0x10, 0x2B];
    let bmp = [le(40), le(2), le(1), vec![1, 0, 24, 0], vec![0; 24], vec![0, 0, 255, 255, 0, 0, 0, 0]].concat();
    for (tipo, d) in [(6, &png), (2, &bmp)] {
        let capo = [&b"AC1027"[..], &[0; 7], &le(17), &segno, &le(0), &[1, tipo], &le(47), &le(d.len())].concat();
        vero(&[&capo[..], d].concat(), "dwg");
    }
    // Blender.
    let punti = [le(2), le(1), vec![255, 0, 0, 255, 0, 0, 255, 255]].concat();
    vero(&[&b"BLENDER-v404"[..], b"TEST", &le(16), &[0; 16], &punti].concat(), "blend");
    assert!(dentro(b"PK\x03\x04").is_none() && dentro(b"").is_none());
}
