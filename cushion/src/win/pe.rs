//! Il caricatore: mette in memoria un `.exe` e le librerie che vuole, e collega le funzioni. Una libreria può
//! essere del programma (accanto all'`.exe`) o una delle nostre (`apps/hcrt`, `apps/huser`); quelle di sistema non sono
//! file: ogni loro funzione è un passaggio verso `win_fn`.
use super::image::{Image, Src};
use super::*;

/// La libreria C di Windows, scritta da noi: gira nel programma, non nel sistema.
#[cfg(target_arch = "x86_64")]
fn hcrt(small: bool) -> &'static [u8] {
    if small { haiku_sistema::grande!("../../../apps/bin/hcrt-i686.dll") } else { haiku_sistema::grande!("../../../apps/bin/hcrt-x86_64.dll") }
}
/// Finestre e disegno, anche questi nostri (`apps/huser`).
#[cfg(target_arch = "x86_64")]
fn huser(small: bool) -> &'static [u8] {
    if small { haiku_sistema::grande!("../../../apps/bin/huser-i686.dll") } else { haiku_sistema::grande!("../../../apps/bin/huser-x86_64.dll") }
}
#[cfg(not(target_arch = "x86_64"))]
fn hcrt(_: bool) -> &'static [u8] {
    &[]
}
#[cfg(not(target_arch = "x86_64"))]
fn huser(_: bool) -> &'static [u8] {
    &[]
}
/// Tetti: librerie che un programma può portarsi dietro, quante una dentro l'altra, funzioni collegate in tutto, sezioni
/// (le stesse di Windows). Il file lo scrive chiunque, e qui lavora il sistema.
pub(crate) const MODULES: usize = 1024;
/// Librerie coi dati per thread: i loro indirizzi stanno in una pagina, dopo il `TEB`.
const TLS: usize = 512;
const DEPTH: usize = 12;
const LINKS: usize = 1 << 17;
const SECTIONS: u64 = 96;
/// Macchina e forma di un programma a 32 bit.
const SMALL: (u64, u64) = (0x14C, 0x10B);

#[derive(Clone, Default)]
pub(crate) struct Module {
    /// Nome del file, minuscolo; vuoto se non si deve ritrovare (aperta solo per leggerla, o non partita).
    pub name: String,
    /// Il file, come lo vede il programma.
    pub path: String,
    /// Aperta solo per quello che contiene: icone, testi.
    pub data: bool,
    pub base: u64,
    pub len: u64,
    entry: u64,
    /// Sezioni: inizio, lunghezza, permessi.
    segs: Vec<(u64, u64, u8)>,
    exports: (u64, u64),
    imports: u64,
}

/// Legge dalla memoria con `f`, anche dove la pagina è ancora solo nel file.
fn see<T>(w: &World, mem: &mut Mem, f: impl Fn(&mut Mem) -> Result<T, i64>) -> Result<T, i64> {
    loop {
        match f(mem) {
            Err(mem::LATER) => {
                let a = mem.want;
                Image::bring(w, mem, a);
                if mem.file(a).is_some() {
                    return Err(ENOMEM);
                }
            }
            r => return r,
        }
    }
}

/// Vero se `dll` è una delle tante forme della libreria C di Microsoft.
fn is_crt(dll: &str) -> bool {
    ["api-ms-win-crt-", "msvcrt", "ucrtbase", "vcruntime"].iter().any(|p| dll.starts_with(p))
}

/// Vero se `dll` è una di quelle delle finestre e del disegno.
fn is_gui(dll: &str) -> bool {
    matches!(dll.split('.').next(), Some("user32" | "dwmapi" | "gdi32" | "msimg32" | "comctl32" | "comdlg32" | "imm32" | "uxtheme" | "gdiplus" | "oleacc" | "dwrite" | "riched32" | "riched20" | "msftedit"))
}

/// Il nome del nostro file che fa la libreria `dll`.
fn ours(dll: &str) -> Option<&'static str> {
    if is_crt(dll) { Some("hcrt.dll") } else if is_gui(dll) { Some("huser.dll") } else { None }
}

/// `Nome@8` → `Nome`: a 32 bit chi collega scrive anche quanti byte di argomenti ci sono.
fn plain(n: &str) -> &str {
    n.rsplit_once('@').filter(|(a, b)| !a.is_empty() && !b.is_empty() && b.bytes().all(|c| c.is_ascii_digit())).map_or(n, |x| x.0)
}

/// I controller di gioco: `xinput1_1` … `xinput1_4`, `xinput9_1_0`.
fn is_xinput(dll: &str) -> bool {
    dll.starts_with("xinput1_") || dll.starts_with("xinput9_")
}

