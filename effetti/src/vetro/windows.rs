//! Windows: una finestra figlia col suo orologio.
use super::{passo, rotella, tocco, Tocco, PASSO_MS};
use clap_sys::{ext::gui::*, plugin::clap_plugin};
use core::ffi::{c_void, CStr};
use core::ptr::{null, null_mut};
use std::sync::OnceLock;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::*;
use windows_sys::Win32::UI::Controls::WM_MOUSELEAVE;
use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

pub const API: &CStr = CLAP_WINDOW_API_WIN32;
pub const PUNTI: bool = false;

pub struct Vetro {
    w: HWND,
    scoperto: bool,
}

/// La classe delle nostre finestre: una per copia di questo file, che nello stesso programma possono essere più d'una.
fn classe() -> (u16, HINSTANCE) {
    static C: OnceLock<(u16, usize)> = OnceLock::new();
    let (c, m) = *C.get_or_init(|| unsafe {
        let mut m: HMODULE = null_mut();
        GetModuleHandleExW(GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT, &C as *const _ as *const u16, &mut m);
        let nome: Vec<u16> = format!("HaikuVetro{:p}\0", &C).encode_utf16().collect();
        let c = WNDCLASSW { style: 0, lpfnWndProc: Some(messaggio), cbClsExtra: 0, cbWndExtra: 0, hInstance: m, hIcon: null_mut(), hCursor: LoadCursorW(null_mut(), IDC_ARROW), hbrBackground: null_mut(), lpszMenuName: null(), lpszClassName: nome.as_ptr() };
        (RegisterClassW(&c), m as usize)
    });
    (c, m as HINSTANCE)
}

unsafe extern "system" fn messaggio(w: HWND, m: u32, a: WPARAM, b: LPARAM) -> LRESULT {
    let p = GetWindowLongPtrW(w, GWLP_USERDATA) as *const clap_plugin;
    if p.is_null() {
        return DefWindowProcW(w, m, a, b);
    }
    let (x, y) = (b as i16 as i32, (b >> 16) as i16 as i32);
    match m {
        WM_TIMER => passo(p),
        WM_PAINT => {
            ValidateRect(w, null());
            if let Some(v) = super::aperta(p).and_then(|a| a.vetro.as_mut()) {
                v.scoperto = true;
            }
            passo(p);
        }
        WM_ERASEBKGND => return 1,
        WM_MOUSEMOVE => {
            // Va chiesto ogni volta di sapere quando la mano esce.
            TrackMouseEvent(&mut TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: w, dwHoverTime: 0 });
            tocco(p, Tocco::Passa(x, y));
        }
        WM_MOUSELEAVE => tocco(p, Tocco::Via),
        WM_LBUTTONDOWN => {
            SetCapture(w);
            tocco(p, Tocco::Giu(x, y));
        }
        WM_LBUTTONUP => {
            tocco(p, Tocco::Su);
            ReleaseCapture();
        }
        WM_MOUSEWHEEL => rotella(p, -(((a >> 16) as i16) as f64) / 120.0),
        _ => return DefWindowProcW(w, m, a, b),
    }
    0
}

impl Vetro {
    pub unsafe fn nuovo(sotto: &clap_window_handle, p: *const clap_plugin, (w, h): (i32, i32), _: f64) -> Option<Vetro> {
        let (c, m) = classe();
        let w = CreateWindowExW(0, c as usize as *const u16, null(), WS_CHILD | WS_VISIBLE | WS_CLIPSIBLINGS, 0, 0, w, h, sotto.win32 as HWND, null_mut(), m, null());
        if w.is_null() {
            return None;
        }
        SetWindowLongPtrW(w, GWLP_USERDATA, p as isize);
        SetTimer(w, 1, PASSO_MS, None);
        Some(Vetro { w, scoperto: true })
    }
    pub fn misura(&self) -> ((i32, i32), f64) {
        let mut r = RECT { left: 0, top: 0, right: 0, bottom: 0 };
        let d = unsafe {
            GetClientRect(self.w, &mut r);
            GetDpiForWindow(self.w)
        };
        ((r.right, r.bottom), if d == 0 { 1.0 } else { d as f64 / 96.0 })
    }
    pub fn grande(&mut self, w: i32, h: i32) {
        unsafe { SetWindowPos(self.w, null_mut(), 0, 0, w, h, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE) };
    }
    pub fn vedi(&self, si: bool) {
        unsafe { ShowWindow(self.w, if si { SW_SHOWNA } else { SW_HIDE }) };
    }
    pub fn scoperto(&mut self) -> bool {
        core::mem::take(&mut self.scoperto)
    }
    pub fn tocchi(&mut self) -> [Tocco; 0] {
        []
    }
    pub fn mostra(&mut self, px: &[u32], (w, h): (i32, i32)) {
        unsafe {
            let mut i: BITMAPINFO = core::mem::zeroed();
            // Alta meno: la prima riga è in cima.
            i.bmiHeader = BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, biCompression: BI_RGB, ..i.bmiHeader };
            let d = GetDC(self.w);
            SetDIBitsToDevice(d, 0, 0, w as u32, h as u32, 0, 0, 0, h as u32, px.as_ptr() as *const c_void, &i, DIB_RGB_COLORS);
            ReleaseDC(self.w, d);
        }
    }
}

impl Drop for Vetro {
    fn drop(&mut self) {
        unsafe {
            SetWindowLongPtrW(self.w, GWLP_USERDATA, 0);
            KillTimer(self.w, 1);
            DestroyWindow(self.w);
        }
    }
}
