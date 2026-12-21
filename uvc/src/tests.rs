use super::*;

fn iface(n: u8, alt: u8, sub: u8, eps: u8) -> Vec<u8> {
    vec![9, 4, n, alt, eps, CLASSE_VIDEO, sub, 0, 0]
}
fn ep(addr: u8, attr: u8, mps: u16) -> Vec<u8> {
    let m = mps.to_le_bytes();
    vec![7, 5, addr, attr, m[0], m[1], 1]
}
fn frame(sub: u8, idx: u8, w: u16, h: u16, fps: &[u32]) -> Vec<u8> {
    let mut d = vec![0, 0x24, sub, idx, 0];
    d.extend_from_slice(&w.to_le_bytes());
    d.extend_from_slice(&h.to_le_bytes());
    d.extend_from_slice(&[0; 8]);
    d.extend_from_slice(&(w as u32 * h as u32 * 2).to_le_bytes());
    d.extend_from_slice(&(10_000_000 / fps[0]).to_le_bytes());
    d.push(fps.len() as u8);
    for f in fps {
        d.extend_from_slice(&(10_000_000 / f).to_le_bytes());
    }
    d[0] = d.len() as u8;
    d
}

/// Una webcam come le Logitech: MJPEG fino a 1080p30, YUY2 640×480 a 30 e 1080p a 5; tre alternative isocrone.
fn cfg() -> Vec<u8> {
    let mut c = vec![9, 2, 0, 0, 2, 1, 0, 0x80, 250];
    c.extend(iface(0, 0, 1, 1));
    // Terminale della camera: esposizione auto e tempo, fuoco auto e assoluto.
    let ct: u32 = 1 << 1 | 1 << 3 | 1 << 5 | 1 << 17;
    c.extend([18, 0x24, 0x02, 1, 0x01, 0x02, 0, 0, 0, 0, 0, 0, 0, 0, 3]);
    c.extend(&ct.to_le_bytes()[..3]);
    // Unità di elaborazione: bianco (temperatura e auto) e guadagno.
    let pu: u16 = 1 << 6 | 1 << 9 | 1 << 12;
    c.extend([11, 0x24, 0x05, 2, 1, 0, 0, 2]);
    c.extend(pu.to_le_bytes());
    c.push(0);
    c.extend(ep(0x83, 3, 16));
    c.extend(iface(1, 0, 2, 0));
    c.extend([11, 0x24, 0x06, 1, 2, 0, 1, 0, 0, 0, 0]);
    c.extend(frame(0x07, 1, 1920, 1080, &[30, 15]));
    c.extend(frame(0x07, 2, 640, 480, &[30]));
    let mut u = vec![27, 0x24, 0x04, 2, 2];
    u.extend_from_slice(b"YUY2\x00\x00\x10\x00\x80\x00\x00\xaa\x00\x38\x9b\x71");
    u.extend([16, 1, 0, 0, 0, 0]);
    c.extend(u);
    c.extend(frame(0x05, 1, 640, 480, &[30]));
    c.extend(frame(0x05, 2, 1920, 1080, &[5]));
    for (alt, mps) in [(1u8, 192u16), (2, 1024), (3, 1024 | 2 << 11)] {
        c.extend(iface(1, alt, 2, 1));
        c.extend(ep(0x81, 5, mps));
    }
    c
}

#[test]
fn legge_la_camera() {
    let c = camera(&cfg()).unwrap();
    assert_eq!((c.vc, c.vs, c.modi.len(), c.alt.len()), (0, 1, 4, 3));
    assert_eq!(c.modi[0], Modo { codifica: Codifica::Mjpeg, formato: 1, fotogramma: 1, w: 1920, h: 1080, intervalli: vec![333_333, 666_666], max_frame: 1920 * 1080 * 2 });
    assert_eq!((c.modi[2].codifica, c.modi[2].formato), (Codifica::Yuy2, 2));
    assert_eq!(c.alt[2], Alt { alt: 3, ep: 0x81, iso: true, banda: 3072, mps: 1024 | 2 << 11, intervallo: 1 });
    assert_eq!((c.fps_a(1920, 1080), c.fps_a(1280, 720), c.fps_a(3840, 2160)), (30, 30, 0));
    // Una tastiera non è una camera.
    assert!(camera(&[9, 2, 0, 0, 1, 1, 0, 0x80, 50, 9, 4, 0, 0, 1, 3, 1, 1, 0]).is_none());
}

