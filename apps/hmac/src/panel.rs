//! «Apri» e «Salva» (`NSOpenPanel`, `NSSavePanel`): la finestra è quella della scrivania, chiesta come fanno le app Linux, con D-Bus
//! (`org.freedesktop.portal.FileChooser`). Il programma vede solo i file che la persona ha scelto.
use crate::cf::string;
use crate::coll::{listing, things};
use crate::found::{auto, words};
use crate::objc::*;
use crate::menu::copy;
use crate::view::{responds, win, NSPanel};
use crate::*;
use alloc::string::String;
use alloc::vec::Vec;

/// Quello che il programma ha chiesto, e quello che la persona ha risposto. `on`: cartelle nuove, file, cartelle, più d'uno, estensione
/// nascosta, file nascosti, altri tipi, pacchetti come cartelle.
#[derive(Default)]
struct Panel { dir: Ref, name: Ref, prompt: Ref, label: Ref, message: Ref, types: Ref, extra: Ref, on: [bool; 8], files: Vec<String> }
unsafe fn panel<'a>(o: Ref) -> &'a mut Panel { state::<Panel>(o, 4) }
unsafe extern "C" fn gone_panel(o: Ref) { let p = panel(o); for r in [p.dir, p.name, p.prompt, p.label, p.message, p.types, p.extra] { objc_release(r); } lose::<Panel>(o, 4) }
/// La connessione, chi aspetta una risposta e i byte arrivati fin qui.
static mut LINE: i32 = 0;
static mut WAITS: Ref = 0;
static mut CAME: Vec<u8> = Vec::new();

