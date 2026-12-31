//! Funzioni da storage avanzato: RAID5/6 a stripe Reed-Solomon (senza write hole) su dischi di
//! taglie diverse, rimozione e ridimensionamento dei dischi a caldo, tiering SSD/HDD, TRIM.

use kintsugi::*;

fn boxed(d: &Shared) -> Box<dyn BlockDevice> {
    Box::new(d.clone())
}

fn pat(n: usize, seed: u64) -> Vec<u8> {
    let mut x = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
    (0..n).map(|_| { x ^= x << 13; x ^= x >> 7; x ^= x << 17; x as u8 }).collect()
}

fn mount(devs: &[Option<&Shared>]) -> Pool {
    Pool::mount(devs.iter().map(|d| d.map(boxed)).collect(), b"t").unwrap()
}

fn clean(p: &mut Pool) {
    let r = p.verify().unwrap();
    assert!(r.errors.is_empty() && r.free_but_used == 0 && r.leaked == 0, "{:?}", r);
}

fn props(copies: u8, parity: u8) -> FsOpts<'static> {
    FsOpts { props: Props { compress: false, dedup: false, copies, parity }, ..Default::default() }
}

#[test]
fn reed_solomon_math() {
    use kintsugi::rs;
    for k in 1..=5usize {
        for m in 1..=3usize {
            let data: Vec<Vec<u8>> = (0..k).map(|i| pat(64, (i + 10 * k) as u64)).collect();
            let refs: Vec<&[u8]> = data.iter().map(|d| &d[..]).collect();
            let par = rs::encode(&refs, m);
            let full: Vec<Vec<u8>> = data.iter().cloned().chain(par).collect();
            // Ogni combinazione di fino a m colonne perse si ricostruisce.
            for mask in 0u32..(1 << (k + m)) {
                if mask.count_ones() as usize > m {
                    continue;
                }
                let mut cols: Vec<Option<Vec<u8>>> = full.iter().enumerate().map(|(i, c)| if mask >> i & 1 == 1 { None } else { Some(c.clone()) }).collect();
                assert!(rs::reconstruct(&mut cols, k, m));
                for i in 0..k + m {
                    assert_eq!(cols[i].as_ref().unwrap(), &full[i], "k={k} m={m} mask={mask:b}");
                }
            }
        }
    }
}

#[test]
fn raid5_raid6_survive_failures_and_bitrot() {
    for parity in 1..=3u8 {
        let disks: Vec<Shared> = [64u64, 48, 40, 64, 56, 32].iter().map(|mb| Shared::new(mb * 256)).collect();
        let mut p = Pool::format(disks.iter().map(boxed).collect(), b"s").unwrap();
        let fs = p.create_fs("ec", props(1, parity)).unwrap();
        for i in 0..40 {
            p.write_file(fs, &format!("/f{i}"), &pat(10_000 + i * 7_000, i as u64)).unwrap();
        }
        p.sync().unwrap();
        // Spazio: con k colonne di dati e m di parità il costo è vicino a (k+m)/k, non a m+1.
        let stored = p.stats().bytes_stored;
        let logical = p.stats().bytes_logical;
        assert!(stored < logical * (parity as u64 + 1), "parità {parity}: {stored} su {logical}");
        clean(&mut p);
        drop(p);
        // Muoiono `parity` dischi, e in più un byte su qualche altro disco marcisce.
        let mut view: Vec<Option<&Shared>> = disks.iter().map(Some).collect();
        for k in 0..parity as usize {
            view[k * 2] = None;
        }
        let mut p = mount(&view);
        for i in 0..40 {
            assert_eq!(p.read_file(fs, &format!("/f{i}")).unwrap(), pat(10_000 + i * 7_000, i as u64), "parità {parity}");
        }
        drop(p);
        // Tutti i dischi presenti, ma un disco ha colonne corrotte: la ricostruzione
        // combinatoria trova la colonna che mente grazie all'impronta e la ripara.
        let d = &disks[1];
        let mut buf = vec![0u8; 4096];
        let n = d.0.borrow().blocks();
        let mut hit = 0;
        for lba in 16..n - 16 {
            d.0.borrow_mut().read(lba, &mut buf).unwrap();
            if buf.iter().any(|b| *b != 0) && lba % 3 == 0 {
                d.0.borrow_mut().corrupt(lba, 100);
                hit += 1;
            }
        }
        assert!(hit > 0);
        let mut p = mount(&disks.iter().map(Some).collect::<Vec<_>>());
        let r = p.scrub().unwrap();
        eprintln!("parità {parity}: colpiti {hit}, scrub {:?}", r);
        assert_eq!(r.lost, 0, "parità {parity}");
        assert!(r.repaired > 0);
        assert_eq!(p.scrub().unwrap().repaired, 0);
        for i in (0..40).step_by(5) {
            assert_eq!(p.read_file(fs, &format!("/f{i}")).unwrap(), pat(10_000 + i * 7_000, i as u64));
        }
        clean(&mut p);
    }
}

#[test]
fn raid_replace_failed_disk() {
    let disks: Vec<Shared> = (0..4).map(|_| Shared::new(48 * 256)).collect();
    let mut p = Pool::format(disks.iter().map(boxed).collect(), b"s").unwrap();
    let fs = p.create_fs("r", props(1, 1)).unwrap();
    for i in 0..30 {
        p.write_file(fs, &format!("/f{i}"), &pat(50_000, i)).unwrap();
    }
    p.sync().unwrap();
    drop(p);
    let mut p = mount(&[Some(&disks[0]), None, Some(&disks[2]), Some(&disks[3])]);
    let fresh = Shared::new(48 * 256);
    let r = p.replace_device(1, boxed(&fresh)).unwrap();
    assert_eq!(r.lost, 0);
    assert!(r.repaired > 0);
    drop(p);
    // Ora può morire un altro disco qualsiasi.
    let mut p = mount(&[Some(&disks[0]), Some(&fresh), None, Some(&disks[3])]);
    for i in 0..30 {
        assert_eq!(p.read_file(fs, &format!("/f{i}")).unwrap(), pat(50_000, i));
    }
}

#[test]
fn remove_device_online_with_snapshots() {
    let disks: Vec<Shared> = [48u64, 48, 64].iter().map(|mb| Shared::new(mb * 256)).collect();
    let mut p = Pool::format(disks.iter().map(boxed).collect(), b"s").unwrap();
    let fs = p.create_fs("m", props(2, 0)).unwrap();
    for i in 0..20 {
        p.write_file(fs, &format!("/f{i}"), &pat(200_000, i)).unwrap();
    }
    let snap = p.snapshot(fs, "prima").unwrap();
    for i in 0..10 {
        p.write_file(fs, &format!("/f{i}"), b"nuovo").unwrap();
    }
    let gone = p.remove_device(0).unwrap();
    drop(gone);
    // Tutto leggibile, snapshot compreso, senza il disco tolto.
    for i in 0..20 {
        assert_eq!(p.read_file(snap, &format!("/f{i}")).unwrap(), pat(200_000, i));
    }
    assert_eq!(p.read_file(fs, "/f3").unwrap(), b"nuovo");
    clean(&mut p);
    drop(p);
    let mut p = mount(&[None, Some(&disks[1]), Some(&disks[2])]);
    for i in 10..20 {
        assert_eq!(p.read_file(fs, &format!("/f{i}")).unwrap(), pat(200_000, i));
    }
    assert!(p.devices()[0].2, "il disco risulta rimosso");
    // Ridondanza mantenuta: ora può morire un altro disco.
    let s = p.scrub().unwrap();
    assert_eq!(s.lost, 0);
    clean(&mut p);
    drop(p);
    let mut p = mount(&[None, None, Some(&disks[2])]);
    assert_eq!(p.read_file(fs, "/f15").unwrap(), pat(200_000, 15));
}

#[test]
fn shrink_and_grow_device_online() {
    let d = Shared::new(96 * 256);
    let mut p = Pool::format(vec![boxed(&d)], b"s").unwrap();
    let fs = p.find("root").unwrap();
    for i in 0..20 {
        p.write_file(fs, &format!("/f{i}"), &pat(500_000, i)).unwrap();
        p.sync().unwrap();
    }
    for i in 0..20 {
        if i % 2 == 0 {
            p.unlink(fs, &format!("/f{i}")).unwrap();
        }
    }
    let snap = p.snapshot(fs, "s").unwrap();
    // Il pool è sparso su tutto il disco: riduzione a metà.
    p.resize_device(0, 48 * 256).unwrap();
    assert_eq!(p.devices()[0].1, 48 * 256 * 4096);
    for i in (1..20).step_by(2) {
        assert_eq!(p.read_file(snap, &format!("/f{i}")).unwrap(), pat(500_000, i));
    }
    clean(&mut p);
    drop(p);
    let mut p = mount(&[Some(&d)]);
    assert_eq!(p.read_file(fs, "/f7").unwrap(), pat(500_000, 7));
    // Troppo poco spazio per ridurre ancora: rifiutato, pool intatto.
    assert!(p.resize_device(0, 4 * 256).is_err());
    assert_eq!(p.read_file(fs, "/f9").unwrap(), pat(500_000, 9));
    // E di nuovo grande.
    p.resize_device(0, 96 * 256).unwrap();
    for i in 0..30 {
        p.write_file(fs, &format!("/g{i}"), &pat(1 << 20, 50 + i)).unwrap();
    }
    p.sync().unwrap();
    clean(&mut p);
    drop(p);
    let mut p = mount(&[Some(&d)]);
    assert_eq!(p.read_file(fs, "/g29").unwrap(), pat(1 << 20, 79));
    clean(&mut p);
}

fn hdd(mb: u64) -> Shared {
    let s = Shared::new(mb * 256);
    s.0.borrow_mut().slow = true;
    s
}

#[test]
fn tiering_ssd_hdd() {
    // Un SSD piccolo davanti a un HDD grande.
    let ssd = Shared::new(32 * 256);
    let disk = hdd(160);
    let mut p = Pool::format(vec![boxed(&ssd), boxed(&disk)], b"s").unwrap();
    assert_eq!(p.tier(0), Some(Tier::Fast));
    assert_eq!(p.tier(1), Some(Tier::Slow));
    let fs = p.find("root").unwrap();
    // 100 MB di dati grandi: l'SSD fa da cache di scrittura finché non si riempie, poi l'HDD.
    for i in 0..100 {
        p.write_file(fs, &format!("/grandi/../g{i}"), &pat(1 << 20, i)).unwrap_or_else(|_| p.write_file(fs, &format!("/g{i}"), &pat(1 << 20, i)).unwrap());
    }
    // File piccoli: sempre sull'SSD.
    p.mkdir(fs, "/piccoli").unwrap();
    for i in 0..300 {
        p.write_file(fs, &format!("/piccoli/p{i}"), &pat(10_000, 1000 + i)).unwrap();
    }
    p.sync().unwrap();
    // La manutenzione sposta i dati freddi sull'HDD finché l'SSD scende sotto la soglia.
    let r = p.maintain(u64::MAX).unwrap();
    assert!(r.demoted > 0, "{:?}", r);
    for _ in 0..3 {
        p.sync().unwrap(); // fine della quarantena dei blocchi spostati
    }
    let (free, total, _) = p.devices()[0];
    assert!((total - free) * 100 / total <= 75, "SSD ancora pieno: {}%", (total - free) * 100 / total);
    // Letture ripetute di un file grande finito sull'HDD: diventa caldo e sale sull'SSD.
    for _ in 0..4 {
        assert_eq!(p.read_file(fs, "/g3").unwrap(), pat(1 << 20, 3));
    }
    let r2 = p.maintain(u64::MAX).unwrap();
    assert!(r2.promoted > 0, "{:?}", r2);
    let before = disk.0.borrow().blocks_read;
    assert_eq!(p.read_file(fs, "/g3").unwrap(), pat(1 << 20, 3));
    assert_eq!(disk.0.borrow().blocks_read, before, "il file caldo si legge solo dall'SSD");
    clean(&mut p);
    drop(p);
    let mut p = mount(&[Some(&ssd), Some(&disk)]);
    for i in (0..100).step_by(11) {
        assert_eq!(p.read_file(fs, &format!("/g{i}")).unwrap(), pat(1 << 20, i));
    }
    for i in (0..300).step_by(37) {
        assert_eq!(p.read_file(fs, &format!("/piccoli/p{i}")).unwrap(), pat(10_000, 1000 + i));
    }
    clean(&mut p);
}

#[test]
fn mirror_hdd_with_two_ssds_reads_from_ssd() {
    // L'esempio "pareggio": un HDD grande e due SSD che insieme lo pareggiano, 2 copie.
    let disk = hdd(96);
    let s1 = Shared::new(48 * 256);
    let s2 = Shared::new(48 * 256);
    let mut p = Pool::format(vec![boxed(&disk), boxed(&s1), boxed(&s2)], b"s").unwrap();
    let fs = p.create_fs("m", props(2, 0)).unwrap();
    for i in 0..30 {
        p.write_file(fs, &format!("/f{i}"), &pat(1 << 20, i)).unwrap();
    }
    p.sync().unwrap();
    drop(p);
    let mut p = mount(&[Some(&disk), Some(&s1), Some(&s2)]);
    let before = disk.0.borrow().blocks_read;
    for i in 0..30 {
        assert_eq!(p.read_file(fs, &format!("/f{i}")).unwrap(), pat(1 << 20, i));
    }
    let hdd_reads = disk.0.borrow().blocks_read - before;
    assert!(p.stats().fast_reads > 0);
    assert!(hdd_reads < 30 * 256 / 4, "le letture devono venire quasi tutte dagli SSD: {hdd_reads} blocchi dall'HDD");
    drop(p);
    // Muore l'HDD: tutto è ancora sugli SSD.
    let mut p = mount(&[None, Some(&s1), Some(&s2)]);
    assert_eq!(p.read_file(fs, "/f29").unwrap(), pat(1 << 20, 29));
}

