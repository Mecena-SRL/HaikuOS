//! Runner test262 (solo sviluppo): `cargo run --release --example test262 -- /tmp/test262 test/built-ins/Array [-v] [-n N] [-f filtro]`
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use web::js::Interp;

const SKIP: &[&str] = &[
    "Proxy", "SharedArrayBuffer", "Atomics", "BigInt", "Temporal", "decorators", "tail-call-optimization", "ShadowRealm", "Intl", "import-assertions", "import-attributes",
    "source-phase-imports", "FinalizationRegistry", "WeakRef", "cross-realm", "resizable-arraybuffer", "ArrayBuffer", "TypedArray", "DataView", "Float16Array", "Reflect.construct",
    "dynamic-import", "top-level-await", "explicit-resource-management", "regexp-v-flag", "regexp-lookbehind", "regexp-named-groups", "regexp-unicode-property-escapes", "regexp-match-indices",
    "regexp-modifiers", "regexp-duplicate-named-groups", "iterator-helpers", "set-methods", "Array.fromAsync", "async-iteration", "json-parse-with-source", "uint8array-base64", "upsert",
    "legacy-regexp", "RegExp.escape", "Math.sumPrecise", "joint-iteration", "iterator-sequencing", "immutable-arraybuffer", "nonextensible-applies-to-private", "Error.isError",
];

fn meta(src: &str) -> (Vec<String>, Vec<String>, Vec<String>, Option<(String, String)>) {
    let (mut inc, mut flags, mut feats, mut neg) = (vec![], vec![], vec![], None);
    let Some(a) = src.find("/*---") else { return (inc, flags, feats, neg) };
    let Some(b) = src.find("---*/") else { return (inc, flags, feats, neg) };
    let fm = &src[a + 5..b];
    let list = |lines: &Vec<&str>, i: usize, key: &str| -> Vec<String> {
        let l = lines[i].trim()[key.len()..].trim();
        let mut out = vec![];
        if l.starts_with('[') {
            out = l.trim_matches(|c| c == '[' || c == ']').split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
        } else {
            let mut j = i + 1;
            while j < lines.len() && lines[j].trim().starts_with('-') {
                out.push(lines[j].trim()[1..].trim().to_string());
                j += 1;
            }
        }
        out
    };
    let lines: Vec<&str> = fm.lines().collect();
    for i in 0..lines.len() {
        let t = lines[i];
        if t.starts_with("includes:") { inc = list(&lines, i, "includes:") }
        else if t.starts_with("flags:") { flags = list(&lines, i, "flags:") }
        else if t.starts_with("features:") { feats = list(&lines, i, "features:") }
        else if t.starts_with("negative:") {
            let (mut p, mut ty) = (String::new(), String::new());
            for l in &lines[i + 1..] {
                if !l.starts_with(' ') { break }
                let l = l.trim();
                if let Some(x) = l.strip_prefix("phase:") { p = x.trim().into() }
                if let Some(x) = l.strip_prefix("type:") { ty = x.trim().into() }
            }
            neg = Some((p, ty));
        }
    }
    (inc, flags, feats, neg)
}

fn walk(d: &Path, out: &mut Vec<PathBuf>) {
    let mut es: Vec<_> = fs::read_dir(d).unwrap().flatten().map(|e| e.path()).collect();
    es.sort();
    for p in es {
        if p.is_dir() { walk(&p, out) } else if p.to_string_lossy().ends_with(".js") && !p.to_string_lossy().contains("_FIXTURE") { out.push(p) }
    }
}

const PRE: &str = "var print=function(s){console.log(s)};var $262={global:globalThis,gc:function(){},evalScript:function(s){return (0,eval)(s)},agent:{}};var $DONOTEVALUATE=function(){throw 'Test262: This statement should not be evaluated.'};\n";

