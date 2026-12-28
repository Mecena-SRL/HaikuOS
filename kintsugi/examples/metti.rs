//! Mette dei file in un disco Kintsugi nuovo, per le prove: `metti IMMAGINE MB sorgente=/percorso …`.
use kintsugi::*;
use std::{fs::File, io::Read, os::unix::fs::FileExt};

struct Disco(File, u64);
impl dev::BlockDevice for Disco {
    fn blocks(&self) -> u64 {
        self.1
    }
    fn read(&mut self, lba: u64, buf: &mut [u8]) -> Result<(), dev::DevError> {
        self.0.read_exact_at(buf, lba * BS as u64).map_err(|_| dev::DevError)
    }
    fn write(&mut self, lba: u64, buf: &[u8]) -> Result<(), dev::DevError> {
        self.0.write_all_at(buf, lba * BS as u64).map_err(|_| dev::DevError)
    }
    fn flush(&mut self) -> Result<(), dev::DevError> {
        Ok(())
    }
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let bytes = a[2].parse::<u64>().unwrap() << 20;
    let f = File::options().read(true).write(true).create(true).truncate(true).open(&a[1]).unwrap();
    f.set_len(bytes).unwrap();
    let mut p = Pool::format(vec![Box::new(Disco(f, bytes / BS as u64))], b"prova").unwrap();
    let ds = p.find("root").unwrap();
    for pair in &a[3..] {
        let (from, to) = pair.split_once('=').unwrap();
        p.mkdir_all(ds, to.rsplit_once('/').unwrap().0).unwrap();
        let ino = p.create(ds, to).unwrap();
        let (mut src, mut buf, mut at) = (File::open(from).unwrap(), vec![0; 4 << 20], 0);
        loop {
            let n = src.read(&mut buf).unwrap();
            if n == 0 {
                break;
            }
            p.write(ds, ino, at, &buf[..n]).unwrap();
            at += n as u64;
            p.sync().unwrap();
        }
    }
    p.sync().unwrap();
}