#[test]
fn trim_frees_blocks_on_ssd() {
    let d = Shared::new(64 * 256);
    let mut p = Pool::format(vec![boxed(&d)], b"s").unwrap();
    let fs = p.find("root").unwrap();
    for i in 0..10 {
        p.write_file(fs, &format!("/f{i}"), &pat(1 << 20, i)).unwrap();
    }
    p.sync().unwrap();
    for i in 0..10 {
        p.unlink(fs, &format!("/f{i}")).unwrap();
    }
    for _ in 0..4 {
        p.sync().unwrap();
    }
    // I blocchi liberati, usciti dalla quarantena, sono andati in TRIM da soli.
    assert!(d.0.borrow().discarded >= 10 * 256, "TRIM: {}", d.0.borrow().discarded);
    let manual = p.trim().unwrap();
    assert!(manual > 0);
    clean(&mut p);
    drop(p);
    let mut p = mount(&[Some(&d)]);
    clean(&mut p);
}

#[test]
fn failed_shrink_then_grow_keeps_data() {
    // Regressione: un blocco nuovo allocato dove stava un blocco spostato non deve essere
    // rediretto alla posizione nuova di quello vecchio (chiave di rilocazione = DVA + nascita).
    let d = Shared::new(96 * 256);
    let mut p = Pool::format(vec![boxed(&d)], b"s").unwrap();
    let fs = p.find("root").unwrap();
    for i in 0..20 {
        p.write_file(fs, &format!("/f{i}"), &pat(500_000, i)).unwrap();
        p.sync().unwrap();
    }
    p.snapshot(fs, "s").unwrap();
    p.resize_device(0, 48 * 256).unwrap();
    assert_eq!(p.resize_device(0, 4 * 256), Err(Error::NoSpace));
    p.resize_device(0, 96 * 256).unwrap();
    for i in 0..30 {
        p.write_file(fs, &format!("/g{i}"), &pat(1 << 20, 50 + i)).unwrap();
    }
    p.sync().unwrap();
    for i in 0..30 {
        assert_eq!(p.read_file(fs, &format!("/g{i}")).unwrap(), pat(1 << 20, 50 + i));
    }
    for i in 0..20 {
        assert_eq!(p.read_file(fs, &format!("/f{i}")).unwrap(), pat(500_000, i));
    }
    clean(&mut p);
}

/// Un passo del giro in corso. Se lo spazio non basta il lavoro chiesto si ferma e il resto riparte.
fn step_on(p: &mut Pool, n: usize) {
    match p.pass_step(n) {
        Ok(Some(r)) => {
            assert_eq!(r.lost, 0);
            assert!(!p.behind() && p.leaving().is_none() && p.protecting().is_none());
        }
        Ok(None) => {}
        Err(Error::NoSpace) => {
            if p.behind() || p.leaving().is_some() || p.protecting().is_some() {
                p.start_pass().unwrap();
            }
        }
        Err(e) => panic!("{e:?}"),
    }
}

#[test]
fn random_ops_raid_tiering_resize() {
    use std::collections::BTreeMap;
    // Due SSD e tre HDD di taglie diverse; un dataset RAID6 e uno mirror.
    let mut disks: Vec<Shared> = vec![Shared::new(40 * 256), Shared::new(32 * 256), hdd(96), hdd(80), hdd(64)];
    let mut p = Pool::format(disks.iter().map(boxed).collect(), b"m").unwrap();
    // E un SSD di memoria veloce, che ogni tanto manca.
    let veloce = Shared::new(24 * 256);
    p.add_scia(boxed(&veloce)).unwrap();
    let raid = p.create_fs("raid6", props(1, 2)).unwrap();
    let mir = p.create_fs("mirror", FsOpts { props: Props { compress: true, dedup: true, copies: 2, parity: 0 }, ..Default::default() }).unwrap();
    let mut x: u64 = std::env::var("KINTSUGI_SEED").ok().and_then(|v| v.parse().ok()).unwrap_or(77);
    let mut rnd = move |n: u64| {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        x % n
    };
    let mut m: BTreeMap<(u64, String), Vec<u8>> = BTreeMap::new();
    let mut frag = kintsugi::Defrag::default();
    let steps: u64 = std::env::var("KINTSUGI_STORAGE_STEPS").ok().and_then(|v| v.parse().ok()).unwrap_or(1500);
    for step in 0..steps {
        // La ricostruzione cominciata prima va avanti in mezzo a tutto il resto.
        if p.progress().is_some() {
            step_on(&mut p, rnd(12) as usize);
        }
        let removed = p.device_guid(3).is_none();
        let fs = if rnd(2) == 0 { raid } else { mir };
        let name = format!("/n{}", rnd(60));
        match rnd(30) {
            0..=11 => {
                let d = pat((rnd(5) * 40_000 + rnd(9000)) as usize, step);
                p.write_file(fs, &name, &d).unwrap();
                m.insert((fs, name), d);
            }
            12..=15 => {
                let r = p.unlink(fs, &name);
                assert_eq!(r.is_ok(), m.remove(&(fs, name)).is_some());
            }
            16..=18 => {
                if m.contains_key(&(fs, name.clone())) {
                    assert_eq!(p.read_file(fs, &name).unwrap(), m[&(fs, name)]);
                }
            }
            19 => p.sync().unwrap(),
            20..=21 => {
                p.maintain(2000).unwrap();
                p.defrag_step(&mut frag).unwrap();
            }
            22 => {
                // Ridimensiona a caldo un HDD (riduce o ripristina).
                let small = rnd(2) == 0;
                let _ = p.resize_device(4, if small { 40 * 256 } else { 64 * 256 });
            }
            23 => {
                if p.protecting().is_some() {
                    assert_eq!(p.start_remove(3), Err(if removed { Error::Invalid } else { Error::Busy }));
                } else if p.leaving().is_some() {
                    // Ripensamento a metà: il disco resta, e le copie tornano separate.
                    if rnd(3) == 0 {
                        p.cancel_remove().unwrap();
                        p.start_pass().unwrap();
                    }
                } else if !removed && step > steps / 2 && rnd(2) == 0 {
                    // A passi, mentre tutto il resto va avanti.
                    p.start_remove(3).unwrap();
                } else if !removed && step > steps / 2 {
                    // Anche con stripe larghe quanto i dischi: si restringono.
                    if rnd(2) == 0 && p.missing().is_empty() && !p.behind() {
                        // Muore, e si toglie senza metterne uno nuovo.
                        drop(p.detach_device(3).unwrap());
                        p.remove_missing(3).unwrap();
                    } else {
                        p.remove_device(3).unwrap();
                    }
                }
            }
            24 => {
                assert_eq!(p.scrub().unwrap().lost, 0);
            }
            25 => {
                p.trim().unwrap();
                // Larghi abbastanza da non fermare le scritture: qui conta che il conto resti giusto.
                let _ = p.set_limits(fs, [0, 60 << 20][rnd(2) as usize], rnd(3) << 20);
            }
            26 => {
                p.sync().unwrap();
                let (half, out, prot) = (p.behind(), p.leaving(), (p.protecting(), p.protection_goal(raid), p.info(raid).unwrap().props));
                drop(p);
                let mut view: Vec<Option<Box<dyn BlockDevice>>> = disks.iter().enumerate().map(|(i, d)| if removed && i == 3 { None } else { Some(boxed(d)) }).collect();
                view.push((rnd(3) > 0).then(|| boxed(&veloce)));
                p = Pool::mount(view, b"m").unwrap();
                p.set_cache(300 << 10, 8 << 15);
                assert!(p.behind() || !half, "la ricostruzione a metà si ricorda");
                assert_eq!(p.leaving(), out);
                assert_eq!((p.protecting(), p.protection_goal(raid), p.info(raid).unwrap().props), prot);
                if p.behind() || p.leaving().is_some() || p.protecting().is_some() {
                    p.start_pass().unwrap();
                }
            }
            27 => {
                // Cambio di protezione a caldo, avanti e indietro.
                let (c, k) = [(1, 2), (3, 0), (1, 2), (1, 1)][rnd(4) as usize];
                // Metà delle volte a passi, mentre tutto il resto va avanti.
                let r = if rnd(2) == 0 { p.start_protection(raid, c, k) } else { p.set_protection(raid, c, k).map(|_| ()) };
                match r {
                    Ok(()) => {}
                    Err(Error::Busy) => assert!(p.leaving().is_some()),
                    Err(Error::NoSpace) => {
                        if p.behind() {
                            p.start_pass().unwrap();
                        }
                    }
                    Err(e) => panic!("{e:?}"),
                }
            }
            28 => {
                // Un disco muore a sistema acceso, a metà delle scritture; poi torna o si sostituisce.
                let k = rnd(5) as usize;
                if removed && k == 3 {
                    continue;
                }
                // Un guasto alla volta: prima si finisce la ricostruzione in corso.
                while p.progress().is_some() {
                    step_on(&mut p, 500);
                }
                let removed = p.device_guid(3).is_none();
                if removed && k == 3 {
                    continue;
                }
                p.sync().unwrap();
                disks[k].0.borrow_mut().fail_after = Some(rnd(60));
                for j in 0..10u64 {
                    let (fs, name) = (if rnd(2) == 0 { raid } else { mir }, format!("/n{}", rnd(60)));
                    if rnd(4) == 0 {
                        assert_eq!(p.unlink(fs, &name).is_ok(), m.remove(&(fs, name)).is_some());
                    } else {
                        let d = pat((rnd(3) * 40_000 + rnd(9000)) as usize, step * 100 + j);
                        p.write_file(fs, &name, &d).unwrap();
                        m.insert((fs, name), d);
                    }
                    if rnd(2) == 0 {
                        p.sync().unwrap();
                    }
                }
                p.sync().unwrap();
                let died = p.missing() == vec![k];
                {
                    let mut d = disks[k].0.borrow_mut();
                    d.fail_after = None;
                    d.failed = false;
                }
                if died && rnd(2) == 0 {
                    // La scorta entra e si ricostruisce un po' per volta, mentre si lavora.
                    let mut new = MemDev::new(disks[k].blocks() + rnd(3) * 1024);
                    new.slow = disks[k].rotational();
                    disks[k] = Shared::from(new);
                    p.add_spare(boxed(&disks[k])).unwrap();
                    p.use_spare(k).unwrap();
                    assert!(p.behind() && p.progress().unwrap().rebuild);
                } else if died && rnd(2) == 0 {
                    let mut new = MemDev::new(disks[k].blocks());
                    new.slow = disks[k].rotational();
                    disks[k] = Shared::from(new);
                    assert_eq!(p.replace_device(k, boxed(&disks[k])).unwrap().lost, 0);
                } else if died {
                    // Una transazione senza di lui: ora è di sicuro rimasto indietro.
                    p.sync().unwrap();
                    drop(p);
                    let view: Vec<Option<Box<dyn BlockDevice>>> = disks.iter().enumerate().map(|(i, d)| if removed && i == 3 { None } else { Some(boxed(d)) }).collect();
                    p = Pool::mount(view, b"m").unwrap();
                    p.set_cache(300 << 10, 8 << 15);
                    assert!(p.behind());
                    p.start_pass().unwrap();
                }
                assert!(p.missing().is_empty());
            }
            _ => {}
        }
        if step % 300 == 299 {
            for ((fs, n), v) in &m {
                assert_eq!(&p.read_file(*fs, n).unwrap(), v, "{fs} {n}");
            }
            clean(&mut p);
        }
    }
    for ((fs, n), v) in &m {
        assert_eq!(&p.read_file(*fs, n).unwrap(), v);
    }
    while p.progress().is_some() {
        step_on(&mut p, 100);
    }
    clean(&mut p);
    let removed = p.device_guid(3).is_none();
    // Le prove sopra possono averlo lasciato a parità 1: si torna a RAID6, che regge due guasti.
    p.set_protection(raid, 1, 2).unwrap();
    clean(&mut p);
    drop(p);
    // Il RAID6 regge due dischi in meno, qualunque siano; il mirror a due copie uno, qualunque sia.
    for a in 0..5 {
        for b in a..5 {
            if removed && (a == 3 || b == 3) {
                continue;
            }
            // Copie dei dischi: ogni prova parte dallo stesso stato.
            let view: Vec<Option<Box<dyn BlockDevice>>> = disks
                .iter()
                .enumerate()
                .map(|(i, d)| if i == a || i == b || (removed && i == 3) { None } else { Some(boxed(&Shared::from(d.0.borrow().clone()))) })
                .collect();
            let mut p = Pool::mount(view, b"m").unwrap();
            for ((fs, n), v) in m.iter().filter(|((fs, _), _)| *fs == raid || a == b) {
                assert_eq!(p.read_file(*fs, n).as_ref(), Ok(v), "senza {a} e {b}: {fs} {n}");
            }
        }
    }
}

