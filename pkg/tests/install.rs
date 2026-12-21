use haiku_pkg::install::*;
use haiku_pkg::*;
use std::collections::BTreeMap;

/// Disco finto: mappa percorso → contenuto (`None` = cartella). `fail_at` fa fallire l'n-esima scrittura.
#[derive(Default, Clone)]
struct Fake {
    m: BTreeMap<String, Option<Vec<u8>>>,
    ops: usize,
    fail_at: Option<usize>,
}
impl Fake {
    fn op(&mut self) -> Result<(), DiskError> {
        self.ops += 1;
        if Some(self.ops) == self.fail_at { Err(DiskError) } else { Ok(()) }
    }
    fn under(&self, p: &str) -> Vec<String> {
        self.m.keys().filter(|k| *k == p || k.starts_with(&format!("{p}/"))).cloned().collect()
    }
}
impl Store for Fake {
    fn read(&self, p: &str) -> Option<Vec<u8>> {
        self.m.get(p).cloned().flatten()
    }
    fn exists(&self, p: &str) -> bool {
        self.m.contains_key(p)
    }
    fn mkdir(&mut self, p: &str) -> Result<(), DiskError> {
        self.op()?;
        self.m.insert(p.into(), None);
        Ok(())
    }
    fn write(&mut self, p: &str, d: &[u8]) -> Result<(), DiskError> {
        self.op()?;
        self.m.insert(p.into(), Some(d.to_vec()));
        Ok(())
    }
    fn rename(&mut self, a: &str, b: &str) -> Result<(), DiskError> {
        self.op()?;
        for k in self.under(a) {
            let v = self.m.remove(&k).unwrap();
            self.m.insert(format!("{b}{}", &k[a.len()..]), v);
        }
        Ok(())
    }
    fn remove_all(&mut self, p: &str) -> Result<(), DiskError> {
        self.op()?;
        for k in self.under(p) {
            self.m.remove(&k);
        }
        Ok(())
    }
}

const ROOT: [u8; 32] = [1; 32];
const BASE: &str = "/Users/anna/Applications";

fn hpk(ver: &str, dev: [u8; 32], body: &[u8]) -> Vec<u8> {
    let m = format!("id = \"org.prova.note\"\nname = \"Note\"\nversion = \"{ver}\"\narch = \"x86_64\"\nentry = \"bin/note\"\n");
    let chain = sign_dev_key(&ROOT, &public_key(&dev));
    pack(&m, &[("bin/note", body, EXEC), ("dati/a/b.txt", b"b", 0)], &dev, &chain).unwrap()
}

#[test]
fn installa_aggiorna_disinstalla() {
    let root = public_key(&ROOT);
    let mut s = Fake::default();
    let v1 = hpk("1.0.0", [2; 32], b"v1");
    assert_eq!(install(&mut s, &v1, &root, BASE, "x86_64").unwrap().version, [1, 0, 0]);
    let app = format!("{BASE}/org.prova.note");
    assert_eq!(s.read(&format!("{app}/bin/note")).unwrap(), b"v1");
    assert_eq!(s.read(&format!("{app}/dati/a/b.txt")).unwrap(), b"b");
    assert_eq!(install(&mut s, &v1, &root, BASE, "x86_64"), Err(InstallError::NotNewer));
    assert_eq!(install(&mut s, &hpk("2.0.0", [3; 32], b"x"), &root, BASE, "x86_64"), Err(InstallError::OtherDeveloper));
    assert_eq!(install(&mut s, &v1, &root, BASE, "aarch64"), Err(InstallError::Arch));
    install(&mut s, &hpk("1.1.0", [2; 32], b"v2"), &root, BASE, "x86_64").unwrap();
    assert_eq!(s.read(&format!("{app}/bin/note")).unwrap(), b"v2");
    assert!(s.m.keys().all(|k| !k.contains(".new") && !k.contains(".old")));
    uninstall(&mut s, BASE, "org.prova.note").unwrap();
    assert!(s.under(&app).is_empty());
    assert!(uninstall(&mut s, BASE, "../x").is_err());
}

#[test]
fn guasto_a_ogni_passo_lascia_tutto_com_era() {
    let root = public_key(&ROOT);
    let mut ok = Fake::default();
    install(&mut ok, &hpk("1.0.0", [2; 32], b"v1"), &root, BASE, "x86_64").unwrap();
    let before = ok.m.clone();
    let v2 = hpk("1.1.0", [2; 32], b"v2");
    // Conta le operazioni di un aggiornamento riuscito, poi fa fallire ciascuna.
    let mut probe = ok.clone();
    probe.ops = 0;
    install(&mut probe, &v2, &root, BASE, "x86_64").unwrap();
    let n = probe.ops;
    assert!(n > 5);
    for i in 1..n {
        let mut s = ok.clone();
        s.ops = 0;
        s.fail_at = Some(i);
        assert_eq!(install(&mut s, &v2, &root, BASE, "x86_64"), Err(InstallError::Disk), "passo {i}");
        assert_eq!(s.m, before, "passo {i}");
    }
    // L'ultima operazione è la pulizia della vecchia: se fallisce la nuova è già al suo posto.
    let mut s = ok.clone();
    s.ops = 0;
    s.fail_at = Some(n);
    install(&mut s, &v2, &root, BASE, "x86_64").unwrap();
    assert_eq!(s.read(&format!("{BASE}/org.prova.note/bin/note")).unwrap(), b"v2");
}
