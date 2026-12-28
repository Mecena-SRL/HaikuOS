//! Le funzioni chieste dal driver. Le firme sono quelle delle intestazioni a licenza permissiva
//! distribuite col driver (`linux_osl.h`, `wl_export.h`).

use crate::fmt::{format, len, put, VaList};
use crate::Dev;
use alloc::alloc::{alloc, dealloc, Layout};
use alloc::boxed::Box;
use core::ffi::c_void;
use core::ptr::{addr_of_mut, null_mut};

static mut DEV: Option<Box<dyn Dev>> = None;
static mut MALLOCED: u32 = 0;

pub fn set_dev(d: Box<dyn Dev>) {
    // SAFETY: un filo solo, e prima di entrare nel driver.
    unsafe { *addr_of_mut!(DEV) = Some(d) };
}

fn dev() -> &'static mut dyn Dev {
    // SAFETY: un filo solo; il riferimento non sopravvive alla funzione che il driver ha chiamato.
    unsafe { (*addr_of_mut!(DEV)).as_deref_mut().expect("wlhost::attach") }
}

// --- memoria ---

/// Blocco con la misura davanti, allineato a 16.
unsafe fn block(size: usize) -> *mut u8 {
    let Ok(l) = Layout::from_size_align(size + 16, 16) else { return null_mut() };
    let p = alloc(l);
    if p.is_null() {
        return p;
    }
    p.write_bytes(0, size + 16);
    (p as *mut usize).write(size);
    p.add(16)
}

unsafe fn unblock(p: *mut u8) {
    if !p.is_null() {
        let b = p.sub(16);
        dealloc(b, Layout::from_size_align_unchecked((b as *const usize).read() + 16, 16));
    }
}

unsafe extern "C" fn osl_malloc(_: *mut c_void, size: u32) -> *mut u8 {
    let p = block(size as usize);
    if !p.is_null() {
        MALLOCED += size;
    }
    p
}

unsafe extern "C" fn osl_mfree(_: *mut c_void, p: *mut u8, size: u32) {
    MALLOCED = MALLOCED.saturating_sub(size);
    unblock(p);
}

unsafe extern "C" fn osl_malloced(_: *mut c_void) -> u32 {
    MALLOCED
}

unsafe extern "C" fn osl_memset(d: *mut u8, c: i32, n: usize) -> *mut u8 {
    core::ptr::write_bytes(d, c as u8, n);
    d
}

unsafe extern "C" fn osl_memcpy(d: *mut u8, s: *const u8, n: usize) -> *mut u8 {
    core::ptr::copy_nonoverlapping(s, d, n);
    d
}

unsafe extern "C" fn osl_memmove(d: *mut u8, s: *const u8, n: usize) -> *mut u8 {
    core::ptr::copy(s, d, n);
    d
}

unsafe extern "C" fn osl_memcmp(a: *const u8, b: *const u8, n: usize) -> i32 {
    core::slice::from_raw_parts(a, n).cmp(core::slice::from_raw_parts(b, n)) as i32
}

// --- stringhe ---

unsafe extern "C" fn osl_strlen(s: *const u8) -> i32 {
    len(s) as i32
}

unsafe extern "C" fn osl_strncmp(a: *const u8, b: *const u8, n: u32) -> i32 {
    for i in 0..n as usize {
        let (x, y) = (*a.add(i), *b.add(i));
        if x != y || x == 0 {
            return x as i32 - y as i32;
        }
    }
    0
}

unsafe extern "C" fn osl_strcmp(a: *const u8, b: *const u8) -> i32 {
    osl_strncmp(a, b, u32::MAX)
}

unsafe extern "C" fn osl_strcpy(d: *mut u8, s: *const u8) -> *mut u8 {
    osl_memcpy(d, s, len(s) + 1)
}

unsafe extern "C" fn osl_strncpy(d: *mut u8, s: *const u8, n: u32) -> *mut u8 {
    let mut end = false;
    for i in 0..n as usize {
        let c = if end { 0 } else { *s.add(i) };
        end |= c == 0;
        *d.add(i) = c;
    }
    d
}

