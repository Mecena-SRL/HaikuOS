//! Il suono dei monitor (HDMI, DisplayPort), nella parte che ogni scheda fa allo stesso modo. Il monitor dice in una
//! tabella (EDID, coi blocchi di CTA-861) che suoni accetta; la scheda video la copia alla scheda audio in un'altra
//! forma (ELD, specifica Intel HDA 1.0a), e da lì in poi lavora `haudio::hda`.
//!
//! Ogni scheda ha un `sound.rs` suo, che trova i monitor accesi dal firmware e scrive i registri. La forma dell'ELD e
//! l'ordine delle letture seguono `drm_edid.c` e `nvkm/subdev/i2c/bit.c` (Linux; Copyright 2006 Luc Verhaegen, 2007-2008
//! Intel Corporation, 2010 Red Hat Inc., 2012 Red Hat Inc.; licenza MIT).

use alloc::vec::Vec;

/// Un blocco della tabella del monitor.
pub type Block = [u8; 128];
/// Blocchi che si leggono, al massimo: i monitor ne hanno uno o due, le TV 8K quattro.
const BLOCKS: u8 = 4;

/// Il monitor, per chi gli manda il suono.
pub struct Sink {
    /// Capisce i pacchetti dell'HDMI: gli altri, dallo stesso cavo, vogliono solo l'immagine.
    pub hdmi: bool,
    /// Si può dirgli che i colori vanno da 0 a 255.
    pub full: bool,
    /// La tabella per la scheda audio, se il monitor suona.
    pub eld: Option<Vec<u8>>,
}

/// Legge la tabella: `block` ne dà un blocco. I blocchi storti si richiedono, poi si fa senza.
pub fn sink(dp: bool, mut block: impl FnMut(u8) -> Option<Block>) -> Option<Sink> {
    let mut good = |n: u8| (0..3).find_map(|_| block(n).filter(|b| b.iter().fold(0u8, |s, v| s.wrapping_add(*v)) == 0));
    let base = good(0).filter(|b| b[..8] == [0, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0])?;
    let mut sink = Sink { hdmi: false, full: false, eld: None };
    let (mut pcm, mut speakers, mut ver, mut basic) = (Vec::new(), 0, 0, false);
    for b in (1..=base[126].min(BLOCKS - 1)).filter_map(&mut good).filter(|b| b[0] == 2 && b[1] >= 3) {
        ver = b[1];
        basic |= b[3] >> 6 & 1 == 1;
        let mut rest = &b[4..(b[2] as usize).clamp(4, 127)];
        while let Some((head, more)) = rest.split_first() {
            let Some((d, next)) = more.split_at_checked((head & 31) as usize) else { break };
            rest = next;
            match (head >> 5, d) {
                (1, _) => pcm.extend(d.chunks_exact(3).map(|s| [s[0], s[1], s[2]])),
                (3, [0x03, 0x0c, 0x00, ..]) => sink.hdmi = true,
                (4, [s, ..]) => speakers = *s,
                (7, [0, caps, ..]) => sink.full = caps >> 6 & 1 == 1,
                _ => {}
            }
        }
    }
    if pcm.is_empty() && basic {
        pcm.push([1 << 3 | 1, 0b111, 1]); // il minimo di chi suona: due canali fino a 48 kHz, 16 bit
    }
    pcm.truncate(15);
    if !pcm.is_empty() && (dp || sink.hdmi) {
        // Il nome sta in uno dei quattro riquadri del primo blocco.
        let name = base[54..126].chunks_exact(18).find(|d| d[..5] == [0, 0, 0, 0xfc, 0]).map_or(&[][..], |d| &d[5..]);
        let name = name.split(|c| *c == b'\n').next().unwrap_or(&[]);
        let mut e = Vec::from([2 << 3, 0, 0, 0, ver << 5 | name.len() as u8, (pcm.len() as u8) << 4 | (dp as u8) << 2, 0, if speakers == 0 { 1 } else { speakers }]);
        e.extend([0; 8]);
        e.extend(&base[8..12]); // marca e modello
        e.extend(name);
        pcm.iter().for_each(|p| e.extend(p));
        e.resize(e.len().next_multiple_of(4), 0);
        e[2] = (e.len() / 4 - 1) as u8;
        sink.eld = Some(e);
    }
    Some(sink)
}

/// L'avviso dell'immagine che l'HDMI vuole insieme ai pacchetti del suono: colori RGB, forma e linee come il segnale.
pub fn picture(full: bool) -> [u8; 17] {
    let mut b = [0; 17];
    (b[0], b[1], b[2], b[5], b[6]) = (0x82, 2, 13, 8, if full { 2 << 2 } else { 0 });
    b[3] = b.iter().fold(0u8, |s, v| s.wrapping_sub(*v));
    b
}

