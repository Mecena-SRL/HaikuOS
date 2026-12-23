//! I programmi dei controller che il sistema sa caricare: nome, misura e SHA-256 di ogni file di linux-firmware
//! (`files.txt`, fatto da `firmware/bluetooth/elenco.py`). I file non sono qui: si scaricano quando servono.

/// Un file del produttore.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct File {
    pub name: &'static str,
    pub len: usize,
    /// SHA-256, in esadecimale.
    pub sha: &'static str,
}

fn row(name: &str) -> Option<(&'static str, &'static str, &'static str)> {
    include_str!("files.txt").lines().find_map(|l| {
        let mut p = l.split(' ');
        let n = p.next().filter(|n| *n == name)?;
        Some((n, p.next()?, p.next()?))
    })
}

/// Il file che si chiama `name`, o quello a cui rimanda.
pub fn find(name: &str) -> Option<File> {
    let mut r = row(name)?;
    if r.1 == "->" {
        r = row(r.2)?;
    }
    Some(File { name: r.0, len: r.1.parse().ok()?, sha: r.2 })
}

/// Le regolazioni che vanno insieme al programma `name`, se ne ha.
pub fn beside(name: &str) -> Option<File> {
    let base = name.strip_suffix(".bin").and_then(|n| n.strip_suffix("_v2").unwrap_or(n).strip_suffix("_fw"));
    match (name.strip_suffix(".sfi"), base) {
        (Some(n), _) => find(&alloc::format!("{n}.ddc")),
        (_, Some(n)) => find(&alloc::format!("{n}_config.bin")),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn elenco() {
        for l in include_str!("files.txt").lines() {
            let f = find(l.split(' ').next().unwrap()).expect(l);
            assert!(f.len > 0 && f.sha.len() == 64, "{l}");
        }
        assert_eq!(find("intel/ibt-19-0-1.sfi").unwrap().name, "intel/ibt-19-0-4.sfi");
        assert_eq!(beside("intel/ibt-19-0-1.sfi").unwrap().name, "intel/ibt-19-0-4.ddc");
        assert_eq!(beside("rtl_bt/rtl8852cu_fw_v2.bin").unwrap().name, "rtl_bt/rtl8761bu_config.bin");
        assert!(find("intel/ibt-0-0.sfi").is_none() && beside("qca/rampatch_usb_00000302.bin").is_none());
    }
}