unsafe extern "C" fn osl_strchr(s: *const u8, c: i32) -> *const u8 {
    (0..=len(s)).map(|i| s.add(i)).find(|&p| *p == c as u8).unwrap_or(core::ptr::null())
}

unsafe extern "C" fn osl_strrchr(s: *const u8, c: i32) -> *const u8 {
    (0..=len(s)).rev().map(|i| s.add(i)).find(|&p| *p == c as u8).unwrap_or(core::ptr::null())
}

extern "C" {
    fn wlhost_printf();
    fn wlhost_sprintf();
    fn wlhost_snprintf();
}

pub unsafe extern "C" fn vprintf(f: *const u8, va: *mut VaList) -> i32 {
    let t = format(f, &mut *va);
    dev().log(&t);
    t.len() as i32
}

pub unsafe extern "C" fn vsprintf(d: *mut u8, f: *const u8, va: *mut VaList) -> i32 {
    let t = format(f, &mut *va);
    put(d, usize::MAX, &t)
}

pub unsafe extern "C" fn vsnprintf(d: *mut u8, n: usize, f: *const u8, va: *mut VaList) -> i32 {
    let t = format(f, &mut *va);
    put(d, n, &t)
}

// --- tempo, PCI e registri ---

unsafe extern "C" fn osl_delay(us: u32) {
    let end = dev().now_us() + us as u64;
    while dev().now_us() < end {
        core::hint::spin_loop();
    }
}

/// In millisecondi.
unsafe extern "C" fn osl_sysuptime() -> u32 {
    (dev().now_us() / 1000) as u32
}

unsafe extern "C" fn osl_pci_read_config(_: *mut c_void, off: u32, size: u32) -> u32 {
    dev().cfg_read(off, size)
}

unsafe extern "C" fn osl_pci_write_config(_: *mut c_void, off: u32, size: u32, val: u32) {
    dev().cfg_write(off, size, val)
}

/// `osl_pci_bus`, `osl_pci_slot`, `wl_osl_pcie_rc`: un dispositivo solo, niente ponte.
unsafe extern "C" fn zero() -> u32 {
    0
}

unsafe extern "C" fn osl_pcmcia_read_attr(_: *mut c_void, _: u32, buf: *mut u8, size: i32) {
    buf.write_bytes(0, size.max(0) as usize);
}

unsafe extern "C" fn osl_pcmcia_write_attr(_: *mut c_void, _: u32, _: *const u8, _: i32) {}

unsafe extern "C" fn osl_readb(r: usize) -> u8 {
    dev().read(r, 1) as u8
}
unsafe extern "C" fn osl_readw(r: usize) -> u16 {
    dev().read(r, 2) as u16
}
unsafe extern "C" fn osl_readl(r: usize) -> u32 {
    dev().read(r, 4)
}
unsafe extern "C" fn osl_writeb(v: u8, r: usize) {
    dev().write(r, 1, v as u32)
}
unsafe extern "C" fn osl_writew(v: u16, r: usize) {
    dev().write(r, 2, v as u32)
}
unsafe extern "C" fn osl_writel(v: u32, r: usize) {
    dev().write(r, 4, v)
}

unsafe extern "C" fn osl_reg_map(pa: u32, size: u32) -> usize {
    dev().map(pa as u64, size)
}
unsafe extern "C" fn osl_reg_unmap(_: usize) {}

/// `osl_cached` e `osl_uncached`: la memoria DMA è già coerente.
unsafe extern "C" fn same(va: *mut c_void) -> *mut c_void {
    va
}

// --- file (NVRAM di prova su disco): non ce ne sono ---

unsafe extern "C" fn osl_os_open_image(_: *const u8) -> *mut c_void {
    null_mut()
}
unsafe extern "C" fn osl_os_get_image_block(_: *mut u8, _: i32, _: *mut c_void) -> i32 {
    0
}
unsafe extern "C" fn osl_os_close_image(_: *mut c_void) {}

