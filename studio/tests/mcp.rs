//! Server MCP pilotato con un copione di righe JSON, come farebbe un client sul trasporto stdio.

use haiku_studio::json::{parse, Value};
use haiku_studio::mcp::serve;

fn run(path: &str, script: &[&str]) -> Vec<Value> {
    let input = script.join("\n");
    let mut out = Vec::new();
    serve(path, input.as_bytes(), &mut out).unwrap();
    String::from_utf8(out).unwrap().lines().map(|l| parse(l).unwrap()).collect()
}

fn text(v: &Value) -> &str {
    v.get("result").get("content").arr().unwrap()[0].get("text").str().unwrap()
}

fn is_error(v: &Value) -> bool {
    *v.get("result").get("isError") == Value::Bool(true)
}

fn temp(name: &str) -> String {
    let p = std::env::temp_dir().join(format!("haiku-studio-{}-{name}.hgame", std::process::id()));
    let _ = std::fs::remove_file(&p);
    p.to_str().unwrap().into()
}

#[test]
fn session() {
    let path = temp("session");
    let r = run(
        &path,
        &[
            r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2024-11-05","capabilities":{},"clientInfo":{"name":"t","version":"1"}}}"#,
            r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
            r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#,
            r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"write","arguments":{"text":"game start=villaggio:0,1\nevent fine\n  say \"Anziano\" \"Grazie!\"\n  win\nend\nmap villaggio \"Villaggio\"\n  |.....\n  |.....\n  npc 1 1 look=vecchio name=\"Anziano\" event=fine\nend"}}}"#,
            r#"{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"paint","arguments":{"map":"villaggio","x":3,"y":0,"w":2,"h":2,"tile":"~"}}}"#,
            r#"{"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"place","arguments":{"map":"villaggio","line":"chest 0 0 item=inesistente"}}}"#,
            r#"{"jsonrpc":"2.0","id":6,"method":"tools/call","params":{"name":"check","arguments":{}}}"#,
            r#"{"jsonrpc":"2.0","id":"r","method":"tools/call","params":{"name":"read","arguments":{"kind":"map","id":"villaggio"}}}"#,
            r#"{"jsonrpc":"2.0","id":8,"method":"nope"}"#,
            r#"{"jsonrpc":"2.0","id":9,"method":"tools/call","params":{"name":"boh"}}"#,
            r#"{oops"#,
            r#"{"jsonrpc":"2.0","id":10,"method":"ping"}"#,
        ],
    );
    // La notifica non ha risposta: 11 risposte per 12 righe.
    assert_eq!(r.len(), 11);
    let init = r[0].get("result");
    assert_eq!(init.get("protocolVersion").str(), Some("2024-11-05"));
    assert_eq!(init.get("serverInfo").get("name").str(), Some("haiku-studio"));
    assert!(!init.get("capabilities").get("tools").is_null());

    let tools = r[1].get("result").get("tools").arr().unwrap();
    let names: Vec<&str> = tools.iter().map(|t| t.get("name").str().unwrap()).collect();
    for n in ["guide", "read", "list", "write", "remove", "paint", "rows", "place", "unplace", "new_map", "add_presets", "check", "presets"] {
        assert!(names.contains(&n), "{n}");
    }
    assert!(tools.iter().all(|t| t.get("inputSchema").get("type").str() == Some("object")));

    assert!(!is_error(&r[2]), "{}", text(&r[2]));
    assert!(text(&r[2]).contains("game, map villaggio, event fine"), "{}", text(&r[2]));
    assert!(text(&r[3]).contains("Dipinte 4 celle"));
    // Oggetto inesistente: errore nuovo, modifica rifiutata.
    assert!(is_error(&r[4]) && text(&r[4]).contains("'inesistente' non esiste"), "{}", text(&r[4]));
    // Il gioco ha un finale raggiungibile: niente avviso sul finale.
    assert!(!text(&r[5]).contains("finale"), "{}", text(&r[5]));
    assert_eq!(r[6].get("id").str(), Some("r"));
    assert!(text(&r[6]).contains("|...~~\n"), "{}", text(&r[6]));
    assert!(!text(&r[6]).contains("chest"));
    assert_eq!(r[7].get("error").get("code").num(), Some(-32601.0));
    assert_eq!(r[8].get("error").get("code").num(), Some(-32602.0));
    assert_eq!(r[9].get("error").get("code").num(), Some(-32700.0));
    assert_eq!(r[10].get("result"), &Value::Obj(vec![]));

    // Salvato su disco e ricaricato da una nuova sessione.
    let saved = std::fs::read_to_string(&path).unwrap();
    assert!(saved.contains("  |...~~\n") && !saved.contains("inesistente"));
    let r = run(&path, &[r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"list"}}"#]);
    assert!(text(&r[0]).contains("event (1): fine"), "{}", text(&r[0]));
    let _ = std::fs::remove_file(&path);
}

#[test]
fn unknown_version_gets_ours() {
    let path = temp("version");
    let r = run(&path, &[r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"1999-01-01"}}"#]);
    assert_eq!(r[0].get("result").get("protocolVersion").str(), Some(haiku_studio::mcp::PROTOCOL));
    // Il file mancante viene creato con il progetto iniziale.
    assert!(std::fs::read_to_string(&path).unwrap().contains("map villaggio"));
    let _ = std::fs::remove_file(&path);
}

#[test]
fn listen_describes_and_writes_wav() {
    let path = temp("listen");
    let wav = std::env::temp_dir().join(format!("haiku-studio-{}-listen.wav", std::process::id()));
    let call = format!(
        r#"{{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{{"name":"listen","arguments":{{"id":"battaglia","seconds":1,"wav":"{}"}}}}}}"#,
        wav.to_str().unwrap()
    );
    let r = run(
        &path,
        &[
            r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18"}}"#,
            &call,
            r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"listen","arguments":{"id":"colpo"}}}"#,
            r#"{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"listen","arguments":{"id":"nulla"}}}"#,
            r#"{"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"add_presets","arguments":{"what":"audio"}}}"#,
        ],
    );
    let t = text(&r[1]);
    assert!(t.contains("canzone battaglia") && t.contains("150 bpm") && t.contains("picco"), "{t}");
    let data = std::fs::read(&wav).unwrap();
    assert_eq!(&data[..4], b"RIFF");
    assert_eq!(data.len(), 44 + 44_100 * 2);
    assert!(text(&r[2]).contains("effetto colpo"));
    assert!(is_error(&r[3]));
    assert!(text(&r[4]).contains("voci aggiunte"), "{}", text(&r[4]));
    assert!(std::fs::read_to_string(&path).unwrap().contains("song battaglia"));
    let _ = std::fs::remove_file(&wav);
    let _ = std::fs::remove_file(&path);
}
