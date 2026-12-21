//! JSON minimo (no_std) per MCP e per i documenti delle app: valore, lettura e scrittura.
//! Gli oggetti tengono l'ordine delle chiavi; i numeri sono `f64` come in JavaScript.

use alloc::{format, string::String, vec::Vec};
use core::fmt::Write;

#[derive(Clone, PartialEq, Debug)]
pub enum Value {
    Null,
    Bool(bool),
    Num(f64),
    Str(String),
    Arr(Vec<Value>),
    Obj(Vec<(String, Value)>),
}

impl Value {
    /// Campo di un oggetto (`Null` se manca o se non è un oggetto).
    pub fn get(&self, k: &str) -> &Value {
        match self {
            Value::Obj(v) => v.iter().find(|(a, _)| a == k).map(|(_, x)| x).unwrap_or(&Value::Null),
            _ => &Value::Null,
        }
    }
    pub fn str(&self) -> Option<&str> {
        match self {
            Value::Str(s) => Some(s),
            _ => None,
        }
    }
    pub fn num(&self) -> Option<f64> {
        match self {
            Value::Num(n) => Some(*n),
            _ => None,
        }
    }
    pub fn arr(&self) -> Option<&[Value]> {
        match self {
            Value::Arr(v) => Some(v),
            _ => None,
        }
    }
    pub fn is_null(&self) -> bool {
        *self == Value::Null
    }
}

impl From<&str> for Value {
    fn from(s: &str) -> Value {
        Value::Str(s.into())
    }
}
impl From<String> for Value {
    fn from(s: String) -> Value {
        Value::Str(s)
    }
}
impl From<bool> for Value {
    fn from(b: bool) -> Value {
        Value::Bool(b)
    }
}
impl From<f64> for Value {
    fn from(n: f64) -> Value {
        Value::Num(n)
    }
}
impl From<Vec<Value>> for Value {
    fn from(v: Vec<Value>) -> Value {
        Value::Arr(v)
    }
}

/// Oggetto da coppie chiave-valore.
pub fn obj<const N: usize>(kv: [(&str, Value); N]) -> Value {
    Value::Obj(kv.into_iter().map(|(k, v)| (k.into(), v)).collect())
}

// ---------------------------------------------------------------- lettura

/// Legge un documento JSON; l'errore dice il byte dove si è fermato.
pub fn parse(s: &str) -> Result<Value, String> {
    let mut r = Reader { b: s.as_bytes(), i: 0, depth: 0 };
    let v = r.value()?;
    r.ws();
    if r.i != r.b.len() {
        return r.fail("testo in più dopo il valore");
    }
    Ok(v)
}

struct Reader<'a> {
    b: &'a [u8],
    i: usize,
    depth: u32,
}