/// Una libreria di sistema: niente file, solo funzioni nostre.
fn is_system(dll: &str) -> bool {
    const S: [&str; 74] = [
        "opengl32", "setupapi", "dsound", "kernel32", "kernelbase", "ntdll", "advapi32", "ws2_32", "wsock32", "mswsock",
        "dnsapi", "netapi32", "rpcrt4", "bcrypt", "bcryptprimitives", "ncrypt", "wintrust", "normaliz", "wtsapi32",
        "crypt32", "secur32", "winmm", "powrprof", "shell32", "shlwapi", "ole32", "userenv", "dbghelp", "psapi", "iphlpapi",
        "version", "oleaut32", "winspool", "oledlg", "propsys", "wininet", "bthprops", "cfgmgr32", "credui",
        "cryptui", "d2d1", "d3d11", "d3d12", "dcomp", "dhcpcsvc", "dxgi", "esent", "hid", "mf", "mfplat", "mfreadwrite", "mmdevapi",
        "ndfapi", "pdh", "tbs", "shcore", "shfolder", "mpr", "lz32", "sfc", "sfc_os", "sensapi", "imagehlp", "sspicli", "olepro32", "cryptbase", "uiautomationcore", "urlmon", "wer", "mfsensorgroup", "wevtapi", "winhttp", "winusb", "xinputuap",
    ];
    dll.starts_with("api-ms-win-") || is_xinput(dll) || dll.split('.').next().is_some_and(|d| S.contains(&d))
}

/// Quelle di sistema che in parte stanno con le finestre, nella nostra `huser`.
fn con_finestre(dll: &str) -> bool {
    ["shell32", "shcore", "ole32", "shlwapi", "winmm", "setupapi", "dsound", "opengl32", "winspool", "d2d1"].iter().any(|d| dll.starts_with(d))
}

/// Funzioni che i programmi chiamano per numero (`dll`, numero): quelle fisse da sempre.
pub(crate) fn by_number(dll: &str, ord: u64) -> Option<&'static str> {
    const WS: [&str; 23] = ["accept", "bind", "closesocket", "connect", "getpeername", "getsockname", "getsockopt", "htonl", "htons", "ioctlsocket", "inet_addr", "inet_ntoa", "listen", "ntohl", "ntohs", "recv", "recvfrom", "select", "send", "sendto", "setsockopt", "shutdown", "socket"];
    const AUT: [&str; 26] = ["SysAllocString", "SysReAllocString", "SysAllocStringLen", "SysReAllocStringLen", "SysFreeString", "SysStringLen", "VariantInit", "VariantClear", "VariantCopy", "VariantCopyInd", "VariantChangeType",
        "VariantTimeToDosDateTime", "DosDateTimeToVariantTime", "SafeArrayCreate", "SafeArrayDestroy", "SafeArrayGetDim", "SafeArrayGetElemsize", "SafeArrayGetUBound", "SafeArrayGetLBound", "SafeArrayLock", "SafeArrayUnlock",
        "SafeArrayAccessData", "SafeArrayUnaccessData", "SafeArrayGetElement", "SafeArrayPutElement", "SafeArrayCopy"];
    Some(match (dll.split('.').next()?, ord) {
        ("ws2_32" | "wsock32", 1..=23) => WS[ord as usize - 1],
        ("ws2_32" | "wsock32", _) => match ord {
            51 => "gethostbyaddr",
            52 => "gethostbyname",
            55 => "getservbyname",
            57 => "gethostname",
            111 => "WSAGetLastError",
            112 => "WSASetLastError",
            115 => "WSAStartup",
            116 => "WSACleanup",
            151 => "__WSAFDIsSet",
            _ => return None,
        },
        ("oleaut32", 2..=27) => AUT[ord as usize - 2],
        ("oleaut32", _) => match ord {
            33 => "RegisterActiveObject",
            35 => "GetActiveObject",
            40 => "SafeArrayRedim",
            77 => "SafeArrayGetVartype",
            114 => "VarBstrFromDate",
            147 => "VariantChangeTypeEx",
            148 => "SafeArrayPtrOfIndex",
            149 => "SysStringByteLen",
            150 => "SysAllocStringByteLen",
            161 => "LoadTypeLib",
            162 => "LoadRegTypeLib",
            163 => "RegisterTypeLib",
            183 => "LoadTypeLibEx",
            184 => "SystemTimeToVariantTime",
            185 => "VariantTimeToSystemTime",
            186 => "UnRegisterTypeLib",
            200 => "GetErrorInfo",
            201 => "SetErrorInfo",
            202 => "CreateErrorInfo",
            277 => "VarUI4FromStr",
            411 => "SafeArrayCreateVector",
            314 => "VarCmp",
            _ => return None,
        },
        ("shlwapi", 14) => "GetAcceptLanguagesW",
        ("shlwapi", 12) => "SHCreateMemStream",
        ("shlwapi", 176) => "IUnknown_QueryService",
        ("shlwapi", 219) => "QISearch",
        ("shlwapi", 437) => "IsOS",
        ("shell32", 2) => "SHChangeNotifyRegister",
        ("shell32", 4) => "SHChangeNotifyDeregister",
        ("shell32", 190) => "SHILCreateFromPath",
        ("mmdevapi", 17) => "ActivateAudioInterfaceAsync",
        ("winspool", 203) => "GetDefaultPrinterW",
        ("d2d1", 1) => "D2D1CreateFactory",
        ("d2d1", 2) => "D2D1MakeRotateMatrix",
        ("d3d12", 101) => "D3D12CreateDevice",
        ("comctl32", 6) => "CreateStatusWindowA",
        ("comctl32", 8) => "CreateMappedBitmap",
        ("comctl32", 16) => "CreateUpDownControl",
        ("comctl32", 17) => "InitCommonControls",
        // Questo è di `uxtheme`, che da noi sta nella stessa libreria.
        ("comctl32" | "uxtheme", 47) => "DrawThemeBackgroundEx",
        ("comctl32", 320..=340) => ["DSA_Create", "DSA_Destroy", "DSA_GetItem", "DSA_GetItemPtr", "DSA_InsertItem", "DSA_SetItem", "DSA_DeleteItem", "DSA_DeleteAllItems", "DPA_Create",
            "DPA_Destroy", "DPA_Grow", "DPA_Clone", "DPA_GetPtr", "DPA_GetPtrIndex", "DPA_InsertPtr", "DPA_SetPtr", "DPA_DeletePtr", "DPA_DeleteAllPtrs", "DPA_Sort", "DPA_Search", "DPA_CreateEx"][ord as usize - 320],
        ("comctl32", 385..=388) => ["DPA_EnumCallback", "DPA_DestroyCallback", "DSA_EnumCallback", "DSA_DestroyCallback"][ord as usize - 385],
        ("comctl32", 380) => "LoadIconMetric",
        ("comctl32", 381) => "LoadIconWithScaleDown",
        ("comctl32", 410) => "SetWindowSubclass",
        ("comctl32", 411) => "GetWindowSubclass",
        ("comctl32", 412) => "RemoveWindowSubclass",
        ("comctl32", 413) => "DefSubclassProc",
        ("shell32", 16..=57) => match ord {
            16 => "ILFindLastID",
            17 => "ILRemoveLastID",
            18 => "ILClone",
            21 => "ILIsEqual",
            25 => "ILCombine",
            28 => "SHILCreateFromPath",
            29 => "PathIsRootW",
            30 => "PathBuildRootW",
            31 => "PathFindExtensionW",
            32 => "PathAddBackslashW",
            33 => "PathRemoveBlanksW",
            34 => "PathFindFileNameW",
            35 => "PathRemoveFileSpecW",
            36 => "PathAppendW",
            37 => "PathCombineW",
            38 => "PathStripPathW",
            39 => "PathIsUNCW",
            40 => "PathIsRelativeW",
            45 => "PathFileExistsW",
            46 => "PathMatchSpecW",
            50 => "PathStripToRootW",
            52 => "PathGetArgsW",
            55 => "PathQuoteSpacesW",
            56 => "PathUnquoteSpacesW",
            57 => "PathGetDriveNumberW",
            _ => return None,
        },
        ("shell32", _) => match ord {
            62 => "PickIconDlg",
            71 => "Shell_GetImageLists",
            89 => "SHCloneSpecialIDList",
            100 => "SHRestricted",
            152 => "ILGetSize",
            153 => "ILGetNext",
            154 => "ILAppendID",
            155 => "ILFree",
            157 => "ILCreateFromPathW",
            162 => "SHSimpleIDListFromPath",
            165 => "SHCreateDirectory",
            175 => "SHGetSpecialFolderPathW",
            182 => "ShellMessageBoxW",
            183 => "ShellMessageBoxA",
            195 => "SHFree",
            196 => "SHAlloc",
            680 => "IsUserAnAdmin",
            727 => "SHGetImageList",
            _ => return None,
        },
        (d, _) if is_xinput(d) => match ord {
            2 => "XInputGetState",
            3 => "XInputSetState",
            4 => "XInputGetCapabilities",
            5 => "XInputEnable",
            7 => "XInputGetBatteryInformation",
            8 => "XInputGetKeystroke",
            100 => "XInputGetStateEx",
            _ => return None,
        },
        _ => return None,
    })
}

