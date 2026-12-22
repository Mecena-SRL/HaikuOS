//! MCP (JSON-RPC 2.0) per le app della suite: un messaggio per riga.
//! Il protocollo sta qui (no_std, testabile); il trasporto stdio in `bin/suite-mcp.rs`.
//! Ogni app registra i suoi strumenti con `tools()` nel proprio modulo.
use crate::json::{self, obj, Value};
use crate::{biblioteca, diapason, kairos, lumen, moviola, musica, proiettore};
use alloc::{format, string::String, vec, vec::Vec};

/// Versione del protocollo MCP preferita; le altre si accettano se il client le chiede.
pub const PROTOCOL: &str = "2025-06-18";
const PROTOCOLS: [&str; 3] = [PROTOCOL, "2025-03-26", "2024-11-05"];

/// Un documento aperto per ciascuna app, più l'accesso ai file (sull'host: `std::fs`).
#[derive(Clone)]
pub struct State {
    pub library: kairos::Library,
    pub song: diapason::Song,
    pub project: moviola::Project,
    pub shelf: biblioteca::Shelf,
    pub music: musica::Musica,
    pub cinema: proiettore::Session,
    pub load: fn(&str) -> Option<Vec<u8>>,
    pub save: fn(&str, &[u8]) -> bool,
    /// Rete per le sorgenti di Biblioteca (senza: solo il catalogo di prova) e pausa in ms tra
    /// le richieste, per rispettare i limiti delle API.
    pub fetch: fn(&biblioteca::servers::Get) -> Result<Vec<u8>, String>,
    pub wait: fn(u64),
}

impl Default for State {
    fn default() -> State {
        State { library: Default::default(), song: Default::default(), project: Default::default(), shelf: Default::default(), music: Default::default(), cinema: Default::default(), load: |_| None, save: |_, _| false, fetch: biblioteca::servers::offline, wait: |_| {} }
    }
}

/// Argomento testuale obbligatorio.
pub fn text<'a>(a: &'a Value, k: &str) -> Result<&'a str, String> {
    a.get(k).str().ok_or_else(|| format!("manca '{k}' / missing '{k}'"))
}

/// Testo da salvare in un campo dei documenti a righe e tabulazioni: niente
/// separatori dentro (né `extra`, es. la virgola delle liste).
pub fn field<'a>(s: &'a str, extra: &str) -> Result<&'a str, String> {
    match s.chars().find(|&c| matches!(c, '\t' | '\n' | '\r') || extra.contains(c)) {
        Some(c) => Err(format!("carattere non ammesso / forbidden character {c:?}")),
        None => Ok(s),
    }
}

/// Argomento numerico intero (facoltativo).
pub fn int(a: &Value, k: &str) -> Option<i64> {
    a.get(k).num().map(|n| n as i64)
}

/// Strumento: nome, descrizione, schema JSON degli argomenti (testo) e corpo.
pub struct Tool {
    pub name: &'static str,
    pub desc: &'static str,
    pub schema: &'static str,
    pub run: fn(&mut State, &Value) -> Result<String, String>,
}

/// Tutti gli strumenti delle app.
pub fn tools() -> impl Iterator<Item = &'static Tool> {
    [kairos::tools(), lumen::tools(), diapason::tools(), moviola::tools(), biblioteca::tools(), musica::tools(), proiettore::tools()].into_iter().flatten()
}

#[derive(Default)]
pub struct Server {
    pub state: State,
}

fn reply(id: Value, r: Result<Value, (i32, String)>) -> Value {
    match r {
        Ok(v) => obj([("jsonrpc", "2.0".into()), ("id", id), ("result", v)]),
        Err((code, msg)) => obj([("jsonrpc", "2.0".into()), ("id", id), ("error", obj([("code", (code as f64).into()), ("message", msg.into())]))]),
    }
}