#[test]
fn remove_device_from_a_raid_as_wide_as_the_pool() {
    // RAID6 su 4 dischi: ogni stripe usa tutti i dischi (2 dati + 2 parità). Togliendone uno non
    // c'è un disco libero per la colonna: i blocchi si riscrivono più stretti (1 + 2).
    let disks: Vec<Shared> = (0..4).map(|_| Shared::new(48 * 256)).collect();
    let mut p = Pool::format(disks.iter().map(boxed).collect(), b"w").unwrap();
    let fs = p.create_fs("r", props(1, 2)).unwrap();
    for i in 0..12 {
        p.write_file(fs, &format!("/f{i}"), &pat(300_000, i)).unwrap();
    }
    let snap = p.snapshot(fs, "prima").unwrap();
    for i in 0..6 {
        p.write_file(fs, &format!("/f{i}"), &pat(100_000, 100 + i)).unwrap();
    }
    p.sync().unwrap();
    drop(p.remove_device(0).unwrap());
    assert!(p.debug_reshaped() > 0, "le stripe sono state ristrette");
    for i in 0..12 {
        assert_eq!(p.read_file(snap, &format!("/f{i}")).unwrap(), pat(300_000, i));
    }
    assert_eq!(p.read_file(fs, "/f2").unwrap(), pat(100_000, 102));
    assert_eq!(p.scrub().unwrap().lost, 0);
    clean(&mut p);
    drop(p);
    // Ridondanza mantenuta: senza il disco tolto può mancarne ancora uno qualsiasi.
    for miss in 1..4 {
        let view: Vec<Option<&Shared>> = (0..4).map(|i| if i == 0 || i == miss { None } else { Some(&disks[i]) }).collect();
        let mut p = mount(&view);
        for i in 0..12 {
            assert_eq!(p.read_file(snap, &format!("/f{i}")).unwrap(), pat(300_000, i), "f{i} senza {miss}");
        }
    }
    let mut p = mount(&[None, Some(&disks[1]), Some(&disks[2]), Some(&disks[3])]);
    // Un disco nuovo, poi via un altro: i blocchi rimodellati si spostano anche loro.
    let extra = Shared::new(48 * 256);
    p.add_device(boxed(&extra)).unwrap();
    drop(p.remove_device(1).unwrap());
    for i in 6..12 {
        assert_eq!(p.read_file(fs, &format!("/f{i}")).unwrap(), pat(300_000, i));
    }
    clean(&mut p);
    // Distrutta la snapshot, lo spazio dei blocchi rimodellati torna libero.
    p.destroy(snap).unwrap();
    p.gc().unwrap();
    clean(&mut p);
    for i in 0..6 {
        p.unlink(fs, &format!("/f{i}")).unwrap();
    }
    p.sync().unwrap();
    clean(&mut p);
    drop(p);
    let mut p = mount(&[None, None, Some(&disks[2]), Some(&disks[3]), Some(&extra)]);
    assert_eq!(p.read_file(fs, "/f9").unwrap(), pat(300_000, 9));
    assert_eq!(p.scrub().unwrap().lost, 0);
    clean(&mut p);
}

#[test]
fn raid5_on_three_disks_shrinks_to_two() {
    let disks: Vec<Shared> = (0..3).map(|_| Shared::new(48 * 256)).collect();
    let mut p = Pool::format(disks.iter().map(boxed).collect(), b"5").unwrap();
    let fs = p.create_fs("r", props(1, 1)).unwrap();
    for i in 0..10 {
        p.write_file(fs, &format!("/f{i}"), &pat(250_000, i)).unwrap();
    }
    p.sync().unwrap();
    drop(p.remove_device(2).unwrap());
    assert!(p.debug_reshaped() > 0, "le stripe 2 + 1 diventano 1 + 1");
    clean(&mut p);
    drop(p);
    // Due dischi, un guasto ammesso.
    for keep in 0..2 {
        let view: Vec<Option<&Shared>> = (0..3).map(|i| if i == keep { Some(&disks[i]) } else { None }).collect();
        let mut p = mount(&view);
        for i in 0..10 {
            assert_eq!(p.read_file(fs, &format!("/f{i}")).unwrap(), pat(250_000, i));
        }
    }
}

#[test]
fn raid6_survives_two_missing_disks_even_if_another_dataset_does_not() {
    // Il dataset "root" ha una copia sola: senza due dischi è perso. Il pool si monta lo stesso
    // e il dataset RAID6 resta tutto leggibile.
    let disks: Vec<Shared> = (0..4).map(|_| Shared::new(48 * 256)).collect();
    let mut p = Pool::format(disks.iter().map(boxed).collect(), b"6").unwrap();
    let root = p.find("root").unwrap();
    let fs = p.create_fs("r", props(1, 2)).unwrap();
    for i in 0..8 {
        p.write_file(fs, &format!("/f{i}"), &pat(200_000, i)).unwrap();
        p.write_file(root, &format!("/g{i}"), &pat(200_000, 50 + i)).unwrap();
    }
    p.sync().unwrap();
    drop(p);
    for miss in [[0usize, 1], [1, 2], [2, 3], [0, 3]] {
        let view: Vec<Option<&Shared>> = (0..4).map(|i| if miss.contains(&i) { None } else { Some(&disks[i]) }).collect();
        let mut p = mount(&view);
        for i in 0..8 {
            assert_eq!(p.read_file(fs, &format!("/f{i}")).unwrap(), pat(200_000, i), "f{i} senza {miss:?}");
        }
        if p.damaged().contains(&root) {
            assert_eq!(p.read_file(root, "/g0"), Err(Error::Corrupt));
        }
        assert!(p.damaged().iter().all(|&d| d == root));
        let _ = p.scrub().unwrap();
    }
    // Con tutti i dischi niente è danneggiato.
    let p = mount(&[Some(&disks[0]), Some(&disks[1]), Some(&disks[2]), Some(&disks[3])]);
    assert!(p.damaged().is_empty());
}

#[test]
fn replacing_a_missing_disk_restores_full_redundancy() {
    // Specchio su due dischi. Uno manca, si continua a scrivere, poi se ne mette uno nuovo più
    // grande: anche ciò che è nato in modo degradato deve reggere la rottura dell'altro disco.
    let (a, b, fresh) = (Shared::new(48 * 256), Shared::new(48 * 256), Shared::new(64 * 256));
    let mut p = Pool::format(vec![boxed(&a), boxed(&b)], b"r").unwrap();
    let fs = p.create_fs("m", props(2, 0)).unwrap();
    for i in 0..6 {
        p.write_file(fs, &format!("/prima{i}"), &pat(200_000, i)).unwrap();
    }
    p.sync().unwrap();
    let snap = p.snapshot(fs, "s").unwrap();
    drop(p);
    let mut p = mount(&[Some(&a), None]);
    assert_eq!(p.missing(), vec![1]);
    for i in 0..6 {
        p.write_file(fs, &format!("/degradato{i}"), &pat(200_000, 20 + i)).unwrap();
    }
    p.sync().unwrap();
    let r = p.replace_device(1, boxed(&fresh)).unwrap();
    assert_eq!(r.lost, 0);
    assert!(p.missing().is_empty());
    assert_eq!(p.devices()[1].1, 64 * 256 * 4096, "si usa tutto il disco nuovo");
    clean(&mut p);
    drop(p);
    let mut p = mount(&[None, Some(&fresh)]);
    assert!(p.damaged().is_empty());
    for i in 0..6 {
        assert_eq!(p.read_file(fs, &format!("/prima{i}")).unwrap(), pat(200_000, i));
        assert_eq!(p.read_file(snap, &format!("/prima{i}")).unwrap(), pat(200_000, i));
        assert_eq!(p.read_file(fs, &format!("/degradato{i}")).unwrap(), pat(200_000, 20 + i), "nato degradato {i}");
    }
    // Troppo piccolo: rifiutato, e il pool resta com'era.
    let small = Shared::new(16 * 256);
    assert!(matches!(p.replace_device(0, boxed(&small)), Err(Error::NoSpace)));
    assert_eq!(p.missing(), vec![0]);
}

#[test]
fn protection_of_an_existing_volume_can_change() {
    let disks: Vec<Shared> = (0..4).map(|_| Shared::new(48 * 256)).collect();
    let mut p = Pool::format(vec![boxed(&disks[0])], b"c").unwrap();
    let root = p.find("root").unwrap();
    let sec = p.create_fs("cifrato", FsOpts { passphrase: Some(b"parola-lunga"), ..props(1, 0) }).unwrap();
    for i in 0..8 {
        p.write_file(root, &format!("/f{i}"), &pat(200_000, i)).unwrap();
        p.write_file(sec, &format!("/s{i}"), &pat(100_000, 70 + i)).unwrap();
    }
    let snap = p.snapshot(root, "prima").unwrap();
    p.write_file(root, "/f0", b"nuovo").unwrap();
    // Con un disco solo la copia doppia non proteggerebbe: rifiutata.
    assert!(matches!(p.set_protection(root, 2, 0), Err(Error::NoSpace)));
    assert_eq!(p.info(root).unwrap().props.copies, 1);
    for d in &disks[1..] {
        p.add_device(boxed(d)).unwrap();
    }
    p.unload_key(sec).unwrap();
    let check = |p: &mut Pool| {
        p.load_key(sec, b"parola-lunga").unwrap();
        for i in 0..8 {
            assert_eq!(p.read_file(snap, &format!("/f{i}")).unwrap(), pat(200_000, i));
            assert_eq!(p.read_file(sec, &format!("/s{i}")).unwrap(), pat(100_000, 70 + i));
        }
        assert_eq!(p.read_file(root, "/f0").unwrap(), b"nuovo");
    };
    for (c, k) in [(2u8, 0u8), (1, 2), (3, 0), (1, 1)] {
        assert!(p.set_protection(root, c, k).unwrap() > 0);
        // Il volume cifrato si converte senza la chiave.
        assert!(p.set_protection(sec, c, k).unwrap() > 0);
        assert_eq!(p.set_protection(root, c, k).unwrap(), 0, "già convertito");
        assert_eq!((p.info(root).unwrap().props.copies, p.info(root).unwrap().props.parity), (c, k));
        p.write_file(root, "/dopo", &pat(150_000, c as u64)).unwrap();
        p.sync().unwrap();
        clean(&mut p);
        drop(p);
        // Ogni disco può mancare; con tolleranza 2, ogni coppia.
        let two = c == 3 || k == 2;
        for a in 0..4 {
            for b in if two { a + 1..4 } else { a..a + 1 } {
                let view: Vec<Option<&Shared>> = (0..4).map(|i| if i == a || i == b { None } else { Some(&disks[i]) }).collect();
                let mut p = mount(&view);
                assert!(p.damaged().is_empty(), "({c},{k}) senza {a} {b}");
                check(&mut p);
                assert_eq!(p.read_file(root, "/dopo").unwrap(), pat(150_000, c as u64));
            }
        }
        p = mount(&disks.iter().map(Some).collect::<Vec<_>>());
        assert_eq!((p.info(root).unwrap().props.copies, p.info(root).unwrap().props.parity), (c, k), "resta dopo il rimontaggio");
    }
    // Tornare a una copia libera spazio.
    let free: u64 = p.devices().iter().map(|d| d.0).sum();
    p.set_protection(root, 1, 0).unwrap();
    p.set_protection(sec, 1, 0).unwrap();
    for _ in 0..3 {
        p.sync().unwrap();
    }
    assert!(p.devices().iter().map(|d| d.0).sum::<u64>() > free);
    check(&mut p);
    clean(&mut p);
}

#[test]
fn changing_protection_without_space_keeps_the_data() {
    let disks: Vec<Shared> = (0..2).map(|_| Shared::new(12 * 256)).collect();
    let mut p = Pool::format(disks.iter().map(boxed).collect(), b"n").unwrap();
    let root = p.find("root").unwrap();
    for i in 0..15 {
        p.write_file(root, &format!("/f{i}"), &pat(1 << 20, i)).unwrap();
    }
    p.sync().unwrap();
    assert!(matches!(p.set_protection(root, 2, 0), Err(Error::NoSpace)));
    assert_eq!(p.info(root).unwrap().props.copies, 1);
    p.sync().unwrap();
    clean(&mut p);
    drop(p);
    let mut p = mount(&[Some(&disks[0]), Some(&disks[1])]);
    for i in 0..15 {
        assert_eq!(p.read_file(root, &format!("/f{i}")).unwrap(), pat(1 << 20, i));
    }
}

#[test]
fn shared_blocks_survive_reuse_of_their_old_address() {
    // Blocchi condivisi (reflink) spostati riducendo il disco; poi il disco ricresce e file nuovi
    // finiscono ai vecchi indirizzi. Cancellarli non deve toccare i contatori dei condivisi.
    let d = Shared::new(32 * 256);
    let mut p = Pool::format(vec![boxed(&d)], b"i").unwrap();
    let fs = p.find("root").unwrap();
    p.write_file(fs, "/riempi", &pat(16 << 20, 1)).unwrap();
    p.sync().unwrap();
    // File da un blocco: gli indirizzi di partenza coincidono di sicuro.
    for i in 0..300 {
        p.write_file(fs, &format!("/a{i}"), &pat(4000, 1000 + i)).unwrap();
    }
    p.sync().unwrap();
    for i in 0..300 {
        p.clone_file(fs, &format!("/a{i}"), &format!("/b{i}")).unwrap();
    }
    p.unlink(fs, "/riempi").unwrap();
    for _ in 0..3 {
        p.sync().unwrap();
    }
    p.resize_device(0, 12 * 256).unwrap();
    p.resize_device(0, 32 * 256).unwrap();
    assert!(!p.debug_remap().is_empty());
    p.write_file(fs, "/riempi", &pat(12 << 20, 2)).unwrap();
    p.sync().unwrap();
    for i in 0..2500 {
        p.write_file(fs, &format!("/n{i}"), &pat(4000, 5000 + i)).unwrap();
    }
    p.sync().unwrap();
    for i in 0..2500 {
        p.unlink(fs, &format!("/n{i}")).unwrap();
    }
    p.sync().unwrap();
    for i in 0..300 {
        p.unlink(fs, &format!("/a{i}")).unwrap();
    }
    for _ in 0..3 {
        p.sync().unwrap();
    }
    p.write_file(fs, "/dopo", &pat(12 << 20, 3)).unwrap();
    p.sync().unwrap();
    for i in 0..300 {
        assert_eq!(p.read_file(fs, &format!("/b{i}")).ok(), Some(pat(4000, 1000 + i)), "b{i}");
    }
    clean(&mut p);
}