/// Un messaggio di D-Bus: i numeri stanno su indirizzi multipli della loro misura.
struct Out(Vec<u8>);
impl Out {
    fn pad(mut self, n: usize) -> Out { while self.0.len() % n != 0 { self.0.push(0); } self }
    fn u(self, v: u32) -> Out { let mut o = self.pad(4); o.0.extend(v.to_le_bytes()); o }
    fn s(self, v: &str) -> Out { let mut o = self.u(v.len() as u32); o.0.extend(v.bytes().chain([0])); o }
    fn g(mut self, v: &str) -> Out { self.0.push(v.len() as u8); self.0.extend(v.bytes().chain([0])); self }
    /// Una lista: davanti ha la sua lunghezza, senza lo spazio prima del primo elemento.
    fn a(self, n: usize, f: impl FnOnce(Out) -> Out) -> Out {
        let o = self.u(0);
        let at = o.0.len();
        let o = o.pad(n);
        let from = o.0.len();
        let mut o = f(o);
        let len = (o.0.len() - from) as u32;
        o.0[at - 4..at].copy_from_slice(&len.to_le_bytes());
        o
    }
    fn key(self, k: &str, t: &str) -> Out { self.pad(8).s(k).g(t) }
}
unsafe fn call(serial: u32, to: &str, path: &str, face: &str, name: &str, types: &str, body: &[u8]) {
    let mut o = Out(alloc::vec![b'l', 1, 0, 1]).u(body.len() as u32).u(serial).a(8, |o| {
        let o = [(1u8, "o", path), (2, "s", face), (3, "s", name), (6, "s", to)].iter().fold(o, |o, f| { let mut o = o.pad(8); o.0.push(f.0); o.g(f.1).s(f.2) });
        if types.is_empty() { return o; }
        let mut o = o.pad(8); o.0.push(8); o.g("g").g(types)
    }).pad(8);
    o.0.extend(body);
    raw!(1, LINE, o.0.as_ptr(), o.0.len());
}
/// Si presenta al sistema; falso se non c'è nessuno a cui chiedere.
unsafe fn dial() -> bool {
    if LINE != 0 { return LINE > 0; }
    LINE = -1;
    let var = |k: &core::ffi::CStr| proc::var(k).filter(|v| !v.is_empty());
    let p = var(c"DBUS_SESSION_BUS_ADDRESS").and_then(|a| Some(a.split_once("unix:path=")?.1.split([',', ';']).next()?.into())).unwrap_or_else(|| [&*var(c"XDG_RUNTIME_DIR").unwrap_or_else(|| "/run/user/1000".into()), "/bus"].concat());
    let fd = way::dial(&p);
    if fd < 0 { return false; }
    LINE = fd;
    // Il nome con cui ci si presenta è il numero della persona, scritto in esadecimale.
    let me: String = alloc::format!("{}", raw!(102)).bytes().map(|b| alloc::format!("{b:02x}")).collect();
    let hello = alloc::format!("\0AUTH EXTERNAL {me}\r\nBEGIN\r\n");
    raw!(1, fd, hello.as_ptr(), hello.len());
    call(1, "org.freedesktop.DBus", "/org/freedesktop/DBus", "org.freedesktop.DBus", "Hello", "", &[]);
    (*&raw mut runloop::EXTRA).push((fd, came));
    true
}
extern "C" fn came() { unsafe {
    let v = &mut *&raw mut CAME;
    let mut b = [0u8; 4096];
    loop {
        let n = raw!(45, LINE, b.as_mut_ptr(), b.len(), 0x40, 0usize, 0usize);
        if n == -4 { continue; }
        if n == 0 || n < 0 && n != -11 { (*&raw mut runloop::EXTRA).retain(|e| e.0 != LINE); raw!(3, LINE); LINE = 0; v.clear(); answer(Vec::new()); return; }
        if n < 0 { break; }
        v.extend(&b[..n as usize]);
    }
    // La presentazione è a righe; poi vengono i messaggi, che cominciano tutti con «l».
    while v.first().is_some_and(|c| *c != b'l') { let Some(i) = v.iter().position(|c| *c == b'\n') else { return }; v.drain(..=i); }
    while v.len() >= 16 {
        let u = |i: usize| u32::from_le_bytes([v[i], v[i + 1], v[i + 2], v[i + 3]]) as usize;
        let head = (16 + u(12)).next_multiple_of(8);
        let len = head + u(4);
        if len > 1 << 20 { v.clear(); break; }
        if v.len() < len { break; }
        let m: Vec<u8> = v.drain(..len).collect();
        if m[1] == 3 { answer(Vec::new()); }
        if m[1] == 4 && find(&m[..head], b"Response\0").is_some() { answer(files(&m[head..])); }
    }
} }
fn find(v: &[u8], s: &[u8]) -> Option<usize> { v.windows(s.len()).position(|w| w == s).map(|i| i + s.len()) }
/// I file scelti: la voce `uris` della risposta, con gli indirizzi scritti come nel web.
fn files(b: &[u8]) -> Vec<String> {
    let u = |i: usize| b.get(i..i + 4).map_or(0, |v| u32::from_le_bytes([v[0], v[1], v[2], v[3]]) as usize);
    let mut v = Vec::new();
    let Some(at) = find(b, b"uris\0\x02as\0").filter(|_| u(0) == 0) else { return v };
    let (mut p, end) = (at.next_multiple_of(4) + 4, at.next_multiple_of(4) + 4 + u(at.next_multiple_of(4)));
    while p < end {
        p = p.next_multiple_of(4);
        let n = u(p);
        let Some(s) = b.get(p + 4..p + 4 + n) else { break };
        p += n + 5;
        let (s, mut o, mut i) = (s.strip_prefix(b"file://").unwrap_or(s), Vec::new(), 0);
        while i < s.len() {
            let x = (s[i] == b'%').then(|| s.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(core::str::from_utf8(h).ok()?, 16).ok())).flatten();
            o.push(x.unwrap_or(s[i]));
            i += if x.is_some() { 3 } else { 1 };
        }
        v.push(String::from_utf8_lossy(&o).into_owned());
    }
    v
}
/// Fa la domanda; se non c'è una scrivania, è come se la persona avesse annullato.
unsafe fn ask(o: Ref) {
    if WAITS != 0 { return; }
    WAITS = objc_retain(o);
    if !dial() { say!("hmac: qui non c'è una finestra per scegliere i file\n"); return answer(Vec::new()); }
    let (p, open) = (panel(o), is_kind(o, &NSOpenPanel.class));
    p.files.clear();
    let title = send!(o, "title");
    let title = if title == 0 { String::new() } else { string(title) };
    let (dir, name) = (if p.dir == 0 { String::new() } else { string(send!(p.dir, "path")) }, if p.name == 0 { String::new() } else { string(p.name) });
    let kinds: Vec<String> = things(p.types).into_iter().map(|t| string(t)).filter(|t| !t.contains('.') && !t.is_empty()).collect();
    let b = Out(Vec::new()).s("").s(&title).a(8, |o| {
        let mut o = o.key("handle_token", "s").s("hmac");
        if p.prompt != 0 { o = o.key("accept_label", "s").s(&string(p.prompt)); }
        if open { o = o.key("multiple", "b").u(p.on[3] as u32).key("directory", "b").u((p.on[2] && !p.on[1]) as u32); }
        if !dir.is_empty() { o = o.key("current_folder", "ay").a(1, |mut o| { o.0.extend(dir.bytes().chain([0])); o }); }
        if !name.is_empty() && !open { o = o.key("current_name", "s").s(&name); }
        if !kinds.is_empty() { o = o.key("filters", "a(sa(us))").a(8, |o| o.pad(8).s(&kinds.join(", ")).a(8, |o| kinds.iter().fold(o, |o, k| o.pad(8).u(0).s(&alloc::format!("*.{k}"))))); }
        o
    });
    call(2, "org.freedesktop.portal.Desktop", "/org/freedesktop/portal/desktop", "org.freedesktop.portal.FileChooser", if open { "OpenFile" } else { "SaveFile" }, "ssa{sv}", &b.0);
}
/// La persona ha scelto, o ha annullato.
unsafe fn answer(files: Vec<String>) {
    let o = core::mem::replace(&mut *&raw mut WAITS, 0);
    if o == 0 { return; }
    let ok = !files.is_empty() as isize;
    panel(o).files = files;
    if ok == 1 { let d = win(o).del; if responds(d, sel!("panelSelectionDidChange:")) { send!(d, "panelSelectionDidChange:", o => ()) } }
    // Chi aspetta la scelta guarda se è finita solo quando arriva un fatto: gliene diamo uno vuoto.
    if app::modal() == o { send!(app::NSApp, "stopModalWithCode:", ok => ()); app::nudge(); }
    app::ended(o, ok);
    objc_release(o);
}
unsafe fn url(p: &str) -> Ref { auto(cf::file_url(p.as_bytes(), folder::is_folder(p))) }

