//! `Shell::mount_store`: i file di Kintsugi compaiono in `/kintsugi` con le cartelle intermedie.
use haiku_gui::{Icon, Shell};
use sysapps::vfs::ROOT;

static ICONS: [Icon; 0] = [];

#[test]
fn mount_store_creates_nested_tree() {
    let mut s = Shell::new(&ICONS, 800, 480);
    static FILES: [(&str, &str); 2] = [("nota.txt", "ciao"), ("docs/lettera.txt", "caro")];
    s.mount_store(&FILES);
    let k = s.fs.resolve(ROOT, "/kintsugi").expect("cartella /kintsugi");
    let docs = s.fs.lookup(k, "docs").expect("sottocartella docs");
    assert!(s.fs.is_dir(docs));
    let lettera = s.fs.lookup(docs, "lettera.txt").expect("file annidato");
    assert_eq!(s.fs.body(lettera), "caro");
    assert_eq!(s.fs.body(s.fs.lookup(k, "nota.txt").unwrap()), "ciao");
}
