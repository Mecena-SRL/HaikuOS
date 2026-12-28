use haiku_aml::{path, Aml, Battery, Host, Obj, EC};

/// EC finto: 256 byte di memoria; registra le scritture.
struct Ec {
    ram: [u8; 256],
    writes: Vec<(u8, u64, u64)>,
}

impl Host for Ec {
    fn read(&mut self, space: u8, addr: u64, width: u8) -> Result<u64, &'static str> {
        if space != EC {
            return Ok(0);
        }
        Ok((0..width as u64).fold(0, |v, i| v | (self.ram[((addr + i) & 0xFF) as usize] as u64) << (8 * i)))
    }
    fn write(&mut self, space: u8, addr: u64, width: u8, v: u64) -> Result<(), &'static str> {
        self.writes.push((space, addr, v));
        if space == EC {
            for i in 0..width as u64 {
                self.ram[((addr + i) & 0xFF) as usize] = (v >> (8 * i)) as u8;
            }
        }
        Ok(())
    }
}

#[test]
fn battery_from_ec_fields() {
    let mut ram = [0u8; 256];
    ram[0x30..0x38].copy_from_slice(&[0x2C, 0x01, 0xF4, 0x01, 0x01, 0xB0, 0x04, 0x10]); // 300, 500, scarica, 1200, AC
    let mut a = Aml::new(Ec { ram, writes: vec![] });
    a.load(include_bytes!("data/bat.aml")).unwrap();
    assert_eq!(a.skipped, 0);
    // Prima di _REG l'EC non è pronto: _STA dice batteria assente.
    assert!(a.batteries().is_empty());
    a.init();
    assert_eq!(a.host.writes, vec![(EC, 0x38, 0x42)]);
    assert_eq!(a.ec_ports(), Some((0x62, 0x66)));
    assert_eq!(a.batteries(), vec![Battery { percent: 60, state: 1, rate: 1200, remaining: 3000, full: 5000 }]);
    assert_eq!(a.ac_online(), Some(true));
    assert_eq!(a.lid_open(), None);
    // In carica: bit 1 di B0ST.
    a.host.ram[0x34] = 2;
    assert_eq!(a.batteries()[0].state, 2);
    let Obj::Pkg(b) = a.eval(&path("\\_SB.BAT0._BIF"), vec![]).unwrap() else { panic!() };
    assert_eq!(b[12], Obj::Str("Haiku".into()));
}

/// Tabelle vere (cartella in `AML_CORPUS`, una sottocartella per macchina con DSDT*.aml e SSDT*.aml):
/// si caricano senza blocchi saltati e le batterie si leggono con un EC finto.
#[test]
fn real_tables() {
    let Ok(dir) = std::env::var("AML_CORPUS") else { return };
    for m in std::fs::read_dir(dir).unwrap().flatten() {
        let mut files: Vec<_> = std::fs::read_dir(m.path()).unwrap().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "aml")).collect();
        files.sort_by_key(|p| !p.file_name().unwrap().to_string_lossy().starts_with("DSDT"));
        if !files.first().is_some_and(|p| p.file_name().unwrap().to_string_lossy().starts_with("DSDT")) {
            continue;
        }
        let mut ram = [0u8; 256];
        ram.iter_mut().enumerate().for_each(|(i, b)| *b = (i * 7) as u8);
        let mut a = Aml::new(Ec { ram, writes: vec![] });
        for f in &files {
            a.load(&std::fs::read(f).unwrap()).unwrap();
        }
        let skipped = a.skipped;
        a.init();
        let devs = a.devices("PNP0C0A");
        let mut res = vec![];
        for d in &devs {
            for m in ["_STA", "_BIF", "_BIX", "_BST"] {
                if let Some(r) = a.child(d, m, vec![]) {
                    res.push(format!("{}={} {:?}", m, if r.is_ok() { "ok" } else { r.unwrap_err() }, a.err_at.take().map(|(p, at)| (String::from_utf8_lossy(&p).into_owned(), at))));
                }
            }
        }
        println!("{:?}: {} oggetti, saltati {}, batterie {}, {:?}, ec {:?}, {:?}", m.file_name(), a.ns.len(), skipped, devs.len(), a.batteries(), a.ec_ports(), res);
    }
}
