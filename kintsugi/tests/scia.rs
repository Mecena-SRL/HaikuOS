//! Memoria veloce su SSD (`Pool::add_scia`): una copia in più di ciò che si legge spesso, che si può perdere.

use kintsugi::argon2::Params;
use kintsugi::velo::SlotKind;
use kintsugi::*;

const SSD: u64 = 40 * 256;

fn noise(seed: u64, n: usize) -> Vec<u8> {
    let mut x = seed.wrapping_mul(0x9E3779B97F4A7C15) | 1;
    (0..n)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            (x >> 24) as u8
        })
        .collect()
}
fn b(d: &Shared) -> Box<dyn BlockDevice> {
    Box::new(d.clone())
}
fn mount(d: &[&Shared]) -> Pool {
    Pool::mount(d.iter().map(|d| Some(b(d))).collect(), b"m").unwrap()
}
fn reads(d: &Shared) -> u64 {
    d.0.borrow().blocks_read
}

/// `n` dischi lenti con la memoria veloce, e 60 file da 100 KB.
fn bench(n: usize, props: Props) -> (Vec<Shared>, Shared, Pool, DsId, Vec<Vec<u8>>) {
    let hdd: Vec<Shared> = (0..n).map(|_| Shared::new(64 * 256)).collect();
    let ssd = Shared::new(SSD);
    let mut p = Pool::format(hdd.iter().map(b).collect(), b"s").unwrap();
    assert_eq!(p.add_scia(b(&ssd)), Err(Error::Invalid), "senza dischi lenti non serve");
    (0..n).for_each(|i| p.set_tier(i, Tier::Slow).unwrap());
    p.add_scia(b(&ssd)).unwrap();
    assert_eq!(p.add_scia(b(&Shared::new(SSD))), Err(Error::Exists));
    let fs = p.create_fs("v", FsOpts { props, ..Default::default() }).unwrap();
    let data: Vec<Vec<u8>> = (0..60).map(|i| noise(i, 100_000)).collect();
    for (i, d) in data.iter().enumerate() {
        p.write_file(fs, &format!("/{i}"), d).unwrap();
    }
    p.sync().unwrap();
    (hdd, ssd, p, fs, data)
}
fn all(p: &mut Pool, fs: DsId, data: &[Vec<u8>]) {
    for (i, d) in data.iter().enumerate() {
        assert!(p.read_file(fs, &format!("/{i}")).unwrap() == *d, "file {i}");
    }
}
fn slow(hdd: &[Shared]) -> u64 {
    hdd.iter().map(reads).sum()
}

/// Dalla terza lettura non si tocca più il disco lento, neanche dopo un riavvio; con copie e con parità.
#[test]
fn si_legge_dall_ssd() {
    for (n, props) in [(1, Props { copies: 1, ..Default::default() }), (2, Props { copies: 2, ..Default::default() }), (3, Props { parity: 1, ..Default::default() })] {
        let (hdd, ssd, mut p, fs, data) = bench(n, props);
        let v: Vec<u64> = (0..4)
            .map(|_| {
                let a = slow(&hdd);
                all(&mut p, fs, &data);
                slow(&hdd) - a
            })
            .collect();
        println!("{n} dischi: blocchi letti dai lenti {v:?}, {:?}", p.scie());
        assert!(v[0] > 1400 && v[3] < 20, "{v:?}");
        p.sync().unwrap();
        drop(p);
        let mut d: Vec<&Shared> = hdd.iter().collect();
        d.push(&ssd);
        let mut p = mount(&d);
        assert_eq!(p.scia(), Some((n, true)));
        assert!(p.spares().is_empty() && p.spare_for(0).is_none() && p.missing().is_empty());
        let a = slow(&hdd);
        all(&mut p, fs, &data);
        let _ = p.scrub();
        println!("dopo il riavvio: {:?}", p.scie());
        // L'ultimo tratto, ancora in memoria, si è perso; e il primo giro ritrova le teste strada facendo.
        let a2 = slow(&hdd);
        all(&mut p, fs, &data);
        all(&mut p, fs, &data);
        let b = slow(&hdd);
        all(&mut p, fs, &data);
        assert!(a2 > a && slow(&hdd) - b < 20, "{}", slow(&hdd) - b);
    }
}

