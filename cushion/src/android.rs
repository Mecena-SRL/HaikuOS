//! Android nel cuscinetto: l'immagine di sistema montata, e quello che all'avvio farebbero `init` e `linkerconfig`.

use crate::files::{Files, Item, Stat, Store, Tree, What};
use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec::Vec;
use core::cell::RefCell;
use haiku_ext::Ext;
use haiku_vol::{Disk, Fs};

/// Le immagini (`system.img`, poi `vendor.img`, ext4) lette a richiesta. Non si scrivono mai. Il numero di un file ha in
/// alto quale immagine è.
struct Image<D: Disk>(RefCell<Vec<Ext<D>>>);

impl<D: Disk> Store for Image<D> {
    fn all(&self) -> Vec<Item> {
        let mut out = Vec::new();
        for (i, ext) in self.0.borrow_mut().iter_mut().enumerate() {
            let at = if i == 0 { "" } else { "vendor/" };
            out.extend(ext.tree().unwrap_or_default().into_iter().map(|n| {
                let what = match n.mode & 0xF000 { 0x4000 => What::Dir, 0xA000 => What::Link, _ => What::File };
                let stat = Stat { what, size: n.size, mtime: n.mtime as u64 * 1_000_000_000, exec: n.mode & 0o111 != 0 };
                Item { path: alloc::format!("{at}{}", n.path), n: (i as u64) << 32 | n.ino as u64, stat, to: n.to }
            }));
        }
        out
    }
    fn read(&self, n: u64, off: u64, len: usize) -> Vec<u8> {
        let mut b = alloc::vec![0; len];
        let k = self.0.borrow_mut().get_mut((n >> 32) as usize).map_or(0, |e| e.read_at(n as u32, off, &mut b).unwrap_or(0));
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
        (1, 1)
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

/// Le proprietà che da Android stanno in `vendor.img`, di cui non abbiamo bisogno per il resto. Solo programmi a 64 bit.
const VENDOR: &str = "ro.product.cpu.abi=x86_64
ro.product.cpu.abilist=x86_64
ro.product.cpu.abilist64=x86_64
ro.zygote=zygote64
dalvik.vm.heapsize=256m
ro.hardware.egl=angle
ro.hardware.vulkan=pastel
ro.property_service.version=2
ro.sf.lcd_density=160
waydroid.xdg_runtime_dir=/run/user/1000
waydroid.wayland_display=wayland-0
waydroid.stub_sensors_hal=1
waydroid.active_apps=Waydroid
sys.use_memfd=true
ro.hw_timeout_multiplier=4
";

/// Mette `/system`, `/apex` e `/vendor` delle immagini nell'albero, con le proprietà di sistema e la configurazione del caricatore.
/// `None`: non è un'immagine di Android. I programmi vanno poi avviati come amministratore (`Session::admin`).
pub fn mount<D: Disk + 'static>(t: &mut Tree, disks: Vec<D>) -> Option<()> {
    let mut exts = disks.into_iter().map(|d| Ext::open(d).ok()).collect::<Option<Vec<_>>>()?;
    let ext = exts.first_mut()?;
    let mut env = alloc::vec![0; 1 << 16];
    let n = ext.read("/init.environ.rc", 0, &mut env).ok()?;
    env.truncate(n);
    t.attach(Rc::new(Image(RefCell::new(exts))), &[("/system", "system"), ("/apex", "system/apex"), ("/vendor", "vendor")]);
    for (from, to) in [("/etc", "/system/etc"), ("/product", "/system/product"), ("/system_ext", "/system/system_ext")] {
        t.put(from, What::Link, to.into(), false).ok()?;
    }
    // Le cartelle che `init` prepara, dal suo copione.
    let init = whole(t, "/system/etc/init/hw/init.rc")?;
    for d in init.lines().filter_map(|l| l.trim().strip_prefix("mkdir ")?.split_whitespace().next()).chain(["/tmp", "/data", "/mnt/user/0", "/data/user_de/0", "/data/misc_de/0", "/data/misc_ce/0", "/data/system_de/0", "/data/system_ce/0"]) {
        if d.starts_with("/data") || d.starts_with("/mnt") || d == "/tmp" {
            // Un collegamento già lì (verso un'altra cartella) resta com'è.
            let _ = t.dirs(d);
        }
    }
    let prop = whole(t, "/system/build.prop")?;
    let vendor = whole(t, "/vendor/build.prop").unwrap_or_default();
    t.put("/dev/__properties__", What::File, properties(&[&prop, VENDOR, &vendor]), false).ok()?;
    t.put("/init.environ.rc", What::File, env, false).ok()?;
    // Il nostro `netd` (`android/Netd.java`).
    t.put("/netd.dex", What::File, include_bytes!("../android/netd.dex").to_vec(), false).ok()?;
    // Al posto di `linkerconfig`, che vuole anche `apexd`: uno spazio di nomi con tutte le librerie, e quelli che qualcuno
    // chiede per nome (`system` e uno per APEX) vi rimandano.
    let apex = t.dirs("/apex").ok()?;
    let (mut libs, mut names) = (String::from("/system/lib64:/system/system_ext/lib64:/vendor/lib64:/vendor/lib64/egl:/vendor/lib64/hw"), ["system", "com_android_art", "sphal", "vndk"].map(String::from).to_vec());
    for (name, id) in t.list(apex) {
        if t.child(id, "lib64").is_some() {
            libs += &alloc::format!(":/apex/{name}/lib64");
            let n = name.replace('.', "_");
            if !names.contains(&n) {
                names.push(n);
            }
        }
    }
    let mut ld = alloc::format!("dir.all = /system\ndir.all = /apex\ndir.all = /vendor\ndir.all = /data\ndir.all = /tmp\n[all]\nadditional.namespaces = {}\nnamespace.default.visible = true\nnamespace.default.search.paths = {libs}\n", names.join(","));
    for n in names {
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

const HEAD: usize = 128;
const AREA: usize = 128 * 1024;

fn get(a: &[u8], o: usize) -> usize {
    a.get(o..o + 4).map_or(0, |b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize)
}
fn put(a: &mut [u8], o: usize, v: usize) {
    a[o..o + 4].copy_from_slice(&(v as u32).to_le_bytes());
}
/// Posto nuovo nell'area: il primo campo della testata dice quanto è già preso.
fn take(a: &mut [u8], n: usize) -> Option<usize> {
    let (used, n) = (get(a, 0), n.next_multiple_of(4));
    (HEAD + used + n <= a.len()).then(|| {
        put(a, 0, used + n);
        HEAD + used
    })
}

/// Mette una proprietà nell'area di `bionic`: un albero a pezzi fra un punto e l'altro, coi fratelli in ordine di lunghezza.
/// Una che c'è già cambia solo con `replace`. `None`: nome o valore che non ci stanno.
fn set(a: &mut [u8], name: &str, value: &str, replace: bool) -> Option<()> {
    // Un valore oltre 91 byte vuole un'altra forma: si salta.
    if name.is_empty() || name.len() > 128 || name.starts_with('#') || value.len() > 91 {
        return None;
    }
    // Un nodo: lunghezza del nome, proprietà, sinistra, destra, figli, nome.
    let mut node = HEAD;
    for part in name.as_bytes().split(|&c| c == b'.') {
        let mut link = node + 16;
        node = loop {
            if get(a, link) == 0 {
                let new = take(a, 20 + part.len() + 1)?;
                put(a, link, new - HEAD);
                put(a, new, part.len());
                a[new + 20..new + 20 + part.len()].copy_from_slice(part);
                break new;
            }
            let at = HEAD + get(a, link);
            let other = a.get(at + 20..at + 20 + get(a, at))?;
            link = match (part.len(), part).cmp(&(other.len(), other)) {
                core::cmp::Ordering::Less => at + 8,
                core::cmp::Ordering::Greater => at + 12,
                core::cmp::Ordering::Equal => break at,
            };
        };
    }
    // Una proprietà: seriale (con la lunghezza in alto), 92 byte di valore, nome intero.
    let at = match get(a, node + 4) {
        0 => {
            let new = take(a, 96 + name.len() + 1)?;
            a[new + 96..new + 96 + name.len()].copy_from_slice(name.as_bytes());
            put(a, node + 4, new - HEAD);
            new
        }
        _ if !replace => return Some(()),
        old => HEAD + old,
    };
    // Il seriale cambia a ogni scrittura, così chi la tiene d'occhio se ne accorge.
    let serial = (get(a, at) + 2) & 0xFF_FFFE;
    a.get_mut(at + 4..at + 96)?.fill(0);
    a[at + 4..at + 4 + value.len()].copy_from_slice(value.as_bytes());
    put(a, at, value.len() << 24 | serial);
    Some(())
}

/// Il file `/dev/__properties__` che `bionic` legge, dai `build.prop` dell'immagine (vale la prima volta di ogni nome).
/// Un'area sola, con una testata di 128 byte e la radice, un nodo senza nome.
pub fn properties(files: &[&str]) -> Vec<u8> {
    let mut a = alloc::vec![0u8; AREA];
    put(&mut a, 0, 24);
    put(&mut a, 8, 0x504F_5250);
    put(&mut a, 12, 0xFC6E_D0AB);
    for (name, value) in files.iter().flat_map(|f| f.lines()).filter_map(|l| l.split_once('=')) {
        set(&mut a, name.trim(), value.trim(), false);
    }
    a
}

/// Il servizio delle proprietà di `init`: quello che un programma manda a `/dev/socket/property_service`. `None`: il
/// messaggio non è ancora intero; dentro, il file delle proprietà da riscrivere (chi lo mappa lo deve vedere cambiare).
pub(crate) fn setprop(files: &dyn Files, m: &[u8]) -> Option<Option<(u64, Vec<u8>)>> {
    let text = |at: usize, n: usize| m.get(at..at + n).and_then(|b| core::str::from_utf8(b.split(|&c| c == 0).next()?).ok());
    let pair = match get(m, 0) {
        // Forma vecchia: campi fissi. Forma nuova: lunghezza e testo, due volte.
        1 => (text(4, 32), text(36, 92)),
        0x0002_0001 => {
            let n = get(m, 4).min(1 << 16);
            (text(8, n), text(12 + n, get(m, 8 + n).min(1 << 16)).filter(|_| m.len() >= 12 + n))
        }
        _ => return None,
    };
    let (Some(name), Some(value)) = pair else { return None };
    let Some(id) = ["dev", "__properties__"].iter().try_fold(files.root(), |d, p| files.child(d, p)) else { return Some(None) };
    let mut a = alloc::vec![0; AREA];
    files.read(id, 0, &mut a);
    // ponytail: chi aspetta che una proprietà cambi (`futex` sul seriale) non viene svegliato; riprova da sé allo scadere.
    Some(set(&mut a, name, value, !name.starts_with("ro.")).map(|_| (id, a)))
}
