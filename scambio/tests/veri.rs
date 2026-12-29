//! Progetti usciti da Resolve e da Premiere, più uno zip rovinato apposta.
use haiku_moviola::film::{Film, Passaggio, Pezzo, Serie, Titolo, Traccia};
use haiku_scambio::leggi;

fn leggi_file(nome: &str) -> Film {
    leggi(nome, &std::fs::read(format!("tests/campioni/{nome}")).unwrap(), None).unwrap().film
}
fn serie(f: &Film) -> &Serie {
    f.get::<Serie>(f.tutti::<Titolo>().next().unwrap().1.serie).unwrap()
}

#[test]
fn resolve_vero() {
    let f = leggi_file("resolve_cafe.drp");
    let s = serie(&f);
    assert_eq!((s.fps.n, s.larga > 0), (25, true));
    assert_eq!((f.tutti::<Pezzo>().count(), f.tutti::<Passaggio>().count()), (8, 3));
    assert!(f.tutti::<Passaggio>().all(|p| p.1.tipo == "dissolvenza"));
    let f = leggi_file("resolve_tracce.drp");
    assert_eq!((f.tutti::<Pezzo>().count(), f.tutti::<Traccia>().filter(|t| t.1.muta).count()), (2, 0));
}

#[test]
fn premiere_vero() {
    let f = leggi_file("premiere_vero.prproj");
    let s = serie(&f);
    assert_eq!((s.nome.as_str(), s.larga, s.alta, s.fps.n, s.fps.d), ("video maquetas 2", 1280, 720, 30000, 1001));
    assert_eq!(f.tutti::<Pezzo>().count(), 3);
}

/// Uno zip senza compressione con dentro un solo XML.
fn zip(xml: &[u8]) -> Vec<u8> {
    let (n, l) = (b"a.xml", xml.len() as u32);
    let mut o = b"PK\x03\x04".to_vec();
    o.resize(26, 0);
    o.extend([5, 0, 0, 0]);
    o.extend(n);
    o.extend(xml);
    let indice = o.len() as u32;
    o.extend(b"PK\x01\x02");
    o.resize(indice as usize + 20, 0);
    o.extend(l.to_le_bytes());
    o.extend([0; 4]);
    o.extend([5, 0]);
    o.resize(indice as usize + 46, 0);
    o.extend(n);
    let lungo = o.len() as u32 - indice;
    o.extend(b"PK\x05\x06\0\0\0\0\x01\0\x01\0");
    o.extend(lungo.to_le_bytes());
    o.extend(indice.to_le_bytes());
    o.extend([0; 2]);
    o
}

#[test]
fn resolve_rovinato() {
    let xml = br#"<r><Sm2Timeline DbId="t"><Name>a</Name><MpTimelineClip>m</MpTimelineClip><Sm2Sequence DbId="s"><FrameRate>0000000000003840</FrameRate>
<MediaExtents>000000000020ac40</MediaExtents></Sm2Sequence></Sm2Timeline><Sm2TiTrack DbId="v"><Type>0</Type><Sequence>s</Sequence><Items><Element>
<Sm2TiVideoClip><Name>x</Name><Start>86400</Start><Duration>48</Duration><In>5</In><MediaRef>r</MediaRef><MediaTimemapBA>024023eaaaaaaaaaab</MediaTimemapBA></Sm2TiVideoClip>
</Element><Element><Sm2TiTransition><Start>86424</Start><Duration>24</Duration><AlignmentType>2</AlignmentType></Sm2TiTransition></Element></Items></Sm2TiTrack></r>"#;
    assert_eq!(leggi("a.drp", &zip(xml), None).unwrap().resoconto.pezzi, 1);
    let mut x = 0x510e_527f_ade6_82d1u64;
    let mut caso = move |n: usize| {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        (x % n.max(1) as u64) as usize
    };
    let intero = zip(xml);
    for i in 0..intero.len() {
        let _ = leggi("a.drp", &intero[..i], None);
    }
    for _ in 0..4000 {
        let mut b = if caso(2) == 0 { intero.clone() } else { xml.to_vec() };
        for _ in 0..=caso(5) {
            let i = caso(b.len());
            match caso(3) {
                0 => b[i] = b"0123456789-<>/ef"[caso(16)],
                1 => drop(b.splice(i..i, *b"99999999999999")),
                _ => drop(b.drain(i..(i + caso(20)).min(b.len()))),
            }
        }
        let b = if b.starts_with(b"PK") { b } else { zip(&b) };
        let _ = leggi("a.drp", &b, None);
    }
}
