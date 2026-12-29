use haiku_aml::{Aml, Host};

/// La memoria del firmware: che cristallo c'è, e se il chip c'è.
struct Nvs([u8; 2]);

impl Host for Nvs {
    fn read(&mut self, _: u8, addr: u64, _: u8) -> Result<u64, &'static str> {
        Ok(*self.0.get(addr as usize - 0x1000).ok_or("fuori")? as u64)
    }
    fn write(&mut self, _: u8, _: u64, _: u8, _: u64) -> Result<(), &'static str> {
        Err("non si scrive")
    }
}

#[test]
fn collegamenti_della_scheda_madre() {
    let read = |nvs| {
        let mut a = Aml::new(Nvs(nvs));
        a.load(include_bytes!("data/sdw.aml")).unwrap();
        assert_eq!(a.skipped, 0);
        a.soundwire()
    };
    let v = read([0, 1]);
    // Tre descritti su quattro dichiarati: per nome, col posto suo, da un metodo.
    assert_eq!(v.iter().map(|l| l.0).collect::<Vec<_>>(), [0, 1, 2]);
    let get = |k: usize, name: &str| v[k].1.get(name).copied();
    assert_eq!((get(0, "intel-sdw-ip-clock"), get(0, "mipi-sdw-max-clock-frequency")), (Some(38_400_000), Some(4_800_000)));
    assert_eq!((get(1, "intel-quirk-mask"), get(2, "intel-sdw-doais")), (Some(2), Some(2)));
    // Un elenco e un nome di oggetto non sono valori.
    assert_eq!((get(0, "mipi-sdw-clock-frequencies-supported"), get(0, "mipi-sdw-clock-stop-mode0")), (None, None));
    // Il firmware corregge la descrizione.
    assert_eq!(read([1, 1])[0].1["intel-sdw-ip-clock"], 48_000_000);
    // Il controller c'è ma nessun chip: come se non ci fosse.
    assert!(read([0, 0]).is_empty());
}
