//! Bus I2C visto dai driver dei sensori. Il driver vero (controller della scheda) sta dietro il
//! canale del microkernel; nei test c'è un chip finto. Nessun heap.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum I2cError {
    /// Nessuno risponde all'indirizzo.
    Nack,
    Bus,
    /// Il chip risponde ma non è quello atteso.
    Chip,
}

pub trait I2c {
    fn write(&mut self, addr: u8, data: &[u8]) -> Result<(), I2cError>;
    /// Scrive `w` (di solito il registro) e legge `r` con uno start ripetuto.
    fn write_read(&mut self, addr: u8, w: &[u8], r: &mut [u8]) -> Result<(), I2cError>;
    /// Sola lettura (chip a comandi come il Si4735).
    fn read(&mut self, addr: u8, r: &mut [u8]) -> Result<(), I2cError> {
        self.write_read(addr, &[], r)
    }
}
