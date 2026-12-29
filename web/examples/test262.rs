//! Prova con la suite ufficiale (solo sviluppo): `cargo run --release --example test262 -- /tmp/test262 test/built-ins/Array… [-v] [-f filtro]`
use web::js::{value::*, *};
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{atomic::{AtomicUsize, Ordering}, Mutex};

/// Proposte non ancora nello standard e cose che non facciamo: un mondo solo, niente memoria condivisa.
const SKIP: &[&str] = &[
    "SharedArrayBuffer", "Temporal", "decorators", "tail-call-optimization", "ShadowRealm", "source-phase-imports", "source-phase-imports-module-source", "cross-realm",
    "resizable-arraybuffer", "explicit-resource-management", "json-parse-with-source", "legacy-regexp", "Math.sumPrecise", "joint-iteration", "immutable-arraybuffer",
    "nonextensible-applies-to-private", "import-defer", "export-defer", "import-text", "import-bytes", "await-dictionary", "error-stack-accessor", "Iterator.prototype.join",
    "regexp-buffer-boundaries", "iterator-chunking", "iterator-includes", "host-gc-required", "canonical-tz", "Intl.DurationFormat", "Intl.Era-monthcode", "Intl.Locale-info",
];

#[derive(Default)]
struct Meta {
    inc: Vec<String>,
    flags: Vec<String>,
    feats: Vec<String>,
    neg: Option<(String, String)>,
}
fn meta(src: &str) -> Meta {
    let mut m = Meta::default();
    let (Some(a), Some(b)) = (src.find("/*---"), src.find("---*/")) else { return m };
    let head = src[a + 5..b].replace('\r', "\n");
    let lines: Vec<&str> = head.lines().collect();
    let list = |i: usize, key: &str| -> Vec<String> {
        let l = lines[i].trim()[key.len()..].trim();
        if l.starts_with('[') {
            let mut t = l.to_string();
            for l in &lines[i + 1..] {
                if t.contains(']') { break }
                t.push_str(l.trim());
            }
            return t.trim_matches(|c| c == '[' || c == ']').split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
        }
        lines[i + 1..].iter().map_while(|l| l.trim().strip_prefix('-')).map(|s| s.trim().to_string()).collect()
    };
    for (i, t) in lines.iter().enumerate() {
        if t.starts_with("includes:") { m.inc = list(i, "includes:") }
        else if t.starts_with("flags:") { m.flags = list(i, "flags:") }
        else if t.starts_with("features:") { m.feats = list(i, "features:") }
        else if t.starts_with("negative:") {
            let get = |k: &str| lines[i + 1..].iter().take_while(|l| l.starts_with(' ')).find_map(|l| l.trim().strip_prefix(k)).unwrap_or("").trim().to_string();
            m.neg = Some((get("phase:"), get("type:")));
        }
    }
    m
}

fn walk(d: &Path, out: &mut Vec<PathBuf>) {
    if d.is_file() { return out.push(d.into()) }
    let mut es: Vec<_> = fs::read_dir(d).into_iter().flatten().flatten().map(|e| e.path()).collect();
    es.sort();
    for p in es {
        if p.is_dir() { walk(&p, out) } else if p.to_string_lossy().ends_with(".js") && !p.to_string_lossy().contains("_FIXTURE") { out.push(p) }
    }
}

// Ogni prova ha 2 GB: qualcuna chiede tutta la memoria che c'è, e il debito dei testi è uno per i quattro fili.
const MEM: usize = 2 << 30;
static FREE: [AtomicUsize; 64] = [const { AtomicUsize::new(MEM) }; 64];
thread_local!(static ME: Cell<usize> = const { Cell::new(0) });
struct Counted;
// SAFETY: passa tutto a `System`; tiene solo il conto dei byte del filo.
unsafe impl GlobalAlloc for Counted {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        FREE[ME.get()].fetch_sub(l.size(), Ordering::Relaxed);
        System.alloc(l)
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        FREE[ME.get()].fetch_add(l.size(), Ordering::Relaxed);
        System.dealloc(p, l)
    }
}
#[global_allocator]
static A: Counted = Counted;

const PRE: &str = "var print=s=>console.log(s);var $262={global:globalThis,gc:__gc,evalScript:__script,detachArrayBuffer:b=>{b.detached||b.transfer()},agent:{},IsHTMLDDA:__all()};for(let k of ['__gc','__script','__all'])delete globalThis[k];";

fn n_gc(it: &mut Interp, _: &Value, _: &[Value]) -> Res { it.gc(); Ok(Value::Undef) }
fn n_script(it: &mut Interp, _: &Value, a: &[Value]) -> Res { let s = it.to_str(&a[0])?; it.run_source(s.as_str(), "script", true) }

fn load(it: &mut Interp) {
    it.run_jobs();
    loop {
        let w = std::mem::take(&mut it.loader.wants);
        if w.is_empty() { break }
        for u in w {
            match fs::read_to_string(&u) { Ok(t) => it.module_text(&u, Ok(&t)), Err(e) => it.module_text(&u, Err(&e.to_string())) }
        }
        it.run_jobs();
    }
}

