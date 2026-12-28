//! Android nel cuscinetto: l'immagine di sistema montata, e quello che all'avvio farebbero `init` e `linkerconfig`.

use crate::files::{Files, Item, Stat, Store, Tree, What};
use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec::Vec;
use core::cell::RefCell;
use haiku_ext::Ext;
use haiku_vol::{Disk, Fs};

/// L'immagine (`system.img`, ext4) letta a richiesta. Non si scrive mai.
struct Image<D: Disk>(RefCell<Ext<D>>);

impl<D: Disk> Store for Image<D> {
    fn all(&self) -> Vec<Item> {
        let nodes = self.0.borrow_mut().tree().unwrap_or_default();
        nodes.into_iter().map(|n| {
            let what = match n.mode & 0xF000 { 0x4000 => What::Dir, 0xA000 => What::Link, _ => What::File };
            Item { path: n.path, n: n.ino as u64, stat: Stat { what, size: n.size, mtime: n.mtime as u64 * 1_000_000_000, exec: n.mode & 0o111 != 0 }, to: n.to }
        }).collect()
    }
    fn read(&self, n: u64, off: u64, len: usize) -> Vec<u8> {
        let mut b = alloc::vec![0; len];
        let k = self.0.borrow_mut().read_at(n as u32, off, &mut b).unwrap_or(0);
        b.truncate(k);
        b
    }
    fn write(&self, _: u64, _: u64, _: &[u8]) -> bool { false }
    fn resize(&self, _: u64, _: u64) -> bool { false }
    fn make(&self, _: &str, _: What, _: &str) -> Option<u64> { None }
    fn rename(&self, _: &str, _: &str) -> bool { false }
    fn remove(&self, _: &str) -> bool { false }
    fn set_exec(&self, _: &str, _: bool) {}
    fn room(&self) -> (u64, u64) {
        // Posto «libero»: così un file nuovo lì dentro resta in memoria invece di dare disco pieno.
        (1, self.0.borrow_mut().info().map_or(1, |i| i.total))
    }
    fn sync(&self) {}
}

/// Il file intero, se non è enorme.
fn whole(t: &Tree, path: &str) -> Option<String> {
    let id = path.split('/').filter(|p| !p.is_empty()).try_fold(t.root(), |d, p| t.child(d, p))?;
    let mut b = alloc::vec![0; t.stat(id)?.size.min(1 << 20) as usize];
    let n = t.read(id, 0, &mut b);
    b.truncate(n);
    String::from_utf8(b).ok()
}

/// Mette `/system` e `/apex` dell'immagine nell'albero, con le proprietà di sistema e la configurazione del caricatore.
/// `None`: non è un'immagine di Android. I programmi vanno poi avviati come amministratore (`Session::admin`).
pub fn mount(t: &mut Tree, disk: impl Disk + 'static) -> Option<()> {
    let mut ext = Ext::open(disk).ok()?;
    let mut env = alloc::vec![0; 1 << 16];
    let n = ext.read("/init.environ.rc", 0, &mut env).ok()?;
    env.truncate(n);
    t.attach(Rc::new(Image(RefCell::new(ext))), &[("/system", "system"), ("/apex", "system/apex")]);
    for d in ["/tmp", "/data"] {
        t.dirs(d).ok()?;
    }
    let prop = whole(t, "/system/build.prop")?;
    t.put("/dev/__properties__", What::File, properties(&[&prop]), false).ok()?;
    t.put("/init.environ.rc", What::File, env, false).ok()?;
    // Al posto di `linkerconfig`, che vuole anche `apexd`: uno spazio di nomi con tutte le librerie, e due che vi rimandano.
    let apex = t.dirs("/apex").ok()?;
    let mut libs = String::from("/system/lib64");
    for (name, id) in t.list(apex) {
        if t.child(id, "lib64").is_some() {
            libs += &alloc::format!(":/apex/{name}/lib64");
        }
    }
    let mut ld = alloc::format!("dir.all = /system\ndir.all = /apex\ndir.all = /data\ndir.all = /tmp\n[all]\nadditional.namespaces = system,com_android_art\nnamespace.default.visible = true\nnamespace.default.search.paths = {libs}\n");
    for n in ["system", "com_android_art"] {
        ld += &alloc::format!("namespace.{n}.visible = true\nnamespace.{n}.links = default\nnamespace.{n}.link.default.allow_all_shared_libs = true\n");
    }
    t.put("/linkerconfig/ld.config.txt", What::File, ld.into_bytes(), false).ok()?;
    Some(())
}

