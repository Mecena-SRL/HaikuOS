//! Server MCP di Haiku Studio (solo host): JSON-RPC 2.0 su stdin/stdout, un messaggio per riga.
//! Il progetto vive in memoria; ogni modifica si fa su una copia, si riscrive e si rilegge,
//! passa da `check` e si salva solo se non introduce errori nuovi.
//! Strumenti: registro `TOOLS` (punto di estensione per `playtest` e `shot`).

use crate::check::{check, Issue};
use crate::format;
use crate::json::{self, obj, Value};
use crate::model::*;
use crate::presets;
use std::io::{BufRead, Write};

/// Versione del protocollo MCP preferita; le altre si accettano se il client le chiede.
pub const PROTOCOL: &str = "2025-06-18";
const PROTOCOLS: [&str; 3] = [PROTOCOL, "2025-03-26", "2024-11-05"];

/// Corpo di uno strumento: legge il progetto o lo modifica (su una copia) e ritorna un testo.
pub enum Run {
    Read(fn(&Project, &Value) -> Result<String, String>),
    Edit(fn(&mut Project, &Value) -> Result<String, String>),
}

pub struct Tool {
    pub name: &'static str,
    pub desc: &'static str,
    /// Schema JSON degli argomenti, come testo.
    pub schema: &'static str,
    pub run: Run,
}

const NONE: &str = r#"{"type":"object","properties":{}}"#;

/// Registro degli strumenti. Per aggiungerne uno (es. `playtest`, `shot` quando il motore
/// `play.rs` sarà pronto) basta una voce qui: `Run::Read` se non cambia il progetto.
pub const TOOLS: &[Tool] = &[
    Tool {
        name: "guide",
        desc: "Guida rapida al formato .hgame: voci, legenda delle tile, aspetti, comandi degli eventi, consigli. Chiamala per prima. / Cheat-sheet of the .hgame format: entries, tile legend, looks, event commands, workflow tips. Call it first.",
        schema: NONE,
        run: Run::Read(guide),
    },
    Tool {
        name: "read",
        desc: "Legge il progetto: tutto il testo, tutte le voci di un tipo, o una voce. / Read the project text: whole file, all entries of a kind, or one entry (kind+id). kind=game for the header.",
        schema: r#"{"type":"object","properties":{"kind":{"type":"string","enum":["game","tile","look","class","actor","item","skill","enemy","troop","doc","map","event","cutscene","block","sound","song","element","creature","trainer","building","unit","sim","kart","track","cup"]},"id":{"type":"string","description":"Identificatore (per tile: il simbolo) / id (for tile: the symbol)"}}}"#,
        run: Run::Read(read),
    },
    Tool {
        name: "list",
        desc: "Elenca gli id per tipo, l'albero del mondo (mappe per genitore) e i conteggi. / List ids per kind, the world tree (maps by parent) and counts.",
        schema: NONE,
        run: Run::Read(list),
    },
    Tool {
        name: "write",
        desc: "Scrive una o più voci in sintassi .hgame: stesso id = sostituisce, id nuovo = aggiunge (anche la riga game, che cambia solo i campi dati). / Write one or more .hgame entries (upsert by id). Several entries per call are fine, e.g. two maps whose doors point at each other.",
        schema: r#"{"type":"object","properties":{"text":{"type":"string","description":"Testo .hgame / .hgame text"}},"required":["text"]}"#,
        run: Run::Edit(write),
    },
    Tool {
        name: "remove",
        desc: "Toglie una voce. / Remove an entry.",
        schema: r#"{"type":"object","properties":{"kind":{"type":"string","enum":["tile","look","class","actor","item","skill","enemy","troop","doc","map","event","cutscene","block","sound","song","element","creature","trainer","building","unit","sim","kart","track","cup"]},"id":{"type":"string"}},"required":["kind","id"]}"#,
        run: Run::Edit(remove),
    },
    Tool {
        name: "paint",
        desc: "Riempie un rettangolo di una mappa con una tile (simbolo o nome, es. '~' o 'acqua'), sul terreno o sul livello sopra (layer=over: tetti, chiome; tile ' ' = svuota). / Fill a map rectangle with a tile (symbol or art name) on the ground or on the over layer (layer=over: drawn above characters, never blocks; tile ' ' clears). x=column, y=row, from 0,0 top-left.",
        schema: r#"{"type":"object","properties":{"map":{"type":"string"},"x":{"type":"integer","minimum":0},"y":{"type":"integer","minimum":0},"w":{"type":"integer","minimum":1,"default":1},"h":{"type":"integer","minimum":1,"default":1},"tile":{"type":"string"},"layer":{"type":"string","enum":["ground","over"],"default":"ground"}},"required":["map","x","y","tile"]}"#,
        run: Run::Edit(paint),
    },
    Tool {
        name: "rows",
        desc: "Sostituisce righe di una mappa a partire da y (un carattere per cella, da x=0; il resto della riga resta). Allarga la mappa se serve. layer=over scrive il livello sopra (' ' = vuoto). / Replace map rows starting at row y (one char per cell from x=0; the rest of a longer row stays). Grows the map if needed. layer=over writes the over layer (' ' = empty cell).",
        schema: r#"{"type":"object","properties":{"map":{"type":"string"},"y":{"type":"integer","minimum":0,"default":0},"rows":{"type":"array","items":{"type":"string"},"minItems":1},"layer":{"type":"string","enum":["ground","over"],"default":"ground"}},"required":["map","rows"]}"#,
        run: Run::Edit(rows),
    },
    Tool {
        name: "stamp",
        desc: "Posa un blocco (preset o del progetto, vedi presets) con l'angolo in alto a sinistra in x,y: terreno e livello sopra, le celle vuote del blocco restano. / Stamp a block (preset or project `block`) with its top-left corner at x,y: ground and over layer; blank cells keep what is there.",
        schema: r#"{"type":"object","properties":{"map":{"type":"string"},"block":{"type":"string"},"x":{"type":"integer","minimum":0},"y":{"type":"integer","minimum":0}},"required":["map","block","x","y"]}"#,
        run: Run::Edit(stamp),
    },
    Tool {
        name: "place",
        desc: "Mette un oggetto su una mappa con la sintassi del blocco map; sostituisce quello sulla stessa cella. / Add a thing to a map using map-block syntax, replacing any thing on the same cell. E.g. 'npc 3 4 look=vecchio name=\"Anziano\" event=anziano', 'door 4 6 -> villaggio:4,5', 'chest 2 2 item=pozione', 'sign 1 1 event=cartello', 'trigger 5 5 event=agguato'.",
        schema: r#"{"type":"object","properties":{"map":{"type":"string"},"line":{"type":"string"}},"required":["map","line"]}"#,
        run: Run::Edit(place),
    },
    Tool {
        name: "unplace",
        desc: "Toglie gli oggetti da una cella. / Remove the things on a map cell.",
        schema: r#"{"type":"object","properties":{"map":{"type":"string"},"x":{"type":"integer","minimum":0},"y":{"type":"integer","minimum":0}},"required":["map","x","y"]}"#,
        run: Run::Edit(unplace),
    },
    Tool {
        name: "new_map",
        desc: "Crea una mappa da un modello (vedi presets) o vuota (w x h riempita con fill). / Create a map from a template (see presets) or blank (w x h filled with `fill`).",
        schema: r#"{"type":"object","properties":{"id":{"type":"string"},"template":{"type":"string"},"name":{"type":"string"},"kind":{"type":"string","enum":["mondo","regione","citta","dungeon","edificio","stanza"]},"parent":{"type":"string"},"w":{"type":"integer","minimum":1,"maximum":1024,"default":20},"h":{"type":"integer","minimum":1,"maximum":1024,"default":15},"fill":{"type":"string","default":"."}},"required":["id"]}"#,
        run: Run::Edit(new_map),
    },
    Tool {
        name: "add_presets",
        desc: "Aggiunge il database pronto: `database` (classi, abilità, oggetti, nemici, gruppi), `mostri` (elementi, mosse, cartigli, 18 creature, allenatori; poi game battle=mostri), `audio` (suoni e canzoni preset), `mascotte` (bibbia delle 10 mascotte di HaikuOS) o `sim` (edifici e unità di strategia/città). Le voci con lo stesso id già presenti non si toccano. / Add a ready-made database (`database` or `mostri`); existing ids are kept.",
        schema: r#"{"type":"object","properties":{"what":{"type":"string","enum":["database","mostri","audio","mascotte","sim"],"default":"database"}}}"#,
        run: Run::Edit(add_presets),
    },
    Tool {
        name: "check",
        desc: "Controlla il progetto: errori (il gioco non funziona) e avvisi. / Validate the project: errors and warnings.",
        schema: NONE,
        run: Run::Read(check_tool),
    },
    Tool {
        name: "presets",
        desc: "Nomi dei preset: mappe modello, tile, aspetti, voci del database. / Preset names: map templates, tiles, looks, database ids.",
        schema: NONE,
        run: Run::Read(|_, _| Ok(presets_text())),
    },
    Tool {
        name: "playtest",
        desc: "Gioca davvero il progetto con un giocatore automatico e ritorna lo stato finale (mappa, posizione, dialogo, battaglia, gruppo, borsa, interruttori, vinto/perso). Passi: 'goto X Y' (cammina, attraversa porte), 'talk X Y' (parla/apre/esamina ciò che sta in X,Y), 'key up|down|left|right|ok|cancel|menu', 'wait N' (tick a 60 Hz), 'settle' (chiude dialoghi e battaglie; le corse le guida il bot fino in fondo), 'drive N' (il bot guida la corsa per N tick, per fermarsi a metà), 'race' (finisce la corsa o la coppa in corso). Le battaglie si combattono da sole. / Really play the project with a bot and return the final state. Use it to verify a game can be finished.",
        schema: r#"{"type":"object","properties":{"steps":{"type":"array","items":{"type":"string"},"description":"Passi in ordine / steps in order"},"from":{"type":"string","description":"Parte da mappa:x,y invece che dall'inizio (salta l'intro) / start at map:x,y"},"encounters":{"type":"boolean","description":"Incontri casuali (predefinito false) / random encounters (default false)"}},"required":["steps"]}"#,
        run: Run::Read(playtest),
    },
    Tool {
        name: "listen",
        desc: "Ascolta una canzone o un effetto (del progetto o preset) col sintetizzatore del gioco: durata, tracce, note, picco e volume medio; con 'wav' scrive anche il file. Senza id: la musica della mappa iniziale. / Render a song or sound (project or preset) with the game synth and describe it (duration, tracks, notes, peak, RMS); 'wav' also writes a WAV file.",
        schema: r#"{"type":"object","properties":{"id":{"type":"string","description":"Canzone o effetto / song or sound id"},"seconds":{"type":"number","minimum":0.1,"maximum":120,"description":"Secondi da generare (predefinito: un giro della canzone o la durata dell'effetto) / seconds to render"},"wav":{"type":"string","description":"Percorso del WAV da scrivere (facoltativo) / optional WAV path"}}}"#,
        run: Run::Read(listen),
    },
    Tool {
        name: "natural",
        desc: "Programma in italiano semplice (regole, nessuna IA): traduce frasi in testo .hgame e, con apply=true, lo applica con le stesse garanzie di write. Comandi di evento: \"l'anziano dice 'Ciao'\", \"chiede 'Vieni?' sì o no\", \"se ha la chiave dai 50 monete altrimenti dice 'No'\", \"porta il giocatore al faro 3 4\", \"combatti contro gli slime\", \"fine del gioco\" (vanno nell'evento `event` o in uno nuovo). Progetto: \"crea un nemico drago con 80 pv e attacco 12\", \"aggiungi una pozione che cura 30 e costa 15\", \"nuova mappa foresta di 30 per 20\", \"metti un png anziano in villaggio 5 4 che dice 'Benvenuto'\", \"metti una porta in villaggio 10 2 verso casa 4 5\", \"quando entro nella grotta trema lo schermo\", \"lo stile del gioco è 16 bit\". / Plain-Italian programming: turns what a non-technical user says into .hgame; apply=true saves it (validated like write). Without apply it only previews.",
        schema: r#"{"type":"object","properties":{"text":{"type":"string","description":"Una o più frasi (punto o a capo) / one or more sentences"},"apply":{"type":"boolean","default":false,"description":"Applica e salva / apply and save"},"event":{"type":"string","description":"Evento a cui aggiungere i comandi / event to append commands to"},"map":{"type":"string","description":"Mappa corrente (per 'metti ...' senza mappa) / current map"},"x":{"type":"integer","minimum":0},"y":{"type":"integer","minimum":0}},"required":["text"]}"#,
        run: Run::Edit(natural),
    },
    Tool {
        name: "wizards",
        desc: "Procedure guidate dell'editor (nuovo gioco, personaggio, classe, nemico, gruppo, oggetto, abilità, mappa, png, negozio, porta, forziere, cartello, evento, cutscene, blocco, suono, canzone). Senza id: elenco con domande, tipi, scelte e valori predefiniti, per guidare l'utente una domanda alla volta. Con id e answers {chiave: valore}: costruisce il risultato (risposte mancanti = predefinite); apply=true lo applica come write ('gioco' sostituisce tutto il progetto). / Guided wizards: list them, or build one from answers (apply=true saves).",
        schema: r#"{"type":"object","properties":{"id":{"type":"string","description":"Id della procedura / wizard id"},"answers":{"type":"object","description":"Risposte per chiave / answers by key"},"apply":{"type":"boolean","default":false},"map":{"type":"string","description":"Mappa corrente (predefinito delle posizioni) / current map"},"x":{"type":"integer","minimum":0},"y":{"type":"integer","minimum":0}}}"#,
        run: Run::Edit(wizards),
    },
    // Estensione: Tool { name: "shot", ... }.
];

