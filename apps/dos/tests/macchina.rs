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
    // Il salvataggio torna in un PC nuovo.
    assert!(pc.changed);
    let mut dopo = Pc::new();
    dopo.restore(&pc.saved());
    assert_eq!(dopo.files.len(), 1);
    assert_eq!((dopo.files[0].name.as_str(), &dopo.files[0].data), ("GIOCHI\\SALVA.DAT", &salva.data));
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

/// La Sound Blaster suona un blocco di memoria e chiama l'IRQ 7; l'AdLib suona un LA.
#[test]
fn suono() {
    let mut pc = Pc::new();
    pc.add("S.COM", include_bytes!("suono.com").to_vec());
    pc.start("S.COM", "").unwrap();
    assert_eq!(pc.run(20_000), State::Running);
    let a = pc.audio();
    // il blocco di 100 campioni a 11 kHz dura 9 ms: un'onda quadra, poi l'IRQ
    assert!(a.iter().any(|&s| s > 3000) && a.iter().any(|&s| s < -3000));
    assert_eq!(pc.run(500_000), State::Running);
    assert!(pc.text().starts_with("irq"), "{}", pc.text());
    let a = pc.audio();
    let tail = &a[a.len() - RATE as usize / 4..];
    // 440 Hz: in un quarto di secondo, 110 salite
    let rises = tail.windows(2).filter(|w| w[0] <= 0 && w[1] > 0).count();
    assert!((108..=112).contains(&rises), "{rises}");
}

/// DPMI, memoria estesa e coprocessore.
#[test]
fn esteso() {
    let mut pc = Pc::new();
    pc.extended(1 << 20);
    pc.add("ESTESO.COM", include_bytes!("esteso.com").to_vec());
    pc.start("ESTESO.COM", "").unwrap();
    assert_eq!(pc.run(100_000), State::Exited(4));
    assert!(pc.text().starts_with('4'), "{}", pc.text());
}

/// Un programma di Windows 3.1: finestra, testo, rettangolo, `MessageBox`, tasti e chiusura.
#[test]
fn windows() {
    let mut pc = Pc::new();
    pc.add("FINESTRA.EXE", include_bytes!("finestra.exe").to_vec());
    pc.add("LIBRERIA.DLL", include_bytes!("libreria.dll").to_vec());
    pc.start("FINESTRA.EXE", "").unwrap();
    assert_eq!(pc.run(200_000), State::Running, "{}", pc.text());
    assert!(pc.audio().iter().filter(|&&s| s > 20_000).count() >= 390, "il suono di Windows");
    let (w, h, px) = pc.frame();
    assert_eq!((w, h), (640, 480));
    // La barra blu (RGB 3-3-2), il fondo bianco, il rettangolo giallo.
    assert_eq!((px[85 * 640 + 105], px[105 * 640 + 105], px[181 * 640 + 150]), (0x000082, 0xffffff, 0xffff00));
    pc.key(0x1e, b'a', true);
    assert_eq!(pc.run(200_000), State::Running);
    assert_eq!(pc.frame().2[215 * 640 + 250], 0xc3c3c3, "il riquadro del messaggio");
    pc.key(0x1c, 13, true);
    pc.run(200_000);
    pc.key(1, 27, true);
    assert_eq!(pc.run(200_000), State::Exited(15), "{}", pc.text());
    assert!(pc.saved().ends_with(b"[P]\r\nn=7\r\n"), "P.INI");
    let s = &pc.shortcuts[0];
    assert_eq!([&s.group, &s.name, &s.program, &s.args, &s.dir], ["Prove", "Uno, due", "C:\\P\\A.EXE", "-x", "C:\\P"]);
}

/// La funzione del mouse (INT 33h AX=0Ch) chiamata a ogni evento: aspetta il tasto e lo restituisce.
#[test]
fn mouse() {
    // mov ax,0Ch; mov cx,1Fh; mov dx,fn; push cs; pop es; int 33h; attesa: cmp [t],0; je attesa; mov al,[t]; mov ah,4Ch; int 21h
    // fn: mov [cs:t],bl; retf; t: db 0
    let code: &[u8] = &[0xb8, 0x0c, 0, 0xb9, 0x1f, 0, 0xba, 0x1b, 1, 0x0e, 0x07, 0xcd, 0x33, 0x80, 0x3e, 0x21, 1, 0, 0x74, 0xf9,
        0xa0, 0x21, 1, 0xb4, 0x4c, 0xcd, 0x21, 0x2e, 0x88, 0x1e, 0x21, 1, 0xcb, 0];
    let mut pc = Pc::new();
    pc.add("M.COM", code.to_vec());
    pc.start("M.COM", "").unwrap();
    assert_eq!(pc.run(50_000), State::Running);
    pc.pointer(100, 100, false);
    assert_eq!(pc.run(50_000), State::Running);
    pc.pointer(100, 100, true);
    assert_eq!(pc.run(50_000), State::Exited(1));
}

/// Un disco in un `Vec` al posto del file di chi ospita.
struct Disco(Vec<u8>);
impl dos::disco::Disco for Disco {
    fn leggi(&mut self, at: u64, out: &mut [u8]) -> bool {
        let Some(src) = self.0.get(at as usize..at as usize + out.len()) else { return false };
        out.copy_from_slice(src);
        true
    }
    fn gonfia(&mut self, _: &[u8], _: usize) -> Option<Vec<u8>> { None }
}