/// Righe di `sh` che danno ai programmi l'ambiente di Android: quello di `init.environ.rc`, poi le classi di Java.
pub const ENV: &str = "export PATH=/system/bin
while read -r e n v; do [ \"$e\" = export ] && export \"$n=$v\"; done < /init.environ.rc
/apex/com.android.sdkext/bin/derive_classpath /tmp/classpath && while read -r e n v; do export \"$n=$v\"; done < /tmp/classpath
export ANDROID_DATA=/data\n";

/// Il file `/dev/__properties__` che `bionic` legge, dai `build.prop` dell'immagine (vale la prima volta di ogni nome).
/// Un'area sola: testata di 128 byte, poi un albero a pezzi fra un punto e l'altro, coi fratelli in ordine di lunghezza.
pub fn properties(files: &[&str]) -> Vec<u8> {
    const HEAD: usize = 128;
    // La radice: un nodo senza nome.
    let mut a = alloc::vec![0u8; HEAD + 24];
    let get = |a: &[u8], o: usize| u32::from_le_bytes([a[o], a[o + 1], a[o + 2], a[o + 3]]) as usize;
    let put = |a: &mut Vec<u8>, o: usize, v: usize| a[o..o + 4].copy_from_slice(&(v as u32).to_le_bytes());
    for (name, value) in files.iter().flat_map(|f| f.lines()).filter_map(|l| l.split_once('=')) {
        let (name, value) = (name.trim(), value.trim());
        // Un valore oltre 91 byte vuole un'altra forma: si salta.
        if name.is_empty() || name.starts_with('#') || value.len() > 91 {
            continue;
        }
        // Un nodo: lunghezza del nome, proprietà, sinistra, destra, figli, nome.
        let mut node = HEAD;
        for part in name.as_bytes().split(|&c| c == b'.') {
            let mut link = node + 16;
            node = loop {
                if get(&a, link) == 0 {
                    let new = a.len();
                    put(&mut a, link, new - HEAD);
                    a.resize(new + (20 + part.len() + 1).next_multiple_of(4), 0);
                    put(&mut a, new, part.len());
                    a[new + 20..new + 20 + part.len()].copy_from_slice(part);
                    break new;
                }
                let at = HEAD + get(&a, link);
                let other = &a[at + 20..at + 20 + get(&a, at)];
                link = match (part.len(), part).cmp(&(other.len(), other)) {
                    core::cmp::Ordering::Less => at + 8,
                    core::cmp::Ordering::Greater => at + 12,
                    core::cmp::Ordering::Equal => break at,
                };
            };
        }
        if get(&a, node + 4) != 0 {
            continue;
        }
        // Una proprietà: seriale (con la lunghezza in alto), 92 byte di valore, nome intero.
        let new = a.len();
        put(&mut a, node + 4, new - HEAD);
        a.resize(new + (96 + name.len() + 1).next_multiple_of(4), 0);
        put(&mut a, new, value.len() << 24);
        a[new + 4..new + 4 + value.len()].copy_from_slice(value.as_bytes());
        a[new + 96..new + 96 + name.len()].copy_from_slice(name.as_bytes());
    }
    let used = a.len() - HEAD;
    put(&mut a, 0, used);
    put(&mut a, 8, 0x504F_5250);
    put(&mut a, 12, 0xFC6E_D0AB);
    a.resize(a.len().next_multiple_of(4096).max(128 * 1024), 0);
    a
}