/// I due fili del canale di servizio di un cavo HDMI o DVI (DDC). Lasciati, salgono da soli: a tirarli giù può essere
/// anche il monitor.
pub trait Wires {
    /// Lascia (vero) o tira giù l'orologio e i dati.
    fn set(&mut self, clock: bool, data: bool);
    fn get(&mut self) -> (bool, bool);
    fn pause(&mut self, us: u64);
}

/// Mezzo battito, in microsecondi: 100 kHz, che vanno bene a tutti.
const HALF: u64 = 5;
/// Quanto può farsi aspettare il monitor.
const SLOW: u64 = 2200;

struct Wire<'a, W>(&'a mut W);

impl<W: Wires> Wire<'_, W> {
    /// Lascia salire l'orologio: se il monitor lo tiene giù, si aspetta.
    fn rise(&mut self, data: bool) -> Option<()> {
        self.0.set(true, data);
        (0..SLOW / HALF).find_map(|_| {
            self.0.pause(HALF);
            self.0.get().0.then_some(())
        })
    }

    /// Un battito: i dati sul filo, l'orologio su e giù. Dice che cosa c'era sul filo.
    fn bit(&mut self, data: bool) -> Option<bool> {
        self.0.set(false, data);
        self.0.pause(HALF);
        self.rise(data)?;
        let seen = self.0.get().1;
        self.0.set(false, data);
        Some(seen)
    }

    /// Si comincia, o si ricomincia: i dati scendono a orologio alto.
    fn start(&mut self) -> Option<()> {
        self.0.set(false, true);
        self.0.pause(HALF);
        self.rise(true)?;
        self.0.set(true, false);
        self.0.pause(HALF);
        self.0.set(false, false);
        self.0.pause(HALF);
        Some(())
    }

    fn send(&mut self, v: u8) -> Option<()> {
        for i in (0..8).rev() {
            self.bit(v >> i & 1 == 1)?;
        }
        // Chi ha capito tiene giù i dati.
        self.bit(true).filter(|up| !up).map(|_| ())
    }

    fn block(&mut self, n: u8) -> Option<Block> {
        if n > 1 {
            // Oltre 256 byte si sceglie la pagina.
            self.start()?;
            self.send(0x60)?;
            self.send(n / 2)?;
        }
        self.start()?;
        self.send(0xa0)?;
        self.send(n % 2 * 128)?;
        self.start()?;
        self.send(0xa1)?;
        let mut b = [0u8; 128];
        for (i, v) in b.iter_mut().enumerate() {
            for _ in 0..8 {
                *v = *v << 1 | self.bit(true)? as u8;
            }
            self.bit(i == 127)?; // l'ultimo non si conferma
        }
        Some(b)
    }
}

/// Un blocco della tabella, dai due fili. Alla fine li lascia tutti e due.
pub fn wires(w: &mut impl Wires, n: u8) -> Option<Block> {
    let b = Wire(w).block(n);
    for (clock, data) in [(false, false), (true, false), (true, true)] {
        w.set(clock, data);
        w.pause(HALF);
    }
    b
}

/// Che cosa ha risposto il canale di servizio di un DisplayPort: i byte arrivati, «più tardi», o no.
pub enum Reply {
    Got(usize),
    Later,
    No,
}

/// Un blocco della tabella, da un DisplayPort. `talk` manda una richiesta: comando, indirizzo, e i byte da mandare o da
/// riempire.
pub fn aux(n: u8, mut talk: impl FnMut(u8, u32, &mut [u8]) -> Reply) -> Option<Block> {
    const WRITE: u8 = 0;
    const READ: u8 = 1;
    /// Il discorso continua.
    const MORE: u8 = 4;
    let mut ask = |how: u8, to: u32, d: &mut [u8]| {
        (0..32).find_map(|_| match talk(how, to, d) {
            Reply::Got(n) => Some(Some(n)),
            Reply::Later => None,
            Reply::No => Some(None),
        })?
    };
    if n > 1 {
        ask(WRITE | MORE, 0x30, &mut [n / 2])?;
    }
    ask(WRITE | MORE, 0x50, &mut [n % 2 * 128])?;
    let (mut b, mut at) = ([0; 128], 0);
    while at < 128 {
        let to = (at + 16).min(128);
        at += ask(READ | MORE, 0x50, &mut b[at..to]).filter(|n| *n > 0)?;
    }
    // Una richiesta vuota chiude il discorso.
    ask(READ, 0x50, &mut []);
    Some(b)
}