class! { NSSavePanel: NSPanel, 1 dies gone_panel;
    + "savePanel"(c) -> Ref { auto(send!(c, "new")) }
    - "init"(o) -> Ref { panel(o).on = [true, true, false, false, false, false, false, false]; send!(o, "initWithContentRect:styleMask:backing:defer:", quartz::rect(0.0, 0.0, 400.0, 300.0), 1usize, 2usize, true) }
    - "makeKeyAndOrderFront:"(o, _s: Ref) { ask(o) } - "orderFront:"(o, _s: Ref) { ask(o) } - "orderOut:"(_o, _s: Ref) {} - "center"(_o) {} - "cancel:"(_o, _s: Ref) { answer(Vec::new()) } - "ok:"(_o, _s: Ref) {}
    - "runModal"(o) -> isize { send!(app::NSApp, "runModalForWindow:", o => isize) }
    - "runModalForDirectory:file:"(o, d: Ref, f: Ref) -> isize { if d != 0 { panel(o).dir = objc_retain(url(&string(d))); } send!(o, "setNameFieldStringValue:", f => ()); send!(o, "runModal" => isize) }
    - "beginWithCompletionHandler:"(o, b: usize) { app::ending(o, b); ask(o) }
    - "beginSheetModalForWindow:completionHandler:"(o, _w: Ref, b: usize) { app::ending(o, b); ask(o) }
    - "URL"(o) -> Ref { panel(o).files.first().map_or(0, |f| url(f)) } - "filename"(o) -> Ref { panel(o).files.first().map_or(0, |f| words(f)) }
    - "directoryURL"(o) -> Ref { let p = panel(o); match p.files.first().and_then(|f| f.rsplit_once('/')) { Some((d, _)) => url(if d.is_empty() { "/" } else { d }), None => p.dir } } - "setDirectoryURL:"(o, u: Ref) { objc_storeStrong(&mut panel(o).dir, u) } - "directory"(o) -> Ref { send!(send!(o, "directoryURL"), "path") } - "setDirectory:"(o, d: Ref) { objc_storeStrong(&mut panel(o).dir, if d == 0 { 0 } else { url(&string(d)) }) }
    - "nameFieldStringValue"(o) -> Ref { let n = panel(o).name; if n == 0 { words("") } else { n } } - "setNameFieldStringValue:"(o, n: Ref) { copy(&mut panel(o).name, n) }
    - "prompt"(o) -> Ref { panel(o).prompt } - "setPrompt:"(o, n: Ref) { copy(&mut panel(o).prompt, n) } - "nameFieldLabel"(o) -> Ref { panel(o).label } - "setNameFieldLabel:"(o, n: Ref) { copy(&mut panel(o).label, n) } - "message"(o) -> Ref { panel(o).message } - "setMessage:"(o, n: Ref) { copy(&mut panel(o).message, n) }
    - "allowedFileTypes"(o) -> Ref { panel(o).types } - "setAllowedFileTypes:"(o, t: Ref) { copy(&mut panel(o).types, t) } - "requiredFileType"(o) -> Ref { things(panel(o).types).first().copied().unwrap_or(0) } - "setRequiredFileType:"(o, t: Ref) { objc_storeStrong(&mut panel(o).types, if t == 0 { 0 } else { listing([t]) }) }
    - "allowedContentTypes"(_o) -> Ref { listing([]) } - "setAllowedContentTypes:"(o, t: Ref) { let v: Vec<Ref> = things(t).into_iter().map(|t| send!(t, "preferredFilenameExtension")).filter(|t| *t != 0).collect(); objc_storeStrong(&mut panel(o).types, listing(v)) }
    - "accessoryView"(o) -> Ref { panel(o).extra } - "setAccessoryView:"(o, v: Ref) { objc_storeStrong(&mut panel(o).extra, v) } - "isAccessoryViewDisclosed"(_o) -> bool { false } - "setAccessoryViewDisclosed:"(_o, _b: bool) {}
    - "canCreateDirectories"(o) -> bool { panel(o).on[0] } - "setCanCreateDirectories:"(o, b: bool) { panel(o).on[0] = b } - "isExtensionHidden"(o) -> bool { panel(o).on[4] } - "setExtensionHidden:"(o, b: bool) { panel(o).on[4] = b } - "canSelectHiddenExtension"(_o) -> bool { false } - "setCanSelectHiddenExtension:"(_o, _b: bool) {}
    - "showsHiddenFiles"(o) -> bool { panel(o).on[5] } - "setShowsHiddenFiles:"(o, b: bool) { panel(o).on[5] = b } - "allowsOtherFileTypes"(o) -> bool { panel(o).on[6] } - "setAllowsOtherFileTypes:"(o, b: bool) { panel(o).on[6] = b } - "treatsFilePackagesAsDirectories"(o) -> bool { panel(o).on[7] } - "setTreatsFilePackagesAsDirectories:"(o, b: bool) { panel(o).on[7] = b }
    - "validateVisibleColumns"(_o) {} - "isExpanded"(_o) -> bool { true } - "showsTagField"(_o) -> bool { false } - "setShowsTagField:"(_o, _b: bool) {} - "tagNames"(_o) -> Ref { 0 } - "setTagNames:"(_o, _t: Ref) {}
}
class! { NSOpenPanel: NSSavePanel, 0;
    + "openPanel"(c) -> Ref { auto(send!(c, "new")) }
    - "URLs"(o) -> Ref { listing(panel(o).files.iter().map(|f| url(f)).collect::<Vec<_>>()) } - "filenames"(o) -> Ref { listing(panel(o).files.iter().map(|f| words(f)).collect::<Vec<_>>()) }
    - "runModalForTypes:"(o, t: Ref) -> isize { send!(o, "setAllowedFileTypes:", t => ()); send!(o, "runModal" => isize) } - "runModalForDirectory:file:types:"(o, d: Ref, f: Ref, t: Ref) -> isize { send!(o, "setAllowedFileTypes:", t => ()); send!(o, "runModalForDirectory:file:", d, f => isize) }
    - "canChooseFiles"(o) -> bool { panel(o).on[1] } - "setCanChooseFiles:"(o, b: bool) { panel(o).on[1] = b } - "canChooseDirectories"(o) -> bool { panel(o).on[2] } - "setCanChooseDirectories:"(o, b: bool) { panel(o).on[2] = b } - "allowsMultipleSelection"(o) -> bool { panel(o).on[3] } - "setAllowsMultipleSelection:"(o, b: bool) { panel(o).on[3] = b }
    - "resolvesAliases"(_o) -> bool { true } - "setResolvesAliases:"(_o, _b: bool) {} - "canDownloadUbiquitousContents"(_o) -> bool { false } - "setCanDownloadUbiquitousContents:"(_o, _b: bool) {} - "canResolveUbiquitousConflicts"(_o) -> bool { false } - "setCanResolveUbiquitousConflicts:"(_o, _b: bool) {}
}
/// La persona sta scegliendo un file: il programma non è più davanti, ma non è andata altrove.
pub unsafe fn busy() -> bool { WAITS != 0 }
