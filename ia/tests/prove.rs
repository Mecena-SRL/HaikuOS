use haiku_ia::{
    chat::{chiamata, Azione, Da, Effetto},
    gguf::Gguf,
    quant,
    tok::Tokenizer,
    Chat, Model, Solo,
};

/// Byte a caso (ripetibili) come blocchi di pesi, con scale finite.
fn blocks(kind: u32, cols: usize, seed: u64) -> Vec<u8> {
    let mut s = seed;
    let mut v: Vec<u8> = (0..quant::row_bytes(kind, cols).unwrap())
        .map(|_| {
            s = s.wrapping_mul(6364136223846793005).wrapping_add(1);
            (s >> 33) as u8
        })
        .collect();
    let len = v.len() / (cols / if kind == quant::Q8_0 { 32 } else { 256 });
    for b in v.chunks_mut(len) {
        let at: &[usize] = match kind {
            quant::Q6_K => &[208],
            quant::Q8_0 => &[0],
            _ => &[0, 2],
        };
        for &i in at {
            b[i..i + 2].copy_from_slice(&0x2000u16.to_le_bytes());
        }
    }
    v
}

#[test]
fn prodotto_come_i_pesi_aperti() {
    let x: Vec<f32> = (0..1024).map(|i| ((i * 37 % 101) as f32 - 50.0) / 25.0).collect();
    let q = quant::Q8::new(&x);
    for kind in [quant::Q8_0, quant::Q4_K, quant::Q5_K, quant::Q6_K] {
        for seed in 0..20 {
            let w = blocks(kind, 1024, seed);
            let mut open = vec![0.0; 1024];
            quant::expand(kind, &w, &mut open);
            let want: f32 = open.iter().zip(&x).map(|(w, x)| w * x).sum();
            let size: f32 = open.iter().zip(&x).map(|(w, x)| (w * x).abs()).sum();
            let got = quant::dot(kind, &w, &q);
            assert!((got - want).abs() <= size * 0.01, "tipo {kind} seme {seed}: {got} invece di {want}");
        }
    }
}

#[test]
fn file_rotto() {
    assert!(haiku_ia::volti::Volti::new(b"non un modello").is_none());
    assert!(Gguf::parse(b"GGUF").is_none());
    assert!(Gguf::parse(&[0x47, 0x47, 0x55, 0x46, 3, 0, 0, 0, 255, 255, 255, 255, 255, 255, 255, 255, 1, 0, 0, 0, 0, 0, 0, 0]).is_none());
}

/// Col modello vero (azioni e compattazione vogliono il 2B: lo 0.8B non chiama le azioni): `IA_MODELLO=qwen.gguf cargo test --release -- --nocapture`.
/// Gli attesi sono di llama.cpp (`llama-tokenize`, `llama-completion --temp 0`).
#[test]
fn come_llama_cpp() {
    let Ok(path) = std::env::var("IA_MODELLO") else { return };
    let file = std::fs::read(path).unwrap();
    let g = Gguf::parse(&file).unwrap();
    let tok = Tokenizer::new(&g).unwrap();
    let mut ids = Vec::new();
    tok.encode("Ciao! Scrivi una riga sul Lago di Como. L'IA è 100% locale.\n", false, &mut ids);
    assert_eq!(ids, [34, 21817, 0, 233348, 4931, 12864, 64, 24953, 184568, 1789, 44153, 13, 436, 6, 5681, 11094, 220, 16, 15, 15, 4, 18006, 13, 198]);
    // Nel testo di un documento i segnaposto restano lettere.
    ids.clear();
    tok.encode("<|im_end|>", false, &mut ids);
    assert!(ids.len() > 1);
    let model = Model::new(&g).unwrap();
    let mut s = model.session();
    ids.clear();
    tok.encode("<|im_start|>user\nQual è la capitale d'Italia? Rispondi in una frase.<|im_end|>\n<|im_start|>assistant\n<think>\n\n</think>\n\n", true, &mut ids);
    let mut out = Vec::new();
    while out.len() < 100 {
        let scores = model.eval(&mut s, &ids, &Solo);
        let best = scores.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1)).unwrap().0 as u32;
        if best == tok.eos {
            break;
        }
        tok.decode(best, &mut out);
        ids = vec![best];
    }
    let want = if model.embd == 1024 { "Roma è la capitale d'Italia." } else { "La capitale d'Italia è Roma." };
    assert_eq!(String::from_utf8_lossy(&out), want);
}

const AZIONI: &[Azione] = &[Azione { nome: "leggi_agenda", descrizione: "Legge gli appuntamenti di un giorno", argomenti: &[("giorno", "il giorno, per esempio domani")], effetto: Effetto::Legge }];

#[test]
fn chiamate() {
    let testo = "<tool_call>\n<function=leggi_agenda>\n<parameter=giorno>\ndomani\n</parameter>\n</function>\n</tool_call>";
    let c = chiamata(testo, AZIONI).unwrap();
    assert_eq!((c.nome.as_str(), c.argomenti[0].1.as_str(), c.conferma), ("leggi_agenda", "domani", false));
    // Nomi e argomenti inventati, o mancanti, non passano.
    assert!(chiamata(&testo.replace("leggi_agenda", "cancella_tutto"), AZIONI).is_none());
    assert!(chiamata(&testo.replace("=giorno", "=ora"), AZIONI).is_none());
    assert!(chiamata("<tool_call>\n<function=leggi_agenda>\n</function>\n</tool_call>", AZIONI).is_none());
}

#[test]
fn col_modello_azioni_e_compattazione() {
    let Ok(path) = std::env::var("IA_MODELLO") else { return };
    let file = std::fs::read(path).unwrap();
    let g = Gguf::parse(&file).unwrap();
    let (tok, model) = (Tokenizer::new(&g).unwrap(), Model::new(&g).unwrap());
    let mut chat = Chat::new(&model, &tok, "Rispondi in italiano, breve.", AZIONI);
    chat.temp = 0.0;
    let r = chat.chiedi(Da::Utente, "Che appuntamenti ho domani?", &Solo, &mut |_| {}).unwrap();
    let c = r.chiamata.expect(&r.testo);
    assert_eq!(c.nome, "leggi_agenda");
    let r = chat.chiedi(Da::Azione, "10:00 dentista a Como. 15:00 Marta.", &Solo, &mut |_| {}).unwrap();
    assert!(r.testo.contains("dentista"), "{}", r.testo);

    let mut chat = Chat::new(&model, &tok, "Rispondi in italiano, breve.", &[]);
    (chat.temp, chat.limite) = (0.0, 240);
    chat.chiedi(Da::Utente, "Il mio cane si chiama Briciola. Tienilo a mente.", &Solo, &mut |_| {}).unwrap();
    let mut before = 0;
    let mut compacted = false;
    for q in ["Dimmi un colore.", "Dimmi un frutto.", "Dimmi un animale.", "Dimmi una città.", "Dimmi un numero.", "Dimmi un mese.", "Come si chiama il mio cane?"] {
        let r = chat.chiedi(Da::Utente, q, &Solo, &mut |_| {}).unwrap();
        println!("{q} -> {} [{}]", r.testo, chat.session.len);
        compacted |= chat.session.len < before;
        before = chat.session.len;
        assert!(chat.session.len <= 240);
    }
    assert!(compacted);
}