/// Vero se un programma può contare su `dll` (minuscolo): c'è già, o al suo posto ce n'è una nostra. O può partire anche senza
/// (il 3D e i filmati della scheda video): se la chiede da sé gli si dice che non c'è, e fa a meno.
pub fn known_dll(dll: &str) -> bool {
    is_crt(dll) || is_gui(dll) || is_system(dll) || matches!(dll, "d3d9.dll" | "d3d11.dll" | "dxgi.dll" | "dxva2.dll" | "evr.dll" | "mf.dll" | "mfplat.dll" | "mfreadwrite.dll")
}

/// `C:\X\Foo` → `foo.dll`.
fn dll_name(s: &str) -> String {
    let n = s.rsplit(['\\', '/']).next().unwrap_or(s).to_lowercase();
    if n.contains('.') { n } else { n + ".dll" }
}

/// La versione di Windows come sta nelle sue librerie (`VS_VERSIONINFO`), in inglese.
fn version() -> Vec<u8> {
    let part = |name: &str, value: Vec<u8>, inside: Vec<u8>| {
        let mut o = [vec![0; 6], wide(name)].concat();
        o.resize(o.len().next_multiple_of(4), 0);
        o.extend(&value);
        o.extend(inside);
        let head = pack(&[(o.len() as u64, 2), (value.len() as u64, 2)]);
        o[..4].copy_from_slice(&head);
        o
    };
    let (hi, lo) = (10 << 16, BUILD << 16);
    let lang = part("VarFileInfo", vec![], part("Translation", pack(&[(0x409, 2), (1200, 2)]), vec![]));
    part("VS_VERSION_INFO", pack(&[(0xFEEF_04BD, 4), (1 << 16, 4), (hi, 4), (lo, 4), (hi, 4), (lo, 4), (0x3F, 4), (0, 4), (0x4_0004, 4), (2, 4), (0, 8), (0, 4)]), lang)
}

impl Win {
    pub(crate) fn module(&self, name: &str) -> Option<&Module> {
        let n = dll_name(name);
        let n = ours(&n).unwrap_or(&n);
        self.modules.iter().find(|m| m.name == n)
    }

