//! Un pool Kintsugi che non si monta più, visto come una chiavetta in sola lettura (`kintsugi::rescue`): File ne
//! copia i file altrove come da qualunque disco. Sui dischi del pool non si scrive niente.
use crate::prelude::*;
use haiku_vol::{Entry, Error, Fs, Info, Why};
use kintsugi::rescue::Rescue;
use kintsugi::{BlockDevice, DsId, DsKind, FileType};

/// Il nome del volume in File.
pub const NOME: &str = "Da recuperare";
const CASE: &str = "/Users";

pub struct Relitto {
    r: Rescue,
    /// I volumi leggibili. Se è uno solo, i suoi file stanno in cima; se no ognuno ha la sua cartella.
    vols: Vec<(DsId, String)>,
    /// File usciti con degli zeri al posto dei dati persi, non ancora detti alla persona.
    buchi: Vec<String>,
    detti: Vec<String>,
}

impl Relitto {
    /// `secret`: la password dei dischi, se sono cifrati. Un volume con una password sua resta fuori.
    pub fn open(devs: Vec<Option<Box<dyn BlockDevice>>>, secret: Option<&[u8]>, seed: &[u8]) -> Result<Relitto, kintsugi::Error> {
        let mut r = Rescue::open(devs, secret, seed)?;
        let mut vols = Vec::new();
        for d in r.pool.datasets().into_iter().filter(|d| d.kind == DsKind::Fs) {
            if r.mend(d.id).is_ok() {
                vols.push((d.id, d.name.replace('/', "-")));
            }
        }
        if vols.is_empty() {
            return Err(kintsugi::Error::NotFound);
        }
        Ok(Relitto { r, vols, buchi: Vec::new(), detti: Vec::new() })
    }

    /// Le persone la cui casa è ancora chiusa.
    pub fn chiuse(&mut self) -> Vec<String> {
        let mut out = Vec::new();
        for &(ds, _) in &self.vols {
            for e in self.r.pool.readdir(ds, CASE).unwrap_or_default() {
                let shut = matches!(self.r.pool.readdir(ds, &format!("{CASE}/{}", e.name)), Err(kintsugi::Error::Locked));
                if shut && !out.contains(&e.name) {
                    out.push(e.name);
                }
            }
        }
        out
    }

    /// Apre la casa di `chi` con la sua password o la sua chiave di recupero.
    pub fn apri(&mut self, chi: &str, parola: &str) -> bool {
        let key = haiku_accounts::recovery::normalize(parola);
        let dir = format!("{CASE}/{chi}");
        let pool = &mut self.r.pool;
        let mut any = false;
        for &(ds, _) in &self.vols {
            any |= [Some(parola), key.as_deref()].into_iter().flatten().any(|p| pool.unlock(ds, &dir, p.as_bytes()).is_ok());
        }
        any
    }

    /// Quanti file letti finora hanno perso dei pezzi e la persona non lo sa ancora.
    pub fn buchi(&self) -> usize {
        self.buchi.len()
    }

    /// I loro percorsi: da qui in poi la persona lo sa.
    pub fn di_buchi(&mut self) -> Vec<String> {
        let v = core::mem::take(&mut self.buchi);
        self.detti.extend_from_slice(&v);
        v
    }

    /// Il volume e il percorso al suo interno; `None`: l'elenco dei volumi.
    fn place<'a>(&self, path: &'a str) -> Result<Option<(DsId, &'a str)>, Error> {
        if let [one] = &self.vols[..] {
            return Ok(Some((one.0, path)));
        }
        let path = path.trim_start_matches('/');
        if path.is_empty() {
            return Ok(None);
        }
        let (name, rest) = path.split_at(path.find('/').unwrap_or(path.len()));
        let ds = self.vols.iter().find(|v| v.1 == name).ok_or(Error::NotFound)?.0;
        Ok(Some((ds, if rest.is_empty() { "/" } else { rest })))
    }
}

fn error(e: kintsugi::Error) -> Error {
    match e {
        kintsugi::Error::NotFound => Error::NotFound,
        kintsugi::Error::Io => Error::Io,
        kintsugi::Error::IsDir => Error::IsDir,
        kintsugi::Error::NotDir => Error::NotDir,
        kintsugi::Error::Locked => Error::Unsupported("cartella chiusa a chiave"),
        _ => Error::Corrupt,
    }
}

impl Fs for Relitto {
    fn info(&mut self) -> Result<Info, Error> {
        Ok(Info { kind: "Kintsugi", label: NOME.into(), total: self.r.pool.space().1, free: 0, read_only: Some(Why::NotYet) })
    }

    fn list(&mut self, path: &str) -> Result<Vec<Entry>, Error> {
        let Some((ds, path)) = self.place(path)? else {
            return Ok(self.vols.iter().map(|v| Entry { name: v.1.clone(), is_dir: true, size: 0 }).collect());
        };
        let list = self.r.pool.readdir(ds, path).map_err(error)?;
        // Un nome senza più il suo file, e i collegamenti, non si copiano.
        let one = |e: kintsugi::DirEntry| {
            let is_dir = e.ftype == FileType::Dir;
            let size = if is_dir { 0 } else { self.r.pool.stat(ds, e.ino).ok()?.size };
            (is_dir || e.ftype == FileType::File).then_some(Entry { name: e.name, is_dir, size })
        };
        Ok(list.into_iter().filter_map(one).collect())
    }

    fn read(&mut self, path: &str, off: u64, buf: &mut [u8]) -> Result<usize, Error> {
        let (ds, inner) = self.place(path)?.ok_or(Error::IsDir)?;
        let ino = self.r.pool.lookup(ds, inner).map_err(error)?;
        let (b, lost) = self.r.read(ds, ino, off, buf.len()).map_err(error)?;
        if lost > 0 && !self.buchi.iter().chain(&self.detti).any(|p| p == path) {
            self.buchi.push(path.into());
        }
        buf[..b.len()].copy_from_slice(&b);
        Ok(b.len())
    }
}
