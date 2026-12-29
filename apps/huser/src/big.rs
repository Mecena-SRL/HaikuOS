//! Quello che chiedono i programmi grandi (Qt, e chi è fatto come lui): il compositore, finestre fatte di soli punti, tocco,
//! avvisi della corrente, zone lette da fuori.
use crate::region::Rect;
use crate::*;

const NOT_HERE: i32 = 0x8007_0490u32 as i32;

w! {
    // Le finestre le compone la scrivania, sempre; vetro, ombre e colore del titolo sono i suoi.
    fn DwmIsCompositionEnabled(p: *mut i32) -> i32 { *p = 1; 0 }
    fn DwmEnableBlurBehindWindow(_h: Hwnd, _p: usize) -> i32 { 0 }
    fn DwmExtendFrameIntoClientArea(_h: Hwnd, _m: usize) -> i32 { 0 }
    fn DwmSetWindowAttribute(_h: Hwnd, _k: u32, _p: usize, _n: u32) -> i32 { 0 }
    /// 9: la cornice che si vede, che è la finestra; 14: se è nascosta.
    fn DwmGetWindowAttribute(h: Hwnd, k: u32, p: *mut Rect, _n: u32) -> i32 {
        match k {
            9 => { wnd::GetWindowRect(h, p); 0 }
            14 => { *(p as *mut u32) = 0; 0 }
            _ => 0x8007_0057u32 as i32,
        }
    }
    fn DwmGetColorizationColor(c: *mut u32, o: *mut i32) -> i32 { (*c, *o) = (0xFF00_0000 | dc::GetSysColor(13), 1); 0 }
    fn DwmDefWindowProc(_h: Hwnd, _m: u32, _w: usize, _l: isize, _r: usize) -> i32 { 0 }
    fn DwmFlush() -> i32 { 0 }

    fn SetLayeredWindowAttributes(_h: Hwnd, _c: u32, _a: u8, _f: u32) -> i32 { 1 }
    fn GetLayeredWindowAttributes(_h: Hwnd, _c: usize, _a: usize, _f: usize) -> i32 { 0 }
    /// La finestra è l'immagine che c'è in `src`, col suo posto e la sua misura.
    fn UpdateLayeredWindow(h: Hwnd, _d: usize, at: *const (i32, i32), size: *const (i32, i32), src: usize, from: *const (i32, i32), _key: u32, mix: *const u32, f: u32) -> i32 {
        let (p, z, o) = (at.as_ref(), size.as_ref(), from.as_ref().copied().unwrap_or_default());
        let (x, y) = p.copied().unwrap_or_default();
        let (w, t) = z.copied().unwrap_or_default();
        wnd::SetWindowPos(h, 0, x, y, w, t, 0x14 | (p.is_none() as u32) << 1 | z.is_none() as u32);
        if src != 0 {
            let mut r = Rect::default();
            wnd::GetClientRect(h, &mut r);
            let d = paint::GetWindowDC(h);
            if f & 2 != 0 && !mix.is_null() && *mix >> 24 == 1 {
                // Le nostre finestre non sono trasparenti: i bordi sfumati stanno sul bianco.
                dc::PatBlt(d, 0, 0, r.w(), r.h(), 0xFF_0062);
                dc::GdiAlphaBlend(d, 0, 0, r.w(), r.h(), src, o.0, o.1, r.w(), r.h(), 0x1FF_0000);
            } else {
                dc::BitBlt(d, 0, 0, r.w(), r.h(), src, o.0, o.1, 0xCC_0020);
            }
            paint::ReleaseDC(h, d);
        }
        1
    }
    /// `UPDATELAYEREDWINDOWINFO`: le stesse cose in fila.
    fn UpdateLayeredWindowIndirect(h: Hwnd, p: *const usize) -> i32 {
        let at = |i: usize| *p.add(i);
        UpdateLayeredWindow(h, at(1), at(2) as _, at(3) as _, at(4), at(5) as _, at(6) as u32, at(7) as _, at(8) as u32)
    }

    fn ChangeWindowMessageFilterEx(_h: Hwnd, _m: u32, _a: u32, _p: usize) -> i32 { 1 }
    fn ChangeWindowMessageFilter(_m: u32, _f: u32) -> i32 { 1 }
    fn RegisterTouchWindow(_h: Hwnd, _f: u32) -> i32 { 0 }
    fn UnregisterTouchWindow(_h: Hwnd) -> i32 { 1 }
    fn IsTouchWindow(_h: Hwnd, _f: usize) -> i32 { 0 }
    fn GetTouchInputInfo(_t: usize, _n: u32, _p: usize, _z: i32) -> i32 { 0 }
    fn CloseTouchInputHandle(_t: usize) -> i32 { 1 }
    fn RegisterPowerSettingNotification(_h: usize, _g: usize, _f: u32) -> usize { 1 }
    fn UnregisterPowerSettingNotification(_h: usize) -> i32 { 1 }
    fn IsHungAppWindow(_h: Hwnd) -> i32 { 0 }
    fn AttachThreadInput(_a: u32, _b: u32, _on: i32) -> i32 { 1 }
    fn GetKeyboardLayoutList(n: i32, p: *mut usize) -> i32 { if n > 0 && !p.is_null() { *p = msg::GetKeyboardLayout(0); } 1 }
    /// `CURSORINFO`: si vede, qual è, dov'è.
    fn GetCursorInfo(p: *mut u8) -> i32 {
        *(p.add(4) as *mut u32) = 1;
        *(p.add(8) as *mut usize) = wnd::GetCursor();
        wnd::GetCursorPos(p.add(8 + P) as _)
    }

    fn ImmGetCandidateListW(_c: usize, _i: u32, _p: usize, _n: u32) -> u32 { 0 }
    fn ImmGetIMEFileNameA(_k: usize, _p: usize, _n: u32) -> u32 { 0 }
    fn ImmSetCompositionStringW(_c: usize, _i: u32, _a: usize, _n: u32, _b: usize, _m: u32) -> i32 { 0 }


    /// `RGNDATA`: una testa di 32 byte coi conti e il contorno, poi i rettangoli.
    fn GetRegionData(h: usize, n: u32, to: *mut u8) -> u32 {
        let Some(r) = st(|s| s.region(h).map(|r| r.0.clone())) else { return 0 };
        let all = 32 + 16 * r.len() as u32;
        if to.is_null() { return all; }
        if n < all { return 0; }
        let b = r.iter().fold(Rect::default(), |a, r| a.or(r));
        (to as *mut [u32; 4]).write_unaligned([32, 1, r.len() as u32, all - 32]);
        (to.add(16) as *mut Rect).write_unaligned(b);
        r.iter().enumerate().for_each(|(i, r)| (to.add(32 + 16 * i) as *mut Rect).write_unaligned(*r));
        all
    }
    fn GetBitmapBits(h: usize, n: i32, to: *mut u8) -> i32 {
        st(|s| s.bitmap(h).map_or(0, |b| { let n = b.bytes().min(n.max(0) as usize); core::ptr::copy_nonoverlapping(b.bits, to, n); n as i32 }))
    }
    /// Solo dritto e a misura vera: chi gira o ingrandisce il testo può disegnarne le curve.
    fn SetWorldTransform(_h: usize, m: *const [f32; 6]) -> i32 { (m.is_null() || m.cast::<[f32; 4]>().read_unaligned() == [1.0, 0.0, 0.0, 1.0]) as i32 }

    /// Le figure degli avvisi e dei file, solo da disegnare.
    fn SHGetStockIconInfo(i: u32, f: u32, o: *mut C3<u32, usize, [i32; 2]>) -> i32 {
        if f & 0x100 != 0 { (*o).1 = res::STOCK | match i { 77 | 78 => 32515, 79 => 32516, 80 => 32513, 23 => 32514, 0 | 1 => 0x7E00, 3 | 4 => 0x7E01, 8 | 9 => 0x7E03, _ => 32512 }; }
        0
    }
    fn SHGetKnownFolderIDList(_g: usize, _f: u32, _t: usize, o: *mut usize) -> i32 { *o = 0; NOT_HERE }
    fn SHCreateItemFromIDList(_i: usize, _g: usize, o: *mut usize) -> i32 { *o = 0; NOT_HERE }
    fn Shell_NotifyIconGetRect(_p: usize, _r: usize) -> i32 { NOT_HERE }
}
