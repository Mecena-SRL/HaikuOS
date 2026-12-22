use haiku_debpkg::{ar_find, tar_walk, unpack, Entry, Error};

fn ar(members: &[(&str, &[u8])]) -> Vec<u8> {
    let mut v = b"!<arch>\n".to_vec();
    for (name, body) in members {
        let n = format!("{name}/");
        v.extend(format!("{n:<16}{:<12}{:<6}{:<6}{:<8}{:<10}`\n", 0, 0, 0, 644, body.len()).bytes());
        v.extend_from_slice(body);
        if body.len() % 2 == 1 {
            v.push(b'\n');
        }
    }
    v
}

/// Aggiunge una voce tar (intestazione ustar + dati allineati a 512).
fn entry(t: &mut Vec<u8>, name: &str, kind: u8, link: &str, data: &[u8]) {
    let mut h = [0u8; 512];
    h[..name.len().min(100)].copy_from_slice(&name.as_bytes()[..name.len().min(100)]);
    h[100..108].copy_from_slice(b"0000644\0");
    h[124..136].copy_from_slice(format!("{:011o}\0", data.len()).as_bytes());
    h[156] = kind;
    h[157..157 + link.len()].copy_from_slice(link.as_bytes());
    h[257..263].copy_from_slice(b"ustar\0");
    t.extend_from_slice(&h);
    t.extend_from_slice(data);
    t.resize(t.len().next_multiple_of(512), 0);
}

fn end(mut t: Vec<u8>) -> Vec<u8> {
    t.extend_from_slice(&[0; 1024]);
    t
}

fn deb(data: &[u8]) -> Vec<u8> {
    ar(&[("debian-binary", b"2.0"), ("control.tar", b"c"), ("data.tar", data)])
}

fn collect(deb: &[u8]) -> Result<Vec<String>, Error> {
    let mut out = vec![];
    unpack(deb, |e| {
        out.push(match e {
            Entry::Dir(p) => format!("d {}", String::from_utf8_lossy(p)),
            Entry::File(p, d) => format!("f {} {}", String::from_utf8_lossy(p), String::from_utf8_lossy(d)),
            Entry::Hard(p, t) => format!("h {} {}", String::from_utf8_lossy(p), String::from_utf8_lossy(t)),
            Entry::Link(p, t) => format!("l {} {}", String::from_utf8_lossy(p), String::from_utf8_lossy(t)),
        })
    })?;
    Ok(out)
}

#[test]
fn unpacks_dirs_files_and_links() {
    let mut t = vec![];
    entry(&mut t, "./", b'5', "", b"");
    entry(&mut t, "./usr/bin/", b'5', "", b"");
    entry(&mut t, "./usr/bin/hello", b'0', "", b"echo hi");
    entry(&mut t, "./usr/bin/hi", b'2', "hello", b"");
    assert_eq!(
        collect(&deb(&end(t))).unwrap(),
        ["d usr/bin", "f usr/bin/hello echo hi", "l usr/bin/hi hello"]
    );
}

#[test]
fn odd_sized_members_are_padded() {
    // "debian-binary" ha 3 byte: il membro successivo parte dopo 1 byte di riempimento.
    let d = deb(&end(vec![]));
    assert_eq!(ar_find(&d, |n| n == b"control.tar").unwrap().1, b"c");
    assert_eq!(collect(&d).unwrap(), Vec::<String>::new());
}

#[test]
fn gnu_long_name() {
    let long = "a/".repeat(60) + "f";
    let mut t = vec![];
    let mut name = long.clone().into_bytes();
    name.push(0);
    entry(&mut t, "././@LongLink", b'L', "", &name);
    entry(&mut t, "short", b'0', "", b"x");
    assert_eq!(collect(&deb(&end(t))).unwrap(), [format!("f {long} x")]);
}

#[test]
fn rejects_unsafe_paths() {
    for bad in ["../etc/passwd", "/etc/passwd", "a/../../b", "a//b", "a/./b"] {
        let mut t = vec![];
        entry(&mut t, bad, b'0', "", b"x");
        assert_eq!(collect(&deb(&end(t))), Err(Error::UnsafePath), "{bad}");
    }
}

#[test]
fn rejects_compressed_missing_and_non_ar() {
    assert_eq!(collect(&ar(&[("debian-binary", b"2.0"), ("data.tar.xz", b"\xfd7zXZ")])), Err(Error::Compressed));
    assert_eq!(collect(&ar(&[("debian-binary", b"2.0")])), Err(Error::Missing));
    assert_eq!(collect(b"not an archive"), Err(Error::Ar));
}

#[test]
fn rejects_unknown_type_and_truncation() {
    let mut t = vec![];
    entry(&mut t, "dev", b'3', "", b""); // dispositivo a caratteri
    assert_eq!(collect(&deb(&end(t))), Err(Error::Unsupported));

    let mut t = vec![];
    entry(&mut t, "f", b'0', "", &[7; 700]);
    let t = end(t);
    for cut in [100, 512, 700, 1100] {
        assert_eq!(tar_walk(&t[..cut], |_| {}), Err(Error::Tar), "cut {cut}");
    }
    let d = deb(&t);
    for cut in [5, 70, d.len() - 30] {
        assert!(collect(&d[..cut]).is_err(), "cut {cut}");
    }
}
