use super::*;

#[test]
fn md5_e_g711() {
    assert_eq!(md5::hex(b""), "d41d8cd98f00b204e9800998ecf8427e");
    assert_eq!(md5::hex(b"abc"), "900150983cd24fb0d6963f7d28e17f72");
    for a in [true, false] {
        // Andata e ritorno di ogni codice, e l'errore sul suono resta piccolo.
        for c in 0..=255u8 {
            assert_eq!(rtp::espandi(rtp::comprimi(rtp::espandi(c, a), a), a), rtp::espandi(c, a));
        }
        for x in (-32000..32000).step_by(97) {
            let y = rtp::espandi(rtp::comprimi(x, a), a) as i32;
            assert!((y - x as i32).abs() <= (x as i32).abs() / 16 + 16, "{a} {x} {y}");
        }
    }
    let mut r = rtp::Rtp::new(7);
    let p = r.voce(&[1000; 160], true);
    assert_eq!((p.len(), p[1]), (172, 8));
    assert_eq!(rtp::ascolta(&p).map(|v| v.len()), Some(160));
    assert_eq!(r.tono('5', 101).len(), 7);
}
