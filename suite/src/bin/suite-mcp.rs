//! Server MCP della suite su stdin/stdout (un messaggio JSON-RPC per riga).
//! I percorsi degli strumenti sono file veri dell'host.
use std::io::{BufRead, Write};
use suite::mcp::Server;

fn main() {
    let mut s = Server::default();
    s.state.load = |p| std::fs::read(p).ok();
    s.state.save = |p, b| std::fs::write(p, b).is_ok();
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