/// Un disco si rompe mentre il pool lavora: specchio e RAID continuano a salvare senza fermarsi, il
/// disco risulta mancante, e il pool si rimonta da quelli rimasti con tutto al suo posto.
#[test]
fn a_disk_that_dies_while_running_does_not_stop_the_pool() {
    for (copies, parity, n) in [(2u8, 0u8, 2usize), (1, 1, 4), (1, 2, 5)] {
        let disks: Vec<Shared> = (0..n).map(|_| Shared::new(32 * 256)).collect();
        let mut p = Pool::format(disks.iter().map(boxed).collect(), b"s").unwrap();
        let fs = p.create_fs("dati", props(copies, parity)).unwrap();
        for i in 0..20 {
            p.write_file(fs, &format!("/a{i}"), &pat(60_000, i)).unwrap();
        }
        p.sync().unwrap();
        assert!(p.missing().is_empty());
        // Metà delle scritture di questa transazione è già sul disco che muore, senza barriera.
        for i in 0..5 {
            p.write_file(fs, &format!("/b{i}"), &pat(60_000, 100 + i)).unwrap();
        }
        disks[1].0.borrow_mut().failed = true;
        for i in 5..10 {
            p.write_file(fs, &format!("/b{i}"), &pat(60_000, 100 + i)).unwrap();
        }
        p.sync().unwrap();
        assert_eq!(p.missing(), vec![1]);
        for i in 0..5 {
            p.write_file(fs, &format!("/c{i}"), &pat(60_000, 200 + i)).unwrap();
            p.sync().unwrap();
        }
        let all = |p: &mut Pool| {
            for i in 0..20 {
                assert_eq!(p.read_file(fs, &format!("/a{i}")).unwrap(), pat(60_000, i));
            }
            for i in 0..10 {
                assert_eq!(p.read_file(fs, &format!("/b{i}")).unwrap(), pat(60_000, 100 + i));
            }
            for i in 0..5 {
                assert_eq!(p.read_file(fs, &format!("/c{i}")).unwrap(), pat(60_000, 200 + i));
            }
        };
        all(&mut p);
        // Su un disco morto non si ripara niente: il rapporto non deve vantarsene.
        let r = p.scrub().unwrap();
        assert!(r.lost == 0 && r.repaired == 0 && r.weak > 0, "{r:?}");
        drop(p);
        let mut p = mount(&(0..n).map(|i| (i != 1).then(|| &disks[i])).collect::<Vec<_>>());
        all(&mut p);
        // Si sostituisce a caldo.
        assert_eq!(p.replace_device(1, boxed(&Shared::new(32 * 256))).unwrap().lost, 0);
        assert!(p.missing().is_empty());
        assert_eq!(p.scrub().unwrap().weak, 0);
        all(&mut p);
        clean(&mut p);
    }
}

/// Il guasto era passeggero (un cavo): al montaggio dopo il disco torna, con la sua mappa rifatta e
/// i blocchi rimasti indietro ricostruiti. Nessun blocco vivo risulta libero.
#[test]
fn a_disk_that_comes_back_is_caught_up() {
    let disks: Vec<Shared> = (0..2).map(|_| Shared::new(32 * 256)).collect();
    let mut p = Pool::format(disks.iter().map(boxed).collect(), b"s").unwrap();
    let fs = p.create_fs("dati", props(2, 0)).unwrap();
    p.write_file(fs, "/prima", &pat(200_000, 1)).unwrap();
    p.sync().unwrap();
    assert!(!p.behind());
    p.write_file(fs, "/meta", &pat(200_000, 2)).unwrap();
    disks[0].0.borrow_mut().failed = true;
    p.sync().unwrap();
    for i in 0..10 {
        p.write_file(fs, &format!("/f{i}"), &pat(100_000, 10 + i)).unwrap();
        p.unlink(fs, "/prima").ok();
        p.sync().unwrap();
    }
    assert_eq!(p.missing(), vec![0]);
    drop(p);
    disks[0].0.borrow_mut().failed = false;
    let mut p = mount(&[Some(&disks[0]), Some(&disks[1])]);
    assert!(p.missing().is_empty() && p.behind());
    assert_eq!(p.scrub().unwrap().lost, 0);
    p.respread().unwrap();
    for i in 0..5 {
        p.write_file(fs, &format!("/g{i}"), &pat(100_000, 50 + i)).unwrap();
    }
    p.sync().unwrap();
    clean(&mut p);
    drop(p);
    // Ora ognuno dei due basta da solo.
    for k in 0..2 {
        let mut p = mount(&[(k == 0).then(|| &disks[0]), (k == 1).then(|| &disks[1])]);
        assert_eq!(p.read_file(fs, "/meta").unwrap(), pat(200_000, 2));
        for i in 0..10 {
            assert_eq!(p.read_file(fs, &format!("/f{i}")).unwrap(), pat(100_000, 10 + i));
        }
    }
}

/// Il disco muore a ogni punto possibile di una serie di salvataggi. Con lo specchio nessun
/// salvataggio riuscito si perde, né a caldo, né rimontando dagli altri, né se il disco poi torna.
/// Con la copia singola qualcosa si può perdere, ma allora `sync` lo dice.
#[test]
fn a_disk_can_die_at_any_write() {
    let (mut told, mut last) = (0, 0);
    for cut in 0..400u64 {
        let disks: Vec<Shared> = (0..3).map(|_| Shared::new(16 * 256)).collect();
        let mut p = Pool::format(disks.iter().map(boxed).collect(), b"s").unwrap();
        let duo = p.create_fs("duo", props(2, 0)).unwrap();
        let solo = p.create_fs("solo", props(1, 0)).unwrap();
        p.write_file(duo, "/base", &pat(90_000, 7)).unwrap();
        p.sync().unwrap();
        disks[2].0.borrow_mut().fail_after = Some(cut);
        let mut saved: Vec<(DsId, String, u64)> = Vec::new();
        for i in 0..6u64 {
            let r = p.write_file(duo, &format!("/d{i}"), &pat(70_000, i)).and_then(|_| p.sync());
            r.unwrap();
            saved.push((duo, format!("/d{i}"), i));
        }
        for i in 6..9u64 {
            // Solo la transazione in cui il disco muore può fallire; quella dopo riesce.
            let before = p.missing();
            let mut r = p.write_file(solo, &format!("/s{i}"), &pat(70_000, i)).and_then(|_| p.sync());
            if r.is_err() {
                assert!(before.is_empty() && p.missing() == vec![2], "cut {cut}: {r:?}");
                told += 1;
                r = p.write_file(duo, &format!("/s{i}"), &pat(70_000, i)).and_then(|_| p.sync());
                r.unwrap();
            } else if before == p.missing() {
                // Nessun guasto in questo salvataggio: ciò che è stato dichiarato salvato c'è.
                assert_eq!(p.read_file(solo, &format!("/s{i}")).ok(), Some(pat(70_000, i)), "cut {cut}");
            }
        }
        let died = !p.missing().is_empty();
        let check = |p: &mut Pool| {
            assert_eq!(p.read_file(duo, "/base").unwrap(), pat(90_000, 7), "cut {cut}");
            for (fs, n, i) in &saved {
                assert_eq!(p.read_file(*fs, n).unwrap(), pat(70_000, *i), "cut {cut} {n}");
            }
        };
        check(&mut p);
        drop(p);
        check(&mut mount(&[Some(&disks[0]), Some(&disks[1]), None].map(|d| d.map(|s| s))));
        // Torna col contenuto di una caduta di corrente: scritture in cache perse o strappate.
        let img: Vec<Shared> = disks.iter().map(|d| Shared::from(d.0.borrow().crash_image(cut + 1))).collect();
        let mut p = mount(&[Some(&img[0]), Some(&img[1]), Some(&img[2])]);
        check(&mut p);
        p.scrub().unwrap();
        check(&mut p);
        for i in 0..4 {
            p.write_file(duo, &format!("/n{i}"), &pat(80_000, 90 + i)).unwrap();
            p.sync().unwrap();
        }
        check(&mut p);
        let v = p.verify().unwrap();
        assert!(v.free_but_used == 0, "cut {cut}: {v:?}");
        if !died {
            last = cut;
            break;
        }
    }
    assert!(last > 50 && told > 0, "ultimo punto {last}, avvisi {told}");
}

/// L'ultimo disco rimasto non si butta fuori: gli errori si vedono e, se passano, si riprende.
#[test]
fn the_last_disk_is_never_dropped() {
    let d = Shared::new(32 * 256);
    let mut p = Pool::format(vec![boxed(&d)], b"s").unwrap();
    let fs = p.find("root").unwrap();
    p.write_file(fs, "/a", &pat(50_000, 1)).unwrap();
    p.sync().unwrap();
    d.0.borrow_mut().failed = true;
    assert!(p.write_file(fs, "/b", &pat(50_000, 2)).and_then(|_| p.sync()).is_err());
    assert!(p.missing().is_empty());
    d.0.borrow_mut().failed = false;
    drop(p);
    let mut p = mount(&[Some(&d)]);
    assert_eq!(p.read_file(fs, "/a").unwrap(), pat(50_000, 1));
}

/// Una scorta non conta come spazio né come protezione, entra al posto del disco rotto e dopo la
/// ricostruzione ognuno degli altri può mancare.
#[test]
fn a_spare_takes_the_place_of_a_dead_disk() {
    for (copies, parity, n) in [(2u8, 0u8, 2usize), (1, 1, 4), (1, 2, 5)] {
        let mut disks: Vec<Shared> = (0..n).map(|_| Shared::new(24 * 256)).collect();
        let mut p = Pool::format(disks.iter().map(boxed).collect(), b"s").unwrap();
        let fs = p.create_fs("dati", props(copies, parity)).unwrap();
        let space = p.space().1;
        let small = p.add_spare(boxed(&Shared::new(20 * 256))).unwrap();
        let big = Shared::new(40 * 256);
        let bigi = p.add_spare(boxed(&big)).unwrap();
        let fit = Shared::new(30 * 256);
        let fiti = p.add_spare(boxed(&fit)).unwrap();
        assert_eq!(p.space().1, space);
        assert_eq!(p.spares(), [(small, true), (bigi, true), (fiti, true)]);
        let used = [p.devices()[bigi].0, p.devices()[fiti].0];
        for i in 0..20 {
            p.write_file(fs, &format!("/a{i}"), &pat(60_000, i)).unwrap();
        }
        p.sync().unwrap();
        // Vuota: solo la sua mappa.
        assert!(used[0] - p.devices()[bigi].0 < 65_536 && used[1] - p.devices()[fiti].0 < 65_536);
        clean(&mut p);
        // La scorta c'è ancora dopo un riavvio, e un pool con la scorta scollegata non è degradato.
        drop(p);
        let mut p = mount(&disks.iter().map(Some).chain([Some(&fit)]).collect::<Vec<_>>());
        assert_eq!(p.spares(), [(small, false), (bigi, false), (fiti, true)]);
        assert!(p.missing().is_empty());
        disks[1].0.borrow_mut().failed = true;
        p.write_file(fs, "/dopo", &pat(60_000, 99)).unwrap();
        p.sync().unwrap();
        assert_eq!(p.missing(), [1]);
        assert_eq!(p.spare_for(1), Some(fiti), "la più piccola che basta, tra quelle collegate");
        assert_eq!(p.use_spare(1), Ok(fiti));
        assert!(p.missing().is_empty() && p.behind() && p.spare_for(1).is_none());
        // Mentre si ricostruisce si legge, si scrive e si cancella.
        let mut k = 0;
        let r = loop {
            if let Some(r) = p.pass_step(1).unwrap() {
                break r;
            }
            let g = p.progress().unwrap();
            assert!(g.rebuild && g.done <= g.total);
            if k < 10 {
                p.unlink(fs, &format!("/a{k}")).unwrap();
                p.write_file(fs, &format!("/n{k}"), &pat(60_000, 300 + k)).unwrap();
                p.sync().unwrap();
            }
            k += 1;
        };
        assert!(r.lost == 0 && r.repaired > 0 && r.weak == 0, "{r:?}");
        assert!(k > 10 && !p.behind() && p.progress().is_none());
        assert_eq!(p.space().1, space + 6 * 256 * BS as u64, "si usa tutta la taglia nuova");
        clean(&mut p);
        drop(p);
        disks[1] = fit;
        for miss in 0..n {
            let img: Vec<Shared> = disks.iter().map(|d| Shared::from(d.0.borrow().clone())).collect();
            let mut p = mount(&(0..n).map(|i| (i != miss).then(|| &img[i])).collect::<Vec<_>>());
            for i in 10..20 {
                assert_eq!(p.read_file(fs, &format!("/a{i}")).unwrap(), pat(60_000, i), "senza {miss}");
            }
            for i in 0..10 {
                assert_eq!(p.read_file(fs, &format!("/n{i}")).unwrap(), pat(60_000, 300 + i), "senza {miss}");
            }
            assert_eq!(p.read_file(fs, "/dopo").unwrap(), pat(60_000, 99));
        }
    }
}

/// Disco che al `cut`-esimo accesso in scrittura, contando tutti i dischi insieme, fotografa cosa
/// resterebbe su ognuno se la corrente andasse via lì.
struct Blackout {
    disk: Shared,
    all: Vec<Shared>,
    n: std::rc::Rc<std::cell::Cell<u64>>,
    cut: u64,
    img: std::rc::Rc<std::cell::RefCell<Vec<Shared>>>,
}

