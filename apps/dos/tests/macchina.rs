//! La macchina intera: un programma che usa schermo, tasti, orologio e file.
use dos::*;

#[test]
fn giochino() {
    let mut pc = Pc::new();
    pc.add("GIOCHI/GIOCO.COM", include_bytes!("gioco.com").to_vec());
    pc.add("GIOCHI/DATI/COLORE.BIN", vec![4]);
    pc.start("GIOCHI\\GIOCO.COM", "").unwrap();
    assert_eq!(pc.run(200_000), State::Running);
    let at = |pc: &Pc, x: usize, y: usize| pc.frame().2[y * 320 + x];
    assert_eq!(pc.frame().0, 320);
    assert_eq!((at(&pc, 0, 100), at(&pc, 10, 100)), (0xaa0000, 0)); // rosso, poi nero
    for (scan, ascii) in [(0x4d, 0), (0x50, 0)] {
        pc.key(scan, ascii, true);
        pc.run(50_000);
        pc.key(scan, ascii, false);
        pc.run(50_000);
    }
    assert_eq!((at(&pc, 10, 110), at(&pc, 0, 100)), (0xaa0000, 0));
    pc.key(1, 27, true);
    assert_eq!(pc.run(200_000), State::Exited(7));
    assert!(pc.text().starts_with("Ciao dal DOS"), "{}", pc.text());
    let salva = pc.files.iter().find(|f| f.name == "GIOCHI\\SALVA.DAT").unwrap();
    assert!(salva.dirty);
    assert_eq!(u16::from_le_bytes([salva.data[0], salva.data[1]]), 32000 + 10 + 3200);
    assert!(salva.data[2] >= 5, "l'orologio non batte");
}

/// Un `.EXE` con una correzione di segmento, che legge un tasto e lo ripete.
#[test]
fn exe() {
    // mov ax,SEG dati; mov ds,ax; xor ah,ah; int 16h; mov dl,al; mov ah,2; int 21h; mov ah,9; xor dx,dx; int 21h; mov ah,4Ch; int 21h
    let code: &[u8] = &[0xb8, 2, 0, 0x8e, 0xd8, 0x30, 0xe4, 0xcd, 0x16, 0x88, 0xc2, 0xb4, 2, 0xcd, 0x21, 0xb4, 9, 0x31, 0xd2, 0xcd, 0x21, 0xb8, 0, 0x4c, 0xcd, 0x21];
    let mut image = vec![0u8; 32];
    image.extend(code);
    image.resize(32 + 32, 0);
    image.extend(b" ok$");
    let size = image.len() as u16;
    for (at, v) in [(0, 0x5a4d), (2, size % 512), (4, 1), (6, 1), (8, 2), (0x0c, 0xffff), (0x0e, 4), (0x10, 0x100), (0x18, 0x1c), (0x1c, 1)] {
        image[at..at + 2].copy_from_slice(&u16::to_le_bytes(v));
    }
    let mut pc = Pc::new();
    pc.add("A.EXE", image);
    pc.start("a.exe", "").unwrap();
    assert_eq!(pc.run(10_000), State::Running); // aspetta il tasto
    pc.key(0x1e, b'a', true);
    assert_eq!(pc.run(10_000), State::Exited(0));
    assert_eq!(pc.text().lines().next(), Some("a ok"));
}
