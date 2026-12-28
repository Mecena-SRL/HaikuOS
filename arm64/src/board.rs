//! La scheda su cui gira il kernel, dal device tree che il firmware passa in x0 (protocollo d'avvio
//! di Linux, docs/arm64-avvio.md). Con x0 vuoto (QEMU con l'ELF) si guarda all'inizio della RAM di QEMU
//! virt; senza device tree valgono gli indirizzi di quella macchina.
use core::ptr::{addr_of, addr_of_mut};

use haiku_mk::fdt::{self, Few, Gic, Uart, UartKind};
pub use haiku_mk::fdt::Board;

/// Dove QEMU virt lascia il device tree quando carica un ELF.
const VIRT_DTB: u64 = 0x4000_0000;
/// Un device tree più lungo non si legge.
const MAX_DTB: u64 = 2 << 20;

static mut BOARD: Board = Board::new();
static mut DTB: &[u8] = &[];

pub fn get() -> &'static Board {
    // SAFETY: scritta una volta da `init`, prima degli altri core.
    unsafe { &*addr_of!(BOARD) }
}

/// Il device tree intero; vuoto se non c'è.
pub fn dtb() -> &'static [u8] {
    // SAFETY: come sopra.
    unsafe { *addr_of!(DTB) }
}

/// Indirizzo e lunghezza del device tree. A MMU spenta: solo letture allineate.
fn find(x0: u64) -> Option<(u64, usize)> {
    [x0, VIRT_DTB].into_iter().filter(|a| *a != 0 && a % 8 == 0).find_map(|a| {
        // SAFETY: indirizzo dato dal firmware; si leggono i primi otto byte.
        let (magic, len) = unsafe { (core::ptr::read_volatile(a as *const u32), core::ptr::read_volatile((a + 4) as *const u32)) };
        let len = u32::from_be(len) as usize;
        (u32::from_be(magic) == fdt::MAGIC && len as u64 <= MAX_DTB).then_some((a, len))
    })
}

/// Trova la scheda e accende la MMU con la sua mappa. Restituisce (device tree letto, MMU accesa).
/// Sul core di avvio, a MMU spenta, prima di stampare.
pub fn init(x0: u64) -> (bool, bool) {
    let at = find(x0);
    // Prima una mappa di solo kernel e device tree: leggerlo bene vuole le cache e gli accessi
    // non allineati, e dove stanno i dispositivi lo dice lui.
    crate::mmu::early(at.map(|(a, n)| (a, n as u64)));
    // SAFETY: un core solo, nessuno ha ancora letto le due statiche; blob mappato da `early`.
    let read = unsafe {
        *addr_of_mut!(DTB) = at.map_or(&[], |(a, n)| core::slice::from_raw_parts(a as *const u8, n));
        let b = fdt::board(dtb());
        *addr_of_mut!(BOARD) = b.unwrap_or_else(virt);
        b.is_some()
    };
    let b = get();
    crate::timer::set_irq(b.timer);
    let on = crate::mmu::enable(b);
    crate::uart::init(b.uart);
    (read, on)
}

/// QEMU virt con 128 MB.
fn virt() -> Board {
    let mut b = Board::new();
    b.ram.push((0x4000_0000, 128 << 20));
    let mut cpu = Few::new((0, 0));
    cpu.push((0x0801_0000, 0x1_0000));
    b.gic = Some(Gic { v3: false, dist: (0x0800_0000, 0x1_0000), cpu, stride: 0 });
    b.uart = Some(Uart { kind: UartKind::Pl011, base: 0x0900_0000, irq: 33 });
    (0..32).for_each(|i| b.virtio.push(0x0a00_0000 + i * 0x200));
    b.fwcfg = Some(0x0902_0000);
    b
}

/// Una riga sul seriale: che scheda è.
pub fn report() {
    use crate::{put_dec, put_hex, puts};
    let b = get();
    puts("[ok] scheda: RAM da ");
    put_hex(b.ram[0].0);
    if let Some(g) = b.gic {
        puts(if g.v3 { ", GICv3 a " } else { ", GICv2 a " });
        put_hex(g.dist.0);
    }
    if let Some(u) = b.uart {
        puts(if u.kind == UartKind::Pl011 { ", seriale a " } else { ", seriale 16550 a " });
        put_hex(u.base);
        puts(" (interrupt ");
        put_dec(u.irq as u64);
        puts(")");
    }
    puts(", kernel a ");
    put_hex(crate::mmu::image());
    puts("\n");
}
