//! La password dei dischi all'avvio: tasti, mouse, dito, e tutto dentro lo schermo più piccolo.
use haiku_desk::input::{Dito, Event, Key, Mods};
use haiku_desk::sblocco::{Sblocco, Scelta, Stato};

fn scrivi(s: &mut Sblocco, t: &str) {
    for c in t.chars() {
        assert_eq!(s.evento(Event::Key(Key::Char(c), Mods::NONE)), None);
    }
}

fn foto(s: &mut Sblocco, w: i32, h: i32, nome: &str) -> Vec<u32> {
    let mut b = vec![0; (w * h) as usize];
    s.disegna(&mut b, w, h, w as usize);
    if let Ok(d) = std::env::var("FOTO") {
        let px: Vec<u8> = b.iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8]).collect();
        std::fs::write(format!("{d}/{nome}.ppm"), [format!("P6 {w} {h} 255\n").as_bytes(), &px].concat()).unwrap();
    }
    b
}

#[test]
fn tasti() {
    let mut s = Sblocco::new(1280, 800, 256);
    assert_eq!(s.evento(Event::Key(Key::Enter, Mods::NONE)), None);
    scrivi(&mut s, "perché no");
    assert_eq!(s.evento(Event::Key(Key::Enter, Mods::NONE)), Some(Scelta::Prova("perché no".into())));
    assert_eq!(s.stato, Stato::Controllo);
    s.sbagliata();
    assert!(s.campo.text.is_empty() && s.stato == Stato::Sbagliata);
    scrivi(&mut s, "a");
    assert_eq!(s.stato, Stato::Attesa);
    // Nascosta e mostrata non si disegnano uguali.
    let a = foto(&mut s, 1280, 800, "sblocco-a");
    s.evento(Event::Key(Key::Tab, Mods::NONE));
    assert!(a != foto(&mut s, 1280, 800, "sblocco-b"));
    assert_eq!(s.evento(Event::Key(Key::Esc, Mods::NONE)), Some(Scelta::Senza));
}

/// La casa di una persona, su dischi da cui si salvano i file.
#[test]
fn casa() {
    let mut s = Sblocco::new(1280, 800, 256);
    let a = foto(&mut s, 1280, 800, "sblocco-a");
    s.casa = Some("ivan".into());
    assert!(a != foto(&mut s, 1280, 800, "sblocco-casa"));
    s.casa = Some("una persona dal nome molto lungo".into());
    let mut s2 = Sblocco::new(480, 272, 256);
    s2.casa = s.casa.clone();
    foto(&mut s2, 480, 272, "sblocco-casa-480");
}

#[test]
fn mouse_e_dito() {
    for (w, h, scale) in [(480, 272, 256), (800, 600, 256), (1280, 800, 256), (3840, 2160, 512)] {
        let mut s = Sblocco::new(w, h, scale);
        let (lw, lh) = (w * 256 / scale, h * 256 / scale);
        let dito = |s: &mut Sblocco, x: i32, y: i32| s.dito(Dito::Giu(0, ((x * 65536 + 32768) / lw) as u16, ((y * 65536 + 32768) / lh) as u16));
        foto(&mut s, w, h, &format!("sblocco-{w}"));
        let z = s.zone();
        for (i, a) in z.iter().enumerate() {
            assert!(a.x >= 0 && a.y >= 0 && a.r() <= lw && a.b() <= lh, "{w}x{h} zona {i}: {a:?}");
        }
        assert!(z[0].b() < z[3].y && z[3].r() <= z[4].x);
        assert_eq!(dito(&mut s, z[3].cx(), z[3].cy()), Some(Scelta::Senza));
        assert_eq!(dito(&mut s, z[4].cx(), z[4].cy()), Some(Scelta::Spegni));
        // Il dito sul campo apre la tastiera; il campo resta in vista sopra.
        assert_eq!(dito(&mut s, z[0].x + 20, z[0].cy()), None);
        let z = s.zone();
        assert!(z[4].b() <= lh - (lh * 45 / 100).min(300), "{w}x{h}: {:?}", z[4]);
        assert!(z[0].b() < z[3].y, "{w}x{h}: {z:?}");
        // La prima riga della tastiera.
        let y = lh - (lh * 45 / 100).min(300) + 8;
        assert_eq!(dito(&mut s, lw / 4, y), None);
        assert_eq!(s.campo.text.chars().count(), 1, "{w}x{h}");
        foto(&mut s, w, h, &format!("sblocco-{w}-dita"));
        assert_eq!(dito(&mut s, z[2].cx(), z[2].cy()), Some(Scelta::Prova(s.campo.text.clone())));
        // Il mouse arriva dove si vede.
        s.evento(Event::Motion(-lw, -lh));
        s.evento(Event::Motion(z[4].cx(), z[4].cy()));
        assert_eq!(s.evento(Event::Button { left: true, right: false, middle: false }), Some(Scelta::Spegni));
        assert_eq!(s.evento(Event::Button { left: true, right: false, middle: false }), None);
    }
}
