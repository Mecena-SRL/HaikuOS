//! Il DOS: caricare `.COM` e `.EXE`, la memoria, i file e le funzioni di `INT 21h`.
use crate::*;

/// Errori del DOS.
const NO_FILE: u16 = 2;
const NO_PATH: u16 = 3;
const NO_HANDLE: u16 = 6;
const NO_MEMORY: u16 = 8;
const NO_MORE: u16 = 18;
/// Primo paragrafo libero e fine della memoria convenzionale.
const LOW: u16 = 0x0800;
const TOP: u16 = 0xa000;

pub(crate) struct Dos {
    /// Blocchi di memoria presi: (segmento, paragrafi), in ordine.
    blocks: Vec<(u16, u16)>,
    /// File aperti (dal numero 5 in su): quale e dove si è arrivati.
    open: Vec<Option<(usize, usize)>>,
    /// Cartella corrente del disco corrente (con `D:` davanti se è il CD) e quella dell'altro disco.
    cwd: String,
    other: String,
    psp: u16,
    dta: (u16, u16),
    /// Ricerche in corso: (quanti già visti, modello, anche le cartelle).
    finds: Vec<(usize, String, bool)>,
    /// La seconda metà di un tasto senza carattere, ancora da leggere.
    extended: Option<u8>,
    /// La riga che `0Ah` sta raccogliendo.
    line: Vec<u8>,
}

impl Dos {
    pub(crate) fn psp(&self) -> u16 { self.psp }
    pub(crate) fn new() -> Dos {
        Dos { extended: None, blocks: Vec::new(), open: Vec::new(), cwd: String::new(), other: String::new(), psp: LOW, dta: (LOW, 0x80), finds: Vec::new(), line: Vec::new() }
    }
    /// Il primo buco di almeno `size` paragrafi, o il più grande se non c'è: (segmento, quanti).
    fn gap(&self, size: u16) -> (u16, u16) {
        let (mut at, mut best) = (LOW, (LOW, 0));
        for &(seg, len) in self.blocks.iter().chain([&(TOP, 0)]) {
            // Un paragrafo tra un blocco e l'altro, dove il DOS tiene il suo.
            let free = seg.saturating_sub(at);
            if free >= size { return (at, free); }
            if free > best.1 { best = (at, free); }
            at = seg.saturating_add(len).saturating_add(1);
        }
        best
    }
    fn take(&mut self, seg: u16, len: u16) {
        let i = self.blocks.partition_point(|b| b.0 < seg);
        self.blocks.insert(i, (seg, len));
    }
}

/// `*` e `?` come li intende il DOS, su nome ed estensione separati.
fn matches(pattern: &str, name: &str) -> bool {
    let split = |s: &str| -> (String, String) {
        let (a, b) = s.split_once('.').unwrap_or((s, ""));
        (a.into(), b.into())
    };
    let part = |p: &str, n: &str| {
        let (mut p, mut n) = (p.bytes(), n.bytes());
        loop {
            match (p.next(), n.next()) {
                (Some(b'*'), _) => return true,
                (Some(b'?'), _) => {}
                (a, b) if a != b => return false,
                (None, _) => return true,
                _ => {}
            }
        }
    };
    let (p, n) = (split(pattern), split(name));
    part(&p.0, &n.0) && part(&p.1, &n.1)
}

impl Pc {
    /// Il percorso pieno di un nome come lo scrive il programma: senza disco per `C:`, con `D:` davanti per il CD.
    fn is_dir(&self, p: &str) -> bool { self.files.iter().any(|f| f.name.strip_prefix(p).is_some_and(|r| r.starts_with('\\'))) }
    pub(crate) fn path(&self, name: &str) -> String {
        let mut name = name.to_ascii_uppercase().replace('/', "\\");
        let drive = if name.get(1..2) == Some(":") { name.drain(..2).next() } else { None };
        let on_cd = self.dos.cwd.starts_with("D:");
        // Gli altri dischi non ci sono: valgono come `C:`.
        let cd = self.cd && drive.map_or(on_cd, |d| d == 'D');
        let cwd = if cd == on_cd { &self.dos.cwd } else { &self.dos.other };
        let mut parts: Vec<&str> = if name.starts_with('\\') { Vec::new() } else { cwd.split('\\').filter(|p| !p.is_empty() && *p != "D:").collect() };
        for p in name.split('\\') {
            match p {
                "" | "." => {}
                ".." => { parts.pop(); }
                p => parts.push(p),
            }
        }
        if cd { parts.insert(0, "D:"); }
        // Come il DOS vero: i nomi lunghi si tagliano a 8+3.
        let breve = |p: &str| {
            let (base, ext) = p.split_once('.').map_or((p, None), |(b, e)| (b, Some(e)));
            let mut out: String = base.chars().take(8).collect();
            if let Some(e) = ext {
                out.push('.');
                out.extend(e.chars().take_while(|&c| c != '.').take(3));
            }
            out
        };
        parts.into_iter().map(breve).collect::<Vec<_>>().join("\\")
    }
    /// La stringa a DS:DX, chiusa da zero.
    fn name(&mut self, seg: usize, off: u16) -> String {
        let mut s = String::new();
        for i in 0..128 {
            let a = self.at(seg, off.wrapping_add(i));
            match self.peek(a, 1) as u8 { 0 => break, c => s.push(c as char) }
        }
        self.path(&s)
    }
    pub(crate) fn find_file(&self, path: &str) -> Option<usize> { self.files.iter().position(|f| f.name == path) }