impl Reader<'_> {
    fn fail<T>(&self, m: &str) -> Result<T, String> {
        Err(format!("JSON non valido al byte {}: {m}", self.i))
    }
    fn ws(&mut self) {
        while matches!(self.b.get(self.i), Some(b' ' | b'\t' | b'\n' | b'\r')) {
            self.i += 1;
        }
    }
    fn eat(&mut self, c: u8) -> bool {
        self.ws();
        let ok = self.b.get(self.i) == Some(&c);
        self.i += ok as usize;
        ok
    }
    fn lit(&mut self, w: &str, v: Value) -> Result<Value, String> {
        if self.b[self.i..].starts_with(w.as_bytes()) {
            self.i += w.len();
            Ok(v)
        } else {
            self.fail("parola sconosciuta")
        }
    }
    fn value(&mut self) -> Result<Value, String> {
        self.ws();
        match self.b.get(self.i) {
            None => self.fail("fine inattesa"),
            Some(b'n') => self.lit("null", Value::Null),
            Some(b't') => self.lit("true", Value::Bool(true)),
            Some(b'f') => self.lit("false", Value::Bool(false)),
            Some(b'"') => Ok(Value::Str(self.string()?)),
            Some(b'[' | b'{') => {
                self.depth += 1;
                if self.depth > 128 {
                    return self.fail("annidamento troppo profondo");
                }
                let v = if self.b[self.i] == b'[' { self.array() } else { self.object() };
                self.depth -= 1;
                v
            }
            Some(_) => self.number(),
        }
    }
    fn array(&mut self) -> Result<Value, String> {
        self.i += 1;
        let mut v = Vec::new();
        if self.eat(b']') {
            return Ok(Value::Arr(v));
        }
        loop {
            v.push(self.value()?);
            if self.eat(b']') {
                return Ok(Value::Arr(v));
            }
            if !self.eat(b',') {
                return self.fail("serve ',' o ']'");
            }
        }
    }
    fn object(&mut self) -> Result<Value, String> {
        self.i += 1;
        let mut v = Vec::new();
        if self.eat(b'}') {
            return Ok(Value::Obj(v));
        }
        loop {
            self.ws();
            if self.b.get(self.i) != Some(&b'"') {
                return self.fail("serve una chiave tra virgolette");
            }
            let k = self.string()?;
            if !self.eat(b':') {
                return self.fail("serve ':'");
            }
            v.push((k, self.value()?));
            if self.eat(b'}') {
                return Ok(Value::Obj(v));
            }
            if !self.eat(b',') {
                return self.fail("serve ',' o '}'");
            }
        }
    }
    fn hex4(&mut self) -> Result<u32, String> {
        let h = self.b.get(self.i..self.i + 4).and_then(|h| core::str::from_utf8(h).ok()).and_then(|h| u32::from_str_radix(h, 16).ok());
        match h {
            Some(n) => {
                self.i += 4;
                Ok(n)
            }
            None => self.fail("\\u vuole 4 cifre esadecimali"),
        }
    }
    fn string(&mut self) -> Result<String, String> {
        self.i += 1;
        let mut o = String::new();
        loop {
            // Copia di un tratto senza escape (UTF-8 già valido: viene da &str).
            let st = self.i;
            while matches!(self.b.get(self.i), Some(&c) if c != b'"' && c != b'\\' && c >= 0x20) {
                self.i += 1;
            }
            o.push_str(core::str::from_utf8(&self.b[st..self.i]).unwrap_or(""));
            let Some(&c) = self.b.get(self.i) else { return self.fail("stringa non chiusa") };
            self.i += 1;
            match c {
                b'"' => return Ok(o),
                b'\\' => {
                    let Some(&e) = self.b.get(self.i) else { return self.fail("stringa non chiusa") };
                    self.i += 1;
                    let ch = match e {
                        b'"' => '"',
                        b'\\' => '\\',
                        b'/' => '/',
                        b'b' => '\u{8}',
                        b'f' => '\u{c}',
                        b'n' => '\n',
                        b'r' => '\r',
                        b't' => '\t',
                        b'u' => {
                            let mut n = self.hex4()?;
                            if (0xD800..0xDC00).contains(&n) && self.b[self.i..].starts_with(b"\\u") {
                                let save = self.i;
                                self.i += 2;
                                let lo = self.hex4()?;
                                if (0xDC00..0xE000).contains(&lo) {
                                    n = 0x10000 + ((n - 0xD800) << 10) + (lo - 0xDC00);
                                } else {
                                    self.i = save;
                                }
                            }
                            char::from_u32(n).unwrap_or('\u{FFFD}')
                        }
                        _ => return self.fail("escape sconosciuto"),
                    };
                    o.push(ch);
                }
                _ => {
                    self.i -= 1;
                    return self.fail("carattere di controllo nella stringa");
                }
            }
        }
    }
    fn number(&mut self) -> Result<Value, String> {
        let st = self.i;
        while matches!(self.b.get(self.i), Some(b'0'..=b'9' | b'-' | b'+' | b'.' | b'e' | b'E')) {
            self.i += 1;
        }
        let t = core::str::from_utf8(&self.b[st..self.i]).unwrap_or("");
        // `f64::from_str` accetta anche "inf", "+1", ".5": li escludiamo.
        let ok = !t.is_empty() && !t.starts_with('+') && !t.starts_with('.') && !t.starts_with("-.") && !t.ends_with('.');
        match t.parse::<f64>() {
            Ok(n) if ok && n.is_finite() => Ok(Value::Num(n)),
            _ => {
                self.i = st;
                self.fail("valore non valido")
            }
        }
    }
}

