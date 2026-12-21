//! Paging PAE con NX: 0..4 GB in identità. Primi 2 MB in pagine da 4 KB (kernel con W^X,
//! pagina 0 assente per prendere i puntatori nulli), il resto in pagine da 2 MB RW e NX.
use core::arch::asm;

const P: u64 = 1;
const RW: u64 = 2;
const PS: u64 = 1 << 7;
const NX: u64 = 1 << 63;

#[repr(C, align(4096))]
struct Tables {
    pdpt: [u64; 4],
    _pad: [u64; 508],
    pd: [[u64; 512]; 4],
    pt: [u64; 512],
}

static mut T: Tables = Tables { pdpt: [0; 4], _pad: [0; 508], pd: [[0; 512]; 4], pt: [0; 512] };

extern "C" {
    static __text_end: u8;
    static __rodata_end: u8;
}

pub fn init() {
    let text_end = unsafe { &__text_end as *const u8 as u64 };
    let ro_end = unsafe { &__rodata_end as *const u8 as u64 };
    let t = unsafe { &mut *core::ptr::addr_of_mut!(T) };
    for (i, e) in t.pt.iter_mut().enumerate().skip(1) {
        let a = i as u64 * 4096;
        *e = a | P | if (0x100000..text_end).contains(&a) {
            0 // testo: sola lettura, eseguibile
        } else if (text_end..ro_end).contains(&a) {
            NX
        } else {
            RW | NX
        };
    }
    for g in 0..4 {
        for (i, e) in t.pd[g].iter_mut().enumerate() {
            *e = ((g * 512 + i) as u64) << 21 | P | RW | PS | NX;
        }
        t.pdpt[g] = t.pd[g].as_ptr() as u64 | P; // le voci PDPT in PAE non hanno RW/NX
    }
    t.pd[0][0] = t.pt.as_ptr() as u64 | P | RW;
    unsafe {
        asm!("rdmsr", "or eax, 0x800", "wrmsr", in("ecx") 0xC000_0080u32, out("eax") _, out("edx") _); // EFER.NXE
        asm!("mov cr3, {}", in(reg) t.pdpt.as_ptr());
        asm!("mov {0}, cr4", "or {0}, 0x20", "mov cr4, {0}", out(reg) _); // PAE
        asm!("mov {0}, cr0", "or {0}, 0x80010000", "mov cr0, {0}", out(reg) _); // PG + WP
    }
}