    /// Maniglia di una libreria già caricata, o di una di sistema.
    pub(crate) fn handle(&mut self, w: &World, mem: &mut Mem, name: &str) -> Option<u64> {
        let n = dll_name(name);
        // Se mezza sta in `huser`, e `huser` non c'è, non è caricata: chi la vuole la chieda (`load`).
        let pronta = is_system(&n) && (!con_finestre(&n) || self.modules.iter().any(|m| m.name == "huser.dll") || self.system.iter().any(|d| d.0 == n));
        self.module(name).map(|m| m.base).or_else(|| if pronta { self.system(w, mem, n).ok() } else { None })
    }

    /// Una libreria di sistema non è un file: ha una pagina sua, con la testata del programma e niente dentro. Così ognuna ha la
    /// sua maniglia, e una funzione chiesta per numero si sa di chi è.
    fn system(&mut self, w: &World, mem: &mut Mem, n: String) -> Result<u64, i64> {
        if let Some(d) = self.system.iter().find(|d| d.0 == n) {
            return Ok(d.1);
        }
        let mut h = see(w, mem, |m| m.get(self.base, 0x400))?;
        let dirs = le(&h, 60, 4) as usize + 24 + 80 + 4 * self.ptr as usize;
        h.get_mut(dirs..dirs + 128).ok_or(ENOEXEC)?.fill(0);
        // C'è una risorsa sola, la versione: qualcuno guarda lì che Windows è.
        let (v, mut r) = (version(), Vec::new());
        for (id, to) in [(16, 1 << 31 | 24), (1, 1 << 31 | 48), (1033, 72)] {
            r.extend(pack(&[(0, 8), (0, 4), (1 << 16, 4), (id, 4), (to, 4)]));
        }
        r.extend(pack(&[(0x400 + 88, 4), (v.len() as u64, 4), (0, 8)]));
        r.extend(v);
        h[dirs + 16..dirs + 24].copy_from_slice(&pack(&[(0x400, 4), (r.len() as u64, 4)]));
        h.extend(r);
        let at = mem.free(PAGE, mem.top)?;
        mem.map(at, PAGE, R | W)?;
        mem.write(at, &h)?;
        mem.protect(at, PAGE, R)?;
        self.system.push((n, at));
        Ok(at)
    }

    /// `LoadLibrary`: la libreria `name` e quelle che le servono. In `order` le nuove, prima chi serve agli altri: le avvia
    /// il programma. `data`: solo per leggerla. L'errore è quello di Windows; quello che si era già caricato torna indietro.
    pub(crate) fn load(&mut self, w: &World, mem: &mut Mem, cwd: u64, name: &str, data: bool, order: &mut Vec<usize>) -> Result<u64, u64> {
        let n = dll_name(name);
        if is_system(&n) {
            if con_finestre(&n) { self.need(w, mem, "user32.dll", order, 0).map_err(code)?; }
            return self.system(w, mem, n).map_err(code);
        }
        // Un percorso intero dice dov'è il file, e lì accanto stanno anche le sue librerie.
        let file = if name.contains(['\\', '/', ':']) && ours(&n).is_none() {
            // Se non è intero parte dalla cartella del programma, o da quella in cui è.
            let id = self.dirs.iter().chain([&cwd]).find_map(|&d| {
                let path = to_unix(w, d, name.trim_end_matches('.'));
                [path.clone(), path + ".dll"].iter().find_map(|p| Session::walk(w, d, p, true, 0).ok()).filter(|&i| w.files.stat(i).is_some_and(|s| s.what == What::File))
            });
            Some(id.ok_or(126u64)?)
        } else {
            None
        };
        let (was, tls, dirs) = (self.modules.len(), self.tls.len(), self.dirs.len());
        self.dirs.push(cwd);
        if let Some(f) = file {
            self.dirs.insert(0, w.files.parent(f));
        }
        let hit = match file.or_else(|| if data && ours(&n).is_none() { self.search(w, &n) } else { None }) {
            Some(f) => {
                let path = to_win(&Session::full(w, f));
                match self.modules.iter().position(|m| m.path == path && m.data == data) {
                    Some(i) => Ok(Some(i)),
                    None => self.bring(w, mem, Src::File(f), n, data, order, 0).map(Some),
                }
            }
            None => self.need(w, mem, &n, order, 0),
        };
        if file.is_some() {
            self.dirs.remove(0);
        }
        self.dirs.truncate(dirs);
        let e = match hit {
            Ok(Some(i)) => return Ok(self.modules[i].base),
            Ok(None) | Err(ENOENT) => 126,
            Err(ENOEXEC) => 193,
            Err(e) => code(e),
        };
        for m in self.modules.drain(was..) {
            let _ = mem.unmap(m.base, m.len);
        }
        self.tls.truncate(tls);
        order.clear();
        Err(e)
    }

    /// `FreeLibrary`: una aperta per leggerla se ne va davvero; le altre restano, perché il programma può averne ancora in
    /// giro gli indirizzi.
    pub(crate) fn free_lib(&mut self, mem: &mut Mem, base: u64) {
        if let Some(i) = self.modules.iter().position(|m| m.base == base && m.data) {
            let m = self.modules.remove(i);
            let _ = mem.unmap(m.base, m.len);
        }
    }

