//! Programmi veri di questa macchina Linux dentro il cuscinetto, confrontati con Linux stesso.
#![cfg(all(target_os = "linux", target_arch = "x86_64"))]
mod host;
use host::{env, run, run_net, Done, Real, Wire};
use std::process::{Command, Stdio};

/// Lo stesso comando nel cuscinetto e su Linux: devono dare le stesse righe e lo stesso stato.
fn same(args: &[&str], input: &str) -> Done {
    let d = std::env::temp_dir().join(format!("cuscinetto-{}-{:?}", std::process::id(), std::thread::current().id()).replace(['(', ')'], ""));
    std::fs::create_dir_all(d.join("sub")).unwrap();
    std::fs::write(d.join("a.txt"), "pera\nmela\nuva\nmela\n").unwrap();
    std::fs::write(d.join("sub/b.txt"), "uno due tre\n").unwrap();
    let mine = run(&mut Real::new(), d.to_str().unwrap(), args, input, None, |_| {});
    let mut c = Command::new(args[0]);
    c.args(&args[1..]).env_clear().envs(env()).current_dir(&d).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut c = c.spawn().unwrap();
    let _ = std::io::Write::write_all(&mut c.stdin.take().unwrap(), input.as_bytes());
    let o = c.wait_with_output().unwrap();
    std::fs::remove_dir_all(&d).unwrap();
    println!("{:>5} ms {args:?} -> {} {}", mine.ms, mine.code, mine.missing);
    assert_eq!((mine.out.as_str(), mine.err.as_str(), mine.code), (&*String::from_utf8_lossy(&o.stdout), &*String::from_utf8_lossy(&o.stderr), o.status.code().unwrap_or_else(|| 128 + std::os::unix::process::ExitStatusExt::signal(&o.status).unwrap())), "{args:?}, chiamate mancanti: {}", mine.missing);
    mine
}

const SH: &str = "/bin/sh";

/// `/dev/binder` con le strutture vere di Linux: qui non c'è un Linux con cui confrontare, il nostro è l'unico.
#[test]
fn binder() {
    let out = std::env::temp_dir().join(format!("binder-{}", std::process::id()));
    let c = Command::new("gcc").args(["-O1", "-static", "-o"]).arg(&out).arg(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/binder.c")).status();
    assert!(c.is_ok_and(|c| c.success()));
    let d = run(&mut Real::new(), "/tmp", &[out.to_str().unwrap()], "", None, |_| {});
    std::fs::remove_file(&out).unwrap();
    assert_eq!((d.out.as_str(), d.code), ("codice 42 da figlio: ciao\nrisposta eccomi\ndal descrittore passato\n", 0), "{} {}", d.err, d.missing);
}

#[test]
#[ignore = "vuole l'immagine di Android: ANDROID=…/system.img"]
fn android() {
    struct Img(std::fs::File);
    impl haiku_vol::Disk for Img {
        fn len(&self) -> u64 {
            self.0.metadata().unwrap().len()
        }
        fn read(&mut self, off: u64, buf: &mut [u8]) -> Result<(), haiku_vol::Error> {
            std::os::unix::fs::FileExt::read_exact_at(&self.0, buf, off).map_err(|_| haiku_vol::Error::Io)
        }
        fn write(&mut self, _: u64, _: &[u8]) -> Result<(), haiku_vol::Error> {
            Err(haiku_vol::Error::Io)
        }
        fn flush(&mut self) -> Result<(), haiku_vol::Error> {
            Ok(())
        }
    }
    let img = std::env::var("ANDROID").expect("ANDROID");
    let mut tree = haiku_cushion::files::Tree::default();
    // Anche `vendor.img`, se gli sta accanto.
    let vendor = std::path::Path::new(&img).with_file_name("vendor.img");
    let disks = [img.into(), vendor].into_iter().filter(|p: &std::path::PathBuf| p.exists()).map(|p| Img(std::fs::File::open(p).unwrap())).collect();
    haiku_cushion::android::mount(&mut tree, disks).expect("non è Android");
    tree.put("/data/ciao.jar", haiku_cushion::files::What::File, include_bytes!("android/ciao.jar").to_vec(), false).unwrap();
    std::env::set_var("ADMIN", "1");
    if std::env::var_os("LIMITE").is_none() {
        std::env::set_var("LIMITE", "20");
    }
    let mut sh = |c: &str| {
        let mut first = true;
        let (mut last, mut seen) = (std::time::Instant::now(), 0);
        let d = run_net(&mut tree, "/tmp", &["/system/bin/sh", "-c", c], "", None, None, |s, w| {
            // `FOTO=file.ppm`: ogni 5 secondi l'ultima finestra che ha mostrato qualcosa di nuovo.
            if let Some(f) = std::env::var_os("FOTO").filter(|_| last.elapsed().as_secs() >= 5) {
                last = std::time::Instant::now();
                if let Some(v) = s.screen.windows.iter().rev().find(|v| v.shown != seen) {
                    seen = v.shown;
                    println!("finestra {:?} {}x{} ({} volte)", v.title, v.w, v.h, v.shown);
                    let rgb = v.px.iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8]);
                    std::fs::write(f, format!("P6 {} {} 255\n", v.w, v.h).into_bytes().into_iter().chain(rgb).collect::<Vec<_>>()).unwrap();
                }
            }
            if core::mem::take(&mut first) {
                s.listen_at(w, "/dev/socket/zygote", 9).unwrap();
                s.listen_at(w, "/dev/socket/usap_pool_primary", 8).unwrap();
            }
        });
        println!("{c}\n{}{}", d.out, d.err);
        d.out
    };
    if let Ok(c) = std::env::var("SCRIPT") {
        let c = format!("{}{}", haiku_cushion::android::ENV, std::fs::read_to_string(c).unwrap());
        sh(&c);
        return;
    }
    assert_eq!(sh("/system/bin/getprop ro.build.version.sdk"), "33\n");
    // `servicemanager` non finisce mai: lo chiude il limite di tempo.
    assert!(sh("/system/bin/servicemanager & /system/bin/sleep 2; /system/bin/service check manager; kill $!").contains("found"));
    let java = format!("{}/apex/com.android.art/bin/dalvikvm64 -cp /data/ciao.jar Ciao", haiku_cushion::android::ENV);
    assert_eq!(sh(&java), "Ciao da Java su Android, somma 5050\n");
}

