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

/// IDENTIFY: numero di settori LBA28 del disco, `None` se assente.
pub fn sectors(slave: bool) -> Option<u32> {
    let id = identify(slave)?;
    let n = u16::from_le_bytes([id[120], id[121]]) as u32 | (u16::from_le_bytes([id[122], id[123]]) as u32) << 16;
    if n == 0 { None } else { Some(n) }
}

/// IDENTIFY DEVICE grezzo (512 byte), `None` se il disco è assente. Decodifica: `haiku_blk::ata`.
pub fn identify(slave: bool) -> Option<[u8; 512]> {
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
        let mut id = [0u8; 512];
        for i in 0..256 {
            let w = inw(DATA);
            id[2 * i] = w as u8;
            id[2 * i + 1] = (w >> 8) as u8;
        }
        Some(id)
    }
}

/// Attende che il disco non sia occupato; con `drq` attende anche i dati pronti. Un disco occupato si
/// aspetta circa 5 secondi (svuotare la cache può durare), uno che tace un decimo di secondo.
unsafe fn wait(drq: bool) -> bool {
    let mut left = 5_000_000;
    while left > 0 {
        let s = inb(STATUS);
        if s == 0xFF {
            return false; // nessun disco sul bus (UTM/AHCI): niente attesa
        }
        if s & 0x80 != 0 {
            left -= 1;
            continue;
        }
        if s & 0x21 != 0 {
            return false; // ERR o DF
        }
        if !drq || s & 0x08 != 0 {
            return true;
        }
        left -= 50;
    }
    false
}