/// Staccata, rotta a metà, o tolta: si legge tutto dai dischi lenti e il pool è sano.
#[test]
fn perderla_non_costa_niente() {
    let (hdd, ssd, mut p, fs, data) = bench(1, Props { copies: 1, ..Default::default() });
    (0..3).for_each(|_| all(&mut p, fs, &data));
    p.sync().unwrap();
    drop(p);
    // Riavvio senza.
    let mut q = mount(&[&hdd[0]]);
    all(&mut q, fs, &data);
    assert_eq!((q.scia(), q.missing().len()), (Some((1, false)), 0));
    q.write_file(fs, "/nuovo", b"dopo").unwrap();
    q.sync().unwrap();
    q.remove_spare(1).unwrap();
    assert_eq!(q.scia(), None);
    drop(q);
    // Tolta, il disco che torna non rientra.
    let mut q = mount(&[&hdd[0], &ssd]);
    assert_eq!(q.scia(), None);
    all(&mut q, fs, &data);

    // Si rompe mentre la si usa: leggendo o scrivendo.
    for after in [0, 1, 3, 6] {
        let (_, ssd, mut p, fs, data) = bench(1, Props { copies: 1, ..Default::default() });
        all(&mut p, fs, &data);
        ssd.0.borrow_mut().fail_after = Some(after);
        (0..3).for_each(|_| all(&mut p, fs, &data));
        ssd.0.borrow_mut().failed = true;
        (0..3).for_each(|_| all(&mut p, fs, &data));
        p.write_file(fs, "/nuovo", b"dopo").unwrap();
        p.sync().unwrap();
        assert_eq!(p.scia(), Some((1, false)), "{after}");
        assert!(p.missing().is_empty() && p.scrub().unwrap().lost == 0);
    }
}

/// Contenuto rovinato sull'SSD, teste comprese: si va al disco lento, mai un byte sbagliato. E se il blocco si perde
/// sul disco lento, la copia di passaggio lo salva.
#[test]
fn niente_passa_senza_controllo() {
    let (hdd, ssd, mut p, fs, data) = bench(1, Props { copies: 1, ..Default::default() });
    (0..3).for_each(|_| all(&mut p, fs, &data));
    p.sync().unwrap();
    for lba in (300..SSD - 300).step_by(3) {
        ssd.0.borrow_mut().corrupt(lba, 77);
    }
    let a = slow(&hdd);
    all(&mut p, fs, &data);
    assert!(slow(&hdd) > a);
    drop(p);
    let mut p = mount(&[&hdd[0], &ssd]);
    (0..4).for_each(|_| all(&mut p, fs, &data));
    assert_eq!(p.scrub().unwrap().lost, 0);

    // Riscrivere un file: la copia vecchia ha un'altra impronta.
    let new = noise(99, 100_000);
    p.write_file(fs, "/5", &new).unwrap();
    assert!((0..3).all(|_| p.read_file(fs, "/5").unwrap() == new));
}

/// L'anello gira molte volte su un SSD piccolo: ciò che si usa sempre resta, un file enorme non lo butta fuori.
#[test]
fn resta_cio_che_si_usa() {
    let hdd = Shared::new(300 * 256);
    let ssd = Shared::new(SSD);
    let mut p = Pool::format(vec![b(&hdd)], b"s").unwrap();
    p.set_tier(0, Tier::Slow).unwrap();
    p.add_scia(b(&ssd)).unwrap();
    let fs = p.find("root").unwrap();
    let hot: Vec<Vec<u8>> = (0..40).map(|i| noise(i, 100_000)).collect();
    for (i, d) in hot.iter().enumerate() {
        p.write_file(fs, &format!("/{i}"), d).unwrap();
    }
    let big = noise(1000, 60 << 20);
    p.write_file(fs, "/film", &big).unwrap();
    for i in 0..1200 {
        p.write_file(fs, &format!("/f{i}"), &noise(2000 + i, 60_000)).unwrap();
    }
    p.sync().unwrap();
    (0..3).for_each(|_| all(&mut p, fs, &hot));
    let w = p.scie().written;
    // Un film visto tre volte resta al disco lento.
    for _ in 0..3 {
        assert!(p.read_file(fs, "/film").unwrap() == big);
    }
    assert!(p.scie().written - w < 600, "{}", p.scie().written - w);
    // 70 MB di altri file letti due volte passano su 38 MB di anello, mentre i 4 MB si usano sempre.
    for i in 0..1200u64 {
        for _ in 0..2 {
            p.read_file(fs, &format!("/f{i}")).unwrap();
        }
        if i % 100 == 0 {
            all(&mut p, fs, &hot);
        }
    }
    let a = reads(&hdd);
    all(&mut p, fs, &hot);
    println!("dopo il giro: {} blocchi dal lento su {}, {:?}", reads(&hdd) - a, 40 * 25, p.scie());
    assert!(p.scie().written > 2 * SSD && reads(&hdd) - a < 150);
}