    /// Base e avvio (`DllMain`, 0 se non c'è) di ognuna, per `apps/hcrt`.
    pub(crate) fn starts(&self, order: &[usize]) -> Vec<u8> {
        order.iter().map(|&i| &self.modules[i]).flat_map(|m| pack(&[(m.base, self.ptr as usize), (if m.entry != 0 { m.base + m.entry } else { 0 }, self.ptr as usize)])).collect()
    }

    /// Il file `n` (minuscolo) nelle cartelle del programma.
    fn search(&self, w: &World, n: &str) -> Option<u64> {
        self.dirs.iter().find_map(|&d| w.files.child(d, n).or_else(|| w.files.list(d).into_iter().find(|x| x.0.to_lowercase() == n).map(|x| x.1)))
    }

    /// Mette in memoria i byte: tutto scrivibile finché `seal` non dà a ogni sezione i suoi permessi.
    fn place(&mut self, w: &World, mem: &mut Mem, src: Src, name: String, exe: bool, data: bool) -> Result<(usize, u64), i64> {
        let mut h = vec![0; src.size(w).min(PAGE) as usize];
        src.read(w, 0, &mut h);
        let get = |o: usize, n: usize| h.get(o..o + n).map(|b| le(b, 0, n)).ok_or(ENOEXEC);
        let pe = get(0x3C, 4)? as usize;
        let opt = pe + 24;
        // PE32, 386; o PE32+, AMD64. Le librerie sono come il programma.
        let p = self.ptr as usize;
        if get(pe, 4)? != 0x4550 || (get(pe + 4, 2)?, get(opt, 2)?) != if p == 4 { SMALL } else { (0x8664, 0x20B) } || self.modules.len() >= MODULES {
            return Err(ENOEXEC);
        }
        // Finestre (2) o console (3).
        if exe && !matches!(get(opt + 68, 2)?, 2 | 3) {
            return Err(ENOSYS);
        }
        let (entry, want, len, heads) = (get(opt + 16, 4)?, if p == 4 { get(opt + 28, 4)? } else { get(opt + 24, 8)? }, get(opt + 56, 4)?, get(opt + 60, 4)?);
        let dir = |i: usize| Ok::<_, i64>((get(opt + 80 + 4 * p + 8 * i, 4)?, get(opt + 84 + 4 * p + 8 * i, 4)?));
        let (exports, imports, relocs, tls) = (dir(0)?, dir(1)?.0, dir(5)?, dir(9)?.0);
        if len == 0 || len > 1 << 30 {
            return Err(ENOEXEC);
        }
        let len = mem::up(len).ok_or(ENOEXEC)?;
        let (mut parts, mut segs) = (vec![(0, (h.len() as u64).min(heads), 0)], vec![(0, heads.min(PAGE), R)]);
        let sections = opt + get(pe + 20, 2)? as usize;
        for i in 0..get(pe + 6, 2)?.min(SECTIONS) as usize {
            let s = sections + i * 40;
            let c = get(s + 36, 4)?;
            let (vlen, va, raw, off) = (get(s + 8, 4)?, get(s + 12, 4)?, get(s + 16, 4)?, get(s + 20, 4)?);
            // I collegatori più vecchi scrivono solo quanto è lunga nel file.
            let vlen = if vlen == 0 { raw } else { vlen };
            if vlen == 0 {
                continue;
            }
            let n = raw.min(vlen);
            if va % PAGE != 0 || va + vlen > len || n > 0 && off + n > src.size(w) {
                return Err(ENOEXEC);
            }
            parts.push((va, n, off));
            segs.push((va, vlen, ((c >> 29 & 1) * X as u64 | R as u64 | (c >> 31) * W as u64) as u8));
        }
        let image = match Image::found(&self.images, src, mem) {
            Some(i) => i,
            None => {
                let top = mem.top.min(1 << 39);
                let fits = want % PAGE == 0 && want.checked_add(len).is_some_and(|e| e <= top) && mem.is_free(want, len);
                // Senza elenco dei punti da correggere si sposta lo stesso, se non dice di averlo tolto (`RELOCS_STRIPPED`).
                let base = if fits { want } else if get(pe + 22, 2)? & 1 == 0 { mem.free(len, top)? } else { return Err(ENOEXEC) };
                let i = Rc::new(Image::new(w, src, (base, len, want), parts, relocs)?);
                self.images.borrow_mut().push(Rc::downgrade(&i));
                i
            }
        };
        let base = image.base;
        mem.map(base, len, R | W)?;
        mem.show(image, src.id());
        // Dati per thread (`__declspec(thread)`, `thread_local!`): ogni modulo ha un posto.
        if tls != 0 && !data {
            if self.tls.len() >= TLS {
                return Err(ENOEXEC);
            }
            Image::touch(w, mem, base + tls, 40);
            let t = mem.nums(base + tls, 5)?;
            let (start, end, index, zeros) = (t[0], t[1], t[2], t[4] & 0xFFFF_FFFF);
            let n = end.checked_sub(start).filter(|&n| n < 1 << 24).ok_or(ENOEXEC)?;
            // Chi fa nascere un thread li trova già qui.
            Image::touch(w, mem, index, 4);
            Image::touch(w, mem, start, n);
            mem.write(index, &(self.tls.len() as u32).to_le_bytes())?;
            self.tls.push((start, n, zeros.min(1 << 24)));
        }
        let path = match src {
            Src::File(f) => to_win(&Session::full(w, f)),
            Src::Own(_) => format!("C:\\Windows\\System32\\{name}"),
        };
        self.modules.push(Module { name, path, data, base, len, entry, segs, exports, imports });
        Ok((self.modules.len() - 1, get(opt + 72, p)?))
    }