// ---------------------------------------------------------------- scrittura

impl core::fmt::Display for Value {
    fn fmt(&self, f: &mut core::fmt::Formatter) -> core::fmt::Result {
        let mut s = String::new();
        write_value(&mut s, self);
        f.write_str(&s)
    }
}

fn write_str(o: &mut String, s: &str) {
    o.push('"');
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            '\r' => o.push_str("\\r"),
            '\t' => o.push_str("\\t"),
            c if (c as u32) < 0x20 || c == '\u{2028}' || c == '\u{2029}' => {
                let _ = write!(o, "\\u{:04x}", c as u32);
            }
            c => o.push(c),
        }
    }
    o.push('"');
}

/// Scrive in forma compatta (una riga: adatta al trasporto stdio di MCP).
pub fn write_value(o: &mut String, v: &Value) {
    match v {
        Value::Null => o.push_str("null"),
        Value::Bool(b) => o.push_str(if *b { "true" } else { "false" }),
        Value::Num(n) if *n == (*n as i64) as f64 && *n > -9e15 && *n < 9e15 => {
            let _ = write!(o, "{}", *n as i64);
        }
        Value::Num(n) if n.is_finite() => {
            let _ = write!(o, "{n}");
        }
        Value::Num(_) => o.push_str("null"),
        Value::Str(s) => write_str(o, s),
        Value::Arr(a) => {
            o.push('[');
            for (i, x) in a.iter().enumerate() {
                if i > 0 {
                    o.push(',');
                }
                write_value(o, x);
            }
            o.push(']');
        }
        Value::Obj(kv) => {
            o.push('{');
            for (i, (k, x)) in kv.iter().enumerate() {
                if i > 0 {
                    o.push(',');
                }
                write_str(o, k);
                o.push(':');
                write_value(o, x);
            }
            o.push('}');
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::string::ToString;

    #[test]
    fn roundtrip_nested() {
        let src = r#" { "a" : [1, -2.5, 3e2, true, false, null], "b": {"c": "d", "e": []}, "f": {} } "#;
        let v = parse(src).unwrap();
        assert_eq!(v.get("a").arr().unwrap()[2], Value::Num(300.0));
        assert_eq!(v.get("b").get("c").str(), Some("d"));
        assert!(v.get("zz").is_null());
        let t = v.to_string();
        assert_eq!(t, r#"{"a":[1,-2.5,300,true,false,null],"b":{"c":"d","e":[]},"f":{}}"#);
        assert_eq!(parse(&t).unwrap(), v);
    }

    #[test]
    fn escapes() {
        let v = parse(r#""a\"b\\c\/\n\t\u00e8\ud83d\ude00\u0001""#).unwrap();
        assert_eq!(v.str(), Some("a\"b\\c/\n\tè😀\u{1}"));
        assert_eq!(v.to_string(), "\"a\\\"b\\\\c/\\n\\tè😀\\u0001\"");
        assert_eq!(parse(&v.to_string()).unwrap(), v);
        // Surrogato solitario: carattere sostitutivo, non un errore.
        assert_eq!(parse(r#""\ud800x""#).unwrap().str(), Some("\u{FFFD}x"));
        assert_eq!(parse("\"già\"").unwrap().str(), Some("già"));
    }

    #[test]
    fn numbers() {
        assert_eq!(parse("-0.125").unwrap(), Value::Num(-0.125));
        assert_eq!(parse("12345678901").unwrap().to_string(), "12345678901");
        assert_eq!(Value::Num(0.5).to_string(), "0.5");
        for bad in ["+1", ".5", "1.", "inf", "NaN", "-", "1e999"] {
            assert!(parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn errors() {
        for bad in ["", "[1,]", "{\"a\" 1}", "{a:1}", "\"x", "[1] 2", "\"\\q\"", "\"a\nb\"", "tru"] {
            assert!(parse(bad).is_err(), "{bad}");
        }
        assert!(parse(&"[".repeat(200)).is_err());
    }
}