impl Blackout {
    fn count(&self) {
        self.n.set(self.n.get() + 1);
        if self.n.get() == self.cut {
            *self.img.borrow_mut() = self.all.iter().enumerate().map(|(i, d)| Shared::from(d.0.borrow().crash_image(self.cut * 7 + i as u64))).collect();
        }
    }
}

impl BlockDevice for Blackout {
    fn blocks(&self) -> u64 {
        self.disk.blocks()
    }
    fn read(&mut self, lba: u64, buf: &mut [u8]) -> Result<(), dev::DevError> {
        self.disk.read(lba, buf)
    }
    fn write(&mut self, lba: u64, buf: &[u8]) -> Result<(), dev::DevError> {
        self.count();
        self.disk.write(lba, buf)
    }
    fn flush(&mut self) -> Result<(), dev::DevError> {
        self.count();
        self.disk.flush()
    }
}

/// La corrente va via a ogni punto della sostituzione con la scorta: al riavvio o la scorta è ancora
/// scorta, o è entrata e la ricostruzione ricomincia. Mai un pool a metà creduto sano.
#[test]
fn power_loss_while_a_spare_goes_in() {
    let (mut before, mut half, mut after) = (0, 0, 0);
    for cut in 1..2000u64 {
        let disks: Vec<Shared> = (0..3).map(|_| Shared::new(12 * 256)).collect();
        let mut p = Pool::format(disks[..2].iter().map(boxed).collect(), b"s").unwrap();
        let fs = p.create_fs("duo", props(2, 0)).unwrap();
        for i in 0..6 {
            p.write_file(fs, &format!("/f{i}"), &pat(50_000, i)).unwrap();
        }
        let s = p.add_spare(boxed(&disks[2])).unwrap();
        p.sync().unwrap();
        drop(p);
        let (n, img) = (std::rc::Rc::default(), std::rc::Rc::default());
        let all = [disks[1].clone(), disks[2].clone()];
        let view = all.iter().map(|d| Some(Box::new(Blackout { disk: d.clone(), all: all.to_vec(), n: std::rc::Rc::clone(&n), cut, img: std::rc::Rc::clone(&img) }) as Box<dyn BlockDevice>)).collect();
        let mut p = Pool::mount(view, b"t").unwrap();
        p.write_file(fs, "/ultimo", &pat(50_000, 9)).unwrap();
        p.sync().unwrap();
        n.set(0);
        img.borrow_mut().clear();
        p.use_spare(0).unwrap();
        while p.progress().is_some() {
            p.pass_step(1).unwrap();
        }
        drop(p);
        let img = img.borrow().clone();
        if img.is_empty() {
            break;
        }
        let mut p = mount(&[Some(&img[0]), Some(&img[1])]);
        let all = |p: &mut Pool| {
            for i in 0..6 {
                assert_eq!(p.read_file(fs, &format!("/f{i}")).unwrap(), pat(50_000, i), "cut {cut}");
            }
            assert_eq!(p.read_file(fs, "/ultimo").unwrap(), pat(50_000, 9));
        };
        all(&mut p);
        if p.missing() == [0] {
            before += 1;
            assert_eq!(p.use_spare(0), Ok(s), "cut {cut}: la scorta è ancora lì");
        } else if p.behind() {
            half += 1;
            p.start_pass().unwrap();
        } else {
            after += 1;
        }
        while p.progress().is_some() {
            assert!(p.pass_step(4).unwrap().map_or(true, |r| r.lost == 0));
        }
        assert!(!p.behind() && p.missing().is_empty());
        clean(&mut p);
        drop(p);
        // La ex scorta basta da sola.
        all(&mut mount(&[None, Some(&img[1])]));
    }
    assert!(before > 3 && half > 3 && after > 0, "prima {before}, a metà {half}, dopo {after}");
}

/// I posti dei dischi tolti si riusano: si può andare avanti a cambiare dischi per sempre.
#[test]
fn slots_of_removed_disks_are_reused() {
    let mut a = Shared::new(24 * 256);
    let mut p = Pool::format(vec![boxed(&a)], b"s").unwrap();
    let fs = p.find("root").unwrap();
    for i in 0..10 {
        p.write_file(fs, &format!("/f{i}"), &pat(90_000, i)).unwrap();
    }
    p.snapshot(fs, "s").unwrap();
    for k in 0..40u64 {
        let b = Shared::new(24 * 256);
        let new = p.add_device(boxed(&b)).unwrap();
        let old = (0..p.devices().len()).find(|&i| i != new && !p.devices()[i].2).unwrap();
        p.remove_device(old).unwrap();
        p.write_file(fs, &format!("/f{}", k % 10), &pat(90_000, 100 + k)).unwrap();
        p.sync().unwrap();
        a = b;
        if k % 5 == 0 {
            drop(p);
            p = mount(&[Some(&a)]);
        }
        assert_eq!(p.scrub().unwrap().lost, 0);
        clean(&mut p);
    }
    assert!(p.devices().len() <= 3);
    for k in 30..40 {
        assert_eq!(p.read_file(fs, &format!("/f{}", k % 10)).unwrap(), pat(90_000, 100 + k));
    }
    let s = p.snapshots_of(fs)[0];
    for i in 0..10 {
        assert_eq!(p.read_file(s, &format!("/f{i}")).unwrap(), pat(90_000, i));
    }
}

/// Mancano due dischi su tre, un volume non si legge e la mappa del disco rimasto è rotta. Quella
/// rifatta non conosce i blocchi di quel volume: finché i dischi possono tornare, lì non si scrive
/// sopra, nemmeno dopo un altro riavvio.
#[test]
fn an_incomplete_map_never_reuses_blocks_that_may_come_back() {
    let disks: Vec<Shared> = (0..3).map(|_| Shared::new(16 * 256)).collect();
    let mut p = Pool::format(disks.iter().map(boxed).collect(), b"s").unwrap();
    let root = p.find("root").unwrap();
    let vols: Vec<DsId> = (0..8).map(|v| p.create_fs(&format!("v{v}"), props(1, 0)).unwrap()).collect();
    for (v, &fs) in vols.iter().enumerate() {
        for i in 0..6 {
            p.write_file(fs, &format!("/f{i}"), &pat(90_000, (v * 10 + i) as u64)).unwrap();
        }
        p.sync().unwrap();
    }
    drop(p);
    // Si rovina la mappa del disco 0.
    let sb = io::Io::scan_sbs(&mut disks[0].clone()).into_iter().max_by_key(|s| s.0.txg).unwrap().0;
    disks[0].0.borrow_mut().corrupt(sb.devs[0].top.0, 9);
    for _ in 0..2 {
        let mut p = mount(&[Some(&disks[0]), None, None]);
        assert!(!p.damaged().is_empty());
        for i in 0..60 {
            // Può non esserci dove scrivere: va bene, purché non si scriva sopra a niente.
            if p.write_file(root, &format!("/x{i}"), &pat(100_000, i)).and_then(|_| p.sync()).is_err() {
                break;
            }
        }
    }
    let mut p = mount(&[Some(&disks[0]), Some(&disks[1]), Some(&disks[2])]);
    assert!(p.damaged().is_empty());
    assert_eq!(p.scrub().unwrap().lost, 0);
    for (v, &fs) in vols.iter().enumerate() {
        for i in 0..6 {
            assert_eq!(p.read_file(fs, &format!("/f{i}")).unwrap(), pat(90_000, (v * 10 + i) as u64));
        }
    }
    assert_eq!(p.verify().unwrap().free_but_used, 0);
    // La mappa ora è completa: si torna a scrivere anche lì.
    let free = p.devices()[0].0;
    for i in 0..10 {
        p.write_file(root, &format!("/y{i}"), &pat(100_000, i)).unwrap();
    }
    p.sync().unwrap();
    assert!(p.devices()[0].0 < free);
}

/// Uno snapshot distrutto a metà ricostruzione: i suoi blocchi vanno al GC e gli indirizzi si
/// riusano. Il giro non deve né darli per persi né riscriverli sopra ai dati nuovi.
#[test]
fn a_snapshot_can_go_away_while_a_disk_is_rebuilt() {
    let disks: Vec<Shared> = (0..2).map(|_| Shared::new(24 * 256)).collect();
    let mut p = Pool::format(disks.iter().map(boxed).collect(), b"s").unwrap();
    let fs = p.create_fs("duo", props(2, 0)).unwrap();
    for i in 0..30 {
        p.write_file(fs, &format!("/f{i}"), &pat(100_000, i)).unwrap();
    }
    let snap = p.snapshot(fs, "s").unwrap();
    for i in 0..30 {
        p.unlink(fs, &format!("/f{i}")).unwrap();
    }
    p.write_file(fs, "/resta", &pat(100_000, 77)).unwrap();
    p.sync().unwrap();
    disks[1].0.borrow_mut().failed = true;
    p.write_file(fs, "/altro", &pat(100_000, 78)).unwrap();
    p.sync().unwrap();
    let new = Shared::new(24 * 256);
    p.start_replace(1, boxed(&new)).unwrap();
    // Fino ai dati: gli alberi sono visitati, la mappa del disco nuovo è pronta.
    while p.progress().unwrap().done == 0 {
        p.pass_step(4).unwrap();
    }
    p.destroy(snap).unwrap();
    // Abbastanza da riusare gli indirizzi appena liberati.
    for r in 0..4 {
        for i in 0..35 {
            p.write_file(fs, &format!("/n{i}"), &pat(100_000, 1000 * r + i)).unwrap();
        }
        p.sync().unwrap();
    }
    let rep = loop {
        if let Some(r) = p.pass_step(3).unwrap() {
            break r;
        }
    };
    assert_eq!(rep.lost, 0);
    clean(&mut p);
    drop(p);
    for k in 0..2 {
        let mut p = mount(&[(k == 0).then_some(&disks[0]), (k == 1).then_some(&new)]);
        for i in 0..35 {
            assert_eq!(p.read_file(fs, &format!("/n{i}")).unwrap(), pat(100_000, 3000 + i));
        }
        assert_eq!(p.read_file(fs, "/resta").unwrap(), pat(100_000, 77));
        assert_eq!(p.read_file(fs, "/altro").unwrap(), pat(100_000, 78));
    }
}

/// Un disco rotto si toglie senza metterne uno nuovo: i dati si ricostruiscono sui dischi rimasti,
/// e dopo può rompersene un altro.
#[test]
fn a_missing_disk_can_go_without_a_new_one() {
    for (copies, parity, n) in [(2u8, 0u8, 3usize), (1, 1, 4), (1, 2, 5), (1, 1, 3)] {
        let disks: Vec<Shared> = (0..n).map(|_| Shared::new(24 * 256)).collect();
        let mut p = Pool::format(disks.iter().map(boxed).collect(), b"s").unwrap();
        let fs = p.create_fs("dati", props(copies, parity)).unwrap();
        for i in 0..15 {
            p.write_file(fs, &format!("/a{i}"), &pat(60_000, i)).unwrap();
        }
        p.snapshot(fs, "prima").unwrap();
        for i in 0..5 {
            p.unlink(fs, &format!("/a{i}")).unwrap();
        }
        p.sync().unwrap();
        assert!(p.remove_missing(1).is_err(), "un disco sano si toglie con remove_device");
        disks[1].0.borrow_mut().failed = true;
        p.write_file(fs, "/dopo", &pat(60_000, 99)).unwrap();
        p.sync().unwrap();
        assert_eq!(p.missing(), [1]);
        p.remove_missing(1).unwrap();
        assert!(p.missing().is_empty() && p.devices()[1].2 && p.device_guid(1).is_none());
        clean(&mut p);
        // Il disco rotto che ritorna è un estraneo, e il pool non è degradato.
        disks[1].0.borrow_mut().failed = false;
        drop(p);
        let mut p = mount(&disks.iter().map(Some).collect::<Vec<_>>());
        assert!(p.missing().is_empty() && !p.behind());
        // Di nuovo protetto: se ne rompe un altro.
        disks[0].0.borrow_mut().failed = true;
        for i in 5..15 {
            assert_eq!(p.read_file(fs, &format!("/a{i}")).unwrap(), pat(60_000, i));
        }
        assert_eq!(p.read_file(fs, "/dopo").unwrap(), pat(60_000, 99));
        let old = p.find("dati@prima").unwrap();
        assert_eq!(p.read_file(old, "/a0").unwrap(), pat(60_000, 0));
    }
}

/// Se qualche dato era solo sul disco che manca, non si toglie e niente cambia: il disco può ancora
/// tornare. Cancellati i file toccati, si toglie.
#[test]
fn a_missing_disk_with_the_only_copy_stays() {
    let disks: Vec<Shared> = (0..3).map(|_| Shared::new(24 * 256)).collect();
    let mut p = Pool::format(disks.iter().map(boxed).collect(), b"s").unwrap();
    let fs = p.create_fs("dati", props(1, 0)).unwrap();
    for i in 0..15 {
        p.write_file(fs, &format!("/a{i}"), &pat(60_000, i)).unwrap();
    }
    p.sync().unwrap();
    drop(p);
    let mut p = mount(&[Some(&disks[0]), None, Some(&disks[2])]);
    let lost: Vec<u64> = (0..15).filter(|i| p.read_file(fs, &format!("/a{i}")).is_err()).collect();
    assert!(!lost.is_empty() && lost.len() < 15);
    assert_eq!(p.remove_missing(1), Err(Error::Corrupt));
    assert_eq!(p.missing(), [1]);
    drop(p);
    let mut p = mount(&disks.iter().map(Some).collect::<Vec<_>>());
    for i in 0..15 {
        assert_eq!(p.read_file(fs, &format!("/a{i}")).unwrap(), pat(60_000, i), "il disco è tornato");
    }
    drop(p);
    let mut p = mount(&[Some(&disks[0]), None, Some(&disks[2])]);
    for i in &lost {
        p.unlink(fs, &format!("/a{i}")).unwrap();
    }
    p.remove_missing(1).unwrap();
    clean(&mut p);
    for i in (0..15).filter(|i| !lost.contains(i)) {
        assert_eq!(p.read_file(fs, &format!("/a{i}")).unwrap(), pat(60_000, i));
    }
}