// ---------------------------------------------------------------- server

/// Stato del server: progetto in memoria e file dove salvarlo.
pub struct Server {
    pub path: String,
    pub p: Project,
}

/// Legge e interpreta un file `.hgame`.
pub fn load(path: &str) -> Result<Project, String> {
    let src = std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
    format::parse(&src).map_err(|e| format!("{path}:{}: {}", e.line, e.msg))
}

/// Scrive il testo in modo atomico (file temporaneo e poi rinomina).
pub fn save(path: &str, text: &str) -> Result<(), String> {
    let tmp = format!("{path}.tmp");
    std::fs::write(&tmp, text).and_then(|_| std::fs::rename(&tmp, path)).map_err(|e| format!("{path}: {e}"))
}

/// Serve richieste MCP finché `input` non finisce. Il file si crea (`presets::starter`) se manca.
pub fn serve(path: &str, input: impl BufRead, mut output: impl Write) -> Result<(), String> {
    let mut s = Server::open(path)?;
    for line in input.lines() {
        let line = line.map_err(|e| e.to_string())?;
        if line.trim().is_empty() {
            continue;
        }
        if let Some(r) = s.handle(&line) {
            writeln!(output, "{r}").and_then(|_| output.flush()).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

fn reply(id: Value, r: Result<Value, (i32, String)>) -> Value {
    match r {
        Ok(v) => obj([("jsonrpc", "2.0".into()), ("id", id), ("result", v)]),
        Err((code, msg)) => obj([("jsonrpc", "2.0".into()), ("id", id), ("error", obj([("code", (code as f64).into()), ("message", msg.into())]))]),
    }
}

impl Server {
    pub fn open(path: &str) -> Result<Server, String> {
        let p = if std::path::Path::new(path).exists() {
            load(path)?
        } else {
            let title = std::path::Path::new(path).file_stem().and_then(|s| s.to_str()).unwrap_or("Gioco");
            let text = format::write(&format::parse(&presets::starter(title)).map_err(|e| e.msg)?);
            save(path, &text)?;
            format::parse(&text).map_err(|e| e.msg)?
        };
        Ok(Server { path: path.into(), p })
    }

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
        let name = params.get("name").str().ok_or((-32602, "manca 'name' / missing tool name".to_string()))?;
        let t = TOOLS.iter().find(|t| t.name == name).ok_or_else(|| (-32602, format!("strumento sconosciuto / unknown tool: {name}")))?;
        let a = params.get("arguments");
        let (text, err) = match t.run {
            Run::Read(f) => match f(&self.p, a) {
                Ok(s) => (s, false),
                Err(e) => (e, true),
            },
            Run::Edit(f) => {
                let mut c = self.p.clone();
                match f(&mut c, a) {
                    // Niente di cambiato (anteprime): non si salva.
                    Ok(s) if c == self.p => (s, false),
                    Ok(s) => self.commit(c, s),
                    Err(e) => (format!("{e}\nNiente è stato modificato."), true),
                }
            }
        };
        let content = Value::Arr(vec![obj([("type", "text".into()), ("text", text.into())])]);
        Ok(if err { obj([("content", content), ("isError", true.into())]) } else { obj([("content", content)]) })
    }

    /// Accetta la copia modificata se si rilegge e non aggiunge errori; poi salva.
    fn commit(&mut self, c: Project, summary: String) -> (String, bool) {
        let text = format::write(&c);
        let np = match format::parse(&text) {
            Ok(p) => p,
            Err(e) => return (format!("Modifica rifiutata: il progetto non si rilegge (riga {}: {}). Niente è stato salvato.", e.line, e.msg), true),
        };
        let before: Vec<Issue> = check(&self.p).into_iter().filter(Issue::is_error).collect();
        let after = check(&np);
        let new: Vec<&Issue> = after.iter().filter(|i| i.is_error() && !before.contains(i)).collect();
        if !new.is_empty() {
            let mut s = format!("Modifica rifiutata: introduce {} errori nuovi. Niente è stato salvato.\n", new.len());
            for i in new {
                s.push_str(&format!("{i}\n"));
            }
            return (s, true);
        }
        if let Err(e) = save(&self.path, &text) {
            return (format!("Errore di scrittura, niente è stato salvato: {e}"), true);
        }
        self.p = np;
        (format!("{summary}\nSalvato.\n{}", issues_text(&after, 25)), false)
    }
}

fn initialize(params: &Value) -> Value {
    let asked = params.get("protocolVersion").str().unwrap_or(PROTOCOL);
    let v = PROTOCOLS.iter().find(|v| **v == asked).unwrap_or(&PROTOCOL);
    obj([
        ("protocolVersion", (*v).into()),
        ("capabilities", obj([("tools", obj([("listChanged", false.into())]))])),
        ("serverInfo", obj([("name", "haiku-studio".into()), ("title", "Haiku Studio".into()), ("version", env!("CARGO_PKG_VERSION").into())])),
        (
            "instructions",
            "Haiku Studio: editor di giochi di ruolo (.hgame). Chiama `guide` per il formato, `list` e `check` per lo stato. Le modifiche che introducono errori vengono rifiutate. / RPG game editor: call `guide` first, then `list`/`check`; changes that add errors are rejected.".into(),
        ),
    ])
}

fn tools_list() -> Value {
    let v = TOOLS
        .iter()
        .map(|t| {
            let ro = matches!(t.run, Run::Read(_));
            obj([
                ("name", t.name.into()),
                ("description", t.desc.into()),
                ("inputSchema", json::parse(t.schema).expect("schema JSON")),
                ("annotations", obj([("readOnlyHint", ro.into())])),
            ])
        })
        .collect();
    obj([("tools", Value::Arr(v))])
}

// ---------------------------------------------------------------- argomenti

fn s<'a>(a: &'a Value, k: &str) -> Result<&'a str, String> {
    a.get(k).str().ok_or_else(|| format!("manca '{k}' (testo)"))
}