    /// Indirizzo della funzione `name` (o del numero `ord`) che il modulo `m` offre.
    pub(crate) fn export(&mut self, w: &World, mem: &mut Mem, m: usize, name: &str, ord: u64, depth: u8) -> Result<Option<u64>, i64> {
        let (base, (dir, size)) = (self.modules[m].base, self.modules[m].exports);
        if dir == 0 || depth > 4 {
            return Ok(None);
        }
        // I nomi del C++ nella nostra libreria a 32 bit hanno un trattino in più, e niente dall'ultima «@»: chi la collega non li accetta interi.
        let name = &*match name.rsplit_once('@') {
            Some((n, _)) if self.ptr == 4 && name.starts_with('?') && self.modules[m].name == "hcrt.dll" => format!("_{n}"),
            _ => name.into(),
        };
        // Di solito nomi e indirizzi stanno tutti qui; per gli altri ci pensa `see`.
        Image::touch(w, mem, base + dir, size.min(1 << 20));
        let d = mem.get(base + dir, 40)?;
        let f = |o| le(&d, o, 4);
        let i = if name.is_empty() {
            ord.wrapping_sub(f(16))
        } else {
            // I nomi sono in ordine.
            let (mut lo, mut hi) = (0, f(24));
            loop {
                if lo >= hi {
                    return Ok(None);
                }
                let mid = (lo + hi) / 2;
                let at = see(w, mem, |m| m.u32(base + f(32) + 4 * mid))? as u64;
                match see(w, mem, |m| m.cstr(base + at, 512))?.as_slice().cmp(name.as_bytes()) {
                    core::cmp::Ordering::Less => lo = mid + 1,
                    core::cmp::Ordering::Greater => hi = mid,
                    core::cmp::Ordering::Equal => {
                        let b = see(w, mem, |m| m.get(base + f(36) + 2 * mid, 2))?;
                        break u16::from_le_bytes([b[0], b[1]]) as u64;
                    }
                }
            }
        };
        if i >= f(20) {
            return Ok(None);
        }
        let rva = see(w, mem, |m| m.u32(base + f(28) + 4 * i))? as u64;
        if !(dir..dir + size).contains(&rva) {
            return Ok((rva != 0).then_some(base + rva));
        }
        // Rimando a un'altra libreria: `KERNEL32.Sleep`.
        let to = String::from_utf8_lossy(&see(w, mem, |m| m.cstr(base + rva, 512))?).into_owned();
        let (dll, name) = to.rsplit_once('.').ok_or(ENOEXEC)?;
        let n = dll_name(&(dll.to_lowercase() + ".dll"));
        match self.modules.iter().position(|x| x.name == n) {
            Some(m) => self.export(w, mem, m, name, 0, depth + 1),
            None => self.stub(mem, name).map(Some),
        }
    }

    /// La libreria `dll`, caricata adesso se serve; `None`: è di sistema, o non si trova.
    fn need(&mut self, w: &World, mem: &mut Mem, dll: &str, order: &mut Vec<usize>, depth: usize) -> Result<Option<usize>, i64> {
        let mut n = dll_name(dll);
        let own = ours(&n);
        if let Some(o) = own {
            n = o.into();
        }
        if let Some(i) = self.modules.iter().position(|m| m.name == n) {
            return Ok(Some(i));
        }
        let src = match own {
            Some("hcrt.dll") => Src::Own(hcrt(self.ptr == 4)),
            Some(_) => Src::Own(huser(self.ptr == 4)),
            None if is_system(&n) => return Ok(None),
            None => match self.search(w, &n) {
                Some(f) => Src::File(f),
                None => return Ok(None),
            },
        };
        self.bring(w, mem, src, n, false, order, depth).map(Some)
    }

    /// In memoria e, se non è solo da leggere, collegata.
    fn bring(&mut self, w: &World, mem: &mut Mem, src: Src, n: String, data: bool, order: &mut Vec<usize>, depth: usize) -> Result<usize, i64> {
        let (i, _) = self.place(w, mem, src, if data { String::new() } else { n }, false, data)?;
        if data {
            mem.protect(self.modules[i].base, self.modules[i].len, R)?;
        } else {
            self.link(w, mem, i, order, depth)?;
        }
        Ok(i)
    }