/// Un disco esce a passi mentre il pool si usa, sano o mancante; un riavvio a metà lo ricorda.
#[test]
fn a_disk_leaves_in_steps_while_the_pool_is_used() {
    for (copies, parity, n, dead) in [(2u8, 0u8, 3usize, false), (2, 0, 3, true), (1, 1, 4, false), (1, 2, 5, true), (1, 0, 3, false)] {
        let disks: Vec<Shared> = (0..n).map(|_| Shared::new(24 * 256)).collect();
        let mut p = Pool::format(disks.iter().map(boxed).collect(), b"s").unwrap();
        let fs = p.create_fs("dati", props(copies, parity)).unwrap();
        for i in 0..60 {
            p.write_file(fs, &format!("/a{i}"), &pat(60_000, i)).unwrap();
        }
        p.snapshot(fs, "prima").unwrap();
        if dead {
            disks[1].0.borrow_mut().failed = true;
            p.write_file(fs, "/dopo", &pat(100, 1)).unwrap();
            p.sync().unwrap();
        }
        let total = p.space().1;
        p.start_remove(1).unwrap();
        assert!(p.space().1 <= total - if dead { 0 } else { 24 * 256 }, "il suo spazio non conta più");
        assert_eq!((p.leaving(), p.progress().unwrap().leaving), (Some(1), Some(1)));
        assert_eq!(p.start_remove(0), Err(Error::Busy), "uno per volta");
        for k in 0..10 {
            assert_eq!(p.pass_step(1).unwrap(), None);
            p.unlink(fs, &format!("/a{k}")).unwrap();
            p.write_file(fs, &format!("/n{k}"), &pat(60_000, 300 + k)).unwrap();
        }
        p.sync().unwrap();
        // Riavvio a metà.
        drop(p);
        let mut p = mount(&disks.iter().enumerate().map(|(i, d)| if dead && i == 1 { None } else { Some(d) }).collect::<Vec<_>>());
        assert_eq!(p.leaving(), Some(1));
        p.start_pass().unwrap();
        while p.progress().is_some() {
            assert!(p.pass_step(3).unwrap().map_or(true, |r| r.lost == 0));
        }
        assert!(p.leaving().is_none() && p.device_guid(1).is_none() && p.missing().is_empty());
        assert_eq!(p.take_removed(1).is_some(), !dead);
        clean(&mut p);
        drop(p);
        let mut p = mount(&disks.iter().enumerate().map(|(i, d)| if i == 1 { None } else { Some(d) }).collect::<Vec<_>>());
        for k in 0..10 {
            assert_eq!(p.read_file(fs, &format!("/n{k}")).unwrap(), pat(60_000, 300 + k));
            assert_eq!(p.read_file(fs, &format!("/a{}", k + 10)).unwrap(), pat(60_000, k + 10));
        }
        let old = p.find("dati@prima").unwrap();
        assert_eq!(p.read_file(old, "/a0").unwrap(), pat(60_000, 0));
    }
}

/// Ripensamento: il disco resta e ogni dato torna ad avere copie su dischi diversi. Lo stesso se
/// non può uscire perché lo spazio non basta.
#[test]
fn a_leaving_disk_can_stay() {
    for full in [false, true] {
        let disks: Vec<Shared> = (0..2).map(|_| Shared::new(16 * 256)).collect();
        let mut p = Pool::format(disks.iter().map(boxed).collect(), b"s").unwrap();
        let fs = p.create_fs("dati", props(2, 0)).unwrap();
        let files = if full { 170 } else { 40 };
        for i in 0..files {
            p.write_file(fs, &format!("/a{i}"), &pat(60_000, i)).unwrap();
        }
        p.sync().unwrap();
        assert_eq!(p.cancel_remove(), Err(Error::Invalid));
        let mut res = p.start_remove(0).map(|_| None);
        if full {
            // Le due copie non stanno su un disco solo.
            while matches!(res, Ok(None)) {
                res = p.pass_step(4);
            }
            assert_eq!(res, Err(Error::NoSpace));
        } else {
            for _ in 0..5 {
                p.pass_step(4).unwrap();
            }
            p.write_file(fs, "/meta", &pat(60_000, 500)).unwrap();
            p.cancel_remove().unwrap();
        }
        assert!(p.leaving().is_none() && p.progress().is_none() && p.behind());
        p.start_pass().unwrap();
        while p.progress().is_some() {
            assert!(p.pass_step(4).unwrap().map_or(true, |r| r.lost == 0));
        }
        assert!(!p.behind());
        clean(&mut p);
        drop(p);
        for one in 0..2 {
            let mut p = mount(&(0..2).map(|i| (i == one).then_some(&disks[i])).collect::<Vec<_>>());
            for i in 0..files {
                assert_eq!(p.read_file(fs, &format!("/a{i}")).unwrap(), pat(60_000, i), "disco {one} da solo");
            }
            assert!(full || p.read_file(fs, "/meta").unwrap() == pat(60_000, 500));
        }
    }
}

/// La corrente va via a ogni punto mentre un disco esce: al riavvio il disco è ancora nel pool, o sta
/// uscendo e si riprende, o è uscito e gli altri bastano.
#[test]
fn power_loss_while_a_disk_leaves() {
    let (mut before, mut half, mut after) = (0, 0, 0);
    for cut in 1..2000u64 {
        let disks: Vec<Shared> = (0..3).map(|_| Shared::new(12 * 256)).collect();
        let mut p = Pool::format(disks.iter().map(boxed).collect(), b"s").unwrap();
        let fs = p.create_fs("duo", props(2, 0)).unwrap();
        for i in 0..8 {
            p.write_file(fs, &format!("/f{i}"), &pat(50_000, i)).unwrap();
        }
        p.sync().unwrap();
        drop(p);
        let (n, img) = (std::rc::Rc::default(), std::rc::Rc::default());
        let view = disks.iter().map(|d| Some(Box::new(Blackout { disk: d.clone(), all: disks.clone(), n: std::rc::Rc::clone(&n), cut, img: std::rc::Rc::clone(&img) }) as Box<dyn BlockDevice>)).collect();
        let mut p = Pool::mount(view, b"t").unwrap();
        n.set(0);
        img.borrow_mut().clear();
        p.start_remove(1).unwrap();
        while p.progress().is_some() {
            p.pass_step(2).unwrap();
            p.sync().unwrap();
        }
        drop(p);
        let img = img.borrow().clone();
        if img.is_empty() {
            break;
        }
        let all = |p: &mut Pool| {
            for i in 0..8 {
                assert_eq!(p.read_file(fs, &format!("/f{i}")).unwrap(), pat(50_000, i), "cut {cut}");
            }
        };
        let mut p = mount(&img.iter().map(Some).collect::<Vec<_>>());
        all(&mut p);
        if p.leaving() == Some(1) {
            half += 1;
            p.start_pass().unwrap();
        } else if p.device_guid(1).is_some() {
            before += 1;
            p.start_remove(1).unwrap();
        } else {
            after += 1;
        }
        while p.progress().is_some() {
            assert!(p.pass_step(4).unwrap().map_or(true, |r| r.lost == 0));
        }
        clean(&mut p);
        drop(p);
        // Senza il disco uscito, e anche se se ne rompe un altro.
        all(&mut mount(&[Some(&img[0]), None, Some(&img[2])]));
        all(&mut mount(&[Some(&img[0]), None, None]));
        all(&mut mount(&[None, None, Some(&img[2])]));
    }
    assert!(before > 3 && half > 3 && after > 0, "prima {before}, a metà {half}, dopo {after}");
}

/// La protezione cambia a passi mentre il volume si usa. In ogni momento, anche dopo un riavvio, il
/// volume regge davvero tanti dischi rotti quanti ne dichiara.
#[test]
fn protection_changes_in_steps_and_never_lies() {
    let tol = |p: Props| if p.parity > 0 { p.parity as usize } else { p.copies as usize - 1 };
    for (from, to) in [((1u8, 0u8), (2u8, 0u8)), ((2, 0), (1, 2)), ((1, 1), (3, 0)), ((3, 0), (1, 1)), ((1, 2), (1, 0)), ((2, 0), (1, 1))] {
        let disks: Vec<Shared> = (0..4).map(|_| Shared::new(24 * 256)).collect();
        let mut p = Pool::format(disks.iter().map(boxed).collect(), b"s").unwrap();
        let fs = p.create_fs("dati", props(from.0, from.1)).unwrap();
        let other = p.create_fs("altro", props(1, 0)).unwrap();
        p.write_file(other, "/x", &pat(60_000, 7)).unwrap();
        let mut m = std::collections::BTreeMap::new();
        for i in 0..30 {
            p.write_file(fs, &format!("/a{i}"), &pat(60_000, i)).unwrap();
            m.insert(format!("/a{i}"), i);
        }
        let snap = p.snapshot(fs, "prima").unwrap();
        // Regge quanto dichiara: si provano tutte le coppie di dischi assenti che promette.
        let honest = |p: &mut Pool, m: &std::collections::BTreeMap<String, u64>| {
            p.sync().unwrap();
            let t = tol(p.info(fs).unwrap().props);
            for a in 0..4 {
                for b in a..4 {
                    let gone: Vec<usize> = [a, b].into_iter().take(t).collect();
                    let img: Vec<Shared> = disks.iter().map(|d| Shared::from(d.0.borrow().clone())).collect();
                    let mut q = mount(&(0..4).map(|i| (!gone.contains(&i)).then_some(&img[i])).collect::<Vec<_>>());
                    for (n, i) in m {
                        assert_eq!(q.read_file(fs, n).unwrap(), pat(60_000, *i), "{from:?} -> {to:?}: {n} senza {gone:?}");
                    }
                    assert_eq!(q.read_file(snap, "/a0").unwrap(), pat(60_000, 0));
                }
            }
        };
        p.start_protection(fs, to.0, to.1).unwrap();
        assert_eq!((p.protecting(), p.protection_goal(fs)), (Some(fs), Some(to)));
        assert_eq!(p.start_protection(other, 2, 0), Err(Error::Busy), "uno per volta");
        assert_eq!(p.start_remove(0), Err(Error::Busy));
        let k = p.info(fs).unwrap().props;
        assert!(tol(k) == tol(props(from.0, from.1).props).min(tol(props(to.0, to.1).props)), "finché cambia vale la più bassa");
        for i in 0..6 {
            assert_eq!(p.pass_step(3).unwrap(), None);
            p.unlink(fs, &format!("/a{i}")).unwrap();
            m.remove(&format!("/a{i}"));
            p.write_file(fs, &format!("/n{i}"), &pat(60_000, 100 + i)).unwrap();
            m.insert(format!("/n{i}"), 100 + i);
            if i % 2 == 0 {
                honest(&mut p, &m);
            }
        }
        // Un altro snapshot nel mezzo, e un riavvio a metà.
        p.snapshot(fs, "durante").unwrap();
        drop(p);
        let mut p = mount(&disks.iter().map(Some).collect::<Vec<_>>());
        assert_eq!((p.protection_goal(fs), p.info(fs).unwrap().props), (Some(to), k));
        p.start_pass().unwrap();
        while p.progress().is_some() {
            assert!(p.pass_step(3).unwrap().map_or(true, |r| r.lost == 0));
        }
        assert!(p.protecting().is_none());
        let now = p.info(fs).unwrap().props;
        assert_eq!((now.copies, now.parity), to);
        honest(&mut p, &m);
        assert_eq!(p.set_protection(fs, to.0, to.1).unwrap(), 0, "non resta niente da convertire");
        assert_eq!(p.info(other).unwrap().props.copies, 1);
        clean(&mut p);
    }
}

/// Mentre la protezione cambia si può scegliere di nuovo, anche quella di partenza.
#[test]
fn protection_can_change_its_mind() {
    let disks: Vec<Shared> = (0..4).map(|_| Shared::new(24 * 256)).collect();
    let mut p = Pool::format(disks.iter().map(boxed).collect(), b"s").unwrap();
    let fs = p.create_fs("dati", props(2, 0)).unwrap();
    for i in 0..40 {
        p.write_file(fs, &format!("/a{i}"), &pat(60_000, i)).unwrap();
    }
    p.start_protection(fs, 1, 2).unwrap();
    for _ in 0..5 {
        p.pass_step(3).unwrap();
    }
    p.start_protection(fs, 2, 0).unwrap();
    while p.progress().is_some() {
        p.pass_step(3).unwrap();
    }
    let k = p.info(fs).unwrap().props;
    assert_eq!((k.copies, k.parity, p.protecting()), (2, 0, None));
    assert_eq!(p.set_protection(fs, 2, 0).unwrap(), 0);
    clean(&mut p);
}

