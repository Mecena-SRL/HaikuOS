//! Stampare (`gdi32`, `winspool`, `comdlg32`): la stampante è una sola, il sistema. Ogni pagina è un'immagine a 300 punti per
//! pollice su cui il programma disegna come su una finestra; finita, diventa la pagina di un PDF, che la scrivania apre in
//! Anteprima, pronto per la stampante vera. Quale, e se stamparlo, lo decide lì la persona: da qui non parte niente da solo.
use crate::dc::{stock, Bitmap, CreateCompatibleDC, Dc, Gdi};
use crate::*;
use alloc::boxed::Box;
use alloc::format;
use prisma::image::{encode, zlib::compress, Format};

pub const DPI: i32 = 300;
/// Righe nuove di una striscia, e quelle della prossima che copre anche lei: se no, a guardarle in piccolo, fra due si vede una riga chiara.
const STRIP: usize = 224;
const OVER: usize = 32;
const NAME: &str = "Stampa di HaikuOS";
/// Un PDF più grande non lo apre nemmeno Anteprima (`cushion/src/win.rs` ne tiene uno così).
const MOST: usize = 16 << 20;
/// I fogli: il numero di Windows, il nome, larghezza e altezza in decimi di millimetro. Il primo è quello solito.
const SHEETS: [(u16, &str, i32, i32); 5] = [(9, "A4", 2100, 2970), (8, "A3", 2970, 4200), (11, "A5", 1480, 2100), (1, "Letter", 2159, 2794), (5, "Legal", 2159, 3556)];

/// Quello che un contesto della stampante ha in più: il foglio in decimi di millimetro, il nome del lavoro, il PDF fin qui, dove
/// comincia ogni suo oggetto, quali sono le pagine, se sta stampando.
pub struct Paper { pub size: (i32, i32), name: String, pages: Vec<u8>, at: Vec<usize>, kids: Vec<usize>, on: bool }