fn opt<'a>(a: &'a Value, k: &str) -> Option<&'a str> {
    a.get(k).str().filter(|s| !s.is_empty())
}

/// Intero 0..=65535; `d` se manca.
fn n(a: &Value, k: &str, d: Option<u16>) -> Result<u16, String> {
    match a.get(k) {
        Value::Null => d.ok_or_else(|| format!("manca '{k}' (numero)")),
        v => v.num().filter(|x| x.fract() == 0.0 && (0.0..=65535.0).contains(x)).map(|x| x as u16).ok_or_else(|| format!("'{k}' deve essere un intero tra 0 e 65535")),
    }
}

fn the_map<'a>(p: &'a mut Project, a: &Value) -> Result<&'a mut Map, String> {
    let id = s(a, "map")?;
    p.map_mut(id).ok_or_else(|| format!("la mappa '{id}' non esiste"))
}

/// Simbolo di tile: un carattere ASCII visibile, o il nome del disegno (`acqua`).
fn tile_ch(p: &Project, t: &str) -> Result<u8, String> {
    if t.len() == 1 {
        let c = t.as_bytes()[0];
        if c.is_ascii_graphic() && c != b'|' {
            return Ok(c);
        }
    } else if let Some(c) = p.tiles.iter().find(|x| x.art == t).map(|x| x.ch).or(presets::tile_art(t).map(|x| x.ch)) {
        return Ok(c);
    }
    Err(format!("tile '{t}' non valida: un carattere ASCII visibile (non '|') o un nome come 'acqua'"))
}

fn valid_id(id: &str) -> Result<(), String> {
    if !id.is_empty() && id.chars().all(|c| c.is_alphanumeric() || c == '_' || c == '-') {
        Ok(())
    } else {
        Err(format!("id '{id}' non valido: lettere, cifre, '_' o '-'"))
    }
}

fn issues_text(v: &[Issue], max: usize) -> String {
    if v.is_empty() {
        return "Nessun problema.".into();
    }
    let e = v.iter().filter(|i| i.is_error()).count();
    let mut s = format!("{e} errori, {} avvisi:\n", v.len() - e);
    // Prima gli errori.
    let mut sorted: Vec<&Issue> = v.iter().collect();
    sorted.sort_by_key(|i| !i.is_error());
    for i in sorted.iter().take(max) {
        s.push_str(&format!("{i}\n"));
    }
    if v.len() > max {
        s.push_str(&format!("... e altri {} (usa check)\n", v.len() - max));
    }
    s
}

/// Id delle voci di un tipo (per le tile: i simboli).
fn ids(p: &Project, kind: &str) -> Vec<String> {
    fn v<T: Named>(x: &[T]) -> Vec<String> {
        x.iter().map(|e| e.id().to_string()).collect()
    }
    match kind {
        "tile" => p.tiles.iter().map(|t| (t.ch as char).to_string()).collect(),
        "look" => v(&p.looks),
        "class" => v(&p.classes),
        "actor" => v(&p.actors),
        "item" => v(&p.items),
        "skill" => v(&p.skills),
        "enemy" => v(&p.enemies),
        "troop" => v(&p.troops),
        "doc" => v(&p.docs),
        "map" => v(&p.maps),
        "event" => v(&p.events),
        "cutscene" => v(&p.cutscenes),
        "block" => v(&p.pieces),
        "sound" => v(&p.sounds),
        "song" => v(&p.songs),
        "element" => v(&p.elements),
        "creature" => v(&p.creatures),
        "trainer" => v(&p.trainers),
        "building" => v(&p.simdb.buildings),
        "unit" => v(&p.simdb.units),
        "sim" => v(&p.simdb.sims),
        "kart" => p.race.karts.iter().map(|k| k.id.clone()).collect(),
        "track" => p.race.tracks.iter().map(|t| t.id.clone()).collect(),
        "cup" => p.race.cups.iter().map(|c| c.id.clone()).collect(),
        _ => Vec::new(),
    }
}

// ---------------------------------------------------------------- strumenti

const GUIDE: &str = r#"HAIKU STUDIO — guida al formato .hgame / .hgame cheat-sheet