/// Un CD con il programma GIOCO.COM e il file D\F di 100 byte che valgono 42.
fn iso(prog: &[u8]) -> Vec<u8> {
    let dati = [42u8; 100];
    // ISO 9660: descrittore al settore 16, radice al 18, cartella D al 19, programma al 20, dati al 21.
    let mut iso = vec![0u8; 22 * 2048];
    iso[0x8000..0x8006].copy_from_slice(b"\x01CD001");
    let record = |lba: u32, size: usize, dir: bool, name: &[u8]| {
        let mut r = vec![0u8; 33 + name.len() + (name.len() + 1) % 2];
        r[0] = r.len() as u8;
        r[2..6].copy_from_slice(&lba.to_le_bytes());
        r[10..14].copy_from_slice(&(size as u32).to_le_bytes());
        r[25] = 2 * dir as u8;
        r[32] = name.len() as u8;
        r[33..33 + name.len()].copy_from_slice(name);
        r
    };
    iso[0x8000 + 156..0x8000 + 190].copy_from_slice(&record(18, 2048, true, &[0]));
    let root = [record(18, 2048, true, &[0]), record(20, prog.len(), false, b"GIOCO.COM;1"), record(19, 2048, true, b"D")].concat();
    iso[18 * 2048..][..root.len()].copy_from_slice(&root);
    let d = record(21, dati.len(), false, b"F.;1");
    iso[19 * 2048..][..d.len()].copy_from_slice(&d);
    iso[20 * 2048..][..prog.len()].copy_from_slice(prog);
    iso[21 * 2048..][..dati.len()].copy_from_slice(&dati);
    iso
}

/// Un CD e uno ZIP montati senza tenerli in memoria: il programma legge un file e ne ripete l'inizio.
#[test]
fn disco() {
    // mov dx,nome; mov ax,3D00h; int 21h; mov bx,ax; mov cx,2; mov dx,200h; mov ah,3Fh; int 21h;
    // mov bx,200h; mov al,[bx]; mov ah,4Ch; int 21h; nome: db "D\F",0
    let prog: &[u8] = &[0xba, 0x1d, 1, 0xb8, 0, 0x3d, 0xcd, 0x21, 0x89, 0xc3, 0xb9, 2, 0, 0xba, 0, 2, 0xb4, 0x3f, 0xcd, 0x21,
        0xbb, 0, 2, 0x8a, 7, 0xb4, 0x4c, 0xcd, 0x21, b'D', b'\\', b'F', 0];
    let dati = [42u8; 100];
    let iso = iso(prog);
    // ZIP senza compressione con gli stessi due file.
    let (mut zip, mut indice) = (Vec::new(), Vec::new());
    for (name, data) in [("GIOCO.COM", prog), ("D/F", &dati[..])] {
        let locale = zip.len() as u32;
        let mut h = [0u8; 30];
        h[..4].copy_from_slice(b"PK\x03\x04");
        h[26] = name.len() as u8;
        zip.extend([&h[..], name.as_bytes(), data].concat());
        let mut c = [0u8; 46];
        c[..4].copy_from_slice(b"PK\x01\x02");
        for at in [20, 24] { c[at..at + 4].copy_from_slice(&(data.len() as u32).to_le_bytes()); }
        c[28] = name.len() as u8;
        c[42..46].copy_from_slice(&locale.to_le_bytes());
        indice.extend([&c[..], name.as_bytes()].concat());
    }
    let mut end = [0u8; 22];
    end[..4].copy_from_slice(b"PK\x05\x06");
    end[10] = 2;
    end[12..16].copy_from_slice(&(indice.len() as u32).to_le_bytes());
    end[16..20].copy_from_slice(&(zip.len() as u32).to_le_bytes());
    zip.extend([indice, end.to_vec()].concat());
    for image in [iso, zip] {
        let mut pc = Pc::new();
        let len = image.len() as u64;
        let program = pc.mount(Box::new(Disco(image)), len, "gioco.zip").expect("niente programma");
        pc.start(&program, "").unwrap();
        assert_eq!(pc.run(100_000), State::Exited(42));
    }
}

/// Il CD è D:: MSCDEX lo dice (un lettore, lettera 3) e da C: si legge «D:\D\F».
#[test]
fn cd() {
    // mov ax,1500h; xor bx,bx; int 2Fh; add cl,bl; mov si,cx; scegli C:; apri; leggi 2; al = byte + si
    let prog: &[u8] = &[0xb8, 0, 0x15, 0x31, 0xdb, 0xcd, 0x2f, 0x00, 0xd9, 0x89, 0xce, 0xb2, 2, 0xb4, 0x0e, 0xcd, 0x21,
        0xba, 0x30, 1, 0xb8, 0, 0x3d, 0xcd, 0x21, 0x89, 0xc3, 0xb9, 2, 0, 0xba, 0, 2, 0xb4, 0x3f, 0xcd, 0x21,
        0xa0, 0, 2, 0x89, 0xf1, 0x00, 0xc8, 0xb4, 0x4c, 0xcd, 0x21, b'D', b':', b'\\', b'D', b'\\', b'F', 0];
    let image = iso(prog);
    let mut pc = Pc::new();
    let len = image.len() as u64;
    let program = pc.mount(Box::new(Disco(image)), len, "gioco.iso").expect("niente programma");
    pc.start(&program, "").unwrap();
    assert_eq!(pc.run(100_000), State::Exited(46));
}
