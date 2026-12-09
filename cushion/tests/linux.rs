use haiku_cushion::*;

fn x(nr: u64, a: &[u64]) -> Act {
    let mut r = [0; 6];
    r[..a.len()].copy_from_slice(a);
    translate(Arch::X86_64, nr, r)
}

/// Traccia vera (`strace -e raw=all`) di `puts("ciao")` statico, glibc 2.39, x86-64.
/// Con le stesse risposte iniettate da strace il programma stampa "ciao" ed esce con 0.
#[test]
fn glibc_static_hello_x86_64() {
    let trace: [(u64, &[u64], Act); 17] = [
        (12, &[0], Act::Brk(0)),
        (12, &[0xf66ed00], Act::Brk(0xf66ed00)),
        (158, &[0x1002, 0xf66e380], Act::Tls(0xf66e380)),
        (218, &[0xf66e650], Act::Ret(TID)),
        (273, &[0xf66e660, 0x18], Act::Ret(-ENOSYS)),            // set_robust_list
        (334, &[0xf66eca0, 0x20, 0, 0x53053053], Act::Ret(-ENOSYS)), // rseq
        (302, &[0, 3, 0, 0x7ffd420f1b50], Act::Ret(-ENOSYS)),    // prlimit64
        (267, &[0xffffff9c, 0x47f706, 0x7ffd420f0ab0, 0x1000], Act::Ret(-ENOSYS)), // readlinkat
        (318, &[0x4b0890, 8, 1], Act::Ret(-ENOSYS)),             // getrandom
        (12, &[0], Act::Brk(0)),
        (12, &[0xf68fd00], Act::Brk(0xf68fd00)),
        (12, &[0xf690000], Act::Brk(0xf690000)),
        (10, &[0x4a5000, 0x5000, 1], Act::Protect { addr: 0x4a5000, len: 0x5000, prot: 1 }),
        (5, &[1, 0x7ffd420f1920], Act::Ret(-ENOSYS)),            // fstat
        (16, &[1, 0x5401, 0x7ffd420f1880], Act::Ret(-ENOTTY)),
        (1, &[1, 0xf66f900, 5], Act::Out { ptr: 0xf66f900, len: 5 }),
        (231, &[0], Act::Mono(Call::Exit)),
    ];
    for (nr, a, want) in trace {
        assert_eq!(x(nr, a), want, "syscall {nr}");
    }
}

/// Lo stesso `hello` senza libc su AArch64: numeri generici, nessun `arch_prctl`.
#[test]
fn bare_hello_aarch64() {
    let a = |nr, r: [u64; 6]| translate(Arch::Aarch64, nr, r);
    assert_eq!(a(64, [1, 0x1000, 5, 0, 0, 0]), Act::Out { ptr: 0x1000, len: 5 });
    assert_eq!(a(66, [2, 0x2000, 2, 0, 0, 0]), Act::OutV { iov: 0x2000, cnt: 2 });
    assert_eq!(a(94, [0; 6]), Act::Mono(Call::Exit));
    assert_eq!(a(158, [0x1002, 1, 0, 0, 0, 0]), Act::Ret(-ENOSYS), "arch_prctl esiste solo su x86-64");
}

/// Rifiuto di base: niente processi, debug, montaggi, riavvio, file per ora.
#[test]
fn unknown_is_refused() {
    for nr in [57, 59, 101, 165, 169, 2, 257, 9] {
        assert_eq!(x(nr, &[]), Act::Ret(-ENOSYS), "x86-64 {nr}");
    }
    for nr in [220, 221, 117, 40, 142, 56, 222] {
        assert_eq!(translate(Arch::Aarch64, nr, [0; 6]), Act::Ret(-ENOSYS), "aarch64 {nr}");
    }
}

#[test]
fn limits() {
    assert_eq!(x(1, &[3, 0, 1]), Act::Ret(-EBADF), "solo stdout e stderr");
    assert_eq!(x(1, &[0, 0, 1]), Act::Ret(-EBADF));
    assert_eq!(x(10, &[0x1000, 0x1000, 7]), Act::Ret(-EACCES), "W^X");
    assert_eq!(x(10, &[0x1000, 0x1000, 6]), Act::Ret(-EACCES));
    assert_eq!(x(10, &[0x1000, 0x1000, 5]), Act::Protect { addr: 0x1000, len: 0x1000, prot: 5 });
    assert_eq!(x(158, &[0x1001, 0]), Act::Ret(-EINVAL), "solo ARCH_SET_FS");
}