/// La corrente manca in qualunque punto del cambio di protezione: si riparte da lì, e il volume
/// regge sempre ciò che dichiara.
#[test]
fn power_loss_while_protection_changes() {
    let (mut before, mut half, mut after) = (0, 0, 0);
    for cut in 1..2000u64 {
        let disks: Vec<Shared> = (0..3).map(|_| Shared::new(12 * 256)).collect();
        let mut p = Pool::format(disks.iter().map(boxed).collect(), b"s").unwrap();
        let fs = p.create_fs("dati", props(1, 0)).unwrap();
        for i in 0..8 {
            p.write_file(fs, &format!("/f{i}"), &pat(50_000, i)).unwrap();
        }
        p.sync().unwrap();
        drop(p);
        let (n, img) = (std::rc::Rc::default(), std::rc::Rc::default());
        let view = disks.iter().map(|d| Some(Box::new(Blackout { disk: d.clone(), all: disks.clone(), n: std::rc::Rc::clone(&n), cut, img: std::rc::Rc::clone(&img) }) as Box<dyn BlockDevice>)).collect();
        let mut p = Pool::mount(view, b"t").unwrap();
        n.set(0);
        img.borrow_mut().clear();
        p.start_protection(fs, 1, 1).unwrap();
        while p.progress().is_some() {
            p.pass_step(2).unwrap();
            p.sync().unwrap();
        }
        drop(p);
        let img = img.borrow().clone();
        if img.is_empty() {
            break;
        }
        let all = |p: &mut Pool| {
            for i in 0..8 {
                assert_eq!(p.read_file(fs, &format!("/f{i}")).unwrap(), pat(50_000, i), "cut {cut}");
            }
        };
        let without = |gone: usize| mount(&(0..3).map(|i| (i != gone).then_some(&img[i])).collect::<Vec<_>>());
        let mut p = mount(&img.iter().map(Some).collect::<Vec<_>>());
        all(&mut p);
        if p.protecting() == Some(fs) {
            half += 1;
            assert_eq!(p.info(fs).unwrap().props.parity, 0);
            p.start_pass().unwrap();
        } else if p.info(fs).unwrap().props.parity == 0 {
            before += 1;
            p.start_protection(fs, 1, 1).unwrap();
        } else {
            after += 1;
            drop(p);
            (0..3).for_each(|g| all(&mut without(g)));
            p = mount(&img.iter().map(Some).collect::<Vec<_>>());
        }
        while p.progress().is_some() {
            assert!(p.pass_step(4).unwrap().map_or(true, |r| r.lost == 0));
        }
        clean(&mut p);
        drop(p);
        (0..3).for_each(|g| all(&mut without(g)));
    }
    assert!(before > 0 && half > 3 && after > 0, "prima {before}, a metà {half}, dopo {after}");
}

/// Disco che cede: non scrive più, e una zona ogni tanto non si legge.
struct Dying {
    disk: Shared,
    /// Un blocco ogni `bad` non si legge (0: si leggono tutti).
    bad: u64,
    on: std::rc::Rc<std::cell::Cell<bool>>,
}

impl BlockDevice for Dying {
    fn blocks(&self) -> u64 {
        self.disk.blocks()
    }
    fn read(&mut self, lba: u64, buf: &mut [u8]) -> Result<(), dev::DevError> {
        let n = (buf.len() / BS) as u64;
        if self.on.get() && self.bad > 0 && (lba..lba + n).any(|a| a % self.bad == 0) {
            return Err(dev::DevError);
        }
        self.disk.read(lba, buf)
    }
    fn write(&mut self, lba: u64, buf: &[u8]) -> Result<(), dev::DevError> {
        if self.on.get() { Err(dev::DevError) } else { self.disk.write(lba, buf) }
    }
    fn flush(&mut self) -> Result<(), dev::DevError> {
        if self.on.get() { Err(dev::DevError) } else { self.disk.flush() }
    }
}

/// Un disco che cede si sostituisce, e ciò che stava solo lì si recupera da lui: anche con più dischi
/// persi di quanti la protezione ne regga, e anche se a metà ci si spegne.
#[test]
fn a_replaced_disk_still_gives_what_it_can() {
    // (copie, parità, dischi, un blocco illeggibile ogni, riavvio a metà)
    for (copies, parity, n, bad, reboot) in [(1u8, 0u8, 2usize, 0u64, false), (1, 0, 2, 0, true), (2, 0, 3, 0, true), (1, 1, 4, 0, false), (1, 1, 4, 0, true), (1, 0, 2, 97, false)] {
        let what = format!("copie {copies}, parità {parity}, bad {bad}, riavvio {reboot}");
        let disks: Vec<Shared> = (0..n).map(|_| Shared::new(24 * 256)).collect();
        let on = std::rc::Rc::new(std::cell::Cell::new(false));
        let view = disks.iter().enumerate().map(|(i, d)| if i == 1 { Box::new(Dying { disk: d.clone(), bad, on: std::rc::Rc::clone(&on) }) as Box<dyn BlockDevice> } else { boxed(d) }).collect();
        let mut p = Pool::format(view, b"s").unwrap();
        let fs = p.create_fs("dati", props(copies, parity)).unwrap();
        for i in 0..30 {
            p.write_file(fs, &format!("/f{i}"), &pat(60_000, i)).unwrap();
        }
        p.sync().unwrap();
        on.set(true);
        // Il guasto si vede scrivendo; ciò che era in volo si può perdere, i file di prima no.
        // Il disco esce mentre parte un gruppo di scritture: quelle hanno la protezione di ciò che c'era già.
        let _ = p.write_file(fs, "/durante", &pat(60_000, 98));
        let _ = p.sync();
        assert_eq!(p.missing(), [1], "{what}");
        assert_eq!(p.read_file(fs, "/durante").unwrap(), pat(60_000, 98), "{what}");
        p.unlink(fs, "/durante").unwrap();
        // Da qui in poi protezione piena sui dischi rimasti.
        p.write_file(fs, "/dopo", &pat(60_000, 99)).unwrap();
        let _ = p.sync();
        let new = Shared::new(32 * 256);
        p.start_replace(1, boxed(&new)).unwrap();
        assert_eq!(p.retired().len(), 1, "{what}");
        if copies > 1 || parity > 0 {
            // Un altro disco perde tutto: da soli gli altri non bastano più.
            let mut other = disks[2].clone();
            for a in 40..other.blocks() - 40 {
                other.write(a, &[0xEE; BS]).unwrap();
            }
            other.flush().unwrap();
        }
        for _ in 0..3 {
            p.pass_step(4).unwrap();
        }
        if reboot {
            p.sync().unwrap();
            drop(p);
            let view = (0..n).map(|i| Some(if i == 1 { boxed(&new) } else { boxed(&disks[i]) }));
            // Il disco vecchio è ancora collegato, in un posto qualunque.
            let old = Box::new(Dying { disk: disks[1].clone(), bad, on: std::rc::Rc::clone(&on) }) as Box<dyn BlockDevice>;
            p = Pool::mount(std::iter::once(Some(old)).chain(view).collect(), b"t").unwrap();
            assert_eq!(p.retired().len(), 1, "{what}");
            p.start_pass().unwrap();
        }
        let mut rep = None;
        while p.progress().is_some() {
            rep = p.pass_step(4).unwrap();
        }
        let r = rep.unwrap();
        assert!(r.salvaged > 0, "{what}: {r:?}");
        assert!(p.retired().is_empty() && !p.behind());
        let mut ok = 0;
        for i in 0..30 {
            match p.read_file(fs, &format!("/f{i}")) {
                Ok(d) => {
                    assert_eq!(d, pat(60_000, i), "{what}");
                    ok += 1;
                }
                Err(e) => assert!(bad > 0 && e == Error::Corrupt, "{what}: {e:?}"),
            }
        }
        // Con zone illeggibili si perdono solo i blocchi che ci stavano.
        assert!(if bad == 0 { r.lost == 0 && ok == 30 } else { r.lost > 0 && ok > 15 }, "{what}: {ok} file, {r:?}");
        if bad == 0 {
            clean(&mut p);
        }
    }
}

/// Un disco del tutto morto non si aspetta all'infinito, e un disco estraneo del vecchio pool non
/// inganna nessuno.
#[test]
fn a_dead_replaced_disk_is_dropped() {
    let disks: Vec<Shared> = (0..2).map(|_| Shared::new(24 * 256)).collect();
    let mut p = Pool::format(disks.iter().map(boxed).collect(), b"s").unwrap();
    let fs = p.create_fs("dati", props(1, 0)).unwrap();
    for i in 0..30 {
        p.write_file(fs, &format!("/f{i}"), &pat(60_000, i)).unwrap();
    }
    p.sync().unwrap();
    disks[1].0.borrow_mut().failed = true;
    let _ = p.write_file(fs, "/dopo", &pat(60_000, 99));
    let _ = p.sync();
    p.start_replace(1, boxed(&Shared::new(24 * 256))).unwrap();
    let mut rep = None;
    while p.progress().is_some() {
        rep = p.pass_step(1).unwrap();
        assert!(p.progress().is_none() || p.retired().len() <= 1);
    }
    let r = rep.unwrap();
    assert!(r.lost > 0 && r.salvaged == 0, "{r:?}");
}

/// Anche gli alberi si leggono a passi: nessun passo costa quanto tutti i metadati, nemmeno se nel
/// frattempo i file si riscrivono, e alla fine non è sfuggito niente.
#[test]
fn trees_are_read_in_steps_while_files_change() {
    for job in ["disco nuovo", "disco che esce", "protezione", "alberi"] {
        let disks: Vec<Shared> = (0..3).map(|_| Shared::new(64 * 256)).collect();
        let mut p = Pool::format(disks.iter().map(boxed).collect(), b"s").unwrap();
        let (from, to) = if job == "protezione" { ((1, 0), (1, 1)) } else { ((2, 0), (2, 0)) };
        let fs = p.create_fs("dati", props(from.0, from.1)).unwrap();
        for d in 0..40 {
            p.mkdir_all(fs, &format!("/d{d}")).unwrap();
        }
        let name = |i: u64| format!("/d{}/un nome lungo per riempire i nodi {i}", i % 40);
        let mut m = std::collections::BTreeMap::new();
        for i in 0..4000 {
            p.write_file(fs, &name(i), &pat(500, i)).unwrap();
            m.insert(i, i);
        }
        // Un clone tiene in vita i nodi vecchi e li fa vedere da due volumi.
        let snap = p.snapshot(fs, "prima").unwrap();
        let clone = p.clone_snapshot(snap, "clone").unwrap();
        p.sync().unwrap();
        let nodes = p.check_trees().unwrap().blocks;
        assert!(nodes > 200, "{nodes} nodi");
        let new = Shared::new(64 * 256);
        match job {
            "disco nuovo" => {
                let before = p.stats().reads;
                p.start_replace(1, boxed(&new)).unwrap();
                let n = p.stats().reads - before;
                assert!(n < 20, "{n} letture per far entrare un disco");
            }
            "disco che esce" => p.start_remove(1).unwrap(),
            "protezione" => p.start_protection(fs, to.0, to.1).unwrap(),
            _ => p.start_trees().unwrap(),
        }
        let (mut n, mut most, mut steps) = (4000u64, 0, 0u64);
        while p.progress().is_some() {
            let before = p.stats().reads;
            assert!(p.pass_step(2).unwrap().map_or(true, |r| r.lost == 0), "{job}");
            most = most.max(p.stats().reads - before);
            steps += 1;
            if steps % 5 == 0 && steps < 4000 {
                let i = steps * 7919 % n;
                if steps % 3 == 0 && m.remove(&i).is_some() {
                    p.unlink(fs, &name(i)).unwrap();
                } else {
                    p.write_file(fs, &name(i), &pat(500, steps + 9000)).unwrap();
                    m.insert(i, steps + 9000);
                    n += 1;
                }
                if steps % 50 == 0 {
                    p.sync().unwrap();
                }
            }
        }
        assert!(steps > nodes / 4 && most < nodes / 2, "{job}: {steps} passi, al massimo {most} letture su {nodes} nodi");
        p.sync().unwrap();
        clean(&mut p);
        drop(p);
        // Ogni disco si può togliere: niente è rimasto indietro.
        for gone in 0..3 {
            let mut view: Vec<Option<&Shared>> = disks.iter().map(Some).collect();
            match job {
                "disco nuovo" => view[1] = Some(&new),
                "disco che esce" => view[1] = None,
                _ => {}
            }
            view[gone] = None;
            let mut q = mount(&view);
            for (i, s) in &m {
                assert_eq!(q.read_file(fs, &name(*i)).unwrap(), pat(500, *s), "{job}: {i} senza {gone}");
            }
            assert_eq!(q.read_file(snap, &name(3)).unwrap(), pat(500, 3));
            if job != "protezione" {
                assert_eq!(q.read_file(clone, &name(5)).unwrap(), pat(500, 5));
            }
        }
    }
}

