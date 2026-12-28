//! Compila un piccolo oggetto con rustc, lo carica sotto i 2 GB e lo esegue davvero.
//! Con `WL_BLOB=/percorso/wlc_hybrid.o_shipped` carica anche il driver Broadcom (non sta nel repo).
#![cfg(all(target_os = "linux", target_arch = "x86_64"))]

use haiku_elfload::rel::{load, Import, Loaded};

extern "C" {
    fn mmap(a: *mut u8, len: usize, prot: i32, flags: i32, fd: i32, off: i64) -> *mut u8;
}

/// Memoria leggibile, scrivibile ed eseguibile sotto i 2 GB (solo per la prova).
fn low(len: usize) -> &'static mut [u8] {
    // PROT_READ|WRITE|EXEC, MAP_PRIVATE|ANONYMOUS|32BIT
    let p = unsafe { mmap(core::ptr::null_mut(), len, 7, 0x02 | 0x20 | 0x40, -1, 0) };
    assert!(p as isize > 0);
    unsafe { core::slice::from_raw_parts_mut(p, len) }
}

extern "C" fn raddoppia(x: u64) -> u64 {
    x * 2
}

const SRC: &str = r#"
#![no_std]
#![crate_type = "lib"]
extern "C" { fn raddoppia(x: u64) -> u64; static quanto: u32; }
static TAB: [u64; 3] = [5, 7, 11];
static mut CONTA: u64 = 0;
#[no_mangle]
pub unsafe extern "C" fn prova(i: usize) -> u64 {
    let c = core::ptr::addr_of_mut!(CONTA);
    c.write_volatile(c.read_volatile() + 1);
    raddoppia(core::ptr::read_volatile(TAB.as_ptr().add(i % 3))) + c.read_volatile()
        + core::ptr::read_volatile(core::ptr::addr_of!(quanto)) as u64
}
"#;

#[test]
fn oggetto_vero() {
    let dir = std::env::temp_dir().join(format!("haiku-rel-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("o.rs"), SRC).unwrap();
    let ok = std::process::Command::new("rustc")
        .args(["--emit=obj", "-Copt-level=2", "-Ccode-model=small", "-Crelocation-model=static", "-Cpanic=abort", "-o", "o.o", "o.rs"])
        .current_dir(&dir)
        .status()
        .unwrap();
    assert!(ok.success());
    let obj = std::fs::read(dir.join("o.o")).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();

    let mem = low(1 << 16);
    let base = mem.as_ptr() as u64;
    let l: Loaded = load(&obj, base, mem, |n| match n {
        "raddoppia" => Some(Import::Func(raddoppia as *const () as usize as u64)),
        "quanto" => Some(Import::Data(4)),
        _ => None,
    })
    .unwrap();
    assert!(l.code.end <= l.ro.start && l.ro.end <= l.rw.start);
    // La variabile importata sta nei dati: chi ospita la riempie.
    let q = (l.symbol("quanto").unwrap() - base) as usize;
    assert!(l.rw.contains(&q));
    mem[q..q + 4].copy_from_slice(&100u32.to_le_bytes());
    let f: extern "C" fn(usize) -> u64 = unsafe { core::mem::transmute(l.symbol("prova").unwrap() as usize) };
    assert_eq!(f(1), 14 + 1 + 100);
    assert_eq!(f(2), 22 + 2 + 100);
    // Un simbolo che nessuno dà ferma il caricamento; oggetti tronchi non fanno danni.
    assert!(load(&obj, base, mem, |_| None).is_err());
    for n in (0..obj.len()).step_by(7) {
        let _ = load(&obj[..n], base, mem, |_| Some(Import::Data(8)));
    }
}

#[test]
fn driver_broadcom() {
    let Ok(path) = std::env::var("WL_BLOB") else { return };
    let obj = std::fs::read(path).unwrap();
    let mem = low(16 << 20);
    let base = mem.as_ptr() as u64;
    let mut n = 0;
    let l = load(&obj, base, mem, |name| {
        n += 1;
        Some(if name == "g_assert_type" { Import::Data(4) } else { Import::Func(raddoppia as *const () as usize as u64) })
    })
    .unwrap();
    std::println!("import {n}, codice {:?}, costanti {:?}, dati {:?}", l.code, l.ro, l.rw);
    assert!(l.symbol("wlc_attach").is_some());
}