fn run(root: &Path, path: &Path, src: &str, inc: &[String], flags: &[String], neg: &Option<(String, String)>) -> Result<(), String> {
    let mut code = String::new();
    if flags.iter().any(|f| f == "raw") { code.push_str(src) } else {
        if flags.iter().any(|f| f == "onlyStrict") { code.push_str("\"use strict\";\n") }
        code.push_str(PRE);
        let mut files = vec!["assert.js".to_string(), "sta.js".to_string()];
        if flags.iter().any(|f| f == "async") { files.push("doneprintHandle.js".into()) }
        files.extend(inc.iter().cloned());
        for f in files {
            code.push_str(&fs::read_to_string(root.join("harness").join(&f)).map_err(|e| format!("{f}: {e}"))?);
            code.push('\n');
        }
        code.push_str(src);
    }
    let _ = path;
    let mut it = Interp::new();
    it.max_steps = 3_000_000;
    let r: Result<(), String> = it.eval_source(&code).map(|_| ());
    let r = match r { Ok(()) => { let t = it.run_timers(1000); t.map_err(|e| it.show(&e)) } e => e };
    let is_async = flags.iter().any(|f| f == "async");
    let r = match r {
        Ok(()) if is_async => {
            if it.log.iter().any(|l| l.starts_with("Test262:AsyncTestComplete")) { Ok(()) }
            else { Err(it.log.iter().find(|l| l.contains("Test262:AsyncTestFailure")).cloned().unwrap_or("async non finito".into())) }
        }
        r => r,
    };
    match (r, neg) {
        (Ok(()), None) => Ok(()),
        (Ok(()), Some(_)) => Err("atteso errore".into()),
        (Err(e), None) => Err(e),
        (Err(e), Some((ph, ty))) => if e.contains(ty.as_str()) || (ph == "parse" && e.starts_with("SyntaxError")) { Ok(()) } else { Err(format!("atteso {ty}, avuto {e}")) },
    }
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let root = PathBuf::from(&a[0]);
    let verbose = a.iter().any(|x| x == "-v");
    let filt = a.iter().position(|x| x == "-f").map(|i| a[i + 1].clone());
    let dirs: Vec<&String> = a[1..].iter().filter(|x| !x.starts_with('-')).collect();
    let dirs: Vec<&String> = dirs.into_iter().filter(|d| root.join(d).exists()).collect();
    let mut table: BTreeMap<String, (u32, u32, u32)> = BTreeMap::new();
    for d in dirs {
        let mut files = vec![];
        walk(&root.join(d), &mut files);
        let e = table.entry(d.clone()).or_default();
        for f in files {
            if let Some(x) = &filt { if !f.to_string_lossy().contains(x.as_str()) { continue } }
            let src = fs::read_to_string(&f).unwrap_or_default();
            let (inc, flags, feats, neg) = meta(&src);
            if flags.iter().any(|x| x == "module") || feats.iter().any(|x| SKIP.contains(&x.as_str())) || src.contains("$262.createRealm") || src.contains("$262.agent") || src.contains("detachArrayBuffer") { e.2 += 1; continue }
            if a.iter().any(|x| x == "-t") { eprintln!("{}", f.display()) }
            let (r2, f2) = (root.clone(), f.clone());
            let h = std::thread::Builder::new().stack_size(256 << 20).spawn(move || run(&r2, &f2, &src, &inc, &flags, &neg)).unwrap();
            match h.join() {
                Ok(Ok(())) => e.0 += 1,
                Ok(Err(m)) => { e.1 += 1; if verbose { println!("FAIL {} : {}", f.strip_prefix(&root).unwrap().display(), m.lines().next().unwrap_or("")) } }
                Err(_) => { e.1 += 1; if verbose { println!("FAIL {} : PANIC", f.strip_prefix(&root).unwrap().display()) } }
            }
        }
        println!("{d}: pass {} fail {} skip {} ({:.1}%)", e.0, e.1, e.2, 100.0 * e.0 as f64 / (e.0 + e.1).max(1) as f64);
    }
}