/// Pool cifrato: sull'SSD non c'è niente in chiaro, neanche cifrando dopo.
#[test]
fn cifrata() {
    let par = Params { t: 1, m: 16, p: 1 };
    let text = b"questo non si deve mai leggere sul disco".repeat(3000);
    let clear = |d: &Shared| {
        let n = d.0.borrow().blocks();
        let mut buf = vec![0; n as usize * BS];
        d.clone().read(0, &mut buf).unwrap();
        buf.windows(20).any(|w| w == b"non si deve mai legg")
    };
    let hdd = Shared::new(32 * 256);
    let ssd = Shared::new(16 * 256);
    let mut p = Pool::format(vec![b(&hdd)], b"s").unwrap();
    p.set_tier(0, Tier::Slow).unwrap();
    p.add_scia(b(&ssd)).unwrap();
    let fs = p.create_fs("v", FsOpts { props: Props { compress: false, ..Default::default() }, ..Default::default() }).unwrap();
    // Abbastanza file da chiudere qualche tratto.
    let put = |p: &mut Pool| {
        for i in 0..30u8 {
            let mut t = text.clone();
            t[0] = i;
            p.write_file(fs, &format!("/{i}"), &t).unwrap();
        }
        p.sync().unwrap();
        for _ in 0..3 {
            (0..30u8).for_each(|i| assert!(p.read_file(fs, &format!("/{i}")).unwrap()[1..] == text[1..]));
        }
    };
    put(&mut p);
    assert!(clear(&ssd), "la prova deve poterlo vedere");
    p.encrypt(&[(SlotKind::Password, b"pw")], par, b"e", b"").unwrap();
    p.cover_finish().unwrap();
    assert!(!clear(&ssd) && !clear(&hdd));
    put(&mut p);
    assert!(p.scie().hits > 0 && !clear(&ssd));
    p.sync().unwrap();
    drop(p);
    let mut p = Pool::mount_locked(vec![Some(b(&hdd)), Some(b(&ssd))], b"m", b"pw").unwrap();
    put(&mut p);
    assert!(p.scie().hits > 0 && !clear(&ssd));
}

/// Guardare un pool non scrive sull'SSD, e il recupero lo ignora.
#[test]
fn solo_guardare() {
    let (hdd, ssd, mut p, fs, data) = bench(1, Props { copies: 1, ..Default::default() });
    all(&mut p, fs, &data);
    p.sync().unwrap();
    drop(p);
    let w = ssd.0.borrow().writes;
    let mut p = Pool::peek(vec![Some(b(&hdd[0])), Some(b(&ssd))], b"m").unwrap();
    (0..3).for_each(|_| all(&mut p, fs, &data));
    assert_eq!((ssd.0.borrow().writes, p.scie().written), (w, 0));
}

/// Teste false ma con l'impronta giusta: niente panico e niente di sbagliato.
#[test]
fn teste_false() {
    let (hdd, ssd, mut p, fs, data) = bench(1, Props { copies: 1, ..Default::default() });
    (0..3).for_each(|_| all(&mut p, fs, &data));
    p.sync().unwrap();
    drop(p);
    let mut d = ssd.clone();
    let mut b = vec![0; BS];
    let mut n = 0;
    for lba in 0..SSD {
        d.read(lba, &mut b).unwrap();
        if &b[..8] != b"KINTSCIA" {
            continue;
        }
        n += 1;
        match n % 3 {
            0 => b[24..32].fill(255),  // il numero più alto che c'è
            1 => b[32] = 255,          // più impronte di quante ne ha
            _ => b[45] = 0,            // un blocco lungo zero: gli altri scalano
        }
        let h = kintsugi::blake3::hash(&b[..BS - 32]);
        b[BS - 32..].copy_from_slice(&h);
        d.write(lba, &b).unwrap();
    }
    assert!(n > 3);
    d.flush().unwrap();
    let mut p = mount(&[&hdd[0], &ssd]);
    (0..6).for_each(|_| all(&mut p, fs, &data));
    assert_eq!(p.scrub().unwrap().lost, 0);
}
