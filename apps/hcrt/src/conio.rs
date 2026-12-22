//! I tasti del Terminale uno per uno, senza aspettare Invio (`conio.h`).
use crate::*;
use core::sync::atomic::AtomicBool;

/// Il Terminale dà i tasti e non le righe. Torna alle righe chi ne legge una (`lines`).
static RAW: AtomicBool = AtomicBool::new(false);
/// Il secondo pezzo di una freccia, da dare alla prossima `_getch`.
static NEXT: AtomicU32 = AtomicU32::new(0);

unsafe fn raw() {
    if !RAW.swap(true, Ordering::Relaxed) { SetConsoleMode(4, 0x1F1); }
}
pub unsafe fn lines() {
    if RAW.swap(false, Ordering::Relaxed) { SetConsoleMode(4, 0x1F7); }
}
unsafe fn key() -> i32 {
    let (mut c, mut n) = (0u8, 0);
    if ReadFile(4, &mut c, 1, &mut n, 0) != 0 && n == 1 { c as i32 } else { -1 }
}

c! {
    fn _getch() -> i32 {
        match NEXT.swap(0, Ordering::Relaxed) { 0 => {} n => return n as i32 }
        raw();
        let c = key();
        // Le frecce: qui arrivano come `ESC [ A`, là sono 0xE0 e un numero.
        if c != 27 || WaitForSingleObject(4, 0) != 0 { return c; }
        key();
        NEXT.store(match key() as u8 { b'A' => 72, b'B' => 80, b'C' => 77, b'D' => 75, b'H' => 71, b'F' => 79, _ => return 27 }, Ordering::Relaxed);
        0xE0
    }
    fn _getche() -> i32 { let c = _getch(); _putch(c); c }
    fn _kbhit() -> i32 { raw(); (NEXT.load(Ordering::Relaxed) != 0 || WaitForSingleObject(4, 0) == 0) as i32 }
    fn _putch(c: i32) -> i32 { let mut n = 0; WriteFile(8, &(c as u8), 1, &mut n, 0); c }
    fn _cputs(s: *const u8) -> i32 { let (b, mut n) = (bytes(s), 0); WriteFile(8, b.as_ptr(), b.len() as u32, &mut n, 0) - 1 }
    fn getch() -> i32 { _getch() }
    fn getche() -> i32 { _getche() }
    fn kbhit() -> i32 { _kbhit() }
    fn putch(c: i32) -> i32 { _putch(c) }
    fn cputs(s: *const u8) -> i32 { _cputs(s) }
}