fn run(root: &Path, path: &Path, src: &str, m: &Meta, strict: bool, gc: bool) -> Result<(), String> {
    let has = |f: &str| m.flags.iter().any(|x| x == f);
    let mut it = Interp::new();
    if gc { it.gc_at = 0 }
    it.max_steps = 30_000_000;
    it.free = &FREE[ME.get()];
    it.free.store(MEM, Ordering::Relaxed);
    it.set_clock(1.7e12);
    let g = it.global;
    for (n, f) in [("__gc", n_gc as Native), ("__script", n_script), ("__all", |_, _, _| Ok(web::js::value::ALL.into()))] {
        let f = it.new_clos(n, 0, f, vec![]);
        it.set_raw(g, n, f.into(), WC);
    }
    if !has("raw") {
        let mut files = vec!["assert.js", "sta.js"];
        if has("async") { files.push("doneprintHandle.js") }
        files.extend(m.inc.iter().map(|s| s.as_str()));
        it.run_source(PRE, "pre", false).map_err(|e| it.describe(&e))?;
        for f in files {
            let t = fs::read_to_string(root.join("harness").join(f)).map_err(|e| format!("{f}: {e}"))?;
            it.run_source(&t, f, false).map_err(|e| format!("{f}: {}", it.describe(&e)))?;
        }
    }
    let url = path.to_string_lossy();
    let r = if has("module") {
        let p = it.module_run(&url, Some(src));
        it.keep.push(p);
        load(&mut it);
        it.run_timers(1000);
        load(&mut it);
        match it.promise_state(p) {
            Some(Err(e)) => Err(e),
            Some(Ok(_)) => Ok(()),
            None => return Err("modulo non concluso".into()),
        }
    } else {
        let r = if strict { it.run_source(&format!("\"use strict\";\n{src}"), &url, false) } else { it.run_source(src, &url, false) };
        load(&mut it);
        it.run_timers(1000);
        load(&mut it);
        r.map(|_| ())
    };
    let r = r.map_err(|e| it.describe(&e));
    if let Some(why) = it.halt { return Err(why.into()) }
    match (r, &m.neg) {
        (Ok(()), None) if has("async") => {
            if it.log.iter().any(|l| l.starts_with("Test262:AsyncTestComplete")) { return Ok(()) }
            Err(it.log.first().cloned().unwrap_or("async non finito".into()))
        }
        (Ok(()), None) => Ok(()),
        (Ok(()), Some((_, t))) => Err(format!("atteso {t}")),
        (Err(e), None) => Err(e),
        (Err(e), Some((_, t))) => if e.starts_with(t.as_str()) { Ok(()) } else { Err(format!("atteso {t}, avuto {e}")) },
    }
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let root = PathBuf::from(&a[0]);
    let flag = |x: &str| a.iter().any(|y| y == x);
    let val = |x: &str| a.iter().position(|y| y == x).map(|i| a[i + 1].clone());
    let (verbose, trace, filt, gc) = (flag("-v"), flag("-t"), val("-f"), flag("-g"));
    let cores = std::thread::available_parallelism().map_or(4, |n| n.get());
    std::panic::set_hook(Box::new(|_| {}));
    let mut total = (0, 0, 0);
    for d in a[1..].iter().filter(|d| root.join(d).exists()) {
        let mut files = vec![];
        walk(&root.join(d), &mut files);
        files.retain(|f| filt.as_ref().is_none_or(|x| f.to_string_lossy().contains(x.as_str())));
        let next = AtomicUsize::new(0);
        let out: Mutex<BTreeMap<usize, Vec<String>>> = Mutex::default();
        let count = Mutex::new((0u32, 0u32, 0u32));
        std::thread::scope(|s| {
            let (next, files, count, out, root) = (&next, &files, &count, &out, &root);
            for me in 0..cores.min(FREE.len()) {
                std::thread::Builder::new().stack_size(1 << 30).spawn_scoped(s, move || loop {
                    ME.set(me);
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    let Some(f) = files.get(i) else { break };
                    let src = String::from_utf8_lossy(&fs::read(f).unwrap_or_default()).into_owned();
                    let m = meta(&src);
                    let has = |x: &str| m.flags.iter().any(|y| y == x);
                    if m.feats.iter().any(|x| SKIP.contains(&x.as_str())) || src.contains("$262.createRealm") || src.contains("$262.agent") || src.contains("SharedArrayBuffer") || has("CanBlockIsFalse") {
                        count.lock().unwrap().2 += 1;
                        continue;
                    }
                    if trace { eprintln!("{}", f.display()) }
                    let modes: &[bool] = if has("onlyStrict") { &[true] } else if has("noStrict") || has("raw") || has("module") { &[false] } else { &[false, true] };
                    let mut bad = vec![];
                    for &st in modes {
                        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run(root, f, &src, &m, st, gc))).unwrap_or_else(|e| {
                            Err(format!("PANIC {}", e.downcast_ref::<String>().map(|s| s.as_str()).or(e.downcast_ref::<&str>().copied()).unwrap_or("")))
                        });
                        if let Err(e) = r { bad.push(format!("FAIL {}{} : {}", f.strip_prefix(root).unwrap().display(), if st { " (strict)" } else { "" }, e.lines().next().unwrap_or(""))) }
                    }
                    let mut c = count.lock().unwrap();
                    if bad.is_empty() { c.0 += 1 } else { c.1 += 1; bad.truncate(1); out.lock().unwrap().insert(i, bad); }
                }).unwrap();
            }
        });
        if verbose { for l in out.into_inner().unwrap().values().flatten() { println!("{l}") } }
        let c = count.into_inner().unwrap();
        println!("{d}: pass {} fail {} skip {} ({:.1}%)", c.0, c.1, c.2, 100.0 * c.0 as f64 / (c.0 + c.1).max(1) as f64);
        total = (total.0 + c.0, total.1 + c.1, total.2 + c.2);
    }
    println!("TOTALE: pass {} fail {} skip {} ({:.2}%)", total.0, total.1, total.2, 100.0 * total.0 as f64 / (total.0 + total.1).max(1) as f64);
}