#[test]
fn comandi() {
    for c in ["echo ciao", "ls -s sub", "ls -R", "cat a.txt sub/b.txt", "sort a.txt", "sort -u -r a.txt", "uniq -c a.txt", "wc a.txt", "head -2 a.txt", "tail -1 a.txt", "cut -c1-2 a.txt", "grep -n mela a.txt", "grep -r due sub", "find . -name b*", "sed s/mela/kiwi/ a.txt", "awk {print$1,length($1)} a.txt", "od -c a.txt", "md5sum a.txt", "sha256sum a.txt", "stat -c %s,%F,%a a.txt", "seq 1 5", "expr 6 * 7", "date -u -d @0", "uname -s", "id -u", "pwd", "basename /a/b", "ls nonce", "cat nonce", "false", "true", "sleep 0.05", "readlink -f sub/../a.txt", "du -b a.txt", "tr -d e", "tac a.txt", "nl a.txt", "base64 a.txt", "diff a.txt sub/b.txt", "cmp a.txt a.txt", "factor 1234567", "xargs echo", "bc"] {
        if std::path::Path::new("/usr/bin").join(c.split(' ').next().unwrap()).exists() && !c.starts_with("id") {
            same(&c.split(' ').collect::<Vec<_>>(), "2+3*4\n");
        }
    }
}

#[test]
fn shell() {
    for c in [
        "for i in 1 2 3; do echo $i; done; echo $((6*7))",
        "cat a.txt | sort | uniq -c | sort -rn | head -1",
        "mkdir x y; cp a.txt x; mv x/a.txt y/b; ln -s b y/c; cat y/c; rm -r x; ls -R; rmdir y; echo $?",
        "echo uno > f; echo due >> f; cat < f; rm f; [ -e f ] || echo sparito",
        "(exit 3); echo $?; sh -c 'kill -9 $$'; echo $?",
        "trap 'echo preso' USR1; kill -USR1 $$; echo dopo",
        "yes | head -3",
        "x=$(seq 1 1000 | wc -l); echo $x; sleep 0.1 & wait; echo fine",
        "tar cf t.tar a.txt sub && rm -r a.txt sub && tar xf t.tar && cat a.txt sub/b.txt; gzip t.tar; gzip -dc t.tar.gz | tar tf -",
        "ls /proc/self/exe; readlink /proc/self/exe; cat /dev/null; head -c 5 /dev/zero | od -c",
        "touch -d @1000 v; touch n; [ n -nt v ] && echo nuovo; chmod +x v; [ -x v ] && echo esegue",
        "printf '#!/bin/sh\\necho script $1\\n' > s; chmod +x s; ./s ok; ./nonce; echo $?",
    ] {
        same(&[SH, "-c", c], "");
    }
}

#[test]
fn bash() {
    same(&["/bin/bash", "-c", "a=(1 2 3); echo ${a[@]} ${#a[*]}; diff <(seq 3) <(seq 4); f() { local x=$1; echo $((x**2)); }; f 9; echo ciao | while read l; do echo \"[$l]\"; done; time_=$SECONDS; wait; echo ${PIPESTATUS[0]}"], "");
}