impl Paper {
    fn dots(&self) -> (i32, i32) { ((self.size.0 * DPI + 127) / 254, (self.size.1 * DPI + 127) / 254) }
    pub fn caps(&self, i: i32) -> i32 {
        let (w, h) = self.dots();
        match i { 2 => 2, 4 => self.size.0 / 10, 6 => self.size.1 / 10, 8 | 110 | 118 => w, 10 | 111 | 117 => h, 88 | 90 => DPI, 12 => 24, 14 => 1, 24 => -1, 28 => 0x1FF, 30 | 32 => 0xFF, 34 => 0x7807, 36 => 1, 38 => 0x6E99, 40 | 42 => 36, 44 => 51, 120 => 255, _ => 0 }
    }
    fn new(size: (i32, i32)) -> Paper { Paper { size, name: String::new(), pages: b"%PDF-1.4\n".to_vec(), at: alloc::vec![0; 2], kids: Vec::new(), on: false } }
    /// L'oggetto `n` del PDF. Il primo dice dove sono le pagine, il secondo le elenca: si scrivono alla fine.
    fn object(&mut self, n: usize, head: &str, body: &[u8]) {
        self.at.resize(self.at.len().max(n), 0);
        self.at[n - 1] = self.pages.len();
        self.pages.extend(format!("{n} 0 obj\n<<{head}").bytes());
        if !body.is_empty() {
            self.pages.extend(format!("/Length {}>>\nstream\n", body.len()).bytes());
            self.pages.extend(body);
            self.pages.extend(b"\nendstream\nendobj\n");
        } else { self.pages.extend(b">>\nendobj\n"); }
    }
    /// La pagina disegnata in `b`: le sue strisce, dove vanno, e il foglio. A strisce, chi la stampa non la tiene mai tutta in memoria.
    unsafe fn page(&mut self, b: &Bitmap) {
        let (n, w, h) = (self.at.len(), b.w as usize, b.h as usize);
        let all = core::slice::from_raw_parts(b.bits as *const u32, w * h);
        // Un punto è 72/300 di punto tipografico: le strisce cadono giuste sui punti di chi stampa a 300 o a 600.
        let pt = |v: usize| format!("{}.{:02}", v * 24 / 100, v * 24 % 100);
        let (mut place, mut names, mut y, mut i) = (String::new(), String::new(), 0, 0);
        while y < h {
            // Si taglia fra due righe uguali: mai a metà di una scritta, se si può.
            let row = |y: usize| &all[y * w..(y + 1) * w];
            let t = if y + STRIP + OVER >= h { h - y } else { (STRIP / 2..=STRIP).rev().find(|t| row(y + t - 1) == row(y + t)).unwrap_or(STRIP) };
            let tall = (t + OVER).min(h - y);
            let px = &all[y * w..(y + tall) * w];
            let gray = px.iter().all(|p| p & 0xFF == p >> 8 & 0xFF && p & 0xFF == p >> 16 & 0xFF);
            let raw: Vec<u8> = if gray { px.iter().map(|p| *p as u8).collect() } else { px.iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8]).collect() };
            let (mut d, mut how, mut ink) = (compress(&raw, 1, false), "Flate", if gray { "Gray" } else { "RGB" });
            // Le foto così resterebbero enormi.
            if d.len() > 1 << 17 {
                let i = prisma::Image { w: b.w as u32, h: tall as u32, px: px.iter().map(|p| p | 0xFF00_0000).collect() };
                if let Ok(j) = encode(&i, Format::Jpeg, 90) { (d, how, ink) = (j, "DCT", "RGB"); }
            }
            self.object(n + i + 1, &format!("/Type/XObject/Subtype/Image/Width {}/Height {tall}/BitsPerComponent 8/ColorSpace/Device{ink}/Filter/{how}Decode", b.w), &d);
            place += &format!("q {} 0 0 {} 0 {} cm /P{i} Do Q\n", pt(w), pt(tall), pt(h - y - tall));
            y += t;
            names += &format!("/P{i} {} 0 R", n + i + 1);
            i += 1;
        }
        let n = self.at.len();
        self.object(n + 1, "", place.as_bytes());
        self.object(n + 2, &format!("/Type/Page/Parent 2 0 R/MediaBox[0 0 {} {}]/Resources<</XObject<<{names}>>>>/Contents {} 0 R", pt(w), pt(h), n + 1), &[]);
        self.kids.push(n + 2);
    }
    /// Il nome del lavoro, un a capo, e il PDF finito.
    fn done(mut self) -> Vec<u8> {
        let n = self.at.len();
        let kids: String = self.kids.iter().map(|i| format!("{i} 0 R ")).collect();
        self.object(1, "/Type/Catalog/Pages 2 0 R", &[]);
        self.object(2, &format!("/Type/Pages/Count {}/Kids[{kids}]", self.kids.len()), &[]);
        let from = self.pages.len();
        self.pages.extend(format!("xref\n0 {}\n0000000000 65535 f \n", n + 1).bytes());
        self.at.iter().for_each(|a| self.pages.extend(format!("{a:010} 00000 n \n").bytes()));
        self.pages.extend(format!("trailer\n<</Size {}/Root 1 0 R>>\nstartxref\n{from}\n%%EOF\n", n + 1).bytes());
        [self.name.as_bytes(), b"\n", &self.pages].concat()
    }
}

// ---- Com'è fatto il foglio: `DEVMODE` ----

