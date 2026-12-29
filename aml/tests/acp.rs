use haiku_aml::{Aml, Host};

/// La memoria del firmware: la risposta di `_WOV`, chi descrive i microfoni, e se il loro dispositivo c'è.
struct Nvs([u8; 3]);

impl Host for Nvs {
    fn read(&mut self, _: u8, addr: u64, _: u8) -> Result<u64, &'static str> {
        self.0.get(addr as usize - 0x1000).map(|b| *b as u64).ok_or("fuori")
    }
    fn write(&mut self, _: u8, _: u64, _: u8, _: u64) -> Result<(), &'static str> {
        Err("non si scrive")
    }
}

#[test]
fn microfoni_amd() {
    let read = |table: &[u8], nvs| {
        let mut a = Aml::new(Nvs(nvs));
        a.load(table).unwrap();
        assert_eq!(a.skipped, 0);
        a.amd_mics()
    };
    let acp = include_bytes!("data/acp.aml");
    for (nvs, want) in [
        ([1, 0, 1], (false, Some(true))),
        ([0, 1, 1], (true, Some(false))),
        ([1, 1, 0], (true, Some(true))),
        ([1, 2, 1], (true, Some(true))),
        ([1, 2, 0], (false, Some(true))),
        // Il tipo di un altro.
        ([1, 3, 1], (false, Some(true))),
    ] {
        assert_eq!(read(acp, nvs), want, "{nvs:?}");
    }
    // Un computer che non ne parla.
    assert_eq!(read(include_bytes!("data/bat.aml"), [0; 3]), (false, None));
}
