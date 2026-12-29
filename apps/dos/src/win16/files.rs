//! KERNEL: file (sugli stessi del DOS), file `.INI`, cartelle di Windows e avvio di altri programmi.
use super::*;
use alloc::format;
use alloc::vec::Vec;

const WINDOWS: &str = "WINDOWS";
const ERR: u32 = 0xffff;

impl Pc {
    pub(super) fn path16(&mut self, p: u32) -> String {
        let s: String = self.string(p).iter().map(|&c| c as char).collect();
        self.path(&s)
    }

    /// Il testo di un `.INI`: senza cartella sta in quella di Windows.
    fn ini_path(&mut self, file: u32) -> String {
        let s: String = if file == 0 { "WIN.INI".into() } else { self.string(file).iter().map(|&c| c as char).collect() };
        if s.contains(['\\', ':']) { self.path(&s) } else { self.path(&format!("C:\\{WINDOWS}\\{s}")) }
    }

    fn ini_text(&mut self, path: &str) -> String {
        let Some(i) = self.find_file(path).filter(|&i| self.size_of(i) <= 1 << 20) else { return String::new() };
        let mut buf = alloc::vec![0; self.size_of(i)];
        let n = self.read_file(i, 0, &mut buf);
        buf[..n].iter().map(|&c| c as char).collect()
    }

    /// Scrive (o toglie, con `value` nullo; senza `key` toglie la sezione) una riga di un `.INI`.
    fn ini_put(&mut self, path: String, app: &str, key: Option<&str>, value: Option<&str>) -> bool {
        let text = self.ini_text(&path);
        let mut out: Vec<String> = text.lines().map(String::from).collect();
        let start = out.iter().position(|l| section(l).is_some_and(|s| s.eq_ignore_ascii_case(app)));
        let end = start.map_or(out.len(), |i| (i + 1..out.len()).find(|&k| section(&out[k]).is_some()).unwrap_or(out.len()));
        match (start, key) {
            (Some(i), None) => { out.drain(i..end); }
            (Some(i), Some(key)) => {
                let at = (i + 1..end).find(|&k| out[k].split_once('=').is_some_and(|(a, _)| a.trim().eq_ignore_ascii_case(key)));
                match (at, value) {
                    (Some(k), Some(v)) => out[k] = format!("{key}={v}"),
                    (Some(k), None) => { out.remove(k); }
                    (None, Some(v)) => out.insert(end, format!("{key}={v}")),
                    (None, None) => {}
                }
            }
            (None, Some(key)) => if let Some(v) = value { out.extend([format!("[{app}]"), format!("{key}={v}")]) },
            (None, None) => {}
        }
        let mut text = out.join("\r\n");
        text.push_str("\r\n");
        let Ok(h) = self.file_open(path, true, false) else { return false };
        let bytes: Vec<u8> = text.chars().map(|c| c as u8).collect();
        let ok = self.file_write(h, &bytes).is_ok();
        self.file_close(h);
        ok
    }

    /// Il valore di una chiave; senza chiave (o sezione), i nomi di tutte, uno dopo l'altro.
    fn ini_get(&mut self, file: u32, app: u32, key: u32, default: u32, out: u32, size: usize) -> u32 {
        let path = self.ini_path(file);
        let text = self.ini_text(&path);
        let (a, k) = (latin(&self.string(app)), latin(&self.string(key)));
        if app == 0 || key == 0 {
            let mut list = Vec::new();
            for name in names(&text, (app != 0).then_some(a.as_str())) { list.extend(name.chars().map(|c| c as u8).chain([0])); }
            if size < 2 { return 0; }
            list.truncate(size - 2);
            let at = self.far(out);
            for (i, &c) in list.iter().chain(&[0, 0]).enumerate() { self.poke(at + i as u32, 1, c as u32); }
            return list.len().saturating_sub(1) as u32;
        }
        let value: Vec<u8> = match lookup(&text, &a, &k) { Some(v) => v.chars().map(|c| c as u8).collect(), None => self.string(default) };
        self.put_string(out, &value, size)
    }

