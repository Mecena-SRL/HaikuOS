//! Quello che un gioco o un emulatore chiede prima di partire: gli schermi e i loro modi, i comandi di gioco, la scheda video.
//! Lo schermo è uno, coi punti della scrivania, e non cambia modo: chi vuole tutto lo schermo ha una finestra grande così.
//! Niente OpenGL e niente comandi di gioco, per ora: chi li cerca trova che non ce n'è, e disegna da sé.
use crate::comdlg::put;
use crate::*;

/// `DISPLAY_DEVICEW`, 840 byte, e `DEVMODEW`, 220: qui contano solo i posti dei campi.
unsafe fn put16(p: *mut u8, at: usize, t: &str) {
    t.encode_utf16().chain([0]).enumerate().for_each(|(i, c)| (p.add(at + 2 * i) as *mut u16).write_unaligned(c));
}
unsafe fn put32(p: *mut u8, at: usize, v: u32) {
    (p.add(at) as *mut u32).write_unaligned(v);
}

/// Un testo largo dentro a una struttura, fino allo zero.
fn letters(b: &[u8]) -> Vec<u16> { b.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|c| *c != 0).collect() }
w! {
    fn EnumDisplayDevicesW(dev: *const u16, i: u32, p: *mut u8, _f: u32) -> i32 {
        if i > 0 || p.is_null() { return 0; }
        core::ptr::write_bytes(p.add(4), 0, 836);
        // Senza nome la scheda, con il nome lo schermo che ci è attaccato.
        put16(p, 4, if dev.is_null() { "\\\\.\\DISPLAY1" } else { "\\\\.\\DISPLAY1\\Monitor0" });
        put16(p, 68, "HaikuOS");
        put32(p, 324, if dev.is_null() { 5 } else { 3 });
        1
    }
    fn EnumDisplaySettingsExW(_d: *const u16, i: u32, p: *mut u8, _f: u32) -> i32 {
        // 0 il primo e unico; -1 quello di adesso, -2 quello di sempre.
        if p.is_null() || i > 0 && i < u32::MAX - 1 { return 0; }
        let (w, h) = msg::screen();
        core::ptr::write_bytes(p.add(72), 0, 148);
        put16(p, 0, "HaikuOS");
        // Posto, verso, colori, misura, frequenza.
        put32(p, 72, 0x20 | 0x80 | 0x4_0000 | 0x8_0000 | 0x10_0000 | 0x40_0000);
        [(168, 32), (172, w as u32), (176, h as u32), (184, 60)].iter().for_each(|x| put32(p, x.0, x.1));
        1
    }
    fn EnumDisplaySettingsW(d: *const u16, i: u32, p: *mut u8) -> i32 { EnumDisplaySettingsExW(d, i, p, 0) }
    /// Va bene solo il modo che c'è già (-2: non si può).
    fn ChangeDisplaySettingsExW(_d: *const u16, m: *const u8, _h: Hwnd, _f: u32, _x: usize) -> i32 {
        let at = |o: usize| (m.add(o) as *const u32).read_unaligned() as i32;
        if m.is_null() || (at(172), at(176)) == msg::screen() { 0 } else { -2 }
    }
    fn ChangeDisplaySettingsW(m: *const u8, f: u32) -> i32 { ChangeDisplaySettingsExW(core::ptr::null(), m, 0, f, 0) }
    // Quelle strette: dove di là c'è un nome da 32 lettere, qui sono 32 byte, e il resto viene più avanti.
    fn EnumDisplayDevicesA(dev: *const u8, i: u32, p: *mut u8, f: u32) -> i32 {
        let mut b = [0u8; 840];
        if p.is_null() || EnumDisplayDevicesW(dev.cast(), i, b.as_mut_ptr(), f) == 0 { return 0; }
        core::ptr::write_bytes(p.add(4), 0, 420);
        for (from, to, n) in [(4, 4, 32), (68, 36, 128)] { put(&letters(&b[from..from + 2 * n]), p as usize + to, n, false); }
        core::ptr::copy_nonoverlapping(b.as_ptr().add(324), p.add(164), 4);
        1
    }
    fn EnumDisplaySettingsExA(_d: *const u8, i: u32, p: *mut u8, f: u32) -> i32 {
        let mut b = [0u8; 220];
        if p.is_null() || EnumDisplaySettingsExW(core::ptr::null(), i, b.as_mut_ptr(), f) == 0 { return 0; }
        put(&letters(&b[..64]), p as usize, 32, false);
        core::ptr::copy_nonoverlapping(b.as_ptr().add(72), p.add(40), 30);
        core::ptr::copy_nonoverlapping(b.as_ptr().add(166), p.add(102), 54);
        1
    }
    fn EnumDisplaySettingsA(d: *const u8, i: u32, p: *mut u8) -> i32 { EnumDisplaySettingsExA(d, i, p, 0) }
    fn ChangeDisplaySettingsExA(_d: *const u8, m: *const u8, h: Hwnd, f: u32, x: usize) -> i32 {
        let mut b = [0u8; 220];
        if !m.is_null() { core::ptr::copy_nonoverlapping(m.add(102), b.as_mut_ptr().add(166), 22); }
        ChangeDisplaySettingsExW(core::ptr::null(), if m.is_null() { core::ptr::null() } else { b.as_ptr() }, h, f, x)
    }
    fn ChangeDisplaySettingsA(m: *const u8, f: u32) -> i32 { ChangeDisplaySettingsExA(core::ptr::null(), m, 0, f, 0) }
    fn GetClipCursor(r: *mut Rect) -> i32 { let (w, h) = msg::screen(); *r = Rect::size(w, h); 1 }
    fn GetDeviceGammaRamp(_d: usize, _p: usize) -> i32 { 0 }
    fn SetDeviceGammaRamp(_d: usize, _p: usize) -> i32 { 0 }
    fn GetICMProfileW(_d: usize, _n: *mut u32, _p: *mut u16) -> i32 { 0 }

    // OpenGL: la finestra si apre come se ci fosse, ma il contesto no, finché non c'è quello del motore grafico.
    // Chi ha anche un disegnatore suo passa a quello.
    fn ChoosePixelFormat(_d: usize, _p: usize) -> i32 { 1 }
    fn DescribePixelFormat(_d: usize, _i: i32, n: u32, p: *mut u8) -> i32 {
        // 40 byte, versione 1, una finestra a due facce con 32 bit di colore, 24 di profondità e 8 di stampo.
        if !p.is_null() && n >= 40 {
            let v = core::slice::from_raw_parts_mut(p, 40);
            v.fill(0);
            v[..9 + 9].copy_from_slice(&[40, 0, 1, 0, 0x65, 0, 0, 0, 0, 32, 8, 16, 8, 8, 8, 0, 8, 24]);
            (v[23], v[24]) = (24, 8);
        }
        1
    }
    fn GetPixelFormat(_d: usize) -> i32 { 1 }
    fn SetPixelFormat(_d: usize, _i: i32, _p: usize) -> i32 { 1 }
    fn SwapBuffers(_d: usize) -> i32 { 0 }
    fn wglCreateContext(_d: usize) -> usize { SetLastError(2000); 0 }
    fn wglDeleteContext(_c: usize) -> i32 { 0 }
    fn wglMakeCurrent(_d: usize, c: usize) -> i32 { (c == 0) as i32 }
    fn wglShareLists(_a: usize, _b: usize) -> i32 { 0 }
    fn wglGetCurrentContext() -> usize { 0 }
    fn wglGetCurrentDC() -> usize { 0 }
    fn wglGetProcAddress(_n: usize) -> usize { 0 }

    // Tastiera e mouse arrivano dai messaggi di sempre: a chi li vuole grezzi si dice che non ce ne sono.
    fn GetRawInputDeviceList(_p: usize, n: *mut u32, _s: u32) -> u32 { *n = 0; 0 }
    fn GetRawInputDeviceInfoA(_h: usize, _c: u32, _p: usize, _n: *mut u32) -> u32 { u32::MAX }
    fn GetRawInputDeviceInfoW(_h: usize, _c: u32, _p: usize, _n: *mut u32) -> u32 { u32::MAX }
    fn GetRawInputData(_h: usize, _c: u32, _p: usize, _n: *mut u32, _s: u32) -> u32 { u32::MAX }
    fn RegisterRawInputDevices(_p: usize, _n: u32, _s: u32) -> i32 { SetLastError(87); 0 }
    fn RegisterDeviceNotificationW(_h: usize, _p: usize, _f: u32) -> usize { 1 }
    fn UnregisterDeviceNotification(_h: usize) -> i32 { 1 }
    fn SetupDiGetClassDevsA(_g: usize, _e: usize, _h: Hwnd, _f: u32) -> isize { SetLastError(259); -1 }
    fn SetupDiGetClassDevsW(_g: usize, _e: usize, _h: Hwnd, _f: u32) -> isize { SetLastError(259); -1 }
    fn SetupDiEnumDeviceInfo(_d: isize, _i: u32, _p: usize) -> i32 { SetLastError(259); 0 }
    fn SetupDiEnumDeviceInterfaces(_d: isize, _p: usize, _g: usize, _i: u32, _q: usize) -> i32 { SetLastError(259); 0 }
    fn SetupDiGetDeviceInterfaceDetailA(_d: isize, _p: usize, _q: usize, _n: u32, _w: usize, _x: usize) -> i32 { SetLastError(259); 0 }
    fn SetupDiGetDeviceRegistryPropertyA(_d: isize, _p: usize, _k: u32, _t: usize, _b: usize, _n: u32, _w: usize) -> i32 { SetLastError(259); 0 }
    fn SetupDiDestroyDeviceInfoList(_d: isize) -> i32 { 1 }
    fn CM_Locate_DevNodeA(_o: usize, _i: usize, _f: u32) -> u32 { 13 }
    fn CM_Get_Parent(_o: usize, _d: u32, _f: u32) -> u32 { 13 }
    fn CM_Get_Device_IDA(_d: u32, _b: usize, _n: u32, _f: u32) -> u32 { 13 }
}