// --- DMA ---

unsafe extern "C" fn osl_dma_alloc_consistent(_: *mut c_void, size: u32, bits: u16, got: *mut u32, pa: *mut u64) -> *mut u8 {
    // Il chiamante allinea da sé dentro il blocco: gli si dà il margine (le pagine lo sono già a 4096).
    let align = 1u32.checked_shl(bits as u32).unwrap_or(0);
    let size = if align > 4096 { size + align } else { size };
    *got = size;
    let Some((va, bus)) = dev().dma_alloc(size as usize) else { return null_mut() };
    va.write_bytes(0, size as usize);
    *pa = bus;
    va
}

unsafe extern "C" fn osl_dma_free_consistent(_: *mut c_void, va: *mut u8, size: u32, _: u64) {
    dev().dma_free(va, size as usize);
}

/// 1 = verso il dispositivo (`DMA_TX`). L'indirizzo torna a 32 bit: lo garantisce chi concede.
unsafe extern "C" fn osl_dma_map(_: *mut c_void, va: *mut u8, size: u32, dir: i32, _: *mut c_void, _: *mut c_void) -> u32 {
    u32::try_from(dev().dma_map(va, size as usize, dir == 1)).unwrap_or(0)
}

unsafe extern "C" fn osl_dma_unmap(_: *mut c_void, pa: u32, size: u32, dir: i32) {
    dev().dma_unmap(pa as u64, size as usize, dir == 1);
}

// --- pacchetti (il posto degli `sk_buff`: per il driver sono opachi) ---

const HEADROOM: usize = 256;

#[repr(C)]
struct Pkt {
    /// Area privata del driver (`OSL_PKTTAG_SZ`).
    tag: [u8; 32],
    next: *mut Pkt,
    link: *mut Pkt,
    buf: *mut u8,
    size: usize,
    head: usize,
    len: usize,
    prio: u32,
}

static mut ALLOCED: u32 = 0;

unsafe fn pkt_new(len: usize) -> *mut Pkt {
    let p = block(core::mem::size_of::<Pkt>()) as *mut Pkt;
    let buf = block(HEADROOM + len);
    if p.is_null() || buf.is_null() {
        unblock(p as *mut u8);
        unblock(buf);
        return null_mut();
    }
    (*p).buf = buf;
    (*p).size = HEADROOM + len;
    (*p).head = HEADROOM;
    (*p).len = len;
    ALLOCED += 1;
    p
}

unsafe extern "C" fn osl_pktget(_: *mut c_void, len: u32) -> *mut Pkt {
    pkt_new(len as usize)
}

/// Copia del primo pezzo, coi suoi dati.
unsafe extern "C" fn osl_pktdup(_: *mut c_void, p: *mut Pkt) -> *mut Pkt {
    let q = pkt_new((*p).size - HEADROOM);
    if !q.is_null() {
        core::ptr::copy_nonoverlapping((*p).buf, (*q).buf, (*p).size);
        (*q).head = (*p).head;
        (*q).len = (*p).len;
        (*q).prio = (*p).prio;
    }
    q
}

/// Libera tutta la catena.
unsafe extern "C" fn osl_pktfree(_: *mut c_void, mut p: *mut Pkt, _send: bool) {
    while !p.is_null() {
        let next = (*p).next;
        unblock((*p).buf);
        unblock(p as *mut u8);
        ALLOCED = ALLOCED.saturating_sub(1);
        p = next;
    }
}