    fn launch(&mut self, line: u32) -> u32 {
        let line = latin(&self.string(line));
        let (program, args) = match line.strip_prefix('"').and_then(|l| l.split_once('"')) {
            Some((p, a)) => (p, a.trim()),
            None => line.split_once(' ').unwrap_or((&line, "")),
        };
        let mut path = self.path(program);
        if !path.rsplit('\\').next().unwrap_or("").contains('.') { path.push_str(".EXE"); }
        let Some(i) = self.find_file(&path) else { return 2 };
        let mut head = [0; 1024];
        let n = if self.bring(i) { self.read_file(i, 0, &mut head) } else { 0 };
        let at = head.get(0x3c..0x40).map_or(0, |b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize);
        if head[..n].get(at..at.saturating_add(2)) != Some(b"PE") { return 8; }
        let full = |p: &str| if p.starts_with("D:") { String::from(p) } else { format!("C:\\{p}") };
        let cwd = self.path(".");
        self.launched = Some((full(&path), args.into(), full(&cwd)));
        self.quit(0);
        33
    }

    /// sndPlaySound: SYNC 0, ASYNC 1, MEMORY 4, LOOP 8. Senza `SYNC` il programma aspetta la fine.
    pub(super) fn play_sound(&mut self, name: u32, flags: u16) -> Out {
        if core::mem::take(&mut self.win.playing) {
            if self.hw.sound.wave.is_empty() { return Out::Ret(1); }
            self.win.playing = true;
            return Out::Wait;
        }
        if name == 0 { self.hw.sound.stop(); return Out::Ret(1); }
        let data = if flags & 4 != 0 {
            let at = self.far(name);
            let size = (0..4).fold(0, |n, i| n | (self.hw.read(at + 4 + i) as u32) << (8 * i));
            (0..size.min(4 << 20) + 8).map(|i| self.hw.read(at + i)).collect()
        } else {
            let file: String = self.string(name).iter().map(|&c| c as char).collect();
            let mut i = None;
            for dir in ["", "C:\\WINDOWS\\"] {
                if i.is_none() { let path = self.path(&format!("{dir}{file}")); i = self.find_file(&path); }
            }
            let Some(i) = i.filter(|&i| self.size_of(i) <= 4 << 20 && self.bring(i)) else { return Out::Ret(0) };
            let mut data = alloc::vec![0; self.size_of(i)];
            self.read_file(i, 0, &mut data);
            data
        };
        if !self.hw.sound.play(&data, flags & 9 == 9) { return Out::Ret(0); }
        if flags & 1 != 0 { return Out::Ret(1); }
        self.win.playing = true;
        Out::Wait
    }