    /// Carica il programma e lo prepara a partire, con la sua riga di comando.
    pub fn start(&mut self, name: &str, args: &str) -> Result<(), &'static str> {
        let path = self.path(name);
        let i = self.find_file(&path).ok_or("il programma non c'è")?;
        if !self.bring(i) { return Err("il programma è troppo grande"); }
        let image = self.files[i].data.clone();
        let dir = path.rsplit_once('\\').map_or("", |p| p.0);
        self.esc.clear();
        let other = if dir.starts_with("D:") || !self.cd { "" } else { "D:" };
        self.dos = Dos { cwd: dir.into(), other: other.into(), ..Dos::new() };
        // Ambiente: le variabili, poi il percorso del programma.
        let env = LOW;
        let mut block = b"COMSPEC=C:\\COMMAND.COM\0PATH=C:\\\0BLASTER=A220 I7 D1 T3\0\0\x01\0".to_vec();
        if !path.starts_with("D:") { block.extend(b"C:\\"); }
        block.extend(path.bytes().chain([0]));
        let at = (env as usize) << 4;
        self.hw.ram[at..at + block.len()].copy_from_slice(&block);
        self.dos.take(env, block.len().div_ceil(16) as u16);

        // Un programma di Windows 3.1: dopo la parte DOS c'è un'intestazione NE.
        if image.starts_with(b"MZ") {
            let ne = image.get(0x3c..0x40).map_or(0, |b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize);
            if ne != 0 && image.get(ne..ne.saturating_add(2)) == Some(b"NE") {
                self.start_ne(&image, name)?;
                return Ok(());
            }
        }
        let word = |i: usize| image.get(i..i + 2).map_or(0, |b| u16::from_le_bytes([b[0], b[1]]));
        let exe = matches!(word(0), 0x5a4d | 0x4d5a) && image.len() >= 0x1c;
        let (psp, size) = self.dos.gap(TOP);
        let load = psp + 0x10;
        let body = if exe {
            let end = (word(4) as usize * 512).saturating_sub(if word(2) == 0 { 0 } else { 512 - word(2) as usize });
            image.get(word(8) as usize * 16..end.min(image.len())).ok_or("programma rovinato")?
        } else {
            &image[..]
        };
        let need = 0x10 + body.len().div_ceil(16) + if exe { word(0x0a) as usize } else { 0x10 };
        if need > size as usize { return Err("memoria insufficiente"); }
        self.dos.take(psp, size);
        self.dos.psp = psp;
        self.dos.dta = (psp, 0x80);
        let base = (psp as usize) << 4;
        self.hw.ram[base..base + ((size as usize) << 4)].fill(0);
        self.hw.ram[base + 0x100..base + 0x100 + body.len()].copy_from_slice(body);
        self.hw.ram[base..base + 2].copy_from_slice(&[0xcd, 0x20]);
        self.hw.ram[base + 2..base + 4].copy_from_slice(&(psp + size).to_le_bytes());
        self.hw.ram[base + 0x2c..base + 0x2e].copy_from_slice(&env.to_le_bytes());
        let tail: Vec<u8> = if args.is_empty() { Vec::new() } else { [b" ", args.as_bytes()].concat() };
        let n = tail.len().min(126);
        self.hw.ram[base + 0x80] = n as u8;
        self.hw.ram[base + 0x81..base + 0x81 + n].copy_from_slice(&tail[..n]);
        self.hw.ram[base + 0x81 + n] = 13;