unsafe extern "C" fn osl_pktalloced(_: *mut c_void) -> u32 {
    ALLOCED
}
unsafe extern "C" fn osl_pktdata(_: *mut c_void, p: *mut Pkt) -> *mut u8 {
    (*p).buf.add((*p).head)
}
unsafe extern "C" fn osl_pktlen(_: *mut c_void, p: *mut Pkt) -> u32 {
    (*p).len as u32
}
unsafe extern "C" fn osl_pktheadroom(_: *mut c_void, p: *mut Pkt) -> u32 {
    (*p).head as u32
}
unsafe extern "C" fn osl_pkttailroom(_: *mut c_void, p: *mut Pkt) -> u32 {
    ((*p).size - (*p).head - (*p).len) as u32
}
unsafe extern "C" fn osl_pktnext(_: *mut c_void, p: *mut Pkt) -> *mut Pkt {
    (*p).next
}
unsafe extern "C" fn osl_pktsetnext(p: *mut Pkt, x: *mut Pkt) {
    (*p).next = x;
}
unsafe extern "C" fn osl_pktlink(p: *mut Pkt) -> *mut Pkt {
    (*p).link
}
unsafe extern "C" fn osl_pktsetlink(p: *mut Pkt, x: *mut Pkt) {
    (*p).link = x;
}
unsafe extern "C" fn osl_pktsetlen(_: *mut c_void, p: *mut Pkt, len: u32) {
    (*p).len = (len as usize).min((*p).size - (*p).head);
}

/// Allunga davanti; fuori posto restituisce nullo invece di scrivere fuori.
unsafe extern "C" fn osl_pktpush(_: *mut c_void, p: *mut Pkt, n: i32) -> *mut u8 {
    let n = n.max(0) as usize;
    if n > (*p).head {
        return null_mut();
    }
    (*p).head -= n;
    (*p).len += n;
    (*p).buf.add((*p).head)
}

unsafe extern "C" fn osl_pktpull(_: *mut c_void, p: *mut Pkt, n: i32) -> *mut u8 {
    let n = n.max(0) as usize;
    if n > (*p).len {
        return null_mut();
    }
    (*p).head += n;
    (*p).len -= n;
    (*p).buf.add((*p).head)
}

unsafe extern "C" fn osl_pkttag(p: *mut Pkt) -> *mut Pkt {
    p // `tag` è il primo campo
}
unsafe extern "C" fn osl_pktprio(p: *mut Pkt) -> u32 {
    (*p).prio
}
unsafe extern "C" fn osl_pktsetprio(p: *mut Pkt, x: u32) {
    (*p).prio = x;
}
/// I dati non si condividono mai: `osl_pktdup` copia.
unsafe extern "C" fn osl_pktshared(_: *mut Pkt) -> bool {
    false
}

/// Tabella nome → indirizzo.
pub fn func(name: &str) -> Option<u64> {
    macro_rules! table {
        ($($f:ident)*, $($n:literal => $g:expr,)*) => {
            match name {
                $(stringify!($f) => Some($f as *const () as u64),)*
                $($n => Some($g as *const () as u64),)*
                _ => crate::wl::func(name),
            }
        };
    }
    table!(
        osl_malloc osl_mfree osl_malloced osl_memset osl_memcpy osl_memmove osl_memcmp osl_strlen osl_strncmp
        osl_strcmp osl_strcpy osl_strncpy osl_strchr osl_strrchr osl_delay osl_sysuptime osl_pci_read_config
        osl_pci_write_config osl_pcmcia_read_attr osl_pcmcia_write_attr osl_readb osl_readw osl_readl osl_writeb
        osl_writew osl_writel osl_reg_map osl_reg_unmap osl_os_open_image osl_os_get_image_block
        osl_os_close_image osl_dma_alloc_consistent osl_dma_free_consistent osl_dma_map osl_dma_unmap osl_pktget
        osl_pktdup osl_pktfree osl_pktalloced osl_pktdata osl_pktlen osl_pktheadroom osl_pkttailroom osl_pktnext
        osl_pktsetnext osl_pktlink osl_pktsetlink osl_pktsetlen osl_pktpush osl_pktpull osl_pkttag osl_pktprio
        osl_pktsetprio osl_pktshared,
        "osl_printf" => wlhost_printf,
        "osl_sprintf" => wlhost_sprintf,
        "osl_snprintf" => wlhost_snprintf,
        "osl_vsnprintf" => vsnprintf,
        "osl_uncached" => same,
        "osl_cached" => same,
        "osl_pci_bus" => zero,
        "osl_pci_slot" => zero,
    )
}