/// Quanto è lunga una `DEVMODE`, e dove cominciano i suoi numeri dopo il nome della stampante.
fn long(wide: bool) -> (usize, usize) { if wide { (220, 64) } else { (156, 32) } }
/// I numeri corti di `DEVMODE` dal verso del foglio in poi, col segno che dice se ci sono.
const FIELDS: [u32; 13] = [1, 2, 4, 8, 0x10, 0x100, 0x200, 0x400, 0x800, 0x1000, 0x2000, 0x4000, 0x8000];
/// Una `DEVMODE` nostra, con quello che dice già `from` (0: niente).
unsafe fn mode(from: usize, wide: bool) -> Vec<u8> {
    let (n, o) = long(wide);
    let mut v = alloc::vec![0u8; n];
    v[o..o + 6].copy_from_slice(&[1, 4, 0, 1, n as u8, 0]);
    name(&mut v[..o], NAME, wide);
    let mut on = 0x3D03;
    let mut put = |i: usize, x: u16| v[o + 12 + 2 * i..][..2].copy_from_slice(&x.to_le_bytes());
    for (i, x) in [(0, 1), (1, SHEETS[0].0), (4, 100), (5, 1), (7, DPI as u16), (8, 2), (9, 1), (10, DPI as u16)] { put(i, x); }
    if from != 0 {
        let has = ((from + o + 8) as *const u32).read_unaligned();
        for (i, f) in FIELDS.into_iter().enumerate().filter(|f| has & f.1 != 0) {
            put(i, ((from + o + 12 + 2 * i) as *const u16).read_unaligned());
            on |= f;
        }
    }
    v[o + 8..o + 12].copy_from_slice(&on.to_le_bytes());
    v
}
/// Il foglio che vuole `m`, in decimi di millimetro.
unsafe fn sheet(m: usize, wide: bool) -> (i32, i32) {
    let (o, d) = (long(wide).1, mode(m, wide));
    let at = |i: usize| u16::from_le_bytes([d[o + 12 + 2 * i], d[o + 13 + 2 * i]]);
    let on = u32::from_le_bytes([d[o + 8], d[o + 9], d[o + 10], d[o + 11]]);
    let s = SHEETS.iter().find(|s| s.0 == at(1)).unwrap_or(&SHEETS[0]);
    let own = |f: u32, i: usize, v: i32| if on & f != 0 && (300..=6000).contains(&at(i)) { at(i) as i32 } else { v };
    let (w, h) = (own(8, 3, s.2), own(4, 2, s.3));
    if at(0) == 2 { (h, w) } else { (w, h) }
}
/// Mette `s` in `to`, che finisce con uno zero.
fn name(to: &mut [u8], s: &str, wide: bool) {
    let k = 1 + wide as usize;
    s.bytes().take(to.len() / k - 1).enumerate().for_each(|(i, b)| to[i * k] = b);
}

unsafe fn is(p: usize, wide: bool) -> bool { p != 0 && String::from_utf16_lossy(&comdlg::text(p, wide).0).eq_ignore_ascii_case(NAME) }
/// `CreateDC`: un contesto della stampante, se è lei.
pub unsafe fn context(driver: usize, device: usize, m: usize, wide: bool) -> usize {
    let h = CreateCompatibleDC(0);
    if is(device, wide) || is(driver, wide) {
        let p = Box::new(Paper::new(sheet(m, wide)));
        st(|s| s.dcs.get_mut(h).map(|d| d.paper = Some(p)));
    }
    h
}
unsafe fn paper<T>(h: usize, no: T, f: impl FnOnce(&mut Dc, &mut Paper) -> T) -> T {
    st(|s| {
        let Some(d) = s.dcs.get_mut(h) else { return no };
        let Some(mut p) = d.paper.take() else { return no };
        let r = f(d, &mut p);
        d.paper = Some(p);
        r
    })
}

