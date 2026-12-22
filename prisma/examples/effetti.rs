//! Fa passare un file audio per gli effetti di sistema, senza avviare niente:
//! `cargo run --release --example effetti -- entra.wav esce.wav "compressore soglia=-30 rapporto=4" "riverbero tipo=1 mix=0.3"`
//! Senza argomenti elenca gli effetti e i loro comandi.
use prisma::audio::{self, fx, wav};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [from, to, chain @ ..] = &args[..] else {
        for e in fx::EFFECTS {
            println!("{} ({})", e.id, e.name);
            for (many, p) in e.params.iter().map(|p| (false, p)).chain(e.each.iter().map(|p| (true, p))) {
                let range = if p.pick.is_empty() { format!("da {} a {} {}", p.min, p.max, p.unit) } else { p.pick.iter().enumerate().map(|(i, w)| format!("{i} {w}")).collect::<Vec<_>>().join(", ") };
                println!("  {}{}: {} ({range}); di serie {}", if many { "N." } else { "" }, p.id, p.name, p.def);
            }
        }
        return;
    };
    let mut p = audio::decode(&std::fs::read(from).expect("non si legge")).expect("non è un suono che so aprire");
    let ch = p.channels.max(1) as usize;
    let side = |c: usize| p.data.chunks(ch).map(|f| f[c.min(ch - 1)] as f32 / 32_768.0).collect::<Vec<f32>>();
    let (mut l, mut r) = (side(0), side(1));
    for step in chain {
        let mut words = step.split_whitespace();
        let id = words.next().unwrap_or("");
        let info = fx::find(id).unwrap_or_else(|| panic!("nessun effetto si chiama «{id}»"));
        let mut f = fx::Fx::new(info, p.rate as f32);
        for (k, v) in words.map(|w| w.split_once('=').unwrap_or((w, "1"))) {
            let v: f32 = v.parse().unwrap_or_else(|_| panic!("{k}: «{v}» non è un numero"));
            match k {
                "mix" => f.mix = v,
                _ => f.set(info.index(k).unwrap_or_else(|| panic!("{id} non ha «{k}»")), v),
            }
        }
        // Il ritardo si toglie: la coda in più entra come silenzio.
        let late = f.delay();
        l.resize(l.len() + late, 0.0);
        r.resize(r.len() + late, 0.0);
        f.process(&mut l, &mut r, None, fx::Time::default());
        l.drain(..late);
        r.drain(..late);
    }
    p.data = l.iter().zip(&r).flat_map(|(l, r)| [*l, *r]).map(|x| (x * 32_768.0).round().clamp(-32_768.0, 32_767.0) as i16).collect();
    p.channels = 2;
    std::fs::write(to, wav::encode(&p)).expect("non si scrive");
}