    /// Collega le funzioni importate dal modulo `i` e ne chiude le pagine. In `order` prima chi serve agli altri.
    fn link(&mut self, w: &World, mem: &mut Mem, i: usize, order: &mut Vec<usize>, depth: usize) -> Result<(), i64> {
        if depth > DEPTH {
            return Err(ENOEXEC);
        }
        let (base, mut d, p) = (self.modules[i].base, self.modules[i].imports, self.ptr);
        while d != 0 {
            let e = see(w, mem, |m| m.get(base + d, 20))?;
            let (names, first) = (le(&e, 0, 4), le(&e, 16, 4));
            if first == 0 {
                break;
            }
            let dll = String::from_utf8_lossy(&see(w, mem, |m| m.cstr(base + le(&e, 12, 4), 256))?).into_owned();
            let from = self.need(w, mem, &dll, order, depth + 1)?;
            if con_finestre(&dll_name(&dll)) { self.system(w, mem, dll_name(&dll))?; }
            // A programma avviato, una libreria che manca è una risposta: chi la chiede sa farne a meno.
            if from.is_none() && self.peb != 0 && !is_system(&dll_name(&dll)) {
                return Err(ENOENT);
            }
            let own = ours(&dll_name(&dll)).is_some();
            self.links += 1;
            for k in 0.. {
                if self.links > LINKS {
                    return Err(ENOEXEC);
                }
                self.links += 1;
                let t = see(w, mem, |m| m.ptr(base + if names != 0 { names } else { first } + k * p))?;
                let number = t >> (8 * p - 1) != 0;
                if t == 0 {
                    break;
                }
                // Il numero di una libreria nostra non è quello di Windows: si passa dal nome.
                let known = if number { by_number(&dll.to_lowercase(), t & 0xFFFF) } else { None };
                let (name, ord) = if let Some(n) = known { (n.into(), 0) } else if number { (String::new(), t & 0xFFFF) } else { (String::from_utf8_lossy(&see(w, mem, |m| m.cstr(base + (t & 0x7FFF_FFFF) + 2, 512))?).into_owned(), 0) };
                let name = if p == 4 && (own || from.is_none()) { plain(&name).into() } else { name };
                // Di sistema, ma non la fa il kernel: forse la fa la nostra libreria C, come `k_Nome`.
                let ours = from.is_none() && !name.is_empty() && NAMES.binary_search(&&*name).is_err();
                let hit = match if ours { self.need(w, mem, "msvcrt.dll", order, depth + 1)? } else { from } {
                    // Quello che ha bisogno di finestre è nell'altra (`apps/huser/src/shell.rs`).
                    Some(m) if ours => match self.export(w, mem, m, &format!("k_{name}"), 0, 0)? {
                        None if con_finestre(&dll.to_lowercase()) => {
                            let g = self.need(w, mem, "user32.dll", order, depth + 1)?.ok_or(ENOEXEC)?;
                            self.export(w, mem, g, &name, 0, 0)?
                        }
                        r => r,
                    },
                    Some(_) if name.is_empty() && own => None,
                    Some(m) => match self.export(w, mem, m, &name, ord, 0)? {
                        // Quello che di finestre e disegno non facciamo risponde «no» da `apps/hcrt/src/poi.rs`.
                        None if own && is_gui(&dll_name(&dll)) => match self.need(w, mem, "msvcrt.dll", order, depth + 1)? {
                            Some(c) => self.export(w, mem, c, &format!("k_{name}"), 0, 0)?,
                            None => None,
                        },
                        r => r,
                    },
                    None => None,
                };
                let to = match hit {
                    Some(a) => a,
                    None if name.is_empty() => self.stub(mem, &format!("{dll} n. {ord}"))?,
                    None => self.stub(mem, &name)?,
                };
                Image::touch(w, mem, base + first + k * p, p);
                mem.write(base + first + k * p, &to.to_le_bytes()[..p as usize])?;
            }
            d += 20;
        }
        let m = &self.modules[i];
        mem.protect(m.base, m.len, R)?;
        for &(va, n, p) in &m.segs {
            mem.protect(m.base + va, mem::up(n).ok_or(ENOEXEC)?, p)?;
        }
        order.push(i);
        Ok(())
    }
}

