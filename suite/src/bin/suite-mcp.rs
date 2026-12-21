//! Server MCP della suite su stdin/stdout (un messaggio JSON-RPC per riga).
//! I percorsi degli strumenti sono file veri dell'host.
use std::io::{BufRead, Write};
use suite::mcp::Server;

fn main() {
    let mut s = Server::default();
    s.state.load = |p| std::fs::read(p).ok();
    s.state.save = |p, b| std::fs::write(p, b).is_ok();
    // le sorgenti di Biblioteca vanno in rete con curl, se c'è; le pause rispettano le API
    s.state.fetch = fetch;
    s.state.wait = |ms| std::thread::sleep(std::time::Duration::from_millis(ms));
    let mut out = std::io::stdout().lock();
    for line in std::io::stdin().lock().lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        if let Some(r) = s.handle(&line) {
            if writeln!(out, "{r}").and_then(|_| out.flush()).is_err() {
                break;
            }
        }
    }
}

fn fetch(g: &suite::biblioteca::servers::Get) -> Result<Vec<u8>, String> {
    if g.url.starts_with("demo:") {
        return suite::biblioteca::servers::offline(g);
    }
    if !(g.url.starts_with("https://") || g.url.starts_with("http://")) {
        return Err(format!("indirizzo non valido: {}", g.url));
    }
    let mut c = std::process::Command::new("curl");
    c.args(["-sSfL", "--max-time", "30", "--proto", "=https,http"]);
    for (k, v) in &g.headers {
        c.arg("-H").arg(format!("{k}: {v}"));
    }
    let out = c.arg("--").arg(&g.url).output().map_err(|e| format!("curl: {e}"))?;
    if out.status.success() {
        Ok(out.stdout)
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
    }
}
