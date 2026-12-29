//! Carica un `bzImage` di Linux nella memoria dell'ospite e prepara il processore virtuale
//! (protocollo di avvio a 64 bit, `Documentation/arch/x86/boot.rst`).
use crate::abi::*;
use crate::iso::Avvio;
use crate::Disco;

const GDT: usize = 0x500;
const PARAMETRI: usize = 0x1_0000;
const RIGA: usize = 0x2_0000;
const PAGINE: usize = 0x3_0000; // PML4, PDPT, 4 PD
const PREFERITO: u64 = 0x100_0000;

fn u(b: &[u8], a: usize, n: usize) -> u64 {
    b.get(a..a + n).map_or(0, |x| x.iter().rev().fold(0, |v, &b| v << 8 | u64::from(b)))
}

fn metti(ram: &mut [u8], a: usize, v: u64, n: usize) {
    ram[a..a + n].copy_from_slice(&v.to_le_bytes()[..n]);
}

/// Il kernel aggiunge questo a ciò che chiede l'immagine: la console è la seriale, niente ACPI né APIC.
const NOSTRA: &[u8] = b"console=ttyS0 console=tty0 acpi=off noapic nolapic nokaslr reboot=k panic=-1 ";

/// `ram` è tutta la memoria dell'ospite, a zero; kernel e initrd vengono dal `disco`. Torna lo stato da
/// cui partire.
pub fn linux(ram: &mut [u8], disco: &mut dyn Disco, avvio: &Avvio) -> Result<Stato, &'static str> {
    const TRONCO: &str = "immagine troncata";
    // Intestazione del kernel: sta nei primi 4 KB.
    let mut kernel = [0u8; 4096];
    if avvio.kernel.lungo < 4096 || !disco.leggi(avvio.kernel.da, &mut kernel) {
        return Err(TRONCO);
    }
    let kernel = &kernel[..];
    if u(kernel, 0x202, 4) != 0x5372_6448 || u(kernel, 0x206, 2) < 0x20C || u(kernel, 0x236, 2) & 1 == 0 {
        return Err("non è un kernel Linux a 64 bit");
    }
    if ram.len() < 64 << 20 || ram.len() > 3 << 30 {
        return Err("memoria da 64 MB a 3 GB");
    }
    let setup = match u(kernel, 0x1F1, 1) {
        0 => 4,
        n => n,
    };
    let inizio = (setup + 1) * 512;
    let corpo = avvio.kernel.lungo.checked_sub(inizio).ok_or(TRONCO)?;
    let dove = match u(kernel, 0x258, 8) {
        0 => PREFERITO,
        a => a,
    };
    let fine = dove.checked_add(u(kernel, 0x260, 4).max(corpo)).ok_or("kernel troppo grande")?;
    // L'initrd in cima, a pagina intera, sopra il kernel.
    let fb = ram.len() - FB_SPAZIO;
    let cima = (fb as u64).min(u(kernel, 0x22C, 4) + 1);
    let rd = cima.saturating_sub(avvio.initrd.lungo) & !0xFFF;
    if dove < 0x10_0000 || fine > rd {
        return Err("memoria dell'ospite troppo piccola");
    }
    let (dove, rd, quanto) = (dove as usize, rd as usize, avvio.initrd.lungo as usize);
    if !disco.leggi(avvio.kernel.da + inizio, &mut ram[dove..dove + corpo as usize]) || !disco.leggi(avvio.initrd.da, &mut ram[rd..rd + quanto]) {
        return Err(TRONCO);
    }
    let max = (u(kernel, 0x238, 4) as usize).min(PAGINE - RIGA - 1);
    let mut n = 0;
    for (&b, dst) in NOSTRA.iter().chain(avvio.riga()).take(max).zip(&mut ram[RIGA..]) {
        *dst = b;
        n += 1;
    }
    ram[RIGA + n] = 0;

    // boot_params: l'intestazione del kernel com'è, poi quello che scrive chi carica.
    let testa = 0x202 + usize::from(kernel[0x201]);
    let testa = kernel.get(0x1F1..testa).ok_or("intestazione troncata")?;
    ram[PARAMETRI + 0x1F1..PARAMETRI + 0x1F1 + testa.len()].copy_from_slice(testa);
    let p = PARAMETRI;
    metti(ram, p + 0x210, 0xFF, 1); // type_of_loader
    metti(ram, p + 0x218, rd as u64, 4);
    metti(ram, p + 0x21C, quanto as u64, 4);
    metti(ram, p + 0x228, RIGA as u64, 4);
    // `screen_info`: un framebuffer VESA lineare a 32 bit, rosso in alto.
    metti(ram, p + 0x0F, 0x23, 1);
    for (a, v) in [(0x12, FB_W as u64), (0x14, FB_H as u64), (0x16, 32), (0x24, 4 * FB_W as u64), (0x10, 16)] {
        metti(ram, p + a, v, 2);
    }
    metti(ram, p + 0x18, fb as u64, 4);
    metti(ram, p + 0x1C, (FB_SPAZIO >> 16) as u64, 4);
    for (i, v) in [8u64, 16, 8, 8, 8, 0, 8, 24].into_iter().enumerate() {
        metti(ram, p + 0x26 + i, v, 1);
    }
    // Mappa della memoria: sotto 640 KB e da 1 MB allo schermo, che resta fuori.
    let voci = [(0u64, 0x9_FC00u64), (0x10_0000, fb as u64 - 0x10_0000)];
    metti(ram, p + 0x1E8, voci.len() as u64, 1);
    for (i, (base, quanto)) in voci.into_iter().enumerate() {
        let a = p + 0x2D0 + i * 20;
        metti(ram, a, base, 8);
        metti(ram, a + 8, quanto, 8);
        metti(ram, a + 16, 1, 4);
    }

    // Identità sui primi 4 GB a pagine da 2 MB.
    metti(ram, PAGINE, PAGINE as u64 + 0x1003, 8);
    for g in 0..4 {
        metti(ram, PAGINE + 0x1000 + g * 8, (PAGINE + 0x2000 + g * 0x1000) as u64 | 3, 8);
    }
    for i in 0..4 * 512 {
        metti(ram, PAGINE + 0x2000 + i * 8, (i as u64) << 21 | 0x83, 8);
    }
    metti(ram, GDT + 0x10, 0x00AF_9B00_0000_FFFF, 8);
    metti(ram, GDT + 0x18, 0x00CF_9300_0000_FFFF, 8);

    let mut s = Stato { rip: dove as u64 + 0x200, rflags: 2, cr0: 0x8000_0011, cr3: PAGINE as u64, cr4: 0x20, efer: 0x500, pat: 0x0007_0406_0007_0406, ..Stato::default() };
    s.r[RSI] = PARAMETRI as u64;
    s.r[RSP] = PARAMETRI as u64;
    let dati = Seg { sel: 0x18, attr: 0xC93, limite: u32::MAX, base: 0 };
    s.seg = [dati; 10];
    s.seg[CS] = Seg { sel: 0x10, attr: 0xA9B, ..dati };
    s.seg[GDTR] = Seg { limite: 0x1F, base: GDT as u64, ..Seg::default() };
    s.seg[IDTR] = Seg::default();
    s.seg[LDTR] = Seg { attr: 0x82, ..Seg::default() };
    s.seg[TR] = Seg { attr: 0x8B, limite: 0x67, ..Seg::default() };
    Ok(s)
}
