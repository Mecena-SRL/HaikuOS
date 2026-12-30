//! Touchpad I2C-HID nelle tabelle ACPI (`data/pad.asl`): trovarli, accenderli, leggerne le risorse.
use haiku_aml::{crs::Res, path, Aml, Host, Obj, MEM};

/// Regione GNVS a 0x1000: tipo 5, indirizzo 0x15, 1 MHz.
struct Ram([u8; 16]);

impl Host for Ram {
    fn read(&mut self, space: u8, addr: u64, w: u8) -> Result<u64, &'static str> {
        assert_eq!(space, MEM);
        Ok((0..w as u64).fold(0, |v, i| v | (self.0[(addr - 0x1000 + i) as usize] as u64) << (8 * i)))
    }
    fn write(&mut self, _: u8, _: u64, _: u8, _: u64) -> Result<(), &'static str> {
        Err("sola lettura")
    }
}

const DSM: &str = "3cdff6f7-4267-4555-ad05-b30a3d8938de";

fn aml(kind: u8) -> Aml<Ram> {
    let mut m = [0; 16];
    m[..4].copy_from_slice(&[kind, 0x15, 0, 1]);
    let mut a = Aml::new(Ram(m));
    a.load(include_bytes!("data/pad.aml")).unwrap();
    assert_eq!(a.skipped, 0);
    a.init();
    a
}

#[test]
fn portatile_intel() {
    let mut a = aml(5);
    let all = a.compatible("PNP0C50");
    assert_eq!(all, [path("_SB.I2CD.TPDD"), path("_SB.PCI0.I2C1.TPD0"), path("_SB.PCI0.I2C2.TPL1")]);
    assert!(!a.prepare(&all[2]), "il controller non c'è");
    let d = &all[1];
    assert!(!a.present(d), "prima di _INI non c'è");
    assert!(a.prepare(d));
    // Una seconda volta non rifà gli _INI.
    assert!(a.prepare(d));
    assert_eq!(a.eval(&path("OSYS"), vec![]), Ok(Obj::Int(0x7DF)));
    assert_eq!(a.hid(d).as_deref(), Some("ELAN0501"));
    assert_eq!(a.dsm(d, DSM, 1, 0), Some(Ok(Obj::Buf(vec![3]))));
    assert_eq!(a.dsm(d, DSM, 1, 1), Some(Ok(Obj::Int(1))));
    let bus = "\\_SB.PCI0.I2C1".to_string();
    assert_eq!(
        a.resources(d),
        [
            Res::I2c { addr: 0x15, ten: false, hz: 1_000_000, bus: bus.clone() },
            Res::GpioInt { pins: vec![0x55], low: true, chip: "\\_SB.GPI0".into() }
        ]
    );
    let c = a.locate(&bus, d).unwrap();
    assert_eq!(a.child(&c, "_ADR", vec![]), Some(Ok(Obj::Int(0x0015_0001))));
    assert_eq!(a.child(&c, "FMCN", vec![]), Some(Ok(Obj::Pkg(vec![Obj::Int(0x80), Obj::Int(0xA0), Obj::Int(0x1E)]))));
    a.power_on(&c);
    assert_eq!(a.child(&c, "PWRD", vec![]), Some(Ok(Obj::Int(1))));
}

#[test]
fn senza_touchpad() {
    let mut a = aml(0);
    assert!(!a.prepare(&path("_SB.PCI0.I2C1.TPD0")));
}

#[test]
fn portatile_amd() {
    let mut a = aml(5);
    let d = path("_SB.I2CD.TPDD");
    assert!(a.prepare(&d));
    assert_eq!(a.hid(&d).as_deref(), Some("SYN2B33"));
    let r = a.resources(&d);
    assert_eq!(r[1], Res::GpioInt { pins: vec![9], low: true, chip: "\\_SB.GPIO".into() });
    let Res::I2c { addr: 0x15, hz: 400_000, bus, .. } = &r[0] else { panic!("{r:?}") };
    let c = a.locate(bus, &d).unwrap();
    assert_eq!(a.hid(&c).as_deref(), Some("AMDI0010"));
    assert_eq!(a.resources(&c), [Res::Memory { base: 0xFEDC_5000, len: 0x1000 }]);
    assert_eq!(a.dsm(&d, DSM, 1, 1), Some(Ok(Obj::Int(0x20))));
    // La risorsa di alimentazione si accende una volta sola.
    a.power_on(&d);
    a.power_on(&d);
    assert_eq!(a.eval(&path("_SB.PTPL.PON"), vec![]), Ok(Obj::Int(1)));
}

#[test]
fn risorse_rovinate() {
    use haiku_aml::crs::parse;
    assert_eq!(parse(&[]), []);
    assert_eq!(parse(&[0x8E, 0xFF, 0xFF, 1]), []);
    // Descrittori veri tagliati in ogni punto: niente panico.
    let mut a = aml(5);
    let Some(Ok(Obj::Buf(b))) = a.child(&path("_SB.I2CD.TPDD"), "_CRS", vec![]) else { panic!() };
    for n in 0..b.len() {
        parse(&b[..n]);
        let mut c = b.clone();
        c[n] = 0xFF;
        parse(&c);
    }
}

/// Le porte: `IO` e `FixedIO`; un descrittore rovinato chiude l'elenco.
#[test]
fn porte() {
    use haiku_aml::crs::parse;
    let b = [0x47, 1, 0, 3, 0, 3, 1, 0x20, 0x4B, 0x70, 0, 2, 0x22, 0x40, 0, 0x47, 1, 0, 7];
    assert_eq!(parse(&b), [Res::Io { base: 0x300, len: 0x20 }, Res::Io { base: 0x70, len: 2 }]);
}