/// Un disco tornato dopo un guasto si rimonta senza leggere tutti i metadati, e finché la sua mappa
/// non è completa non si riusa niente di ciò che ha. Ci si può spegnere in ogni momento.
#[test]
fn a_map_is_rebuilt_in_steps() {
    let disks: Vec<Shared> = (0..3).map(|_| Shared::new(32 * 256)).collect();
    let mut p = Pool::format(disks.iter().map(boxed).collect(), b"s").unwrap();
    let fs = p.create_fs("dati", props(2, 0)).unwrap();
    let lone = p.create_fs("una copia", props(1, 0)).unwrap();
    for i in 0..1500 {
        p.write_file(fs, &format!("/un nome piuttosto lungo {i}"), &pat(3_000, i)).unwrap();
    }
    for i in 0..60 {
        p.write_file(lone, &format!("/{i}"), &pat(60_000, i)).unwrap();
    }
    p.sync().unwrap();
    disks[1].0.borrow_mut().failed = true;
    p.write_file(fs, "/dopo", &pat(60_000, 9)).unwrap();
    p.sync().unwrap();
    assert_eq!(p.missing(), [1]);
    drop(p);
    disks[1].0.borrow_mut().failed = false;
    let view: Vec<Option<&Shared>> = disks.iter().map(Some).collect();
    for round in 0..6u64 {
        let mut p = mount(&view);
        assert!(p.behind());
        p.start_pass().unwrap();
        // I file con una copia sola, anche sul disco tornato, non si toccano mai.
        for k in 0..10 * round {
            assert_eq!(p.pass_step(2).unwrap(), None);
            p.write_file(fs, &format!("/r{round}-{k}"), &pat(9_000, k)).unwrap();
        }
        p.sync().unwrap();
        drop(p);
    }
    let mut p = mount(&view);
    p.start_pass().unwrap();
    while p.progress().is_some() {
        assert!(p.pass_step(8).unwrap().map_or(true, |r| r.lost == 0));
    }
    assert!(!p.behind());
    clean(&mut p);
    for i in 0..60 {
        assert_eq!(p.read_file(lone, &format!("/{i}")).unwrap(), pat(60_000, i));
    }
    drop(p);
    for gone in 0..3 {
        let mut v = view.clone();
        v[gone] = None;
        let mut p = mount(&v);
        for i in (0..1500).step_by(7) {
            assert_eq!(p.read_file(fs, &format!("/un nome piuttosto lungo {i}")).unwrap(), pat(3_000, i));
        }
        for round in 0..6u64 {
            for k in 0..10 * round {
                assert_eq!(p.read_file(fs, &format!("/r{round}-{k}")).unwrap(), pat(9_000, k), "senza {gone}");
            }
        }
    }
}

/// Un pool pieno rifiuta le scritture prima di accettarle: ciò che c'è resta, e cancellare funziona.
#[test]
fn a_full_pool_still_deletes() {
    for (copies, parity, n) in [(1u8, 0u8, 1usize), (2, 0, 2), (1, 1, 4)] {
        let disks: Vec<Shared> = (0..n).map(|_| Shared::new(24 * 256)).collect();
        let mut p = Pool::format(disks.iter().map(boxed).collect(), b"s").unwrap();
        let fs = p.create_fs("v", props(copies, parity)).unwrap();
        for round in 0..3u64 {
            let mut kept = 0;
            let e = loop {
                match p.write_file(fs, &format!("/{kept}"), &pat(150_000, round * 1000 + kept)) {
                    Ok(_) => kept += 1,
                    Err(e) => break e,
                }
            };
            assert_eq!(e, Error::NoSpace);
            let (free, total) = p.space();
            assert!(free < total / 10, "{free} liberi su {total}");
            // Il file rifiutato non resta a metà, e nemmeno quello da sostituire si perde.
            assert_eq!(p.lookup(fs, &format!("/{kept}")), Err(Error::NotFound));
            assert_eq!(p.write_file(fs, "/0", &pat(3_000_000, 1)), Err(Error::NoSpace));
            while p.create(fs, &format!("/vuoto {}", p.stats().writes)).is_ok() {
                p.sync().unwrap();
            }
            p.sync().unwrap();
            clean(&mut p);
            for i in 0..kept {
                assert_eq!(p.read_file(fs, &format!("/{i}")).unwrap(), pat(150_000, round * 1000 + i));
            }
            for e in p.readdir(fs, "/").unwrap() {
                p.unlink(fs, &format!("/{}", e.name)).unwrap();
            }
            p.sync().unwrap();
            clean(&mut p);
        }
    }
}

#[test]
fn a_volume_stops_at_its_limit() {
    let disks: Vec<Shared> = (0..2).map(|_| Shared::new(64 * 256)).collect();
    let mut p = Pool::format(disks.iter().map(boxed).collect(), b"s").unwrap();
    let fs = p.create_fs("v", FsOpts { props: Props { compress: true, dedup: true, copies: 2, parity: 0 }, ..Default::default() }).unwrap();
    let other = p.create_fs("altro", props(1, 0)).unwrap();
    const MAX: u64 = 4 << 20;
    assert_eq!(p.set_limits(fs, MAX, MAX + 1), Err(Error::Invalid));
    p.set_limits(fs, MAX, 0).unwrap();
    // Zeri e testo ripetuto occupano poco: contano per ciò che occupano davvero.
    for i in 0..10u8 {
        p.write_file(fs, &format!("/comprimibile {i}"), &vec![b'a' + i; 1 << 20]).unwrap();
    }
    let mut n = 0;
    while p.write_file(fs, &format!("/{n}"), &pat(100_000, n)).is_ok() {
        n += 1;
    }
    assert_eq!(p.write_file(fs, "/troppo", &pat(100_000, 5000)), Err(Error::Quota));
    p.sync().unwrap();
    let used = p.info(fs).unwrap().used().unwrap();
    assert!(used <= MAX && used > MAX - 200_000, "{used}");
    assert!(p.available(fs).unwrap() < 200_000);
    // Al limite un file si può ancora riscrivere, e gli altri volumi non se ne accorgono.
    for r in 0..5 {
        p.write_file(fs, "/0", &pat(100_000, 7000 + r)).unwrap();
        p.sync().unwrap();
    }
    p.write_file(other, "/grande", &pat(6_000_000, 1)).unwrap();
    // Una copia istantanea non occupa altro; riscriverla sì.
    p.clone_file(fs, "/1", "/copia").unwrap();
    let c = p.lookup(fs, "/copia").unwrap();
    let mut r = Ok(0);
    for k in 0..40 {
        r = r.and_then(|_| p.write(fs, c, 0, &pat(100_000, 8000 + k)));
        p.sync().unwrap();
    }
    assert!(p.info(fs).unwrap().used().unwrap() <= MAX);
    clean(&mut p);
    // Cancellare fa posto anche se uno snapshot tiene i dati; il limite resta dopo il riavvio.
    let snap = p.snapshot(fs, "s").unwrap();
    for i in 1..20 {
        p.unlink(fs, &format!("/{i}")).unwrap();
    }
    p.write_file(fs, "/nuovo", &pat(1_000_000, 3)).unwrap();
    p.sync().unwrap();
    drop(p);
    let mut p = mount(&[Some(&disks[0]), Some(&disks[1])]);
    assert_eq!((p.info(fs).unwrap().quota, p.info(snap).unwrap().quota), (MAX, 0));
    clean(&mut p);
    p.rollback(fs, snap).unwrap();
    clean(&mut p);
    assert_eq!(p.write_file(fs, "/troppo", &pat(300_000, 5000)), Err(Error::Quota));
    // Un limite più basso di ciò che c'è: si può solo cancellare. Senza limite si riparte.
    p.set_limits(fs, 1 << 20, 0).unwrap();
    assert_eq!(p.create(fs, "/x"), Err(Error::Quota));
    p.unlink(fs, "/2").unwrap();
    p.set_limits(fs, 0, 0).unwrap();
    p.write_file(fs, "/troppo", &pat(300_000, 5000)).unwrap();
    clean(&mut p);
}

#[test]
fn a_volume_keeps_its_guaranteed_space() {
    for (copies, parity, n) in [(1u8, 0u8, 1usize), (2, 0, 3), (1, 1, 4), (1, 2, 5)] {
        let disks: Vec<Shared> = (0..n).map(|_| Shared::new(32 * 256)).collect();
        let mut p = Pool::format(disks.iter().map(boxed).collect(), b"s").unwrap();
        let fs = p.create_fs("importante", props(copies, parity)).unwrap();
        let other = p.create_fs("altro", props(1, 0)).unwrap();
        const KEEP: u64 = 10 << 20;
        assert_eq!(p.set_limits(fs, 0, 1 << 30), Err(Error::NoSpace));
        assert_eq!(p.info(fs).unwrap().reserve, 0);
        p.set_limits(fs, 0, KEEP).unwrap();
        let mut k = 0;
        while p.write_file(other, &format!("/{k}"), &pat(200_000, k)).is_ok() {
            k += 1;
        }
        assert!(k > 10);
        assert_eq!(p.create(other, "/vuoto").and_then(|i| p.write(other, i, 0, &pat(200_000, 1))), Err(Error::NoSpace));
        assert!(p.available(fs).unwrap() > KEEP * 9 / 10);
        for i in 0..KEEP / 200_000 - 3 {
            p.write_file(fs, &format!("/{i}"), &pat(200_000, i)).unwrap_or_else(|e| panic!("{copies}+{parity}: {i} {e:?}"));
        }
        p.sync().unwrap();
        clean(&mut p);
    }
}

/// Si lavora a caso su un pool quasi sempre pieno: una modifica accettata si riesce sempre a
/// scrivere, e lo spazio garantito c'è.
#[test]
fn random_ops_on_a_full_pool() {
    let mut x: u64 = std::env::var("KINTSUGI_SEED").ok().and_then(|v| v.parse().ok()).unwrap_or(5);
    let mut rnd = move |n: u64| {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        x % n
    };
    for (copies, parity, n) in [(1u8, 0u8, 1usize), (2, 0, 2), (3, 0, 3), (1, 1, 3), (1, 1, 5), (1, 2, 4)] {
        let disks: Vec<Shared> = (0..n).map(|_| Shared::new(16 * 256)).collect();
        let mut p = Pool::format(disks.iter().map(boxed).collect(), b"s").unwrap();
        let mut one = |name: &str, dedup| p.create_fs(name, FsOpts { props: Props { compress: rnd(2) == 0, dedup, copies, parity }, ..Default::default() }).unwrap();
        let vols = [one("a", false), one("b", true)];
        p.set_limits(vols[0], 0, 2 << 20).unwrap();
        p.set_limits(vols[1], 6 << 20, 0).unwrap();
        let mut m = std::collections::BTreeMap::new();
        let mut refused = 0;
        for step in 0..1200u64 {
            let fs = vols[rnd(2) as usize];
            let name = format!("/un nome abbastanza lungo da occupare un po' di spazio {}", rnd(400));
            match rnd(20) {
                0..=13 => {
                    let max = [200, 5_000, 70_000, 400_000][rnd(4) as usize];
                    let d = pat(rnd(max) as usize, step);
                    match p.write_file(fs, &name, &d) {
                        Ok(_) => {
                            m.insert((fs, name), d);
                        }
                        Err(Error::NoSpace | Error::Quota) => refused += 1,
                        Err(e) => panic!("{e:?}"),
                    }
                }
                14..=15 => assert_eq!(p.unlink(fs, &name).is_ok(), m.remove(&(fs, name)).is_some()),
                16 => {
                    let to = format!("{name} copia");
                    if let Some(d) = m.get(&(fs, name.clone())).cloned() {
                        match p.clone_file(fs, &name, &to) {
                            Ok(_) => {
                                m.insert((fs, to), d);
                            }
                            // Resta un file vuoto: la destinazione era già da sostituire.
                            Err(Error::NoSpace | Error::Quota) => {
                                let _ = p.unlink(fs, &to);
                                m.remove(&(fs, to));
                            }
                            Err(e) => panic!("{e:?}"),
                        }
                    }
                }
                _ => p.sync().unwrap_or_else(|e| panic!("{copies}+{parity} passo {step}: {e:?} {:?}", p.space())),
            }
            if step % 400 == 399 {
                clean(&mut p);
            }
        }
        // La prova vale solo se il pool si è riempito davvero.
        assert!(refused > 20, "{refused}");
        drop(p);
        let mut p = mount(&disks.iter().map(Some).collect::<Vec<_>>());
        for ((fs, name), d) in &m {
            assert!(&p.read_file(*fs, name).unwrap() == d, "{name}: contenuto diverso");
        }
        for (fs, name) in m.keys() {
            p.unlink(*fs, name).unwrap();
        }
        p.sync().unwrap();
        clean(&mut p);
    }
}

/// Un disco che muore durante il TRIM: niente altro lo tocca, ma esce subito dal pool e si avvisa. Uno
/// che rifiuta solo il TRIM resta.
#[test]
fn a_disk_that_dies_while_trimming_is_noticed() {
    struct NoTrim(Shared, std::rc::Rc<std::cell::Cell<bool>>);
    impl BlockDevice for NoTrim {
        fn blocks(&self) -> u64 {
            self.0.blocks()
        }
        fn read(&mut self, lba: u64, buf: &mut [u8]) -> Result<(), kintsugi::dev::DevError> {
            self.0.read(lba, buf)
        }
        fn write(&mut self, lba: u64, buf: &[u8]) -> Result<(), kintsugi::dev::DevError> {
            self.0.write(lba, buf)
        }
        fn flush(&mut self) -> Result<(), kintsugi::dev::DevError> {
            self.0.flush()
        }
        fn discard(&mut self, _: u64, _: u64) -> Result<(), kintsugi::dev::DevError> {
            self.0 .0.borrow_mut().failed = self.1.get();
            Err(kintsugi::dev::DevError)
        }
    }
    let disks: Vec<Shared> = (0..2).map(|_| Shared::new(16 * 256)).collect();
    let dies = std::rc::Rc::new(std::cell::Cell::new(false));
    let mut p = Pool::format(vec![boxed(&disks[0]), Box::new(NoTrim(disks[1].clone(), dies.clone()))], b"s").unwrap();
    let fs = p.create_fs("dati", props(2, 0)).unwrap();
    p.write_file(fs, "/a", &pat(90_000, 1)).unwrap();
    p.sync().unwrap();
    p.trim().unwrap();
    assert!(p.missing().is_empty());
    dies.set(true);
    p.trim().unwrap();
    assert_eq!(p.missing(), [1]);
    assert_eq!(p.read_file(fs, "/a").unwrap(), pat(90_000, 1));
    p.write_file(fs, "/b", &pat(90_000, 2)).unwrap();
    p.sync().unwrap();
    assert_eq!(p.read_file(fs, "/b").unwrap(), pat(90_000, 2));
}
