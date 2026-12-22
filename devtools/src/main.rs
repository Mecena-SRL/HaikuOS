//! `hdev build <arch> <dir>...`: legge `haiku.toml` di ogni dir, compila in ordine.
//! `hdev install <repo-git|cartella> <prefix>`: compila e installa `<prefix>/bin/<name>`.

use devtools::{build, graph, install, manifest::{Manifest, Package}};
use std::collections::BTreeMap;
use std::path::Path;

const USO: &str = "uso: hdev build <arch> <dir>... | hdev install <repo-git|cartella> <prefix> [haiku.toml] | hdev deepseek key (chiave letta da stdin) | hdev sign <build> <immagine> (seme hex da stdin) | hdev seal <build> <impronta-hex> <out.sig> (seme hex da stdin) | hdev pubkey (seme hex da stdin) | hdev hpk build <dir> <out.hpk> <catena-hex> [target-cargo] (seme sviluppatore da stdin) | hdev hpk info <file.hpk> [radice-hex] | hdev hpk sign-root <chiave-sviluppatore-hex> (seme radice da stdin)";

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
        ["deepseek", "key"] => deepseek_key_cmd(),
        ["sign", build, image] => sign_cmd(build, image),
        ["seal", build, digest, out] => seal_cmd(build, digest, out),
        ["pubkey"] => seed_stdin().map(|s| println!("{}", devtools::release::public_key(&s))),
        ["hpk", "build", dir, out, chain, rest @ ..] if rest.len() <= 1 => hpk_build(dir, out, chain, rest.first().copied()),
        ["hpk", "info", file] => hpk_info(file, None),
        ["hpk", "info", file, root] => hpk_info(file, Some(root)),
        ["hpk", "sign-root", dev] => {
            let dev = devtools::hpk::unhex::<32>(dev)?;
            seed_stdin().map(|s| println!("{}", devtools::release::hex(&haiku_pkg::sign_dev_key(&s, &dev))))
        }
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

/// Seme della chiave di rilascio da stdin: non resta nella cronologia della shell.
fn seed_stdin() -> Result<[u8; 32], String> {
    let mut line = String::new();
    std::io::stdin().read_line(&mut line).map_err(|e| e.to_string())?;
    devtools::release::parse_seed(&line)
}

/// Firma l'impronta del volume sigillato del sistema (`x86/scripts/mkseal.sh`).
fn seal_cmd(build: &str, digest: &str, out: &str) -> Result<(), String> {
    let build: u32 = build.parse().map_err(|_| "build: numero non valido")?;
    let digest = devtools::hpk::unhex::<32>(digest)?;
    std::fs::write(out, devtools::release::seal(build, &digest, &seed_stdin()?)).map_err(|e| format!("{out}: {e}"))
}

fn sign_cmd(build: &str, image: &str) -> Result<(), String> {
    let build: u32 = build.parse().map_err(|_| "build: numero non valido")?;
    let img = std::fs::read(image).map_err(|e| format!("{image}: {e}"))?;
    print!("{}", devtools::release::manifest(build, &img, &seed_stdin()?));
    Ok(())
}

fn hpk_build(dir: &str, out: &str, chain: &str, target: Option<&str>) -> Result<(), String> {
    let chain = std::fs::read_to_string(chain).map_err(|e| format!("{chain}: {e}"))?;
    let b = devtools::hpk::build(Path::new(dir), &seed_stdin()?, &devtools::hpk::unhex::<64>(&chain)?, target)?;
    std::fs::write(out, &b).map_err(|e| format!("{out}: {e}"))?;
    println!("hdev: {out} ({} byte)", b.len());
    Ok(())
}

fn hpk_info(file: &str, root: Option<&str>) -> Result<(), String> {
    let b = std::fs::read(file).map_err(|e| format!("{file}: {e}"))?;
    let root = root.map(devtools::hpk::unhex::<32>).transpose()?;
    print!("{}", devtools::hpk::info(&b, root.as_ref())?);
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

/// Legge la chiave da stdin (una riga) e la salva per Hermes in `$HERMES_HOME` o `~/.hermes`.
fn deepseek_key_cmd() -> Result<(), String> {
    let home = match std::env::var_os("HERMES_HOME") {
        Some(h) => std::path::PathBuf::from(h),
        None => std::path::PathBuf::from(std::env::var_os("HOME").ok_or("HOME non impostata")?).join(".hermes"),
    };
    let mut key = String::new();
    std::io::stdin().read_line(&mut key).map_err(|e| e.to_string())?;
    let file = devtools::deepseek::set_key(&home, key.trim())?;
    println!("hdev: chiave DeepSeek salvata in {}", file.display());
    Ok(())
}
