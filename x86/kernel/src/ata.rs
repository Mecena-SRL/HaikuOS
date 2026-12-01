// Driver ATA PIO (LBA28) sul canale primario, disco master.
use crate::io::{inb, inw, outb, outw};

const DATA: u16 = 0x1F0;
const STATUS: u16 = 0x1F7;

/// Legge un settore da 512 byte. Restituisce false se il disco non risponde o dà errore.
pub fn read_sector(lba: u32, buf: &mut [u8; 512]) -> bool {
    read_sector_on(false, lba, buf)
}

/// Bit di selezione del disco nel registro 0x1F6: master o slave.
fn drive(slave: bool) -> u8 {
    if slave { 0xF0 } else { 0xE0 }
}

/// Come `read_sector`, sul disco master o slave del canale primario.
pub fn read_sector_on(slave: bool, lba: u32, buf: &mut [u8; 512]) -> bool {
    unsafe {
        if !wait(false) {
            return false;
        }
        outb(0x1F6, drive(slave) | ((lba >> 24) as u8 & 0x0F));
        outb(0x1F2, 1);
        outb(0x1F3, lba as u8);
        outb(0x1F4, (lba >> 8) as u8);
        outb(0x1F5, (lba >> 16) as u8);
        outb(STATUS, 0x20); // comando: READ SECTORS
        if !wait(true) {
            return false;
        }
        for i in 0..256 {
            let w = inw(DATA);
            buf[2 * i] = w as u8;
            buf[2 * i + 1] = (w >> 8) as u8;
        }
        true
    }
}

/// Scrive un settore da 512 byte (PIO, WRITE SECTORS) e svuota la cache del disco.
pub fn write_sector(lba: u32, buf: &[u8; 512]) -> bool {
    write_sector_on(false, lba, buf)
}

/// Come `write_sector`, sul disco master o slave del canale primario.
pub fn write_sector_on(slave: bool, lba: u32, buf: &[u8; 512]) -> bool {
    unsafe {
        if !wait(false) {
            return false;
        }
        outb(0x1F6, drive(slave) | ((lba >> 24) as u8 & 0x0F));
        outb(0x1F2, 1);
        outb(0x1F3, lba as u8);
        outb(0x1F4, (lba >> 8) as u8);
        outb(0x1F5, (lba >> 16) as u8);
        outb(STATUS, 0x30); // comando: WRITE SECTORS
        if !wait(true) {
            return false;
        }
        for i in 0..256 {
            outw(DATA, u16::from_le_bytes([buf[2 * i], buf[2 * i + 1]]));
        }
        outb(STATUS, 0xE7); // FLUSH CACHE
        wait(false)
    }
}

/// Dati di IDENTIFY DEVICE utili al file system.
pub struct Identify {
    /// Settori LBA28.
    pub sectors: u32,
    /// Disco rotante (parola 217: 1 = SSD, 0 = non dichiarato, altro = giri al minuto).
    pub rotational: bool,
}

/// IDENTIFY: numero di settori LBA28 del disco, `None` se assente.
pub fn sectors(slave: bool) -> Option<u32> {
    identify(slave).map(|i| i.sectors)
}

/// IDENTIFY DEVICE completo, `None` se il disco non c'è.
pub fn identify(slave: bool) -> Option<Identify> {
    unsafe {
        outb(0x1F6, if slave { 0xB0 } else { 0xA0 });
        for _ in 0..4 {
            inb(STATUS); // circa 400 ns dopo la selezione
        }
        outb(0x1F2, 0);
        outb(0x1F3, 0);
        outb(0x1F4, 0);
        outb(0x1F5, 0);
        outb(STATUS, 0xEC);
        let s = inb(STATUS);
        if s == 0 || s == 0xFF {
            return None;
        }
        if !wait(true) {
            return None;
        }
        let mut id = [0u16; 256];
        for w in id.iter_mut() {
            *w = inw(DATA);
        }
        let n = id[60] as u32 | (id[61] as u32) << 16;
        let rot = id[217];
        if n == 0 { None } else { Some(Identify { sectors: n, rotational: rot > 1 && rot != 0xFFFF }) }
    }
}

/// Attende che il disco non sia occupato; con `drq` attende anche i dati pronti.
unsafe fn wait(drq: bool) -> bool {
    for _ in 0..100_000 {
        let s = inb(STATUS);
        if s == 0xFF {
            return false; // nessun disco sul bus (UTM/AHCI): niente attesa
        }
        if s & 0x80 == 0 {
            if s & 0x21 != 0 {
                return false; // ERR o DF
            }
            if !drq || s & 0x08 != 0 {
                return true;
            }
        }
    }
    false
}