impl Session {
    /// Un `.exe` pronto a partire, con le sue librerie.
    pub(crate) fn load_pe(&mut self, w: &mut World, exe: u64, path: &str, mut args: Vec<Vec<u8>>, env: Vec<Vec<u8>>, cmd: Option<&str>) -> Result<Loaded, i64> {
        let mut mem = Mem::default();
        (mem.stack, mem.top, mem.max) = (mem::TOP - PAGE, mem::TOP - (1 << 30), self.max_pages);
        let mut h = [0; PAGE as usize];
        w.files.read(exe, 0, &mut h);
        let pe = le(&h, 0x3C, 4) as usize;
        let small = h.get(pe..pe + 26).is_some_and(|h| (le(h, 4, 2), le(h, 24, 2)) == SMALL);
        if small {
            mem.shrink();
            (mem.stack, mem.top) = (x86::TOP, x86::TOP);
        }
        let ptr = mem.long();
        // Su Windows ogni zona comincia a un multiplo di 64 KB, e c'è chi ci conta (V8).
        mem.grain = 1 << 16;
        let mut win = Win { ptr, exe: to_win(&Self::full(w, exe)), images: self.images.clone(), ..Win::default() };
        win.stubs = mem.free(STUBS, mem.top)?;
        mem.map(win.stubs, STUBS, R | W)?;
        win.stub(&mut mem, "HaikuEnd")?;
        win.stub(&mut mem, "HaikuHold")?;
        let (_, stack) = win.place(w, &mut mem, Src::File(exe), dll_name(&win.exe.clone()), true, false)?;
        win.base = win.modules[0].base;
        win.dirs.push(w.files.parent(exe));
        // Molti programmi di installazione mettono lì le librerie in comune.
        for d in ["/Windows/SysWOW64", "/Windows/System32"] {
            win.dirs.extend(Session::walk(w, 0, d, true, 0).ok());
        }
        let mut order = Vec::new();
        win.link(w, &mut mem, 0, &mut order, 0)?;
        mem.map(SHARED, PAGE, R)?;
        mem.poke(SHARED + 0x260, &pack(&[(BUILD, 4), (1, 4), (1, 4), (10, 4), (0, 4)]));
        // PEB, parametri, riga di comando e ambiente.
        win.env = env.iter().filter_map(|e| core::str::from_utf8(e).ok()?.split_once('=')).map(|(k, v)| (k.into(), if v.starts_with('/') && k != "PATH" { to_win(v) } else { v.into() })).collect();
        let home = win.env.iter().find(|e| e.0 == "HOME").map_or("C:\\tmp".into(), |e| e.1.clone());
        let (roaming, local) = (format!("{home}\\AppData\\Roaming"), format!("{home}\\AppData\\Local"));
        let mie = [("USERPROFILE", &home[..]), ("APPDATA", &roaming), ("LOCALAPPDATA", &local), ("TEMP", "C:\\tmp"), ("TMP", "C:\\tmp"), ("OS", "Windows_NT"), ("PROCESSOR_ARCHITECTURE", if small { "x86" } else { "AMD64" }), ("SystemDrive", "C:"), ("SystemRoot", "C:\\Windows")];
        // Chi nasce da un altro programma ha già le sue, tranne quella che dice com'è fatto lui.
        win.env.retain(|e| !e.0.starts_with("PROCESSOR_ARCHITE"));
        if small {
            win.env.push(("PROCESSOR_ARCHITEW6432".into(), "AMD64".into()));
        }
        for (k, v) in mie {
            if !win.env.iter().any(|e| e.0.eq_ignore_ascii_case(k)) {
                win.env.push((k.into(), v.into()));
            }
        }
        if let Some(a) = args.first_mut() {
            *a = win.exe.clone().into_bytes();
        }
        let cmd = wide(&cmd.map_or_else(|| command_line(&args), Into::into));
        let mut envs: Vec<u8> = win.env.iter().flat_map(|(k, v)| wide(&format!("{k}={v}"))).collect();
        envs.extend([0, 0]);
        let image = wide(&win.exe);
        let n = mem::up(4 * PAGE + (cmd.len() + envs.len() + image.len()) as u64).ok_or(E2BIG)?;
        let at = mem.free(n, mem.top)?;
        mem.map(at, n, R | W)?;
        let (params, list) = (at + PAGE, at + 3 * PAGE);
        (win.peb, win.cmd) = (at, at + 4 * PAGE);
        win.envs = win.cmd + cmd.len() as u64;
        let img = win.envs + envs.len() as u64;
        mem.write(win.cmd, &cmd)?;
        mem.write(win.envs, &envs)?;
        mem.write(img, &image)?;
        // A 0x110 il lucchetto di chi carica le librerie (`RTL_CRITICAL_SECTION`): libero, chi lo guarda da sé lo vede così.
        let text = |b: &[u8]| (b.len() as u64 - 2) | (b.len().min(0xFFFF) as u64) << 16;
        let (a, b) = if small {
            ([(8, win.base), (0x10, params), (0x18, 0x1000_0000), (0xA0, at + 0x800), (0xA4, 10), (0xAC, BUILD | 2 << 32), (0x804, 0xFFFF_FFFF)],
             [(0x18, 4), (0x1C, 8), (0x20, 12), (0x38, text(&image)), (0x3C, img), (0x40, text(&cmd)), (0x44, win.cmd), (0x48, win.envs)])
        } else {
            ([(0x10, win.base), (0x20, params), (0x30, 0x1000_0000), (0x110, at + 0x800), (0x118, 10), (0x120, BUILD | 2 << 32), (0x808, 0xFFFF_FFFF)],
             [(0x20, 4), (0x28, 8), (0x30, 12), (0x60, text(&image)), (0x68, img), (0x70, text(&cmd)), (0x78, win.cmd), (0x80, win.envs)])
        };
        for (to, v) in a.map(|(o, v)| (at + o, v)).into_iter().chain(b.map(|(o, v)| (params + o, v))) {
            mem.write(to, &v.to_le_bytes())?;
        }
        let mut entry = win.modules[0].base + win.modules[0].entry;
        // Con delle librerie si parte da `haiku_start` (`apps/hcrt`), che le prepara in ordine e poi va all'ingresso.
        if order.len() > 1 {
            let crt = win.need(w, &mut mem, "msvcrt.dll", &mut order, 0)?.ok_or(ENOEXEC)?;
            order.retain(|&i| i != 0);
            let mut b = pack(&[(entry, ptr as usize), (order.len() as u64, ptr as usize)]);
            b.extend(win.starts(&order));
            mem.write(list, &b)?;
            entry = win.export(w, &mut mem, crt, "haiku_start", 0, 0)?.ok_or(ENOEXEC)?;
        }
        mem.protect(win.stubs, STUBS, R | X)?;
        let pid = self.next;
        let mut cpu = win.thread(&mut mem, pid, pid, entry, at, stack)?;
        // Il secondo argomento di `haiku_start`.
        cpu.regs[RDX] = list;
        if small {
            mem.write(cpu.regs[RSP] + 8, &list.to_le_bytes()[..4])?;
        }
        let name = path.rsplit('/').next().unwrap_or(path).into();
        Ok(Loaded { mem, cpu, exe, name, args, win: Some(Box::new(win)) })
    }
}