#[test]
fn python() {
    for c in [
        "print(sum(range(101)), 2**100, 1/3)",
        "import json, os, re, sys; print(json.dumps({'a': [1, 2.5, None]}), sorted(os.listdir('.')), re.findall(r'\\w+', open('a.txt').read()), sys.argv)",
        "import subprocess as s; print(s.run(['sort', 'a.txt'], capture_output=True, text=True)); print(s.run('exit 4', shell=True).returncode)",
        "import threading as t, queue; q = queue.Queue(); v = [t.Thread(target=lambda i=i: q.put(i * i)) for i in range(8)]; [x.start() for x in v]; [x.join() for x in v]; print(sorted(q.get() for _ in v))",
        "import signal, os, time; signal.signal(signal.SIGALRM, lambda *a: print('sveglia')); signal.setitimer(signal.ITIMER_REAL, 0.05); time.sleep(0.2); os.kill(os.getpid(), signal.SIGTERM)",
        "import tempfile, shutil, os; d = tempfile.mkdtemp(dir='.'); f = tempfile.TemporaryFile(dir=d); f.write(b'x' * 100000); f.seek(0); print(len(f.read())); shutil.rmtree(d); os.rename('a.txt', 'z'); print(os.path.exists('a.txt'), os.stat('z').st_size)",
        "import sqlite3; c = sqlite3.connect('db'); c.execute('create table t(a, b)'); c.executemany('insert into t values(?, ?)', [(i, i * i) for i in range(1000)]); c.commit(); print(c.execute('select sum(b), count(*) from t').fetchone())",
        "import multiprocessing as m; p = m.get_context('fork').Process(target=print, args=('figlio',), kwargs={'flush': True}); p.start(); p.join(); print(p.exitcode)",
        "import mmap, os; f = open('a.txt', 'r+b'); f.truncate(9000); m = mmap.mmap(f.fileno(), 0); m[0:3] = b'ABC'; m[8999] = 90; m.flush(); print(os.pread(f.fileno(), 5, 0), os.pread(f.fileno(), 9, 8995)); m[1] = 33; m.close(); print(open('a.txt', 'rb').read()[:4]); m = mmap.mmap(f.fileno(), 0); m[2] = 63; os.execv('/usr/bin/od', ['od', '-c', 'a.txt'])",
        // La stessa pagina vista due volte, per scriverci e per eseguirla: ci contano libffi e LibreOffice.
        "import mmap as m, os; f = os.memfd_create('x'); os.ftruncate(f, 8192); w = m.mmap(f, 8192, prot=3); x = m.mmap(f, 8192, prot=5)\nfor i in range(3): w[i] = 65 + i; w[4096 + i] = 97 + i; print(x[:4], x[4096:4100]); w.flush(); print(os.pread(f, 4, 0) == w[:4])",
        "import ctypes as c; T = c.CFUNCTYPE(c.c_int, c.POINTER(c.c_int), c.POINTER(c.c_int)); v = (c.c_int * 5)(3, 1, 4, 1, 5); c.CDLL(None).qsort(v, 5, 4, T(lambda a, b: a[0] - b[0])); print(list(v))",
        "import os, signal\nfor i in range(2):\n  p = os.fork() or os._exit(i + 3)\n  r = [os.waitid(os.P_PID, p, os.WEXITED | f) for f in (os.WNOWAIT, 0)]; print([(x.si_pid == p, x.si_status, x.si_code, x.si_signo) for x in r])\nprint(os.waitstatus_to_exitcode(os.system('kill -9 $$')))\ntry: os.waitid(os.P_ALL, 0, os.WEXITED)\nexcept OSError as e: print(e.errno)",
        "raise SystemExit(7)",
    ] {
        same(&["/usr/bin/python3", "-c", c], "");
    }
}

/// Compilare: C e C++ con gcc, poi `make`, poi il programma appena fatto.
/// `/proc`: i processi della sessione, e solo quelli.
#[test]
fn processi() {
    let d = run(&mut Real::new(), "/tmp", &["/bin/sh", "-c", "sleep 5 & ls /proc | tr '\\n' ' '; ls /proc/self/task | wc -l; cd /; cat proc/$$/comm /proc/$!/comm; ls /proc/$$/fd | head -3 | tr '\\n' ' '; ls /proc/99999; cut -d' ' -f1-4 /proc/$!/stat; head -c 4 /proc/stat"], "", None, |_| {});
    let righe: Vec<&str> = d.out.lines().collect();
    // Il primo numero cambia a ogni avvio (`numeri_nuovi`).
    let n: i32 = righe[0].split(' ').next().unwrap().parse().unwrap();
    assert!(righe[0].starts_with(&format!("{n} {} ", n + 1)) && righe[0].contains(" cpuinfo ") && righe[0].ends_with(" version 1"), "{}", d.out);
    assert_eq!(righe[1..], ["sh", "sleep", &format!("0 1 2 {} (sleep) S {n}", n + 1), "cpu "], "{}", d.err);
    assert!(d.err.contains("99999"));
}