FILE: UTF-8 text, one entry per line, `#` starts a comment. "Quotes" hold text with spaces (escapes \" \\ \n).
Blocks (actor, doc/lore, map, event, cutscene) close with `end`. Ids: letters, digits, _ (no spaces).
Lists are comma-separated without spaces (party=a,b). Game text is usually Italian.

ENTRIES
game "Title" start=MAP:X,Y battle=turni|atb|mostri gold=N party=ACTOR,... intro=CUTSCENE
  + style=STYLE on the game line: graphics of the whole game, era-inspired (default vettoriale = smooth, full res).
    8bit 256x240 flat 54-color palette, scanlines | gb 160x144 four greens | gbc 160x144 pastel
    16bit 256x224 15-bit color, blue windows, scanlines | gba 240x160 vivid | 32bit 320x240 dithered, wobbly vertices
    crpg PC '90s: double pixels, earthy palette, stone panels. Change it with `write` of the game line (only style=...).
tile C ART solid|walk [auto|noauto] [anim|noanim] [color=#rrggbb]
                                          custom symbol C drawn as tile preset ART;
                                          auto = autotile, anim = animated (defaults from ART)
look ID base=LOOK_PRESET color=#a,#b,#c   recolored look (outfit, hair/details, skin/eyes)
class ID "Name" hp= mp= atk= def= mag= spd= skills=S1,S2
skill ID "Name" kind=physical|magic|heal mp= power= [target=all]
item ID "Name" kind=heal|mana|revive|weapon|armor|key power= price= desc="..."
enemy ID "Name" hp= atk= def= mag= spd= xp= gold= look=LOOK [drop=ITEM] [skills=...]
troop ID ENEMY ENEMY ... [flee=no]
actor ID "Name" class=CLASS look=LOOK [lv=N]      (no class = story-only character)
  bio "notes: one `key "text"` per line"
end
doc ID "Title" kind=story|design|note      free text lines until `end` (`lore ID "Title"` = kind lore)
map ID "Name" kind=mondo|regione|citta|dungeon|edificio|stanza [parent=MAP] [view=mode7|iso] [troop=TROOP rate=0-255] [enter=EVENT]
  |one tile symbol per cell; first row is y=0, first column x=0
  |...
  :over layer rows (optional, after the | rows): drawn ABOVE characters (roofs, tree
  :crowns, arches); ' ' = nothing; never blocks: walkability comes from the | rows only
  npc X Y look=LOOK name="Name" event=EVENT     talk with Action
  door X Y -> MAP:X,Y                           stepping on it teleports
  chest X Y item=ITEM [n=N]                     opens once
  sign X Y event=EVENT                          examine with Action
  trigger X Y event=EVENT                       invisible, runs when stepped on
  (any thing) id=NAME  if=SWITCH (shown only if on)  unless=SWITCH (hidden if on)
end
event ID      (run by npc/sign/trigger/enter=)
block ID "Name"      reusable map piece (house, big tree...) for `stamp`; ' ' = keep
  |ground rows
  :over rows
end
cutscene ID   (run by game intro= or `play`)
  COMMANDS ...
end

COMMANDS
say WHO "text"  |  say "narration"
ask "Question?" "answer 0" "answer 1" ...     then `if choice 0` ...
if [not] sw S | var V ==|!=|<|<=|>|>= N | item I [N] | choice K | gold N | party ACTOR
else
end                                           closes an if (blocks nest)
set S on|off      var V = N | += N | -= N
give ITEM [N]     take ITEM [N]     gold N (negative pays)
join ACTOR  leave ACTOR  heal  battle TROOP  shop ITEM ITEM ...
warp MAP X Y      play CUTSCENE     win     lose
wait FRAMES  fade in|out  shake N  cam X Y  view flat|mode7|iso
move THING_ID up|down|left|right [N]    hide [THING_ID]    show [THING_ID]
sim SCENARIO      starts a strategy/city scenario; the script continues after victory
                  (switch sim_SCENARIO turns on); defeat = game over

ISOMETRIC VIEW
map ... view=iso  draws the map as 2:1 diamonds with raised tiles (walls, trees, mountains,
houses: `r` roofs over `h` facades). RPG maps work normally in iso (walk, doors, npcs).

STRATEGY & CITY (real-time, isometric)  —  `add_presets what=sim` adds ready buildings/units
Resources: cibo legno pietra oro. Gatherable tiles: T trees=legno, ^ mountain=pietra, * crystal=oro,
f bushes=cibo, ~ water=cibo (fishing from the shore). `,` = road.
building ID "Name" [hall] [store] [wonder] [road] w=N h=N cost=legno:30,pietra:10 build=SECS
    [produce=cibo:2/5s,oro:1/10s] [pop=+N] hp=N [zone=casa|bottega|campo] [train=UNIT,...]
    [atk=N range=N] [happy=N] look=casa|municipio|campo|deposito|segheria|cava|mercato|tempio|torre|caserma|mura|bottega|meraviglia|pozzo|tenda [color=#rrggbb]
  hall = town hall (drop-off, losing it = defeat); store = drop-off; road = placing paints a road tile;
  zone buildings work only when a road (`,`) connects them to the hall; happy = happiness bonus.
unit ID "Name" [worker] hp=N atk=N speed=TENTHS_OF_CELL_PER_SEC range=CELLS cost=cibo:40 time=SECS look=LOOK
sim ID "Name" map=MAP goal=pop:N,legno:N,build:BUILDING,waves [time=SECS limit] [tax=0-5] [allow=B1,B2] [music=SONG]
  res legno 100          starting resources
  place BUILDING X Y     finished building (top-left corner)
  unit UNIT X Y          own unit;   foe UNIT X Y   enemy already on the map
  spawn X Y              where waves enter
  wave SECS UNIT N       at second SECS, N enemies of UNIT
end
Economy: every 10 s people eat (pop/5 cibo), pay taxes (oro), happiness = 55 + services - tax*6
(-30 if hungry); population grows toward housing (pop=) when happy and fed.
Controls: arrows move the cursor (screen directions), Ok selects/orders/places, Ok twice = all units
of that kind nearby, Cancel deselects, Menu = command panel (build, train, speed, taxes, idle workers,
army). Mouse: click select/order, drag box, right click order, minimap, panel buttons, edges scroll.
Playtest: `settle`/`talk` let the bot play the scenario to the end; `startsim ID`, `sim SECONDS`,
`simcur X Y` for partial runs.

TILES, LAYERS, BLOCKS
Autotile: water ~, path ',', sand s, swamp p, snow n, lava c, mountains ^, walls #, roofs r join
their neighbours by themselves (curved shores, soft path edges, continuous walls, eaves): just paint
areas, no edge tiles needed. Animated: water, lava, flowers f, crystals *.
Over layer: roof rows above a house front, crowns over a path (`:` rows, or paint/rows with
layer=over). Put the solid part (walls, trunks) on the ground and the overhang on the over layer:
the player walks behind/under it.
Blocks: `stamp` a preset block (see presets: casetta, casa, albero_grande, viale, mercato, faro,
cimitero, grotta_ingresso, ponte_lungo...) or your own `block` entry at x,y (top-left).

WORKFLOW
1. `list` + `check` to see the project; `presets` for templates; `add_presets` for a ready database.
2. Maps: `new_map` (template or blank), draw with `rows` (whole rows) or `paint` (rectangles), drop
   ready pieces with `stamp`, add things with `place`.
3. Database, actors, events, cutscenes: `write` (many entries per call; same id replaces the entry).
4. Every change is validated: if it introduces NEW errors it is rejected and nothing is saved. Warnings are fine.
   So create what you reference first (items before chests, events before npcs, target map before doors),
   or write all related entries in one `write` call (e.g. two maps with doors to each other).
5. Door and warp targets must be walkable cells; put the arrival cell next to the return door, not on it.
6. Use `parent=` to build the world tree (mondo > regione > citta > edificio > stanza).
7. The game needs an ending: an event or cutscene reachable from the start must run `win`.
8. Story flags: `set` switches and `if sw`; hide/show npcs with if=/unless= on things.

MONSTER COLLECTOR (game ... battle=mostri; `add_presets what=mostri` gives a ready database)
1 vs 1 turn battles, team of up to 6 creatures (rest in the box), 4 moves with PP, elements, levels/XP,
evolution, moves learned by level, status (veleno, sonno, brucia), catching, running, trainers.
element ID "Name" strong=EL,EL weak=EL [color=#rrggbb]     attacks of ID do x2 to strong, x1/2 to weak
skill ID "Name" kind=physical|heal power=N element=EL pp=N [effect=veleno|sonno|brucia chance=%]
    power=0 + effect = status move (chance = accuracy); kind=heal heals power% of max HP
creature ID "Name" element=EL hp= atk= def= spd= [evolve=ID@LV] learn=SKILL@LV,SKILL@LV catch=1-255 xp=N
    body=blob|quad|bird|biped|serpe|bug|roccia|barca|germoglio (or a mascot id, e.g. body=tanpo)
    color=#body,#belly,#eyes parts=corna,ali,coda,fiamma,foglia,pinne,orecchie,spine,antenne,
    cappello,cresta,guscio,chele,bordo,vela,striscia [desc="dex text"]
    (drawn from these parameters: a new species is one line)
trainer ID "Name" team=CREATURE:LV,CREATURE:LV reward=GOLD look=LOOK lose="line when beaten"
item ID "Name" kind=catch power=10 (20 = double odds) | kind=cure (status) | heal | revive | mana (= PP)
map ... wild=CREATURE:MIN-MAX,CREATURE:LV [rate=0-255, default 24]   wild creatures on tall grass `"`
commands: trainer ID (battle; if you lose the event stops and you wake at the last heal spot, so put
    `set beaten_x on` right after it) | givemon CREATURE LV | box (storage screen) | heal (heals the
    creatures too and remembers the spot)
conditions: if mon CREATURE (in team or box) | if caught N (species caught)
Starter choice: ask "..." "A" "B" "C" then `if choice 0` givemon ... Esc opens Team/Dex/Bag/Save.
Set game style=gba for the 32-bit handheld look. Playtest step `wild CREATURE LV` starts a wild battle.
AUDIO (chiptune synth; ids not in the project fall back to the presets listed below)
sound ID wave=square|pulse|triangle|saw|sine|noise freq=HZ [to=HZ] ms=N vol=0-15
                                       effect: pitch glides from freq to `to` in ms
song ID "Name" bpm=N [loop=no]         tracker song, one `track` line per voice (max 6)
  track WAVE vol=0-15 "C4 D#4 Eb4 . - G4 ..."   one word per step = a 16th note at bpm:
                                       NOTE+OCTAVE (C4, F#3, Bb2; A4 = 440 Hz), `.` rest, `-` hold.
                                       Each track loops on its own length (16-step drums under a
                                       64-step melody); the song ends/loops at the longest track.
end
game ... battlemusic=SONG              battle music (default: preset `battaglia`)
map ... music=SONG                     music while on the map (none = silence)
music SONG | music stop                event command: change music now (kept until next map)
sound ID                               event command: play an effect
Noise tracks are drums: low notes (C2) = kick, high (G5) = snare/hats.
The game plays standard effects by itself (ok, annulla, cursore, porta, forziere, colpo, magia,
cura, sconfitta) and the song `vittoria` after a won battle and on `win`.
Tools: `listen` renders a song/sound and describes it (optionally writes a WAV);
`add_presets what=audio` copies all preset sounds/songs into the project to edit them.
NON-TECHNICAL USERS (Italian)
- `natural` turns plain Italian into .hgame: pass the user's own words (text) and show the summary;
  call it with apply=true once they agree. Event commands go to `event` (or a new event); sentences
  like "metti un png ...", "quando entro nella grotta ...", "crea un nemico ..." change the project.
  Unknown sentences return an error with the closest example: rephrase with it.
- `wizards` lists the guided procedures of the editor (same as its Crea panel, Ctrl+G) with their
  questions, choices and defaults: ask the user one question at a time, then call
  `wizards` with id, answers and apply=true. Missing answers take the default.
KART RACING (finto 3D Mode 7; esempio completo: games/kart.hgame "Turbo Valle")
kart ID "Name" speed=1-10 accel=1-10 grip=1-10 weight=1-10 look=LOOK [color=#rrggbb]
track ID "Name" map=MAP laps=N [music=SONG] [sky=giorno|tramonto|notte]
  start X Y dir=DEG           grid start (cars line up behind it); dir 0=up(north) 90=right 180=down 270=left
  check X Y                   ordered checkpoints along the lap (at least 3, on road)
end
cup ID "Name" tracks=T1,T2,T3,T4     points per race 15,12,10,8,6,4,2,1
Command `race CUP|TRACK` runs it from an event/cutscene; when it ends the event continues with
  var posizione = final place (1 = winner) and var punti = points (cup), e.g. `if var posizione == 1`.
  Set before it: `var pilota = N` (1-based index of the kart the player drives, default 1) and
  `var difficolta = 1|2|3` (1 = easy, 2 = normal, 3 = hard; default 2). The other karts are the AI rivals (up to 8 cars).
Track map: view=mode7, draw the circuit with race tiles, put `start` on the finish line (template `pista`).
  a asfalto (road)  F traguardo (finish line)  > turbo (booster)  J rampa (jump: water/void after it)
  ? scatola (item box)  i ghiaccio (slippery)  e cordolo (kerb)  B barriera (wall, bounces)
  grass/flowers/snow slow down, sand slows a lot, water/lava/void = fall (respawn), solid tiles = walls.
Items from boxes: scintilla (boost), olio (oil slick behind), razzo (homing on the kart ahead), scudo (shield).
Keys in a race: left/right steer, up/Ok accelerate, down/Cancel brake (brake while steering = drift,
  release for a mini-turbo), Menu = use item. `playtest` steps: `drive N`, `race`.
"#;

fn guide(_: &Project, _: &Value) -> Result<String, String> {
    Ok(format!("{GUIDE}\n{}", presets_text()))
}

/// Elenco dei preset (anche per `haiku-studio presets`).
pub fn presets_text() -> String {
    let mut s = String::from("TILES (symbol art name solid/walk [auto] [anim])\n");
    for t in presets::TILES {
        s.push_str(&format!("  {} {} \"{}\" {}{}{}\n", t.ch as char, t.art, t.name, if t.solid { "solid" } else { "walk" }, if t.auto { " auto" } else { "" }, if t.anim { " anim" } else { "" }));
    }
    s.push_str("BLOCKS (stamp block=): ");
    s.push_str(&presets::PIECES.iter().map(|b| format!("{} {}x{}", b.0, b.2.first().map_or(0, |r| r.len()), b.2.len())).collect::<Vec<_>>().join(", "));
    s.push('\n');
    s.push_str("LOOKS (id shape): ");
    s.push_str(&presets::LOOKS.iter().map(|l| format!("{} ({})", l.id, l.shape)).collect::<Vec<_>>().join(", "));
    s.push_str("\nMASCOTS (look id; add_presets what=mascotte adds the bible; say \"Name:felice\" (felice, triste, arrabbiato) picks the portrait mood): ");
    s.push_str(&crate::mascots::MASCOTTE.iter().map(|m| format!("{} = {} ({})", m.id, m.nome, m.ruolo)).collect::<Vec<_>>().join(", "));
    s.push_str("\nMAP TEMPLATES (new_map template=): ");
    s.push_str(&presets::MAPS.iter().map(|(n, _)| *n).collect::<Vec<_>>().join(", "));
    if let Ok(au) = format::parse(presets::AUDIO) {
        s.push_str("\nSOUNDS (preset): ");
        s.push_str(&au.sounds.iter().map(|x| x.id.as_str()).collect::<Vec<_>>().join(", "));
        s.push_str("\nSONGS (preset): ");
        s.push_str(&au.songs.iter().map(|x| format!("{} ({} bpm)", x.id, x.bpm)).collect::<Vec<_>>().join(", "));
    }
    s.push_str("\nDATABASE (add_presets):\n");
    if let Ok(db) = format::parse(presets::DATABASE) {
        for k in ["class", "skill", "item", "enemy", "troop"] {
            s.push_str(&format!("  {k}: {}\n", ids(&db, k).join(", ")));
        }
    }
    s.push_str("MOSTRI (add_presets what=mostri):\n");
    if let Ok(db) = format::parse(presets::MOSTRI) {
        for k in ["element", "skill", "item", "creature", "trainer"] {
            s.push_str(&format!("  {k}: {}\n", ids(&db, k).join(", ")));
        }
    }
    s.push_str("STRATEGIA (add_presets what=sim):\n");
    if let Ok(db) = format::parse(presets::SIM) {
        for k in ["building", "unit"] {
            s.push_str(&format!("  {k}: {}\n", ids(&db, k).join(", ")));
        }
    }
    s
}

fn read(p: &Project, a: &Value) -> Result<String, String> {
    let Some(kind) = opt(a, "kind") else { return Ok(format::write(p)) };
    if kind == "game" {
        return Ok(format::entry(p, "game", "").unwrap_or_default());
    }
    if !format::KINDS.contains(&kind) {
        return Err(format!("tipo '{kind}' sconosciuto: game, {}", format::KINDS.join(", ")));
    }
    match opt(a, "id") {
        Some(id) => format::entry(p, kind, id).ok_or_else(|| format!("{kind} '{id}' non esiste")),
        None => Ok(ids(p, kind).iter().filter_map(|id| format::entry(p, kind, id)).collect()),
    }
}

fn list(p: &Project, _: &Value) -> Result<String, String> {
    let g = &p.game;
    let mut s = format!("game {} start={} party={}\n\nMONDO / WORLD\n", format::q(&g.title), format::loc(&g.start), g.party.join(","));
    let mut seen = vec![false; p.maps.len()];
    fn tree(p: &Project, id: &str, depth: usize, seen: &mut Vec<bool>, s: &mut String) {
        for m in p.children(id) {
            let i = find(&p.maps, &m.id).unwrap_or(0);
            if seen[i] {
                continue;
            }
            seen[i] = true;
            s.push_str(&format!("{}{} {} ({} {}x{}, {} oggetti)\n", "  ".repeat(depth + 1), m.id, format::q(&m.name), format::map_kind(m.kind), m.w, m.h, m.things.len()));
            tree(p, &m.id, depth + 1, seen, s);
        }
    }
    tree(p, "", 0, &mut seen, &mut s);
    for (m, _) in p.maps.iter().zip(&seen).filter(|(_, v)| !**v) {
        s.push_str(&format!("  {} (genitori in ciclo / parent cycle)\n", m.id));
    }
    s.push('\n');
    for k in format::KINDS {
        let v = ids(p, k);
        if !v.is_empty() {
            s.push_str(&format!("{k} ({}): {}\n", v.len(), v.join(", ")));
        }
    }
    Ok(s)
}

fn check_tool(p: &Project, _: &Value) -> Result<String, String> {
    Ok(issues_text(&check(p), usize::MAX))
}

fn write(p: &mut Project, a: &Value) -> Result<String, String> {
    let text = s(a, "text")?;
    let err = |e: format::Error| format!("riga {}: {}", e.line, e.msg);
    // Lettura a parte solo per riassumere cosa c'era nel testo.
    let part = format::parse(text).map_err(err)?;
    format::merge(p, text).map_err(err)?;
    let mut done: Vec<String> = format::KINDS.iter().flat_map(|k| ids(&part, k).into_iter().map(move |id| format!("{k} {id}"))).collect();
    if text.lines().any(|l| l.trim_start().starts_with("game")) {
        done.insert(0, "game".into());
    }
    Ok(format!("Scritto: {}.", if done.is_empty() { "niente".into() } else { done.join(", ") }))
}

fn remove(p: &mut Project, a: &Value) -> Result<String, String> {
    let (kind, id) = (s(a, "kind")?, s(a, "id")?);
    if format::remove(p, kind, id) {
        Ok(format!("Tolto {kind} {id}."))
    } else {
        Err(format!("{kind} '{id}' non esiste"))
    }
}

/// Livello scelto con `layer`: `false` = terreno, `true` = sopra.
fn over_layer(a: &Value) -> Result<bool, String> {
    match opt(a, "layer") {
        None | Some("ground") => Ok(false),
        Some("over") => Ok(true),
        Some(o) => Err(format!("layer '{o}': ground o over")),
    }
}

fn paint(p: &mut Project, a: &Value) -> Result<String, String> {
    let over = over_layer(a)?;
    let t = s(a, "tile")?;
    let ch = if over && (t == " " || t.is_empty()) { b' ' } else { tile_ch(p, t)? };
    let (x, y, w, h) = (n(a, "x", None)?, n(a, "y", None)?, n(a, "w", Some(1))?, n(a, "h", Some(1))?);
    let m = the_map(p, a)?;
    let (x1, y1) = ((x as u32 + w as u32).min(m.w as u32), (y as u32 + h as u32).min(m.h as u32));
    if x as u32 >= x1 || y as u32 >= y1 {
        return Err(format!("rettangolo fuori dalla mappa '{}' ({}x{})", m.id, m.w, m.h));
    }
    for yy in y as i32..y1 as i32 {
        for xx in x as i32..x1 as i32 {
            if over {
                m.set_over(xx, yy, ch);
            } else {
                m.set(xx, yy, ch);
            }
        }
    }
    if m.over.iter().all(|&c| c == b' ') {
        m.over.clear();
    }
    Ok(format!("Dipinte {} celle di '{}' in {}{}.", (x1 - x as u32) * (y1 - y as u32), ch as char, m.id, if over { " (livello sopra)" } else { "" }))
}

fn rows(p: &mut Project, a: &Value) -> Result<String, String> {
    let over = over_layer(a)?;
    let y0 = n(a, "y", Some(0))? as usize;
    let rs: Vec<&str> = a.get("rows").arr().ok_or("manca 'rows' (lista di testi)")?.iter().map(|v| v.str().unwrap_or("")).collect();
    if rs.is_empty() {
        return Err("'rows' è vuota".into());
    }
    if let Some(r) = rs.iter().find(|r| !r.bytes().all(|c| (c.is_ascii_graphic() || (over && c == b' ')) && c != b'|')) {
        return Err(format!("riga {r:?}: solo caratteri ASCII visibili, niente '|' (spazi solo nel livello sopra)"));
    }
    let m = the_map(p, a)?;
    let w = rs.iter().map(|r| r.len()).max().unwrap_or(0).max(m.w as usize);
    let h = (y0 + rs.len()).max(m.h as usize);
    if w > 1024 || h > 1024 {
        return Err("la mappa supererebbe 1024x1024".into());
    }
    if (w, h) != (m.w as usize, m.h as usize) {
        m.resize(w as u16, h as u16, b'.');
    }
    if over && m.over.len() != m.tiles.len() {
        m.over = vec![b' '; m.tiles.len()];
    }
    let grid = if over { &mut m.over } else { &mut m.tiles };
    for (i, r) in rs.iter().enumerate() {
        let at = (y0 + i) * w;
        grid[at..at + r.len()].copy_from_slice(r.as_bytes());
    }
    if m.over.iter().all(|&c| c == b' ') {
        m.over.clear();
    }
    Ok(format!("Scritte {} righe di {} da y={y0}{}; mappa {}x{}.", rs.len(), m.id, if over { " (livello sopra)" } else { "" }, m.w, m.h))
}

fn stamp(p: &mut Project, a: &Value) -> Result<String, String> {
    let id = s(a, "block")?;
    let b = p.piece(id).ok_or_else(|| format!("il blocco '{id}' non esiste (vedi presets)"))?;
    let (x, y) = (n(a, "x", None)?, n(a, "y", None)?);
    let m = the_map(p, a)?;
    if x >= m.w || y >= m.h {
        return Err(format!("{x},{y} fuori dalla mappa '{}' ({}x{})", m.id, m.w, m.h));
    }
    m.stamp(&b, x as i32, y as i32);
    let cut = x as u32 + b.w as u32 > m.w as u32 || y as u32 + b.h as u32 > m.h as u32;
    Ok(format!("Posato {} ({}x{}) in {} {x},{y}{}.", b.id, b.w, b.h, m.id, if cut { " (tagliato dal bordo)" } else { "" }))
}

fn place(p: &mut Project, a: &Value) -> Result<String, String> {
    let line = s(a, "line")?.trim();
    let first = line.split_whitespace().next().unwrap_or("");
    if line.contains('\n') || !["npc", "door", "chest", "sign", "trigger"].contains(&first) {
        return Err("'line' deve essere una riga che inizia con npc, door, chest, sign o trigger".into());
    }
    let id = s(a, "map")?;
    let mut text = format::entry(p, "map", id).ok_or_else(|| format!("la mappa '{id}' non esiste"))?;
    // Il testo della mappa finisce con "end\n": la riga nuova va prima.
    text.truncate(text.len() - 4);
    text.push_str(&format!("  {line}\nend\n"));
    format::merge(p, &text).map_err(|e| e.msg)?;
    let m = p.map_mut(id).ok_or("mappa sparita")?;
    let t = m.things.pop().ok_or("nessun oggetto letto")?;
    let before = m.things.len();
    m.things.retain(|o| (o.x, o.y) != (t.x, t.y));
    let replaced = before - m.things.len();
    let (x, y) = (t.x, t.y);
    m.things.push(t);
    Ok(format!("{} {first} in {id} {x},{y}.", if replaced > 0 { "Sostituito con" } else { "Messo" }))
}

fn unplace(p: &mut Project, a: &Value) -> Result<String, String> {
    let (x, y) = (n(a, "x", None)?, n(a, "y", None)?);
    let m = the_map(p, a)?;
    let before = m.things.len();
    m.things.retain(|t| (t.x, t.y) != (x, y));
    match before - m.things.len() {
        0 => Err(format!("nessun oggetto in {} {x},{y}", m.id)),
        k => Ok(format!("Tolti {k} oggetti da {} {x},{y}.", m.id)),
    }
}

fn new_map(p: &mut Project, a: &Value) -> Result<String, String> {
    let id = s(a, "id")?;
    valid_id(id)?;
    if p.map(id).is_some() {
        return Err(format!("la mappa '{id}' esiste già (usa remove o rows/paint)"));
    }
    let kind = match opt(a, "kind") {
        None => None,
        Some(k) => Some(
            [MapKind::Mondo, MapKind::Regione, MapKind::Citta, MapKind::Dungeon, MapKind::Edificio, MapKind::Stanza]
                .into_iter()
                .find(|x| format::map_kind(*x) == k)
                .ok_or_else(|| format!("kind '{k}': mondo, regione, citta, dungeon, edificio, stanza"))?,
        ),
    };
    let fill = tile_ch(p, opt(a, "fill").unwrap_or("."))?;
    match opt(a, "template") {
        Some(t) => {
            let text = presets::map_template(t, id).ok_or_else(|| {
                let names: Vec<&str> = presets::MAPS.iter().map(|(n, _)| *n).collect();
                format!("modello '{t}' sconosciuto: {}", names.join(", "))
            })?;
            format::merge(p, &text).map_err(|e| e.msg)?;
        }
        None => {
            let (w, h) = (n(a, "w", Some(20))?, n(a, "h", Some(15))?);
            if !(1..=1024).contains(&w) || !(1..=1024).contains(&h) {
                return Err("w e h tra 1 e 1024".into());
            }
            p.maps.push(Map::new(id, w, h, fill));
        }
    }
    let m = p.map_mut(id).ok_or("mappa sparita")?;
    if opt(a, "template").is_some() && (!a.get("w").is_null() || !a.get("h").is_null()) {
        let (w, h) = (n(a, "w", Some(m.w))?.clamp(1, 1024), n(a, "h", Some(m.h))?.clamp(1, 1024));
        m.resize(w, h, fill);
    }
    if let Some(v) = opt(a, "name") {
        m.name = v.into();
    }
    if let Some(k) = kind {
        m.kind = k;
    }
    if let Some(v) = opt(a, "parent") {
        m.parent = v.into();
    }
    Ok(format!("Creata la mappa {} {} ({} {}x{}).", m.id, format::q(&m.name), format::map_kind(m.kind), m.w, m.h))
}

fn add_presets(p: &mut Project, a: &Value) -> Result<String, String> {
    let what = opt(a, "what").unwrap_or("database");
    if what == "audio" {
        let au = format::parse(presets::AUDIO).map_err(|e| e.msg)?;
        let (mut added, mut kept) = (0, 0);
        for s in au.sounds {
            if find(&p.sounds, &s.id).is_some() {
                kept += 1;
            } else {
                p.sounds.push(s);
                added += 1;
            }
        }
        for s in au.songs {
            if find(&p.songs, &s.id).is_some() {
                kept += 1;
            } else {
                p.songs.push(s);
                added += 1;
            }
        }
        return Ok(format!("Suoni e canzoni preset: {added} voci aggiunte, {kept} già presenti (non toccate)."));
    }
    if what == "sim" {
        let db = format::parse(presets::SIM).map_err(|e| e.msg)?;
        let (mut added, mut kept) = (0, 0);
        for b in db.simdb.buildings {
            if p.simdb.building(&b.id).is_some() {
                kept += 1;
            } else {
                p.simdb.buildings.push(b);
                added += 1;
            }
        }
        for u in db.simdb.units {
            if p.simdb.unit(&u.id).is_some() {
                kept += 1;
            } else {
                p.simdb.units.push(u);
                added += 1;
            }
        }
        return Ok(format!("edifici e unità: {added} aggiunti, {kept} già presenti"));
    }
    let src = match what {
        "database" => presets::DATABASE,
        "mostri" => presets::MOSTRI,
        "mascotte" => presets::MASCOTS,
        _ => return Err(format!("'{what}' sconosciuto: database, mostri, audio, mascotte, sim (per le mappe usa new_map template=)")),
    };
    let db = format::parse(src).map_err(|e| e.msg)?;
    let (mut added, mut kept) = (0, 0);
    fn add<T: Named + Clone>(to: &mut Vec<T>, from: &[T], added: &mut usize, kept: &mut usize) {
        for e in from {
            if find(to, e.id()).is_some() {
                *kept += 1;
            } else {
                to.push(e.clone());
                *added += 1;
            }
        }
    }
    add(&mut p.classes, &db.classes, &mut added, &mut kept);
    add(&mut p.skills, &db.skills, &mut added, &mut kept);
    add(&mut p.items, &db.items, &mut added, &mut kept);
    add(&mut p.enemies, &db.enemies, &mut added, &mut kept);
    add(&mut p.troops, &db.troops, &mut added, &mut kept);
    add(&mut p.elements, &db.elements, &mut added, &mut kept);
    add(&mut p.creatures, &db.creatures, &mut added, &mut kept);
    add(&mut p.trainers, &db.trainers, &mut added, &mut kept);
    add(&mut p.actors, &db.actors, &mut added, &mut kept);
    add(&mut p.docs, &db.docs, &mut added, &mut kept);
    if what == "mascotte" {
        let ids: Vec<&str> = crate::mascots::MASCOTTE.iter().map(|m| m.id).collect();
        return Ok(format!("Mascotte: {added} voci aggiunte, {kept} già presenti (non toccate). Look: {}.", ids.join(", ")));
    }
    Ok(format!("Database preset: {added} voci aggiunte, {kept} già presenti (non toccate)."))
}

/// Contesto dei comandi in italiano dagli argomenti (`event`, `map`, `x`, `y`).
fn nl_ctx(p: &Project, a: &Value) -> crate::nl::Ctx {
    let map = opt(a, "map").map(String::from).unwrap_or_else(|| p.game.start.map.clone());
    let at = |k: &str, d: u16| n(a, k, Some(d)).unwrap_or(d);
    let (dx, dy) = if map == p.game.start.map { (p.game.start.x, p.game.start.y) } else { (u16::MAX, u16::MAX) };
    crate::nl::Ctx { event: opt(a, "event").unwrap_or("").into(), x: at("x", dx), y: at("y", dy), map, who: String::new() }
}

fn natural(p: &mut Project, a: &Value) -> Result<String, String> {
    let text = s(a, "text")?;
    let ctx = nl_ctx(p, a);
    let d = crate::nl::run(p, &ctx, text)?;
    let apply = matches!(a.get("apply"), Value::Bool(true));
    if apply {
        format::merge(p, &d.text).map_err(|e| format!("riga {}: {}", e.line, e.msg))?;
    }
    Ok(format!("{}\n\n.hgame{}:\n{}", d.summary.join("\n"), if apply { "" } else { " (anteprima: apply=true per applicare)" }, d.text))
}

fn wizards(p: &mut Project, a: &Value) -> Result<String, String> {
    use crate::wizard::{describe_all, find_proc, Wizard, PROCS};
    let ctx = nl_ctx(p, a);
    let Some(id) = opt(a, "id") else { return Ok(describe_all(p, &ctx)) };
    let pi = find_proc(id).ok_or_else(|| format!("procedura '{id}' sconosciuta: {}", PROCS.iter().map(|x| x.id).collect::<Vec<_>>().join(", ")))?;
    let ans = a.get("answers");
    if let Value::Obj(kv) = ans {
        if let Some((k, _)) = kv.iter().find(|(k, _)| !PROCS[pi].asks.iter().any(|q| q.key == k)) {
            return Err(format!("risposta '{k}' sconosciuta: {}", PROCS[pi].asks.iter().map(|q| q.key).collect::<Vec<_>>().join(", ")));
        }
    }
    let mut w = Wizard::new(p, &ctx, pi);
    for q in PROCS[pi].asks {
        let v = match ans.get(q.key) {
            Value::Str(s) => s.clone(),
            Value::Num(x) => format!("{x}"),
            Value::Bool(b) => (if *b { "si" } else { "no" }).into(),
            Value::Arr(v) => v.iter().filter_map(|x| x.str()).collect::<Vec<_>>().join(", "),
            _ => String::new(),
        };
        w.answer(p, &ctx, &v).map_err(|e| format!("{}: {e}", q.key))?;
    }
    let b = w.build(p, &ctx)?;
    let apply = matches!(a.get("apply"), Value::Bool(true));
    if apply {
        if b.replace {
            *p = format::parse(&b.text).map_err(|e| e.msg)?;
        } else {
            format::merge(p, &b.text).map_err(|e| format!("riga {}: {}", e.line, e.msg))?;
        }
    }
    Ok(format!("{}\n\n.hgame{}:\n{}", b.say, if apply { "" } else { " (anteprima: apply=true per applicare)" }, b.text))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn schemas_are_json() {
        for t in TOOLS {
            assert!(json::parse(t.schema).is_ok(), "{}", t.name);
        }
    }

    fn proj() -> Project {
        format::parse(&presets::starter("T")).unwrap()
    }

    fn args(s: &str) -> Value {
        json::parse(s).unwrap()
    }

    #[test]
    fn edits() {
        let mut p = proj();
        rows(&mut p, &args(r#"{"map":"casa","y":7,"rows":["wwwwwwwwwwww"]}"#)).unwrap();
        let m = p.map("casa").unwrap();
        assert_eq!((m.w, m.h), (12, 8));
        place(&mut p, &args(r#"{"map":"casa","line":"chest 2 3 item=pozione"}"#)).unwrap();
        place(&mut p, &args(r#"{"map":"casa","line":"chest 2 3 item=etere n=2"}"#)).unwrap();
        let m = p.map("casa").unwrap();
        assert_eq!(m.things.len(), 1);
        assert_eq!(m.things[0].kind, ThingKind::Chest { item: "etere".into(), n: 2 });
        assert!(place(&mut p, &args(r#"{"map":"casa","line":"|...."}"#)).is_err());
        paint(&mut p, &args(r#"{"map":"casa","x":10,"y":6,"w":5,"h":5,"tile":"acqua"}"#)).unwrap();
        assert_eq!(p.map("casa").unwrap().tile(11, 7), Some(b'~'));
        new_map(&mut p, &args(r#"{"id":"bosco","template":"foresta","parent":"villaggio"}"#)).unwrap();
        new_map(&mut p, &args(r##"{"id":"cella","w":3,"h":2,"fill":"#","kind":"stanza"}"##)).unwrap();
        assert_eq!(p.map("cella").unwrap().tiles, b"######");
        assert!(new_map(&mut p, &args(r#"{"id":"cella"}"#)).is_err());
        assert!(add_presets(&mut p, &args("{}")).unwrap().starts_with("Database preset: 0 voci"));
        assert!(add_presets(&mut p, &args(r#"{"what":"mascotte"}"#)).unwrap().starts_with("Mascotte: 11 voci aggiunte"));
        assert!(p.actor("fudino").unwrap().notes.iter().any(|n| n.0 == "frase"));
        let l = list(&p, &Value::Null).unwrap();
        assert!(l.contains("    bosco \"Foresta\""), "{l}");
    }

    #[test]
    fn layers_and_blocks() {
        let mut p = proj();
        paint(&mut p, &args(r#"{"map":"villaggio","x":1,"y":1,"w":2,"h":1,"tile":"T","layer":"over"}"#)).unwrap();
        let m = p.map("villaggio").unwrap();
        assert_eq!((m.over_at(1, 1), m.over_at(3, 1), m.tile(1, 1)), (Some(b'T'), None, Some(b'.')));
        rows(&mut p, &args(r#"{"map":"villaggio","y":1,"rows":["   r"],"layer":"over"}"#)).unwrap();
        assert_eq!(p.map("villaggio").unwrap().over_at(3, 1), Some(b'r'));
        assert_eq!(p.map("villaggio").unwrap().over_at(1, 1), None);
        assert!(rows(&mut p, &args(r#"{"map":"villaggio","rows":["  "]}"#)).is_err());
        paint(&mut p, &args(r#"{"map":"villaggio","x":3,"y":1,"tile":" ","layer":"over"}"#)).unwrap();
        assert!(p.map("villaggio").unwrap().over.is_empty());
        stamp(&mut p, &args(r#"{"map":"villaggio","block":"casetta","x":10,"y":7}"#)).unwrap();
        let m = p.map("villaggio").unwrap();
        assert_eq!((m.tile(10, 8), m.over_at(10, 7), m.tile(11, 10)), (Some(b'r'), Some(b'r'), Some(b'+')));
        assert!(stamp(&mut p, &args(r#"{"map":"villaggio","block":"nessuno","x":1,"y":1}"#)).is_err());
        // Il livello sopra resta nel file.
        let back = format::parse(&format::write(&p)).unwrap();
        assert_eq!(back.map("villaggio").unwrap().over, p.map("villaggio").unwrap().over);
        assert!(guide(&p, &Value::Null).unwrap().contains("stamp"));
    }

    #[test]
    fn natural_and_wizards() {
        let mut p = proj();
        let before = p.clone();
        let t = natural(&mut p, &args(r#"{"text":"crea un nemico drago con 80 pv"}"#)).unwrap();
        assert!(t.contains("enemy drago2 \"Drago\" hp=80") && p == before, "{t}");
        natural(&mut p, &args(r#"{"text":"metti un png anziano in villaggio 5 5 che dice 'Ciao'","apply":true}"#)).unwrap();
        assert!(p.event("anziano").is_some());
        assert!(natural(&mut p, &args(r#"{"text":"vola sulla luna"}"#)).unwrap_err().contains("Prova"));
        assert!(wizards(&mut p, &Value::Null).unwrap().contains("negozio"));
        let t = wizards(&mut p, &args(r#"{"id":"forziere","answers":{"map":"casa","at":"2 2","n":3},"apply":true}"#)).unwrap();
        assert!(t.contains("chest 2 2 item=pozione n=3"), "{t}");
        assert!(wizards(&mut p, &args(r#"{"id":"forziere","answers":{"boh":1}}"#)).is_err());
        assert!(wizards(&mut p, &args(r#"{"id":"forziere","answers":{"at":"99 99"}}"#)).unwrap_err().starts_with("at:"));
        wizards(&mut p, &args(r#"{"id":"gioco","answers":{"title":"Nuovo","genre":"dungeon"},"apply":true}"#)).unwrap();
        assert!(p.game.title == "Nuovo" && p.map("grotta").is_some());
    }
}

/// Gioca i passi con `bot` e descrive lo stato. Si ferma al primo passo che fallisce.
fn playtest(p: &Project, a: &Value) -> Result<String, String> {
    use crate::{bot, play::Play};
    let mut g = match opt(a, "from") {
        Some(l) => Play::at(p, crate::format::parse_loc(l)?),
        None => Play::new(p),
    };
    g.encounters = matches!(a.get("encounters"), Value::Bool(true));
    let steps = a.get("steps").arr().ok_or("manca 'steps' (lista di passi)")?;
    let mut out = String::new();
    for (i, v) in steps.iter().enumerate() {
        let st = v.str().unwrap_or("");
        if let Err(e) = bot::step(&mut g, st) {
            out.push_str(&format!("passo {} '{st}' fallito: {e}\n", i + 1));
            break;
        }
        if g.won || g.lost {
            out.push_str(&format!("partita finita al passo {} '{st}'\n", i + 1));
            break;
        }
    }
    out.push_str(&g.describe());
    Ok(out)
}

/// Genera l'audio di una canzone o di un effetto (`id` vuoto = musica della mappa iniziale)
/// e lo descrive. Ritorna campioni mono, frequenza e descrizione.
pub fn render_audio(p: &Project, id: &str, secs: Option<f64>) -> Result<(Vec<i16>, u32, String), String> {
    use crate::synth::{self, Synth};
    const RATE: u32 = 44_100;
    let id = if id.is_empty() { p.map(&p.game.start.map).map(|m| m.music.clone()).filter(|m| !m.is_empty()).unwrap_or_else(|| "titolo".into()) } else { id.to_string() };
    let mut syn = Synth::new(RATE);
    let mut d = String::new();
    let auto = if let Some(s) = p.song(&id) {
        let ms = synth::song_ms(&s);
        let src = if find(&p.songs, &id).is_some() { "progetto" } else { "preset" };
        d.push_str(&format!("canzone {} \"{}\" ({src}): {} bpm, {} passi, un giro = {:.2} s{}\n", s.id, s.name, s.bpm, synth::song_steps(&s), ms as f64 / 1000.0, if s.looped { ", in loop" } else { ", una volta" }));
        for (i, t) in s.tracks.iter().enumerate() {
            let notes: Vec<u8> = t.notes.split_whitespace().filter_map(synth::note).collect();
            let bad: Vec<&str> = t.notes.split_whitespace().filter(|w| synth::step_code(w).is_none()).collect();
            let range = match (notes.iter().min(), notes.iter().max()) {
                (Some(&a), Some(&b)) => format!("{}..{}", synth::note_name(a), synth::note_name(b)),
                _ => "-".into(),
            };
            d.push_str(&format!("  traccia {} {} vol {}: {} passi, {} note, estensione {range}", i + 1, format::wave_text(t.wave), t.vol, t.notes.split_whitespace().count(), notes.len()));
            if !bad.is_empty() {
                d.push_str(&format!(", parole non valide (suonano come pause): {}", bad.join(" ")));
            }
            if i >= synth::MUSIC_VOICES {
                d.push_str(" (ignorata: massimo 6 tracce)");
            }
            d.push('\n');
        }
        syn.play_song(&s);
        (ms.max(500) as f64 / 1000.0).min(60.0) + if s.looped { 0.0 } else { 0.3 }
    } else if let Some(s) = p.sound(&id) {
        let src = if find(&p.sounds, &id).is_some() { "progetto" } else { "preset" };
        d.push_str(&format!("effetto {} ({src}): {} da {} Hz{} in {} ms, volume {}\n", s.id, format::wave_text(s.wave), s.freq, if s.to != 0 { format!(" a {} Hz", s.to) } else { String::new() }, s.ms, s.vol));
        syn.sfx(&s);
        s.ms as f64 / 1000.0 + 0.1
    } else {
        return Err(format!("'{id}': nessuna canzone o effetto con questo id (né nel progetto né nei preset)"));
    };
    let secs = secs.unwrap_or(auto).clamp(0.1, 120.0);
    let mut buf = vec![0i16; (secs * RATE as f64) as usize];
    syn.render(&mut buf);
    let peak = buf.iter().map(|x| (*x as i32).abs()).max().unwrap_or(0);
    let rms = (buf.iter().map(|x| (*x as f64) * (*x as f64)).sum::<f64>() / buf.len().max(1) as f64).sqrt();
    let quiet = buf.chunks(RATE as usize / 10).filter(|c| c.iter().all(|x| x.abs() < 200)).count();
    let db = |v: f64| if v <= 0.0 { -99.0 } else { 20.0 * (v / 32767.0).log10() };
    d.push_str(&format!(
        "generati {:.2} s a {} Hz mono: picco {} ({:.1} dBFS), RMS {:.0} ({:.1} dBFS), {}/{} decimi di secondo in silenzio{}",
        secs,
        RATE,
        peak,
        db(peak as f64),
        rms,
        db(rms),
        quiet,
        buf.len().div_ceil(RATE as usize / 10),
        if peak >= 32767 { ", SATURA: abbassa i volumi" } else { "" }
    ));
    Ok((buf, RATE, d))
}

/// Strumento `listen`.
fn listen(p: &Project, a: &Value) -> Result<String, String> {
    let secs = match a.get("seconds") {
        Value::Num(n) => Some(*n),
        _ => None,
    };
    let (buf, rate, mut d) = render_audio(p, opt(a, "id").unwrap_or(""), secs)?;
    if let Some(path) = opt(a, "wav") {
        std::fs::write(path, crate::synth::wav(&buf, rate, 1)).map_err(|e| format!("{path}: {e}"))?;
        d.push_str(&format!("\nscritto {path}"));
    }
    Ok(d)
}
