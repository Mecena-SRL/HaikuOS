//! `hdev build <arch> <dir>...`: legge `haiku.toml` di ogni dir, compila in ordine.
//! `hdev install <repo-git|cartella> <prefix>`: compila e installa `<prefix>/bin/<name>`.

use devtools::{build, graph, install, manifest::{Manifest, Package}};
use std::collections::BTreeMap;
use std::path::Path;

const USO: &str = "uso: hdev build <arch> <dir>... | hdev install <repo-git|cartella> <prefix> [haiku.toml]";

fn main() {
    if let Err(e) = real_main() {
        eprintln!("hdev: {e}");
        std::process::exit(1);
    }
}

fn real_main() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        ["build", arch, dirs @ ..] if !dirs.is_empty() => build_cmd(arch, dirs),
        ["install", src, prefix] => install_cmd(src, prefix, None),
        ["install", src, prefix, manifest] => install_cmd(src, prefix, Some(manifest)),
        _ => Err(USO.into()),
    }
}

fn build_cmd(arch: &str, dirs: &[&str]) -> Result<(), String> {
    let mut pkgs: Vec<Package> = Vec::new();
    for d in dirs {
        let src = std::fs::read_to_string(format!("{d}/haiku.toml")).map_err(|e| format!("{d}: {e}"))?;
        pkgs.push(Manifest::parse(&src)?.package);
    }
    let deps: BTreeMap<String, Vec<String>> =
        pkgs.iter().map(|p| (p.name.clone(), p.deps.clone())).collect();
    let order = graph::build_order(&deps)?;
    let steps = build::plan(&pkgs, &order, arch)?;
    let n = build::run(&steps, build::exec_shell)?;
    println!("hdev: {n} passi completati per {arch}");
    Ok(())
}

fn install_cmd(src: &str, prefix: &str, manifest: Option<&str>) -> Result<(), String> {
    let work = std::env::temp_dir().join(format!("hdev-install-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).map_err(|e| e.to_string())?;
    let result = install::fetch(src, &work).and_then(|dir| {
        // Manifest esterno per repo clonati (non tocca le cartelle locali dell'utente).
        if let (Some(m), true) = (manifest, dir.starts_with(&work)) {
            std::fs::copy(m, dir.join("haiku.toml")).map_err(|e| format!("{m}: {e}"))?;
        }
        install::install(&dir, Path::new(prefix))
    });
    let _ = std::fs::remove_dir_all(&work);
    let dest = result?;
    println!("hdev: installato {}", dest.display());
    Ok(())
}