/// Socket con un nome nel file system, e descrittori che passano da un processo all'altro.
#[test]
fn canali() {
    same(&["/usr/bin/python3", "-c", r#"
import os, socket, stat
def prova(f, *a):
    try: return f(*a)
    except OSError as e: return e.errno
s = socket.socket(socket.AF_UNIX); s.bind("porta"); print(stat.S_ISSOCK(os.stat("porta").st_mode), prova(socket.socket(socket.AF_UNIX).bind, "porta"))
print(prova(socket.socket(socket.AF_UNIX).connect, "a.txt"), prova(socket.socket(socket.AF_UNIX).connect, "nonce"), prova(socket.socket(socket.AF_UNIX).connect, "porta"))
s.listen(4)
if os.fork() == 0:
    c = socket.socket(socket.AF_UNIX); c.connect("porta")
    m = os.memfd_create("m"); os.write(m, b"dal figlio"); r, w = os.pipe()
    socket.send_fds(c, [b"due"], [m, w]); c.shutdown(socket.SHUT_WR); os.close(w)
    print(os.read(r, 9), c.recv(9), c.recv(9), flush=True); os._exit(0)
c, _ = s.accept(); d, f, _, _ = socket.recv_fds(c, 99, 9)
print(d, len(f), os.pread(f[0], 99, 0), c.recv(9), flush=True)
os.write(f[1], b"alla pipe"); os.close(f[1]); c.sendall(b"ciao"); c.close(); os.wait()
os.unlink("porta"); print(prova(socket.socket(socket.AF_UNIX).connect, "porta"))
"#], "");
}

/// Memoria in comune chiusa coi sigilli: senza, Firefox rifiuta quella che gli passano gli altri suoi processi.
#[test]
fn sigilli() {
    same(&["/usr/bin/python3", "-c", r#"
import fcntl as c, mmap, os
def prova(f, *a, **k):
    try: return f(*a, **k) and 1
    except OSError as e: return e.errno
no = os.memfd_create("a"); f = os.memfd_create("b", os.MFD_ALLOW_SEALING | os.MFD_CLOEXEC); os.write(f, b"x" * 4096)
print(c.fcntl(no, c.F_GET_SEALS), prova(c.fcntl, no, c.F_ADD_SEALS, 2), prova(c.fcntl, 0, c.F_GET_SEALS), c.fcntl(f, c.F_GET_SEALS))
c.fcntl(f, c.F_ADD_SEALS, c.F_SEAL_SHRINK | c.F_SEAL_GROW); print(c.fcntl(f, c.F_GET_SEALS), prova(os.ftruncate, f, 0), prova(os.ftruncate, f, 8192), prova(os.ftruncate, f, 4096))
print(prova(os.pwrite, f, b"yy", 4095), prova(os.pwrite, f, b"yy", 0), prova(os.posix_fallocate, f, 0, 9999))
c.fcntl(f, c.F_ADD_SEALS, c.F_SEAL_WRITE | c.F_SEAL_SEAL); print(prova(os.pwrite, f, b"yy", 0), prova(c.fcntl, f, c.F_ADD_SEALS, 0), prova(mmap.mmap, f, 4096), len(mmap.mmap(f, 4096, prot=1)))
"#], "");
}

/// Segnali letti da un descrittore (`signalfd`).
#[test]
fn segnali_letti() {
    same(&["/usr/bin/python3", "-c", r#"
import ctypes, os, select, signal, struct
c = ctypes.CDLL(None, use_errno=True)
signal.pthread_sigmask(signal.SIG_BLOCK, [signal.SIGCHLD, signal.SIGUSR1, signal.SIGTERM])
m = ctypes.c_uint64(1 << signal.SIGCHLD - 1 | 1 << signal.SIGUSR1 - 1); f = c.signalfd(-1, ctypes.byref(m), os.O_NONBLOCK)
def leggi():
    try: b = os.read(f, 999); return [struct.unpack_from("I", b, i)[0] for i in range(0, len(b), 128)]
    except OSError as e: return e.errno
print(select.select([f], [], [], 0)[0] == [], leggi())
if os.fork() == 0: os._exit(3)
p = select.epoll(); p.register(f, 1); print(p.poll() == [(f, 1)], leggi(), os.wait()[1] >> 8, leggi())
os.kill(os.getpid(), signal.SIGUSR1); os.kill(os.getpid(), signal.SIGTERM); print(leggi(), signal.sigpending())
m.value = 1 << signal.SIGTERM - 1; print(c.signalfd(f, ctypes.byref(m), 0) == f, leggi(), signal.sigpending())
"#], "");
}

/// Un processo tenuto in mano (`pidfd`): si aspetta come un file, gli si scrive, e se ne chiede la fine.
#[test]
fn processi_in_mano() {
    same(&["/usr/bin/python3", "-c", r#"
import ctypes, os, select, signal
c = ctypes.CDLL(None, use_errno=True)
def giri(f, p):
    print(select.select([f], [], [], 0)[0], os.readlink(f"/proc/self/fd/{f}"), os.get_inheritable(f))
    signal.pidfd_send_signal(f, signal.SIGTERM); print(select.select([f], [], [], 5)[0] == [f]); r = os.waitid(os.P_PIDFD, f, os.WEXITED); print(r.si_pid == p, r.si_status, r.si_code)
    for g in (lambda: signal.pidfd_send_signal(f, 0), lambda: os.waitid(os.P_PIDFD, f, os.WEXITED), lambda: os.read(f, 8), lambda: os.pidfd_open(p)):
        try: print(g())
        except OSError as e: print(e.errno)
p = os.fork()
if p == 0: signal.pause()
giri(os.pidfd_open(p), p)
f = ctypes.c_int(-1); p = c.syscall(56, 0x1000 | signal.SIGCHLD, 0, ctypes.byref(f), 0, 0)
if p == 0: signal.pause()
giri(f.value, p)
print(c.syscall(247, 3, 0x7fffffff, 0, 5, 0), ctypes.get_errno())
p = os.fork()
if p == 0: sum(range(2000000)); os._exit(3)
u = (ctypes.c_long * 18)(*[-1] * 18); print(c.syscall(61, p, None, 0, u) == p, u[0] < 60, 0 < u[0] * 10**6 + u[1], u[3] < 10**6)
import socket
u, v = socket.socketpair(); f = u.getsockopt(1, 77); print(f > 2, os.readlink(f"/proc/self/fd/{f}"), [r for r in open(f"/proc/self/fdinfo/{f}") if r.startswith("Pid:")] == [f"Pid:\t{os.getpid()}\n"])
"#], "");
}

/// Ogni avvio ha numeri di processo suoi: Steam, spento di colpo, si ritrovava nel suo `steam.pid` e si credeva già aperto.
#[test]
fn numeri_nuovi() {
    let n = || run(&mut Real::new(), "/tmp", &[SH, "-c", "echo $$"], "", None, |_| {}).out;
    assert!((0..3).any(|_| n() != n()));
}

/// Riaperta mentre gira, l'app è una sola: chi arriva parla con chi c'era, e finché ne resta uno non è finita.
#[test]
fn riaperta() {
    let sh = |c: &str| vec![b"sh".to_vec(), b"-c".to_vec(), c.as_bytes().to_vec()];
    let mut poi = Some(sh("echo ciao; echo per te >riaperta; sleep 0.3; echo secondo; exit 4"));
    let r = run_net(&mut Real::new(), "/tmp", &[SH, "-c", "rm -f riaperta; mkfifo riaperta; echo primo; cat riaperta; rm riaperta"], "", None, None, |s, w| {
        if s.term.out.ends_with(b"primo\n") {
            poi.take().into_iter().for_each(|a| s.again(w, SH, a).unwrap());
        }
    });
    // Quello che scrive chi arriva sta con gli errori: l'uscita è di chi c'era.
    assert_eq!((r.out.as_str(), r.err.as_str(), r.code), ("primo\nper te\n", "ciao\nsecondo\n", 4));
}

/// Un lucchetto in memoria comune, tenuto da chi muore: gli altri lo sanno (`EOWNERDEAD`) e vanno avanti.
#[test]
fn lucchetto_di_chi_muore() {
    same(&["/usr/bin/python3", "-c", r#"
import ctypes, mmap, os, time
c = ctypes.CDLL(None); m = mmap.mmap(-1, 4096); b = ctypes.addressof(ctypes.c_char.from_buffer(m)); a = ctypes.create_string_buffer(64)
c.pthread_mutexattr_init(a); c.pthread_mutexattr_setpshared(a, 1); c.pthread_mutexattr_setrobust(a, 1); k = ctypes.c_void_p(b); print(c.pthread_mutex_init(k, a))
for dorme in (0, 0.2):
    r, w = os.pipe()
    if os.fork() == 0:
        c.pthread_mutex_lock(k); os.write(w, b"x"); time.sleep(dorme); os._exit(0)
    os.read(r, 1)
    if not dorme: os.wait()
    print(c.pthread_mutex_lock(k), c.pthread_mutex_consistent(k), c.pthread_mutex_unlock(k), c.pthread_mutex_lock(k), c.pthread_mutex_unlock(k))
h, n = ctypes.c_uint64(), ctypes.c_uint64(); print(c.syscall(274, 0, ctypes.byref(h), ctypes.byref(n)), h.value != 0, n.value)
"#], "");
}

/// Pipe con un nome.
#[test]
fn pipe_con_nome() {
    same(&["/usr/bin/python3", "-c", r#"
import os, stat, select
def prova(f, *a):
    try: return f(*a)
    except OSError as e: return e.errno
os.mkfifo("p", 0o600); print(stat.S_ISFIFO(os.stat("p").st_mode), prova(os.mkfifo, "p"), prova(os.open, "p", os.O_WRONLY | os.O_NONBLOCK))
r = os.open("p", os.O_RDONLY | os.O_NONBLOCK); print(select.select([r], [], [], 0)[0]); w = os.open("p", os.O_WRONLY | os.O_NONBLOCK)
print(prova(os.read, r, 9)); os.close(w); print(os.read(r, 9)); os.close(r)
r = os.open("p", os.O_RDONLY | os.O_NONBLOCK); print(os.read(r, 9)); w = os.open("p", os.O_WRONLY | os.O_NONBLOCK); print(prova(os.read, r, 9)); os.write(w, b"ciao"); print(os.read(r, 9)); os.close(w); print(os.read(r, 9)); os.close(r)
print(prova(os.open, "p", os.O_WRONLY | os.O_NONBLOCK))
for i in range(2):
    if os.fork() == 0:
        w = os.open("p", os.O_WRONLY); os.write(w, b"dal figlio"); os._exit(0)
    print(open("p").read()); os.wait()
d = os.open("p", os.O_RDWR); os.write(d, b"da solo"); print(os.read(d, 99)); os.close(d)
os.unlink("p"); os.mknod("p"); print(stat.S_ISREG(os.stat("p").st_mode))
"#], "");
    same(&["/bin/bash", "-c", "mkfifo p; cat p & echo uno > p; wait; (echo due; echo tre) > p & while read a; do echo \"[$a]\"; done < p"], "");
}

/// Un'app che si parla da sola in rete: ascolta su una porta, si collega, e sa con chi parla.
#[test]
fn porte() {
    let py = r#"
import errno, socket, threading
s = socket.socket(); s.bind(("127.0.0.1", 0)); s.listen(); h, p = s.getsockname()
v = []
def servi():
    c, a = s.accept(); v.append((a, c.getpeername(), c.getsockname() == (h, p), c.family.name)); c.sendall(c.recv(99).upper()); c.close()
t = threading.Thread(target=servi); t.start()
c = socket.create_connection((h, p)); c.sendall(b"ciao"); print(h, c.recv(99), c.recv(99), c.getpeername() == (h, p)); t.join()
print(v[0][0] == v[0][1] == c.getsockname(), *v[0][2:])
s2 = socket.socket()
try: s2.bind((h, p))
except OSError as e: print(errno.errorcode[e.errno])
# Chi c'è dall'altra parte, come lo cerca `lsof`: dalla porta al numero del socket, e da lì al programma.
import os, stat
c = socket.create_connection((h, p)); d, _ = s.accept(); q = c.getsockname()[1]
v = sorted(l.split()[1:4] + [l.split()[9] in (f"{os.fstat(x.fileno()).st_ino}" for x in (s, c, d))] for l in open("/proc/net/tcp").readlines()[1:] if f":{p:04X}" in l)
print([[a.replace(f"{p:04X}", "P").replace(f"{q:04X}", "Q"), b.replace(f"{p:04X}", "P").replace(f"{q:04X}", "Q"), st, mio] for a, b, st, mio in v if st in ("01", "0A")])
print([os.readlink(f"/proc/{os.getpid()}/fd/{x.fileno()}") == f"socket:[{os.fstat(x.fileno()).st_ino}]" and stat.S_ISSOCK(os.stat(f"/proc/self/fd/{x.fileno()}").st_mode) for x in (s, c, d)])
s.close(); print(errno.errorcode[socket.socket().connect_ex((h, p))])
a, b = (socket.socket(socket.AF_INET, socket.SOCK_DGRAM) for _ in "ab"); a.bind(("127.0.0.1", 0)); b.sendto(b"posta", a.getsockname())
d, da = a.recvfrom(99); print(d, da == ("127.0.0.1", b.getsockname()[1]))
"#;
    let r = run_net(&mut Real::new(), "/tmp", &["/usr/bin/python3", "-c", py], "", None, Some(&Wire::new(1)), |_, _| {});
    assert_eq!(r.out, "127.0.0.1 b'CIAO' b'' True\nTrue True AF_INET\nEADDRINUSE\n[['0100007F:P', '00000000:0000', '0A', True], ['0100007F:P', '0100007F:Q', '01', True], ['0100007F:Q', '0100007F:P', '01', True]]\n[True, True, True]\nECONNREFUSED\nb'posta' True\n", "{}", r.err);
}

#[test]
fn timer() {
    same(&[SH, "-c", r#"
cat > t.c <<'F'
#include <signal.h>
#include <stdio.h>
#include <stdint.h>
#include <sys/timerfd.h>
#include <time.h>
#include <unistd.h>
static volatile int n;
static void su(union sigval v) { n = v.sival_int; }
static void scatta(int s) { n++; }
int main(void) {
    struct itimerspec i = {{0, 5000000}, {0, 5000000}}, una = {{0, 0}, {0, 5000000}};
    timer_t a, b, c;
    signal(SIGUSR1, scatta);
    struct sigevent e = {.sigev_notify = SIGEV_SIGNAL, .sigev_signo = SIGUSR1};
    printf("%d ", timer_create(CLOCK_MONOTONIC, &e, &a) + timer_settime(a, 0, &i, 0));
    while (n < 3) pause();
    printf("%d %d\n", timer_delete(a), timer_delete((timer_t)77));
    struct sigevent f = {.sigev_notify = SIGEV_THREAD, .sigev_notify_function = su, .sigev_value.sival_int = 42};
    timer_create(CLOCK_REALTIME, &f, &b);
    timer_settime(b, 0, &una, 0);
    while (n != 42) usleep(1000);
    puts("thread");
    sigset_t s; siginfo_t x; struct timespec poco = {0, 1000000};
    sigemptyset(&s); sigaddset(&s, SIGUSR2); sigprocmask(SIG_BLOCK, &s, 0);
    printf("%d ", sigtimedwait(&s, &x, &poco));
    e.sigev_signo = SIGUSR2; e.sigev_value.sival_int = 7;
    timer_create(CLOCK_MONOTONIC, &e, &c); timer_settime(c, 0, &una, 0);
    printf("%d %d %d\n", sigwaitinfo(&s, &x) == SIGUSR2, x.si_code == SI_TIMER, x.si_value.sival_int);
    uint64_t k = 0; int d = timerfd_create(CLOCK_MONOTONIC, TFD_NONBLOCK);
    printf("%zd ", read(d, &k, 8));
    timerfd_settime(d, 0, &i, 0); usleep(22000);
    printf("%zd %d ", read(d, &k, 8), k >= 4);
    timerfd_gettime(d, &una);
    printf("%ld %d\n", una.it_interval.tv_nsec, una.it_value.tv_nsec > 0);
    return 0;
}
F
gcc -o t t.c && ./t
"#], "");
}

#[test]
fn compila() {
    same(&[SH, "-c", r#"
cat > m.c <<'F'
#include <stdio.h>
#include <pthread.h>
#include <setjmp.h>
#include <signal.h>
int quadrato(int);
static jmp_buf j;
static void guasto(int s) { longjmp(j, s); }
static void *corri(void *p) { *(int *)p = quadrato(*(int *)p); return 0; }
int main(void) {
    int v[4]; pthread_t t[4];
    for (int i = 0; i < 4; i++) { v[i] = i + 1; pthread_create(&t[i], 0, corri, &v[i]); }
    for (int i = 0; i < 4; i++) { pthread_join(t[i], 0); printf("%d ", v[i]); }
    signal(SIGSEGV, guasto);
    int s = setjmp(j);
    if (!s) *(volatile int *)8 = 1;
    printf("segnale %d %.3f\n", s, 2.0 / 3);
    return 0;
}
F
echo 'int quadrato(int x) { return x * x; }' > q.c
printf 'prog: m.o q.o\n\tgcc -o prog m.o q.o -lpthread\n%%.o: %%.c\n\tgcc -O2 -c $< -o $@\n' > Makefile
make && ./prog && make
"#], "");
}

/// Un comando a scelta (con `TTY=1` in un terminale), per provare a mano: `PROVA='node -e 1' cargo test --test linux prova -- --ignored --nocapture`.
#[test]
#[ignore]
fn prova() {
    let d = std::env::var("CARTELLA").unwrap_or("/tmp".into());
    // Con `RETE=1` in rete davvero; 192.0.2.1 è questo computer, alla porta `GITHUB_FINTO`.
    let net = std::env::var_os("RETE").map(|_| Wire::new(0));
    let r = run_net(&mut Real::new(), &d, &[SH, "-c", &std::env::var("PROVA").unwrap()], "", std::env::var_os("TTY").map(|_| (80, 24)), net.as_ref().map(|n| n as _), |_, _| {});
    println!("{}\n--- errori\n{}\n--- stato {} in {} ms, mancanti: {}", r.out, r.err, r.code, r.ms, r.missing);
}

/// I programmi che il kernel prova all'avvio (`x86/kernel/src/linux.rs`).
#[test]
fn senza_libc() {
    for p in ["ciao", "muro", "coro"] {
        same(&[&format!("{}/../apps/bin/linux-{p}-x86_64.elf", env!("CARGO_MANIFEST_DIR"))], "");
    }
    same(&[&format!("{}/../apps/bin/linux-vecchio-i386.elf", env!("CARGO_MANIFEST_DIR"))], "");
}

/// Col terminale: riga corretta, eco, a capo, Ctrl+C, Ctrl+D, e la shell interattiva coi suoi tasti.
#[test]
fn terminale() {
    let t = |args: &[&str], input: &str| run(&mut Real::new(), "/tmp", args, input, Some((80, 24)), |_| {});
    let r = t(&["cat"], "ciax\x7fo due\x17tre\r\x04");
    assert_eq!((r.out.as_str(), r.code), ("ciax\x08 \x08o due\x08 \x08\x08 \x08\x08 \x08tre\r\nciao tre\r\n", 0));
    let r = t(&["sleep", "20"], "boh\x03");
    assert_eq!((r.out.as_str(), r.code), ("boh^C\r\n", 130));
    let r = t(&["/bin/sh", "-c", "stty size; read x; echo [$x]; tty"], "ecco\n");
    assert_eq!(r.out, "ecco\r\n24 80\r\n[ecco]\r\n/dev/tty\r\n");
    // `readline`: tasti uno a uno, frecce, storia. Ogni riga dopo il suo invito, come farebbe una persona.
    let mut keys = ["PS1='> '\r", "echo $((6*7))\r", "\x1b[A\x7f\x7f\x7f8))\r", "exit 5\r"].iter();
    let mut seen = 0;
    let r = run(&mut Real::new(), "/tmp", &["/bin/bash", "--norc", "--noprofile", "-i"], "", Some((80, 24)), |s| {
        if s.term.out[seen..].ends_with(b"$ ") || s.term.out[seen..].ends_with(b"> ") {
            seen = s.term.out.len();
            s.type_in(keys.next().map_or(b"", |k| k.as_bytes()));
        }
    });
    assert!(r.out.contains("\r42\r\n") && r.out.contains("\r48\r\n") && r.code == 5, "{:?}", r.out);
}

/// Memoria e semafori di System V, fra due processi.
#[test]
fn system_v() {
    same(&["/usr/bin/python3", "-c", r#"
import ctypes as c, errno, os, time
l = c.CDLL(None, use_errno=True); l.shmat.restype = c.c_void_p
def v(f, *a):
    r = f(*a); return errno.errorcode[c.get_errno()] if r in (-1, 2**64 - 1) else r
k = os.getpid() + 77000
i = l.shmget(k, 10000, 0o1600); print(v(l.shmget, k, 10000, 0o3600), v(l.shmget, k, 0, 0) == i, v(l.shmget, k, 20000, 0), v(l.shmget, k + 1, 1, 0))
p, q = c.c_void_p(l.shmat(i, None, 0)), c.c_void_p(l.shmat(i, None, 0o10000)); c.memmove(p, b"padre", 5); print(c.string_at(q, 5))
s = l.semget(0, 2, 0o600); print(v(l.semctl, s, 0, 16, 1), v(l.semctl, s, 0, 12), v(l.semctl, s, 5, 12))
def op(*o): return v(l.semop, s, (c.c_short * (3 * len(o)))(*sum(o, ())), len(o))
print(op((0, -1, 0)), op((0, -1, 0o4000)), op((1, 1, 0), (0, -1, 0o4000)), v(l.semctl, s, 1, 12))
if os.fork() == 0:
    op((0, -1, 0)); print(c.string_at(p, 5), flush=True); c.memmove(p, b"figli", 5); op((1, 3, 0)); os._exit(0)
time.sleep(.05); c.memmove(p, b"dopo!", 5); op((0, 1, 0)); print(op((1, -3, 0)), c.string_at(q, 5)); os.wait()
b = (c.c_long * 14)(); l.shmctl(i, 2, b); print(b[6], b[11]); print(v(l.shmctl, i, 0, None), v(l.shmdt, q), v(l.shmdt, p), v(l.shmdt, p), v(l.shmat, i, None, 0))
t = (c.c_long * 2)(0, 10**7); print(v(l.semtimedop, s, (c.c_short * 3)(0, -1, 0), 1, t), v(l.semctl, s, 0, 0), op((0, 1, 0)))
"#], "");
}

/// Un terminale dentro l'app (xterm, tmux): stessa shell, stesse risposte che su Linux.
#[test]
fn terminale_dentro() {
    same(&["/usr/bin/python3", "-c", r#"
import errno, fcntl, os, pty, select, signal, struct, sys, termios, time
p, m = pty.fork()
if p == 0:
    os.environ["PS1"] = "> "; os.execv("/bin/sh", ["sh", "-i"])
n = os.ptsname(m); print(n.startswith("/dev/pts/"), os.isatty(m))
fcntl.ioctl(m, termios.TIOCSWINSZ, struct.pack("4H", 30, 100, 0, 0))
def fino(x, b=b""):
    while not b.endswith(x): b += os.read(m, 4096)
    return b
print(fino(b"> "))
for c in ["stty size", "[ $(tty) = %s ] && echo stesso" % n, "echo $((6*7)) > /dev/tty", "sleep .1 & wait", "ps -o comm= -t $(tty) | head -1"]:
    os.write(m, c.encode() + b"\n"); print(fino(b"> ").replace(n.encode(), b"T"))
os.write(m, b"sleep 20\n"); time.sleep(.3); os.write(m, b"\x03"); print(fino(b"> "))
os.write(m, b"exit 3\n"); r = b""
try:
    while True: r += os.read(m, 4096)
except OSError as e: print(r, errno.errorcode[e.errno])
print(os.waitstatus_to_exitcode(os.waitpid(p, 0)[1]))
m, s = pty.openpty(); q = select.poll(); q.register(m, 1); q.register(s, 1); print(len(q.poll(0)))
os.write(m, b"riga\n"); print(os.read(s, 99), os.read(m, 99), termios.tcgetattr(s)[3] & 2)
fcntl.ioctl(m, termios.TIOCPKT, struct.pack("i", 1)); os.write(s, b"a\nb"); print(os.read(m, 99)); os.close(m); print(os.read(s, 9))
"#], "");
}

/// Rete: nomi, HTTP, connessioni in parallelo, rifiuti e attese. Senza permesso, niente.
#[test]
fn rete() {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    std::thread::spawn(move || for c in l.incoming() {
        std::thread::spawn(move || {
            use std::io::{BufRead, Read, Write};
            let mut r = std::io::BufReader::new(c.unwrap());
            let lines: Vec<String> = r.by_ref().lines().map(|l| l.unwrap_or_default()).take_while(|l| !l.is_empty()).collect();
            let n = lines.iter().find_map(|l| l.to_lowercase().strip_prefix("content-length: ")?.parse().ok()).unwrap_or(0);
            let mut body = vec![0; n];
            r.read_exact(&mut body).unwrap();
            let Some(first) = lines.first() else { return };
            match first.split(' ').nth(1).unwrap() {
                "/lento" => std::thread::sleep(std::time::Duration::from_secs(5)),
                "/tanto" => body = vec![b'x'; 3_000_000],
                p => body.extend(p.as_bytes()),
            }
            let _ = write!(r.get_mut(), "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len()).and_then(|_| r.get_mut().write_all(&body));
            // Un'altra prova può aver sdoppiato il processo adesso, con questa connessione aperta: chiuderla qui non basta.
            let _ = r.get_ref().shutdown(std::net::Shutdown::Write);
        });
    });
    let net = Wire::new(port);
    let go = |net: Option<&Wire>, args: &[&str]| {
        let r = run_net(&mut Real::new(), "/tmp", args, "", None, net.map(|n| n as _), |_, _| {});
        println!("{:>5} ms {args:?} -> {} {}", r.ms, r.code, r.missing);
        if r.code != 0 {
            println!("{}", r.err);
        }
        r.out
    };
    let py = |c: &str| go(Some(&net), &["/usr/bin/python3", "-c", c]);
    assert_eq!(py("import urllib.request as u; print(u.urlopen('http://prova.test/ciao').read(), len(u.urlopen('http://prova.test/tanto').read()), u.urlopen('http://prova.test/x', b'y' * 200000).read()[-3:])"), "b'/ciao' 3000000 b'y/x'\n");
    assert_eq!(py("import socket as s; print(s.gethostbyname('prova.test'), s.create_connection(('prova.test', 80)).getpeername())\ntry: s.gethostbyname('altro.test')\nexcept OSError as e: print(e)\nfor a in ('10.9.9.9', 99), ('127.0.0.1', 80):\n try: s.create_connection(a)\n except OSError as e: print(e)"), "10.1.2.3 ('10.1.2.3', 80)\n[Errno -5] No address associated with hostname\n[Errno 111] Connection refused\n[Errno 111] Connection refused\n");
    assert_eq!(py("import urllib.request as u\ntry: u.urlopen('http://prova.test/lento', timeout=0.2)\nexcept OSError as e: print(e)"), "timed out\n");
    assert_eq!(py(r#"
import asyncio
async def f(i):
    r, w = await asyncio.open_connection('prova.test', 80)
    w.write(b'GET /%d HTTP/1.0\r\n\r\n' % i); await w.drain()
    d = await r.read(); w.close(); return d[-1:]
async def m(): print(b''.join(await asyncio.gather(*(f(i) for i in range(10)))))
asyncio.run(m())"#), "b'0123456789'\n");
    if std::path::Path::new("/usr/bin/curl").exists() {
        assert_eq!(go(Some(&net), &["curl", "-s", "http://prova.test/{a,b}", "-d", "z"]), "z/az/b");
    }
    assert_eq!(go(None, &["/usr/bin/python3", "-c", "import socket as s\ntry: s.create_connection(('10.1.2.3', 80))\nexcept OSError as e: print(e)"]), "[Errno 13] Permission denied\n");
    // Prima chiede, e intanto aspetta: qui la persona dice di no.
    let mut asked = 0;
    let r = run(&mut Real::new(), "/tmp", &["/usr/bin/python3", "-c", "import socket as s\ntry: s.socket()\nexcept OSError as e: print(e)"], "", None, |s| {
        asked += s.asks_net as u32;
        (s.may_ask, s.asks_net) = (asked == 0, false);
    });
    assert_eq!((r.out.as_str(), asked), ("[Errno 13] Permission denied\n", 1));
}
