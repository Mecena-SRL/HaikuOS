use haiku_aml::{Aml, Host};

struct Niente;

impl Host for Niente {
    fn read(&mut self, _: u8, _: u64, _: u8) -> Result<u64, &'static str> {
        Err("non si legge")
    }
    fn write(&mut self, _: u8, _: u64, _: u8, _: u64) -> Result<(), &'static str> {
        Err("non si scrive")
    }
}

#[test]
fn porte_rivolte_all_esterno() {
    let mut a = Aml::new(Niente);
    a.load(include_bytes!("data/ext.aml")).unwrap();
    assert_eq!(a.skipped, 0);
    let mut v = a.external_ports();
    v.sort();
    // La presa Thunderbolt, quella dietro un ponte, quella dell'altro bus. Non quella spenta, né quella finta.
    assert_eq!(v, [(0, vec![(7, 0)]), (0, vec![(0x1C, 4), (0, 0)]), (0x80, vec![(1, 0)])]);
}

#[test]
fn comando_dell_usb4() {
    let mut a = Aml::new(Niente);
    assert_eq!(a.usb4_control(7), None);
    a.load(include_bytes!("data/osc.aml")).unwrap();
    assert_eq!(a.skipped, 0);
    // Gli schermi (2) il firmware non li dà.
    assert_eq!(a.usb4_control(7), Some(5));
    assert_eq!(a.usb4_control(4), Some(4));
}