    pub(super) fn kernel_files(&mut self, n: u16, a: &Args) -> Option<u32> {
        Some(match n {
            // GetProfileInt, GetProfileString, WriteProfileString e i tre «Private».
            57 | 127 => {
                let file = if n == 127 { a.l(3) } else { 0 };
                let path = self.ini_path(file);
                let text = self.ini_text(&path);
                let (app, key) = (latin(&self.string(a.l(0))), latin(&self.string(a.l(1))));
                lookup(&text, &app, &key).map_or(a.w(2) as u32, |v| v.trim().bytes().take_while(u8::is_ascii_digit).fold(0u32, |n, c| n.wrapping_mul(10) + (c - b'0') as u32) & 0xffff)
            }
            58 => self.ini_get(0, a.l(0), a.l(1), a.l(2), a.l(3), a.w(4) as usize),
            128 => self.ini_get(a.l(5), a.l(0), a.l(1), a.l(2), a.l(3), a.w(4) as usize),
            59 | 129 => {
                let path = self.ini_path(if n == 129 { a.l(3) } else { 0 });
                if a.l(0) == 0 { return Some(1); }
                let app = latin(&self.string(a.l(0)));
                let key = (a.l(1) != 0).then(|| latin(&self.string(a.l(1))));
                let value = (a.l(2) != 0).then(|| latin(&self.string(a.l(2))));
                self.ini_put(path, &app, key.as_deref(), value.as_deref()) as u32
            }
            // OpenFile: OFS_EXIST 0x4000, OFS_DELETE 0x200, OFS_CREATE 0x1000.
            74 => {
                let path = self.path16(a.l(0));
                let full = if path.starts_with("D:") { path.clone() } else { format!("C:\\{path}") };
                let at = self.far(a.l(1));
                self.poke(at, 1, 136);
                for (i, c) in full.bytes().take(127).chain([0]).enumerate() { self.poke(at + 8 + i as u32, 1, c as u32); }
                let mode = a.w(2);
                if mode & 0x200 != 0 {
                    let Some(i) = self.find_file(&path) else { return Some(ERR) };
                    let f = &mut self.files[i];
                    (f.far, f.dirty) = (None, true);
                    f.name.clear();
                    f.data.clear();
                    self.changed = true;
                    return Some(1);
                }
                match self.file_open(path, mode & 0x1000 != 0, false) {
                    Ok(h) => { if mode & 0x4000 != 0 { self.file_close(h); } h as u32 }
                    Err(_) => ERR,
                }
            }
            81 => { self.file_close(a.w(0)); 0 }
            82 | 349 => {
                let want = if n == 82 { a.w(2) as usize } else { a.l(2) as usize };
                let Some(data) = self.file_read(a.w(0), want.min(8 << 20)) else { return Some(ERR) };
                let at = self.far(a.l(1));
                for (i, &b) in data.iter().enumerate() { self.poke(at + i as u32, 1, b as u32); }
                data.len() as u32
            }
            83 | 85 => {
                let path = self.path16(a.l(0));
                self.file_open(path, n == 83, false).map_or(ERR, |h| h as u32)
            }
            84 => self.file_seek(a.w(0), a.w(2) as u8, a.l(1) as i32 as i64).unwrap_or(u32::MAX),
            86 | 350 => {
                let len = if n == 86 { a.w(2) as usize } else { a.l(2) as usize }.min(8 << 20);
                let at = self.far(a.l(1));
                let bytes: Vec<u8> = (0..len).map(|i| self.peek(at + i as u32, 1) as u8).collect();
                if self.file_write(a.w(0), &bytes).is_ok() { len as u32 } else { ERR }
            }
            88 | 89 => {
                let mut s = if n == 89 { self.string(a.l(0)) } else { Vec::new() };
                s.extend(self.string(a.l(1)));
                self.put_string(a.l(0), &s, usize::MAX);
                a.l(0)
            }
            90 => self.string(a.l(0)).len() as u32,
            // GetTempFileName: un nome che non c'è ancora, in C:\WINDOWS\TEMP.
            97 => {
                let prefix: String = self.string(a.l(1)).iter().take(3).map(|&c| c as char).collect();
                let (k, path) = (1..=0xffffu16).map(|k| (k, format!("{WINDOWS}\\TEMP\\{prefix}{k:04X}.TMP"))).find(|p| self.find_file(&p.1.to_ascii_uppercase()).is_none())?;
                self.put_string(a.l(3), format!("C:\\{path}").as_bytes(), 144);
                k as u32
            }
            107 => 0,
            134 => self.put_string(a.l(0), b"C:\\WINDOWS", a.w(1) as usize),
            135 => self.put_string(a.l(0), b"C:\\WINDOWS\\SYSTEM", a.w(1) as usize),
            // GetDriveType: fisso, o di rete per il CD.
            136 => match a.w(0) { 2 => 3, 3 if self.cd => 4, _ => 0 },
            166 => self.launch(a.l(0)),
            _ => return None,
        })
    }
}

fn latin(s: &[u8]) -> String { s.iter().map(|&c| c as char).collect() }

fn section(line: &str) -> Option<&str> { line.trim().strip_prefix('[')?.split_once(']').map(|p| p.0) }

fn lookup<'a>(text: &'a str, app: &str, key: &str) -> Option<&'a str> {
    let mut mine = false;
    for line in text.lines() {
        if let Some(s) = section(line) { mine = s.eq_ignore_ascii_case(app); continue; }
        if let Some((k, v)) = line.split_once('=').filter(|_| mine) {
            if k.trim().eq_ignore_ascii_case(key) { return Some(v.trim()); }
        }
    }
    None
}

/// Le chiavi di una sezione, o i nomi delle sezioni.
fn names<'a>(text: &'a str, app: Option<&str>) -> Vec<&'a str> {
    let mut mine = false;
    let mut out = Vec::new();
    for line in text.lines() {
        match (section(line), app) {
            (Some(s), Some(a)) => mine = s.eq_ignore_ascii_case(a),
            (Some(s), None) => out.push(s),
            (None, Some(_)) if mine && !line.trim_start().starts_with(';') => out.extend(line.split_once('=').map(|p| p.0.trim())),
            _ => {}
        }
    }
    out
}