        self.cpu = Cpu::default();
        self.dpmi = Default::default();
        self.cpu.flags |= IF;
        let seg = |c: &mut Cpu, hw: &mut Hw, s, v| c.load(hw, s, v).ok();
        for s in [DS, ES] { seg(&mut self.cpu, &mut self.hw, s, psp); }
        if exe {
            for i in 0..word(6) as usize {
                let at = word(0x18) as usize + i * 4;
                let fix = base + 0x100 + word(at + 2) as usize * 16 + word(at) as usize;
                if fix + 2 > self.hw.ram.len() { return Err("programma rovinato"); }
                let v = u16::from_le_bytes([self.hw.ram[fix], self.hw.ram[fix + 1]]).wrapping_add(load);
                self.hw.ram[fix..fix + 2].copy_from_slice(&v.to_le_bytes());
            }
            seg(&mut self.cpu, &mut self.hw, SS, load.wrapping_add(word(0x0e)));
            seg(&mut self.cpu, &mut self.hw, CS, load.wrapping_add(word(0x16)));
            self.cpu.r[SP] = word(0x10) as u32;
            self.cpu.ip = word(0x14) as u32;
        } else {
            for s in [CS, SS] { seg(&mut self.cpu, &mut self.hw, s, psp); }
            self.cpu.r[SP] = 0xfffe;
            self.cpu.ip = 0x100;
        }
        self.set_mode(3);
        self.state = State::Running;
        Ok(())
    }

    /// Memoria del DOS: il segmento, o il blocco più grande libero.
    pub(crate) fn dos_alloc(&mut self, size: u16) -> Result<u16, u16> {
        let (seg, free) = self.dos.gap(size);
        if free < size || size == 0 { return Err(free); }
        self.dos.take(seg, size);
        Ok(seg)
    }
    pub(crate) fn dos_free(&mut self, seg: u16) { self.dos.blocks.retain(|b| b.0 != seg); }

    pub(crate) fn quit(&mut self, code: u8) { self.state = State::Exited(code); }

    fn fail(&mut self, code: u16) {
        self.set(AX, code);
        self.answer(CF, true);
    }
    /// Apre un file (creandolo o svuotandolo, se si chiede): il suo numero o il codice d'errore del DOS.
    pub(crate) fn file_open(&mut self, p: String, create: bool, new_only: bool) -> Result<u16, u16> {
        let i = match (create, self.find_file(&p)) {
            (false, None) => return Err(NO_FILE),
            (false, Some(i)) => {
                // Un file compresso si scompatta intero; gli altri si leggono dove stanno.
                if self.files[i].far.is_some_and(|f| f.packed != 0) && !self.bring(i) { return Err(5); }
                i
            }
            (true, Some(_)) if new_only => return Err(80),
            (true, Some(i)) => { self.files[i].far = None; self.files[i].data.clear(); self.files[i].dirty = true; self.changed = true; i }
            (true, None) => { self.files.push(File { name: p, data: Vec::new(), dirty: true, far: None }); self.changed = true; self.files.len() - 1 }
        };
        let slot = self.dos.open.iter().position(Option::is_none).unwrap_or(self.dos.open.len());
        if slot >= 32 { return Err(4); }
        if slot == self.dos.open.len() { self.dos.open.push(None); }
        self.dos.open[slot] = Some((i, 0));
        Ok(slot as u16 + 5)
    }
    pub(crate) fn file_close(&mut self, h: u16) { if let Some(x) = self.dos.open.get_mut((h as usize).wrapping_sub(5)) { *x = None } }
    pub(crate) fn file_read(&mut self, h: u16, n: usize) -> Option<Vec<u8>> {
        let (i, pos) = self.handle(h)?;
        let mut buf = alloc::vec![0; n.min(self.size_of(i).saturating_sub(pos))];
        let n = self.read_file(i, pos, &mut buf);
        buf.truncate(n);
        self.dos.open[h as usize - 5] = Some((i, pos + n));
        Some(buf)
    }
    /// Scrive dove si è arrivati; scrivere zero byte taglia il file lì. Un disco più grande di 64 MB non serve.
    pub(crate) fn file_write(&mut self, h: u16, bytes: &[u8]) -> Result<(), u16> {
        let (i, pos) = self.handle(h).ok_or(NO_HANDLE)?;
        if !self.bring(i) || pos + bytes.len() > 64 << 20 { return Err(5); }
        let file = &mut self.files[i];
        if bytes.is_empty() { file.data.resize(pos, 0); }
        if file.data.len() < pos + bytes.len() { file.data.resize(pos + bytes.len(), 0); }
        file.data[pos..pos + bytes.len()].copy_from_slice(bytes);
        file.dirty = true;
        self.changed = true;
        self.dos.open[h as usize - 5] = Some((i, pos + bytes.len()));
        Ok(())
    }
    pub(crate) fn file_seek(&mut self, h: u16, whence: u8, off: i64) -> Option<u32> {
        let (i, pos) = self.handle(h)?;
        let from = match whence { 0 => 0, 1 => pos as i64, _ => self.size_of(i) as i64 };
        let to = (from + off).clamp(0, i32::MAX as i64) as usize;
        self.dos.open[h as usize - 5] = Some((i, to));
        Some(to as u32)
    }
    /// Il file di un numero aperto.
    fn handle(&mut self, h: u16) -> Option<(usize, usize)> { *self.dos.open.get((h as usize).checked_sub(5)?)? }

    fn typed_char(&mut self) -> Option<u8> {
        if let Some(scan) = self.dos.extended.take() { return Some(scan); }
        let k = self.typed()?;
        self.untype();
        // Un tasto senza carattere arriva in due letture: zero, poi la scansione.
        if k as u8 == 0 { self.dos.extended = Some((k >> 8) as u8); }
        Some(k as u8)
    }

    pub(crate) fn int21(&mut self) -> bool {
        let (f, al) = (self.ah(), self.al());
        let [bx, cx, dx] = [self.lo(BX), self.lo(CX), self.lo(DX)];
        self.answer(CF, false);
        match f {
            0 => self.quit(0),
            0x4c => self.quit(al),
            0x01 | 0x07 | 0x08 => {
                let Some(c) = self.typed_char() else { return false };
                if f == 1 { self.console(c); }
                self.set_al(c);
            }
            0x02 => { self.console(dx as u8); self.set_al(dx as u8); }
            0x06 => {
                if dx as u8 != 0xff { self.console(dx as u8); return true; }
                let c = self.typed_char();
                self.answer(ZF, c.is_none());
                self.set_al(c.unwrap_or(0));
            }
            0x09 => for i in 0..=0xffffu16 {
                let a = self.at(DS, dx.wrapping_add(i));
                match self.peek(a, 1) as u8 { b'$' => break, c => self.console(c) }
            },
            0x0a => {
                let buf = self.at(DS, dx);
                let max = self.peek(buf, 1) as usize;
                while let Some(c) = self.typed_char() {
                    match c {
                        13 => {
                            let line = core::mem::take(&mut self.dos.line);
                            for (i, &b) in line.iter().chain(&[13]).enumerate() { self.poke(buf + 2 + i as u32, 1, b as u32); }
                            self.poke(buf + 1, 1, line.len() as u32);
                            self.teletype(13);
                            return true;
                        }
                        8 => if self.dos.line.pop().is_some() { for c in [8, b' ', 8] { self.teletype(c); } },
                        c if c >= 32 && self.dos.line.len() + 1 < max => { self.dos.line.push(c); self.teletype(c); }
                        _ => {}
                    }
                }
                return false;
            }
            0x0b => { let any = self.dos.extended.is_some() || self.typed().is_some(); self.set_al(if any { 0xff } else { 0 }) },
            0x0c => {
                self.dos.extended = None;
                while self.typed().is_some() { self.untype(); }
                if matches!(al, 1 | 6 | 7 | 8 | 0x0a) {
                    self.set(AX, (al as u16) << 8 | al as u16);
                    return false;
                }
            }
            0x0d => {}
            0x0e => {
                let d = dx as u8;
                if (d == 2 || d == 3 && self.cd) && (d == 3) != self.dos.cwd.starts_with("D:") { core::mem::swap(&mut self.dos.cwd, &mut self.dos.other); }
                self.set_al(if self.cd { 4 } else { 3 });
            }
            0x19 => self.set_al(if self.dos.cwd.starts_with("D:") { 3 } else { 2 }),
            // Spazio libero: sul CD niente, su C: circa un gigabyte.
            0x36 => {
                let cd = self.cd && (dx as u8 == 4 || dx as u8 == 0 && self.dos.cwd.starts_with("D:"));
                for (r, v) in [(AX, if cd { 1 } else { 32 }), (BX, if cd { 0 } else { 0xf000 }), (CX, if cd { 2048 } else { 512 }), (DX, 0xffff)] { self.set(r, v); }
            }
            0x1a => self.dos.dta = (self.cpu.seg[DS].sel, dx),
            0x25 => { let v = (self.cpu.seg[DS].sel as u32) << 16 | dx as u32; self.poke(al as u32 * 4, 4, v); }
            0x35 => {
                let v = self.peek(al as u32 * 4, 4);
                self.set(BX, v as u16);
                let _ = self.cpu.load(&mut self.hw, ES, (v >> 16) as u16);
            }
            0x2a => { self.set(CX, 1995); self.set(DX, 0x0101); self.set_al(0); }
            0x2c => {
                let t = self.hw.time / 10_000 + 12 * 360_000;
                self.set(CX, ((t / 360_000 % 24) << 8 | t / 6000 % 60) as u16);
                self.set(DX, ((t / 100 % 60) << 8 | t % 100) as u16);
            }
            0x2f => {
                let (s, o) = self.dos.dta;
                self.set(BX, o);
                let _ = self.cpu.load(&mut self.hw, ES, s);
            }
            0x30 => { self.set(AX, 0x0005); self.set(BX, 0); }
            0x33 => self.set(DX, 0),
            // Le cartelle stanno nei nomi dei file; una vuota è un segnaposto che finisce con `\`.
            0x39 => {
                let p = self.name(DS, dx);
                if p.is_empty() || p.starts_with("D:") || self.is_dir(&p) || self.find_file(&p).is_some() { self.fail(5); }
                else { self.files.push(File { name: p + "\\", data: Vec::new(), dirty: true, far: None }); self.changed = true; }
            }
            0x3a => {
                let p = self.name(DS, dx) + "\\";
                let inside = self.files.iter().filter(|f| f.name.starts_with(&p)).count();
                match self.files.iter().position(|f| f.name == p) {
                    Some(i) if inside == 1 => { let f = &mut self.files[i]; f.name.clear(); f.dirty = true; self.changed = true; }
                    _ => self.fail(5),
                }
            }
            0x3b => {
                let p = self.name(DS, dx);
                if p.is_empty() || p == "D:" || self.is_dir(&p) {
                    // Cambiare cartella sull'altro disco non cambia disco.
                    if p.starts_with("D:") == self.dos.cwd.starts_with("D:") { self.dos.cwd = p; } else { self.dos.other = p; }
                } else { self.fail(NO_PATH); }
            }
            0x3c | 0x3d | 0x5b => {
                let p = self.name(DS, dx);
                match self.file_open(p, f != 0x3d, f == 0x5b) { Ok(h) => self.set(AX, h), Err(e) => self.fail(e) }
            }
            0x3e => self.file_close(bx),
            0x3f => {
                let n = if let Some(data) = self.file_read(bx, cx as usize) {
                    for (k, &b) in data.iter().enumerate() {
                        let a = self.at(DS, dx.wrapping_add(k as u16));
                        self.poke(a, 1, b as u32);
                    }
                    data.len()
                } else if bx == 0 {
                    let Some(c) = self.typed_char() else { return false };
                    self.teletype(c);
                    let a = self.at(DS, dx);
                    self.poke(a, 1, c as u32);
                    1
                } else { self.fail(NO_HANDLE); return true };
                self.set(AX, n as u16);
            }
            0x40 => {
                let bytes: Vec<u8> = (0..cx).map(|k| { let a = self.at(DS, dx.wrapping_add(k)); self.peek(a, 1) as u8 }).collect();
                if self.handle(bx).is_some() {
                    if let Err(e) = self.file_write(bx, &bytes) { self.fail(e); return true; }
                } else if bx == 1 || bx == 2 {
                    for &c in &bytes { self.console(c) }
                } else { self.fail(NO_HANDLE); return true; }
                self.set(AX, cx);
            }
            0x41 => {
                let p = self.name(DS, dx);
                match self.find_file(&p) {
                    // Si svuota e perde il nome: i numeri aperti restano validi.
                    Some(i) => { self.files[i].far = None; self.files[i].name.clear(); self.files[i].data.clear(); self.files[i].dirty = true; self.changed = true; }
                    None => self.fail(NO_FILE),
                }
            }
            0x42 => {
                let off = ((cx as u32) << 16 | dx as u32) as i32 as i64;
                let Some(to) = self.file_seek(bx, al, off) else { self.fail(NO_HANDLE); return true };
                self.set(AX, to as u16);
                self.set(DX, (to >> 16) as u16);
            }
            0x43 => {
                let p = self.name(DS, dx);
                if p.is_empty() || self.is_dir(&p) { self.set(CX, 0x10); }
                else if self.find_file(&p).is_some() { self.set(CX, 0x20); }
                else { self.fail(NO_FILE); }
            }
            // Informazioni sul dispositivo: la console o un file.
            0x44 => match al {
                0 => self.set(DX, if bx < 5 { 0x80d3 } else { 2 }),
                // Un CD è un disco «di rete» non rimovibile: così lo riconoscono.
                9 => { let cd = self.cd && (bx as u8 == 4 || bx as u8 == 0 && self.dos.cwd.starts_with("D:")); self.set(DX, if cd { 0x1000 } else { 0 }) }
                8 => self.set(AX, 1),
                _ => self.set_al(0),
            },
            0x47 => {
                let s = self.cpu.seg[DS].base + self.lo(SI) as u32;
                let drive = dx as u8;
                let cwd = if drive == 0 || (drive == 4) == self.dos.cwd.starts_with("D:") { &self.dos.cwd } else { &self.dos.other };
                let cwd = String::from(cwd.strip_prefix("D:").unwrap_or(cwd).trim_start_matches('\\'));
                for (k, b) in cwd.bytes().chain([0]).enumerate() { self.poke(s + k as u32, 1, b as u32); }
            }
            0x48 => match self.dos_alloc(bx) {
                Ok(seg) => self.set(AX, seg),
                Err(free) => { self.set(BX, free); self.fail(NO_MEMORY); }
            },
            0x49 => { let es = self.cpu.seg[ES].sel; self.dos_free(es); }
            0x4a => {
                let es = self.cpu.seg[ES].sel;
                let Some(i) = self.dos.blocks.iter().position(|b| b.0 == es) else { self.fail(9); return true };
                let limit = self.dos.blocks.get(i + 1).map_or(TOP, |b| b.0 - 1);
                if bx <= limit - es { self.dos.blocks[i].1 = bx; } else { self.set(BX, limit - es); self.fail(NO_MEMORY); }
            }
            0x4e | 0x4f => {
                let (seg, off) = self.dos.dta;
                let dta = if self.cpu.protected { self.base_of(seg) } else { (seg as u32) << 4 } + off as u32;
                if f == 0x4e {
                    let pattern = self.name(DS, dx);
                    self.poke(dta, 1, self.dos.finds.len() as u32);
                    self.dos.finds.push((0, pattern, cx & 0x10 != 0));
                }
                let id = self.peek(dta, 1) as usize;
                let Some((seen, pattern, dirs)) = self.dos.finds.get(id).cloned() else { self.fail(NO_MORE); return true };
                let (dir, pat) = pattern.rsplit_once('\\').unwrap_or(("", &pattern));
                let found = self.files.iter().enumerate().skip(seen).find_map(|(i, file)| {
                    let (d, n) = file.name.rsplit_once('\\').unwrap_or(("", &file.name));
                    if d == dir { return (!n.is_empty() && matches(pat, n)).then(|| (i, String::from(n), self.size_of(i), 0x20)); }
                    // Una cartella è il primo pezzo del percorso di chi ci sta dentro: si conta una volta.
                    let under = |name: &str| {
                        let rest = if dir.is_empty() { name } else { name.strip_prefix(dir)?.strip_prefix('\\')? };
                        rest.split_once('\\').map(|p| String::from(p.0))
                    };
                    let sub = under(&file.name).filter(|_| dirs)?;
                    let first = !self.files[..i].iter().any(|f| under(&f.name).as_ref() == Some(&sub));
                    (first && matches(pat, &sub)).then_some((i, sub, 0, 0x10))
                });
                let Some((i, name, len, attr)) = found else { self.fail(NO_MORE); return true };
                self.dos.finds[id].0 = i + 1;
                self.poke(dta + 0x15, 1, attr);
                self.poke(dta + 0x16, 4, 0x1e21_0000);
                self.poke(dta + 0x1a, 4, len as u32);
                for (k, b) in name.bytes().take(12).chain([0]).enumerate() { self.poke(dta + 0x1e + k as u32, 1, b as u32); }
            }
            // Niente nomi lunghi: così DJGPP torna alle chiamate di sempre.
            0x71 => { self.set(AX, 0x7100); self.answer(CF, true); }
            0x50 => self.dos.psp = bx,
            0x51 | 0x62 => self.set(BX, self.dos.psp),
            _ => self.fail(1),
        }
        true
    }
}