/// Un pezzo delle strutture con cui `winspool` parla di una stampante: un testo, un numero, la sua `DEVMODE`, niente.
enum Bit { T(&'static str), N(u32), M, No }
/// `PRINTER_INFO_…` di grado `level` in `to`, coi testi in fondo. Dice in `need` quanto è lunga.
unsafe fn about(level: u32, to: usize, room: u32, need: *mut u32) -> i32 {
    use Bit::*;
    let v: &[Bit] = match level {
        1 => &[N(0x80_0000), T(NAME), T(NAME), T("")],
        2 => &[No, T(NAME), T(""), T("HAIKU:"), T(NAME), T(""), T(""), M, T(""), T("winprint"), T("RAW"), T(""), No, N(0x44), N(1), N(1), N(0), N(0), N(0), N(0), N(0)],
        4 => &[T(NAME), No, N(0x40)],
        5 => &[T(NAME), T("HAIKU:"), N(0x44), N(15000), N(45000)],
        8 | 9 => &[M],
        _ => { SetLastError(124); return 0; }
    };
    let (mut b, mut end, mut at) = (Vec::new(), Vec::new(), Vec::new());
    for x in v {
        if let N(n) = x { b.extend(n.to_le_bytes()); continue; }
        b.resize(b.len().next_multiple_of(P), 0);
        if !matches!(x, No) { at.push((b.len(), end.len())); }
        b.extend([0; P]);
        match x {
            T(s) => end.extend(s.encode_utf16().chain([0]).flat_map(u16::to_le_bytes)),
            M => end.extend(mode(0, true)),
            _ => {}
        }
        end.resize(end.len().next_multiple_of(8), 0);
    }
    b.resize(b.len().next_multiple_of(P), 0);
    let n = b.len();
    if !need.is_null() { *need = (n + end.len()) as u32; }
    if to == 0 || (room as usize) < n + end.len() { SetLastError(122); return 0; }
    for (p, e) in at { b[p..p + P].copy_from_slice(&(to + n + e).to_le_bytes()); }
    b.append(&mut end);
    core::ptr::copy_nonoverlapping(b.as_ptr(), to as *mut u8, b.len());
    1
}

/// `PRINTDLG` e `PRINTDLGEX`, che cominciano uguali: la stampante è una e la persona sceglie dopo, in Anteprima. Tutte le
/// pagine, una copia.
unsafe fn dialog(p: usize, wide: bool) {
    let f = p as *mut usize;
    let flags = (p + 5 * P) as *mut u32;
    if *f.add(2) == 0 { *f.add(2) = clip::block(&mode(0, wide)); }
    if *f.add(3) == 0 {
        // `DEVNAMES`: dove cominciano i tre nomi, in lettere.
        let k = 1 + wide as usize;
        let mut v = alloc::vec![0u8; 8 + 64 * k];
        for (i, (s, at)) in [("winspool", 0), (NAME, 16), ("HAIKU:", 48)].into_iter().enumerate() {
            v[2 * i] = (8 / k + at) as u8;
            name(&mut v[8 + at * k..], s, wide);
        }
        v[6] = 1;
        *f.add(3) = clip::block(&v);
    }
    if *flags & 0x300 != 0 {
        let n: Vec<u16> = NAME.encode_utf16().chain([0]).collect();
        *f.add(4) = context(0, n.as_ptr() as usize, 0, true);
        if wide { ResetDCW(*f.add(4), *f.add(2)); } else { ResetDCA(*f.add(4), *f.add(2)); }
    }
    *flags &= !0x33;
}

w! {
    fn CreateDCW(a: usize, b: usize, _c: usize, m: usize) -> usize { context(a, b, m, true) }
    fn CreateDCA(a: usize, b: usize, _c: usize, m: usize) -> usize { context(a, b, m, false) }
    fn CreateICW(a: usize, b: usize, _c: usize, m: usize) -> usize { context(a, b, m, true) }
    fn CreateICA(a: usize, b: usize, _c: usize, m: usize) -> usize { context(a, b, m, false) }
    fn ResetDCW(h: usize, m: usize) -> usize { let s = sheet(m, true); paper(h, 0, |_, p| { p.size = s; h }) }
    fn ResetDCA(h: usize, m: usize) -> usize { let s = sheet(m, false); paper(h, 0, |_, p| { p.size = s; h }) }

    fn StartDocW(h: usize, d: *const usize) -> i32 { start(h, *d.add(1), true) }
    fn StartDocA(h: usize, d: *const usize) -> i32 { start(h, *d.add(1), false) }
    fn StartPage(h: usize) -> i32 {
        let Some((w, t)) = paper(h, None, |_, p| p.on.then(|| p.dots())) else { return -1 };
        let Some(b) = Bitmap::new(w, t, 32, false, false) else { return -5 };
        core::ptr::write_bytes(b.bits, 0xFF, b.bytes());
        st(|s| { let b = s.gdi.add(Gdi::Bitmap(b)); s.dcs.get_mut(h).map(|d| d.bmp = b) });
        1
    }
    fn EndPage(h: usize) -> i32 {
        let Some(b) = leave(h) else { return -1 };
        paper(h, -1, |_, p| { p.page(&b); if p.pages.len() > MOST { -4 } else { 1 } })
    }
    fn EndDoc(h: usize) -> i32 {
        leave(h);
        let Some(p) = paper(h, None, |_, p| core::mem::replace(&mut p.on, false).then(|| core::mem::replace(p, Paper::new(p.size)))) else { return -1 };
        if p.kids.is_empty() { return 1; }
        let v = p.done();
        if HaikuWindow(0, 19, v.as_ptr() as usize, v.len()) != 0 { 1 } else { -1 }
    }
    fn AbortDoc(h: usize) -> i32 { leave(h); paper(h, -1, |_, p| { *p = Paper::new(p.size); 1 }) }
    fn SetAbortProc(h: usize, _f: usize) -> i32 { paper(h, -1, |_, _| 1) }
    /// Le domande di una volta alle stampanti: nessuna.
    fn Escape(_h: usize, _k: i32, _n: i32, _i: usize, _o: usize) -> i32 { 0 }
    fn ExtEscape(_h: usize, _k: i32, _n: i32, _i: usize, _m: i32, _o: usize) -> i32 { 0 }

    fn PrintDlgW(p: usize) -> i32 { dialog(p, true); 1 }
    fn PrintDlgA(p: usize) -> i32 { dialog(p, false); 1 }
    fn PrintDlgExW(p: usize) -> u32 { dialog(p, true); *((p + off(80, 52)) as *mut u32) = 1; *((p + off(132, 80)) as *mut u32) = 1; 0 }

    fn OpenPrinterW(n: usize, h: *mut usize, _d: usize) -> i32 {
        let ok = n == 0 || is(n, true);
        if ok { *h = 0x5052; } else { SetLastError(1801); }
        ok as i32
    }
    fn ClosePrinter(_h: usize) -> i32 { 1 }
    fn EnumPrintersW(_f: u32, _n: usize, level: u32, to: usize, room: u32, need: *mut u32, got: *mut u32) -> i32 { *got = about(level, to, room, need) as u32; *got as i32 }
    fn GetPrinterW(_h: usize, level: u32, to: usize, room: u32, need: *mut u32) -> i32 { about(level, to, room, need) }
    fn GetPrinterDriverW(_h: usize, _e: usize, _l: u32, _to: usize, _n: u32, need: *mut u32) -> i32 { *need = 0; SetLastError(1797); 0 }
    fn GetDefaultPrinterW(o: *mut u16, n: *mut u32) -> i32 {
        let v: Vec<u16> = NAME.encode_utf16().chain([0]).collect();
        let ok = !o.is_null() && *n as usize >= v.len();
        if ok { core::ptr::copy_nonoverlapping(v.as_ptr(), o, v.len()); } else { SetLastError(122); }
        *n = v.len() as u32;
        ok as i32
    }
    fn GetJobW(_h: usize, _j: u32, _l: u32, _to: usize, _n: u32, need: *mut u32) -> i32 { *need = 0; SetLastError(87); 0 }
    fn DocumentPropertiesW(_w: Hwnd, _h: usize, _n: usize, out: *mut u8, from: usize, how: u32) -> i32 {
        let v = mode(if how & 8 != 0 { from } else { 0 }, true);
        if how == 0 || out.is_null() { return v.len() as i32; }
        core::ptr::copy_nonoverlapping(v.as_ptr(), out, v.len());
        1
    }
    fn DeviceCapabilitiesW(_d: usize, _p: usize, k: u16, o: *mut u16, _m: usize) -> i32 {
        let n = SHEETS.len();
        let names = |v: &[&str], each: usize| v.iter().enumerate().for_each(|(i, s)| s.encode_utf16().chain([0]).enumerate().for_each(|(j, c)| *o.add(i * each + j) = c));
        let some = !o.is_null();
        match k {
            1 => 0x3D0F,
            2 => { if some { (0..n).for_each(|i| *o.add(i) = SHEETS[i].0); } n as i32 }
            3 => { if some { (0..n).for_each(|i| (o as *mut (i32, i32)).add(i).write_unaligned((SHEETS[i].2, SHEETS[i].3))); } n as i32 }
            4 => 300 | 300 << 16,
            5 => 6000 | 6000 << 16,
            6 => { if some { *o = 7; } 1 }
            7 | 22 => 0,
            8 => 220,
            10 => 0x401,
            12 => { if some { names(&["Automatico"], 24); } 1 }
            13 => { if some { (o as *mut (i32, i32)).write_unaligned((DPI, DPI)); } 1 }
            16 => { if some { names(&SHEETS.map(|s| s.1), 64); } n as i32 }
            17 => 90,
            18 | 32 => 1,
            _ => -1,
        }
    }
}
unsafe fn start(h: usize, title: usize, wide: bool) -> i32 {
    let t = if title == 0 { Vec::new() } else { comdlg::text(title, wide).0 };
    paper(h, -1, |_, p| {
        *p = Paper::new(p.size);
        (p.name, p.on) = (String::from_utf16_lossy(&t), true);
        1
    })
}
/// Toglie al contesto la pagina che aveva.
unsafe fn leave(h: usize) -> Option<Bitmap> {
    st(|s| {
        let none = stock(s, 21);
        let d = s.dcs.get_mut(h).filter(|d| d.paper.is_some() && d.bmp != none)?;
        let b = core::mem::replace(&mut d.bmp, none);
        if let Some(Gdi::Bitmap(b)) = s.gdi.remove(b) { Some(b) } else { None }
    })
}