impl Server {
    /// Risponde a un messaggio JSON-RPC; `None` per notifiche e risposte del client.
    pub fn handle(&mut self, line: &str) -> Option<Value> {
        let msg = match json::parse(line) {
            Ok(v) => v,
            Err(e) => return Some(reply(Value::Null, Err((-32700, e)))),
        };
        let id = msg.get("id").clone();
        let Some(method) = msg.get("method").str() else {
            let response = !msg.get("result").is_null() || !msg.get("error").is_null();
            return (!response).then(|| reply(id, Err((-32600, "richiesta non valida / invalid request".into()))));
        };
        if id.is_null() {
            return None; // notifica (es. notifications/initialized)
        }
        let params = msg.get("params");
        let r = match method {
            "initialize" => Ok(initialize(params)),
            "ping" => Ok(obj([])),
            "tools/list" => Ok(tools_list()),
            "tools/call" => self.call(params),
            _ => Err((-32601, format!("metodo sconosciuto / method not found: {method}"))),
        };
        Some(reply(id, r))
    }

    fn call(&mut self, params: &Value) -> Result<Value, (i32, String)> {
        let name = params.get("name").str().ok_or((-32602, String::from("manca 'name' / missing tool name")))?;
        let t = tools().find(|t| t.name == name).ok_or_else(|| (-32602, format!("strumento sconosciuto / unknown tool: {name}")))?;
        let (text, err) = match (t.run)(&mut self.state, params.get("arguments")) {
            Ok(s) => (s, false),
            Err(e) => (e, true),
        };
        let content = Value::Arr(vec![obj([("type", "text".into()), ("text", text.into())])]);
        Ok(if err { obj([("content", content), ("isError", true.into())]) } else { obj([("content", content)]) })
    }
}

fn initialize(params: &Value) -> Value {
    let asked = params.get("protocolVersion").str().unwrap_or(PROTOCOL);
    let v = PROTOCOLS.iter().find(|v| **v == asked).unwrap_or(&PROTOCOL);
    obj([
        ("protocolVersion", (*v).into()),
        ("capabilities", obj([("tools", obj([("listChanged", false.into())]))])),
        ("serverInfo", obj([("name", "haiku-suite".into()), ("title", "HaikuOS Suite".into()), ("version", env!("CARGO_PKG_VERSION").into())])),
        ("instructions", "Suite di HaikuOS: Kairos (album foto), Lumen (sviluppo foto), Diapason (musica), Moviola (video), Biblioteca (libri), Musica (lettore), Proiettore (filmati, taglio senza ricodifica). / HaikuOS creative apps: photo album, photo editing, music, video, books, movie player.".into()),
    ])
}

fn tools_list() -> Value {
    let v: Vec<Value> = tools()
        .map(|t| obj([("name", t.name.into()), ("description", t.desc.into()), ("inputSchema", json::parse(t.schema).unwrap_or(Value::Null))]))
        .collect();
    obj([("tools", Value::Arr(v))])
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::string::ToString;

    #[test]
    fn schemas_are_json() {
        for t in tools() {
            assert!(json::parse(t.schema).is_ok(), "{}", t.name);
            assert_eq!(tools().filter(|u| u.name == t.name).count(), 1, "{}", t.name);
        }
        for app in ["kairos_", "lumen_", "diapason_", "moviola_", "biblioteca_", "musica_", "proiettore_"] {
            assert!(tools().any(|t| t.name.starts_with(app)), "{app}");
        }
    }

    #[test]
    fn handshake() {
        let mut s = Server::default();
        let r = s.handle(r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-03-26"}}"#).unwrap();
        assert_eq!(r.get("id"), &Value::Num(1.0));
        assert_eq!(r.get("result").get("protocolVersion").str(), Some("2025-03-26"));
        assert_eq!(r.get("result").get("serverInfo").get("name").str(), Some("haiku-suite"));
        assert!(s.handle(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#).is_none());
        let r = s.handle(r#"{"jsonrpc":"2.0","id":"a","method":"tools/list"}"#).unwrap();
        assert_eq!(r.get("result").get("tools").arr().map(|a| a.len()), Some(tools().count()));
        let r = s.handle(r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"nope"}}"#).unwrap();
        assert_eq!(r.get("error").get("code"), &Value::Num(-32602.0));
        let r = s.handle(r#"{"jsonrpc":"2.0","id":3,"method":"boh"}"#).unwrap();
        assert_eq!(r.get("error").get("code"), &Value::Num(-32601.0));
        let r = s.handle("{rotto").unwrap();
        assert_eq!(r.get("error").get("code"), &Value::Num(-32700.0));
        assert_eq!(s.handle(r#"{"jsonrpc":"2.0","id":4,"method":"ping"}"#).unwrap().to_string(), r#"{"jsonrpc":"2.0","id":4,"result":{}}"#);
    }
}