#[test]
fn sceglie_modo_e_banda() {
    let c = camera(&cfg()).unwrap();
    // 1080p a 30: solo MJPEG ce la fa (YUY2 si ferma a 5).
    let m = c.scegli(1920, 1080, 30).unwrap();
    assert_eq!((m.codifica, m.intervallo(30)), (Codifica::Mjpeg, 333_333));
    // 640×480: a pari misura vince MJPEG; 1280×720 non c'è, si scende a 640×480.
    assert_eq!(c.scegli(1280, 720, 30).map(|m| (m.w, m.codifica)), Some((640, Codifica::Mjpeg)));
    assert_eq!(c.alt_per(900).map(|a| a.alt), Some(2));
    assert_eq!(c.alt_per(10_000).map(|a| a.alt), Some(3));
}

#[test]
fn negoziazione_e_controlli() {
    let c = camera(&cfg()).unwrap();
    let m = c.scegli(1920, 1080, 30).unwrap();
    let p = proposta(m, m.intervallo(30));
    assert_eq!(&p[..8], &[1, 0, 1, 1, 0x15, 0x16, 0x05, 0x00]);
    assert_eq!(probe(1, false, false), (0x21, 1, 0x0100, 1, 34));
    assert_eq!(probe(1, true, true), (0xA1, 0x81, 0x0200, 1, 34));
    let mut r = p;
    r[18..22].copy_from_slice(&4_147_200u32.to_le_bytes());
    r[22..26].copy_from_slice(&3072u32.to_le_bytes());
    assert_eq!(accordo(&r).map(|a| (a.max_frame, a.max_payload)), Some((4_147_200, 3072)));
    assert_eq!(set_interfaccia(1, 3), (1, 11, 3, 1, 0));
    // Tempo d'esposizione dal terminale 1, bianco dall'unità 2; la messa a fuoco relativa no.
    assert_eq!(c.controllo(Controllo::Tempo, SET_CUR), Some((0x21, 1, 0x0400, 0x0100, 4)));
    assert_eq!(c.controllo(Controllo::Bianco, GET_MAX), Some((0xA1, 0x83, 0x0A00, 0x0200, 2)));
    assert!(c.ha(Controllo::FuocoAuto) && c.ha(Controllo::Guadagno) && c.ha(Controllo::BiancoAuto));
}

#[test]
fn ricompone_i_fotogrammi() {
    let mut f = Flusso::new(64);
    assert_eq!(f.pacchetto(&[2, 0x80, 1, 2]), None);
    assert_eq!(f.pacchetto(&[2, 0x82, 3]), Some(vec![1, 2, 3]));
    // Fotogramma senza EOF: lo chiude il cambio di FID.
    assert_eq!(f.pacchetto(&[2, 0x81, 4]), None);
    assert_eq!(f.pacchetto(&[2, 0x80, 5]), Some(vec![4]));
    // Errore: il fotogramma si butta e si conta (il cambio di FID chiude prima quello buono).
    assert_eq!(f.pacchetto(&[2, 0xC1, 6]), Some(vec![5]));
    assert_eq!(f.pacchetto(&[2, 0x83, 7]), None);
    assert_eq!(f.persi, 1);
    // Intestazione rotta: ignorata.
    assert_eq!(f.pacchetto(&[9, 0x80]), None);
}

#[test]
fn yuy2_in_rgb() {
    let mut o = [0u32; 2];
    yuy2_rgb(&[235, 128, 16, 128], &mut o);
    assert_eq!(o, [0xFFFF_FFFF, 0xFF00_0000]);
}
