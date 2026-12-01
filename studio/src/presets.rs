//! Preset: tile, aspetti dei personaggi, database pronto (classi, abilità, oggetti, nemici,
//! gruppi) e mappe modello. Il database e le mappe sono testo `.hgame`: inserirli è un `merge`.

use alloc::string::String;

/// Tile predefinita: simbolo nella mappa, disegno (`art`), nome in italiano, passabile o no, colore base.
#[derive(Clone, Copy, Debug)]
pub struct TileP {
    pub ch: u8,
    pub art: &'static str,
    pub name: &'static str,
    pub solid: bool,
    pub color: u32,
    /// Autotile: bordi raccordati con le celle uguali.
    pub auto: bool,
    /// Animata.
    pub anim: bool,
}

const fn t(ch: u8, art: &'static str, name: &'static str, solid: bool, color: u32) -> TileP {
    let auto = matches!(ch, b'~' | b',' | b'#' | b'^' | b'c' | b's' | b'p' | b'n' | b'r');
    let anim = matches!(ch, b'~' | b'c' | b'f' | b'*');
    TileP { ch, art, name, solid, color, auto, anim }
}

/// Blocchi pronti: id, nome, righe del terreno, righe del livello sopra (`' '` = lascia).
pub const PIECES: &[(&str, &str, &[&str], &[&str])] = &[
    ("casetta", "Casetta", &["rrrr", "hhhh", "h+hh"], &["    ", "    ", "    "]),
    ("casa", "Casa grande", &["rrrrrr", "rrrrrr", "hhhhhh", "hh+hhh"], &["      ", "      ", "      ", "      "]),
    ("albero_grande", "Albero grande", &[" TT ", "TTTT", " TT "], &["    ", "    ", "    "]),
    ("boschetto", "Boschetto", &["TT.T", "T.TT", ".TT."], &["    ", "    ", "    "]),
    ("laghetto", "Laghetto", &[" ~~ ", "~~~~", "~~~~", " ~~ "], &["    ", "    ", "    ", "    "]),
    ("pozzo", "Pozzo", &["o"], &[" "]),
    ("ponte", "Ponte", &["~~~", "bbb", "~~~"], &["   ", "   ", "   "]),
    ("recinto", "Recinto", &["####", "#..#", "#..#", "##,#"], &["    ", "    ", "    ", "    "]),
    ("piazza", "Piazza", &[",,,,,", ",fff,", ",fof,", ",fff,", ",,,,,"], &["     ", "     ", "     ", "     ", "     "]),
    ("stanza", "Stanza", &["#####", "#===#", "#===#", "##+##"], &["     ", "     ", "     ", "     "]),
    ("camera", "Camera da letto", &["#####", "#lwk#", "#www#", "#d=w#", "##+##"], &["     ", "     ", "     ", "     ", "     "]),
    ("negozio", "Bancone", &["kkkk", "dddd", "===="], &["    ", "    ", "    "]),
    ("altare", "Altare", &["g*g", "ggg"], &["   ", "   "]),
    ("arco", "Arco di pietra", &["#.#", "#.#"], &["###", "   "]),
];

/// Blocco preset `id`.
pub fn piece(id: &str) -> Option<crate::model::Piece> {
    let (pid, name, rows, over) = PIECES.iter().find(|p| p.0 == id)?;
    let w = rows.iter().map(|r| r.len()).max().unwrap_or(0);
    let grid = |rs: &[&str]| -> alloc::vec::Vec<u8> {
        let mut v = alloc::vec![b' '; w * rows.len()];
        for (y, r) in rs.iter().enumerate().take(rows.len()) {
            for (x, c) in r.bytes().enumerate() {
                v[y * w + x] = c;
            }
        }
        v
    };
    Some(crate::model::Piece { id: (*pid).into(), name: (*name).into(), w: w as u16, h: rows.len() as u16, tiles: grid(rows), over: grid(over) })
}

/// Legenda delle tile. L'ordine è quello della tavolozza dell'editor.
pub const TILES: &[TileP] = &[
    t(b'.', "erba", "Erba", false, 0x5DAE4B),
    t(b',', "sentiero", "Sentiero", false, 0xC9A66B),
    t(b'f', "fiori", "Fiori", false, 0x5DAE4B),
    t(b's', "sabbia", "Sabbia", false, 0xE8D49A),
    t(b'~', "acqua", "Acqua", true, 0x3C7DD9),
    t(b'b', "ponte", "Ponte", false, 0x9B6B3D),
    t(b'T', "albero", "Albero", true, 0x2E7D32),
    t(b'^', "montagna", "Montagna", true, 0x8D8070),
    t(b'#', "muro", "Muro", true, 0x7A7F8C),
    t(b'=', "pavimento", "Pavimento", false, 0xB89B72),
    t(b'w', "legno", "Parquet", false, 0xA0703C),
    t(b'+', "porta", "Porta", false, 0x6B4423),
    t(b'd', "tavolo", "Tavolo", true, 0x8A5A2B),
    t(b'l', "letto", "Letto", true, 0xC94C4C),
    t(b'k', "scaffale", "Scaffale", true, 0x6E4B2A),
    t(b'c', "lava", "Lava", true, 0xE8531E),
    t(b'*', "cristallo", "Cristallo", true, 0x7FDBFF),
    t(b'g', "grotta", "Pietra", false, 0x5A5560),
    t(b'n', "neve", "Neve", false, 0xEEF3F8),
    t(b'p', "palude", "Palude", false, 0x4F6B3A),
    t(b'r', "tetto", "Tetto", true, 0xB5452F),
    t(b'h', "casa", "Facciata", true, 0xD9C4A0),
    t(b'o', "pozzo", "Pozzo", true, 0x6C7A89),
    t(b'x', "vuoto", "Vuoto", true, 0x0B0B12),
];

/// Tile del simbolo `ch` (sconosciuto = vuoto).
pub fn tile(ch: u8) -> &'static TileP {
    TILES.iter().find(|t| t.ch == ch).unwrap_or(&TILES[TILES.len() - 1])
}

pub fn tile_art(art: &str) -> Option<&'static TileP> {
    TILES.iter().find(|t| t.art == art)
}

/// Aspetto predefinito: forma (`umano`, `slime`, `bestia`, `volante`, `spettro`, `drago`, `golem`)
/// e tre colori (abito, capelli o dettagli, pelle o occhi).
#[derive(Clone, Copy, Debug)]
pub struct LookP {
    pub id: &'static str,
    pub shape: &'static str,
    pub colors: [u32; 3],
}

const fn l(id: &'static str, shape: &'static str, a: u32, b: u32, c: u32) -> LookP {
    LookP { id, shape, colors: [a, b, c] }
}

pub const LOOKS: &[LookP] = &[
    l("eroe", "umano", 0x2F6FD6, 0x6B3E1E, 0xF1C9A0),
    l("eroina", "umano", 0xC23B5A, 0xE0A030, 0xF1C9A0),
    l("mago", "umano", 0x5B3FA8, 0xDDDDDD, 0xEBC29B),
    l("ladro", "umano", 0x3E4A3D, 0x222222, 0xD9A77F),
    l("chierico", "umano", 0xEDEDED, 0xC8A24A, 0xF1C9A0),
    l("guardia", "umano", 0x8C1F1F, 0x4A4A4A, 0xE3B890),
    l("vecchio", "umano", 0x7A6A55, 0xEEEEEE, 0xE8C09A),
    l("bambino", "umano", 0x3FA34D, 0x8B5A2B, 0xF6D2B0),
    l("mercante", "umano", 0xD08C2A, 0x3A2A1A, 0xD9A77F),
    l("re", "umano", 0x7A1FA2, 0xF2C230, 0xF1C9A0),
    l("contadino", "umano", 0x8D6E4A, 0xC9A66B, 0xD9A77F),
    l("marinaio", "umano", 0x1F3D7A, 0xFFFFFF, 0xD9A77F),
    l("slime", "slime", 0x47C26B, 0x1E6B35, 0xFFFFFF),
    l("slime_blu", "slime", 0x3C8CE0, 0x1C4A80, 0xFFFFFF),
    l("pipistrello", "volante", 0x5A3D6B, 0x2A1A33, 0xFF3B3B),
    l("lupo", "bestia", 0x6E6E78, 0x3A3A40, 0xFFD23B),
    l("goblin", "umano", 0x5E8C31, 0x3A2A1A, 0x7DB043),
    l("scheletro", "umano", 0xE8E4D8, 0x9A9488, 0xE8E4D8),
    l("fantasma", "spettro", 0xCFE3F5, 0x8FB1D6, 0x223355),
    l("golem", "golem", 0x8A8178, 0x5A534C, 0x55E0FF),
    l("drago", "drago", 0xB3261E, 0xF2A33A, 0xFFE15A),
    l("cartello", "oggetto", 0x9B6B3D, 0x5A3D22, 0x000000),
    l("gatto", "bestia", 0xE89B3C, 0xFFFFFF, 0x3BAA3B),
];

pub fn look(id: &str) -> Option<&'static LookP> {
    LOOKS.iter().find(|l| l.id == id)
}

/// Database pronto: classi, abilità, oggetti, nemici, gruppi. Si inserisce con `format::merge`.
pub const DATABASE: &str = r#"
class guerriero "Guerriero" hp=34 mp=6 atk=8 def=6 mag=1 spd=4 skills=fendente,grido
class mago "Mago" hp=22 mp=24 atk=3 def=3 mag=9 spd=5 skills=fuoco,gelo,tuono
class ladro "Ladro" hp=26 mp=10 atk=6 def=4 mag=2 spd=9 skills=pugnale,furto
class chierico "Chierico" hp=26 mp=20 atk=4 def=4 mag=7 spd=4 skills=cura,cura_tutti,luce
class arciere "Arciere" hp=26 mp=10 atk=7 def=3 mag=2 spd=7 skills=pioggia
class paladino "Paladino" hp=32 mp=12 atk=7 def=7 mag=4 spd=3 skills=fendente,cura
skill fendente "Fendente" kind=physical mp=2 power=16
skill grido "Grido di guerra" kind=physical mp=4 power=10 target=all
skill pugnale "Pugnale rapido" kind=physical mp=2 power=13
skill furto "Colpo basso" kind=physical mp=3 power=18
skill pioggia "Pioggia di frecce" kind=physical mp=5 power=10 target=all
skill fuoco "Fuoco" kind=magic mp=4 power=16
skill gelo "Gelo" kind=magic mp=6 power=12 target=all
skill tuono "Tuono" kind=magic mp=9 power=26
skill luce "Luce sacra" kind=magic mp=5 power=18
skill cura "Cura" kind=heal mp=4 power=24
skill cura_tutti "Cura di gruppo" kind=heal mp=9 power=16 target=all
skill morso "Morso" kind=physical mp=0 power=10
skill fiamma "Soffio di fuoco" kind=magic mp=0 power=14 target=all
item pozione "Pozione" kind=heal power=30 price=12 desc="Cura 30 PV."
item superpozione "Superpozione" kind=heal power=80 price=40 desc="Cura 80 PV."
item etere "Etere" kind=mana power=15 price=30 desc="Ridà 15 PM."
item piuma "Piuma di fenice" kind=revive power=50 price=60 desc="Rialza un alleato a terra."
item spada "Spada di ferro" kind=weapon power=5 price=60 desc="+5 attacco."
item ascia "Ascia" kind=weapon power=8 price=110 desc="+8 attacco."
item bastone "Bastone di quercia" kind=weapon power=3 price=40 desc="+3 attacco."
item cotta "Cotta di maglia" kind=armor power=4 price=70 desc="+4 difesa."
item scudo "Scudo" kind=armor power=6 price=120 desc="+6 difesa."
item chiave "Chiave antica" kind=key desc="Apre qualcosa di importante."
enemy slime "Slime" hp=16 atk=6 def=1 mag=0 spd=2 xp=4 gold=3 look=slime
enemy slime_blu "Slime blu" hp=24 atk=8 def=2 mag=3 spd=3 xp=7 gold=5 look=slime_blu drop=etere
enemy pipistrello "Pipistrello" hp=14 atk=7 def=1 mag=0 spd=8 xp=5 gold=2 look=pipistrello skills=morso
enemy lupo "Lupo" hp=28 atk=10 def=3 mag=0 spd=7 xp=9 gold=4 look=lupo skills=morso
enemy goblin "Goblin" hp=30 atk=9 def=4 mag=0 spd=5 xp=10 gold=9 look=goblin drop=pozione
enemy scheletro "Scheletro" hp=40 atk=12 def=6 mag=0 spd=4 xp=16 gold=12 look=scheletro
enemy fantasma "Fantasma" hp=34 atk=6 def=8 mag=10 spd=6 xp=18 gold=10 look=fantasma skills=gelo
enemy golem "Golem" hp=90 atk=16 def=12 mag=0 spd=1 xp=40 gold=30 look=golem
enemy drago "Drago" hp=220 atk=20 def=10 mag=14 spd=6 xp=200 gold=150 look=drago skills=fiamma,morso
troop slimes slime slime
troop slimi slime slime_blu slime
troop notturni pipistrello pipistrello
troop branco lupo lupo
troop goblin goblin slime
troop cripta scheletro fantasma
troop guardiano golem flee=no
troop drago drago flee=no
"#;

/// Strategia e città: edifici e unità pronti (nomi originali). Si inseriscono con `format::merge`.
/// Aspetti degli edifici (`look=`): casa, municipio, campo, deposito, segheria, cava, mercato,
/// tempio, torre, caserma, mura, bottega, meraviglia, pozzo, tenda.
pub const SIM: &str = r#"
building municipio "Casa del Consiglio" hall store w=3 h=3 cost=legno:150,pietra:80 build=60 pop=8 hp=900 train=contadino look=municipio
building casa "Capanna" w=1 h=1 cost=legno:25 build=8 pop=5 hp=150 look=casa
building fattoria "Campo di farro" w=2 h=2 cost=legno:35 build=10 produce=cibo:3/6s hp=120 look=campo
building deposito "Rimessa" store w=1 h=1 cost=legno:40 build=10 hp=200 look=deposito
building segheria "Segheria" w=2 h=1 cost=legno:60 build=15 produce=legno:2/8s hp=250 look=segheria
building cava "Cava" w=2 h=2 cost=legno:50 build=15 produce=pietra:2/10s hp=250 look=cava
building pozzo "Pozzo" w=1 h=1 cost=pietra:20 build=6 hp=120 happy=5 look=pozzo
building mercato "Mercato" w=2 h=2 cost=legno:60,pietra:20 build=20 produce=oro:3/10s hp=300 happy=8 look=mercato
building tempio "Santuario" w=2 h=2 cost=pietra:120,oro:40 build=30 hp=500 happy=15 look=tempio
building caserma "Caserma" w=2 h=2 cost=legno:80,pietra:40 build=25 hp=500 train=lanciere,arciere look=caserma
building torre "Torre di guardia" w=1 h=1 cost=legno:30,pietra:60 build=20 hp=400 atk=6 range=5 look=torre
building mura "Palizzata" w=1 h=1 cost=legno:8 build=3 hp=250 look=mura
building abitazioni "Abitazioni" w=1 h=1 cost=legno:15 build=6 pop=8 hp=120 zone=casa look=casa
building botteghe "Botteghe" w=1 h=1 cost=legno:20 build=8 produce=oro:2/10s hp=120 zone=bottega look=bottega
building campi "Campi" w=2 h=2 cost=legno:20 build=8 produce=cibo:3/8s hp=100 zone=campo look=campo
building strada "Strada" road w=1 h=1 cost=pietra:1 build=0
building meraviglia "Fiamma del Fiume" wonder w=3 h=3 cost=legno:300,pietra:300,oro:150 build=90 hp=1500 happy=20 look=meraviglia
unit contadino "Contadino" worker hp=25 atk=2 speed=14 range=1 cost=cibo:40 time=8 look=contadino
unit lanciere "Lanciere" hp=55 atk=7 speed=13 range=1 cost=cibo:50,legno:20 time=12 look=guardia
unit arciere "Arciere" hp=35 atk=5 speed=14 range=4 cost=cibo:40,legno:30 time=12 look=ladro
unit predone "Predone" hp=45 atk=6 speed=12 range=1 look=goblin
unit fromboliere "Fromboliere" hp=30 atk=4 speed=13 range=3 look=goblin
unit capobranco "Capobranco" hp=120 atk=10 speed=11 range=1 look=lupo
"#;

/// Mappe modello: `{id}` diventa l'identificatore scelto.
pub const MAPS: &[(&str, &str)] = &[
    ("villaggio", r#"map {id} "Villaggio" kind=citta
  |TTTTTTTTTTTTTTTTTTTT
  |T....f.......f.....T
  |T.rrr.....rrrr.....T
  |T.hhh.....hhhh..f..T
  |T.h+h.....h+hh.....T
  |T..,.......,.......T
  |T..,,,,,,,,,,,,....T
  |T.f....,.o....,....T
  |T......,......,....T
  |T..~~~.,......,.f..T
  |T..~~~.,,,,,,,,....T
  |T......,...........T
  |TTTTTTT,TTTTTTTTTTTT
end"#),
    ("casa", r#"map {id} "Casa" kind=edificio
  |##########
  |#ww#wwwww#
  |#wl#wwdww#
  |#wwwwwwww#
  |#wwwwwwkk#
  |#wwwwwwww#
  |####+#####
end"#),
    ("foresta", r#"map {id} "Foresta" kind=regione troop=slimes rate=14
  |TTTTTTTTTTTTTTTTTTTT
  |T..T...TT.....T....T
  |T.....f....T.....T.T
  |TT..T....T....f....T
  |T.....TT.....T...TTT
  |T..f.......T.......T
  |TT....T........T...T
  |T...T....f..T....f.T
  |T.f.....T.......T..T
  |TTTTTTTTT.TTTTTTTTTT
end"#),
    ("grotta", r#"map {id} "Grotta" kind=dungeon troop=notturni rate=16
  |####################
  |#gggg##ggggggg##ggg#
  |#g##ggg##g###ggg#gg#
  |#g#*##ggggg#*##g#g##
  |#ggggg##g#ggg#gggg##
  |##g##ggg#g#g###g#gg#
  |#gg#gg###ggg#ggg#*g#
  |#g##g#ggggg##g##ggg#
  |#gggg#g###gggggg#gg#
  |##########g#########
end"#),
    ("castello", r#"map {id} "Castello" kind=edificio
  |####################
  |#==================#
  |#=##=##======##=##=#
  |#==================#
  |#=##=##==dd==##=##=#
  |#==================#
  |#========kk========#
  |#==================#
  |#########+##########
end"#),
    ("isola", r#"map {id} "Isola" kind=mondo view=mode7
  |~~~~~~~~~~~~~~~~~~~~~~~~
  |~~~~ssss~~~~~~~~~~~~~~~~
  |~~~ss..ss~~~~~sssss~~~~~
  |~~s...T..sssss.....s~~~~
  |~~s..TTT.......^^...s~~~
  |~~s...T...,,,,.^^^..s~~~
  |~~~s.....,....,.....s~~~
  |~~~s.f..,..TT.,..f.s~~~~
  |~~~~ss..,.TTT.,...s~~~~~
  |~~~~~ss.,.....,.ss~~~~~~
  |~~~~~~~sssbbbsss~~~~~~~~
  |~~~~~~~~~~~~~~~~~~~~~~~~
end"#),
    ("pianura", r#"map {id} "Pianura" kind=regione view=iso
  |TTTTTTTT..........^^^^^^
  |TTTTTT...........^^^**^^
  |TTTT..............^^^^^.
  |TTT.....................
  |TT..........,,,,........
  |T...........,..,......ff
  |............,..,.....fff
  |..ff........,,,,......ff
  |.fff....................
  |..f.....................
  |~~~~~~~~~bb~~~~~~~~~~~~~
  |~~~~~~~~~bb~~~~~~~~~~~~~
end"#),
];

/// Testo della mappa modello `name` con identificatore `id`.
pub fn map_template(name: &str, id: &str) -> Option<String> {
    MAPS.iter().find(|(n, _)| *n == name).map(|(_, s)| s.replace("{id}", id))
}

/// Nuovo gioco minimo: database pronto, un villaggio, una casa, un eroe.
pub fn starter(title: &str) -> String {
    let mut s = alloc::format!("game {} start=villaggio:7,6 battle=turni gold=50 party=eroe\n", crate::format::q(title));
    s.push_str(DATABASE);
    s.push_str("actor eroe \"Eroe\" class=guerriero look=eroe\n  bio \"Il protagonista.\"\nend\n");
    s.push_str(&map_template("villaggio", "villaggio").unwrap_or_default());
    s.push('\n');
    s.push_str(&map_template("casa", "casa").unwrap_or_default());
    s.push('\n');
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::format::{merge, parse};

    #[test]
    fn presets_parse() {
        let mut p = parse(&starter("Prova")).unwrap();
        assert!(p.classes.len() >= 6 && p.enemies.len() >= 9 && p.troops.len() >= 8);
        for (n, _) in MAPS {
            merge(&mut p, &map_template(n, n).unwrap()).unwrap();
        }
        assert_eq!(p.map("isola").unwrap().view, crate::model::View::Mode7);
        // Ogni nemico dei gruppi e ogni abilità delle classi esiste.
        for t in &p.troops {
            assert!(t.enemies.iter().all(|e| p.enemy(e).is_some()), "{}", t.id);
        }
        for c in &p.classes {
            assert!(c.skills.iter().all(|s| p.skill(s).is_some()), "{}", c.id);
        }
        for e in &p.enemies {
            assert!(look(&e.look).is_some(), "{}", e.id);
        }
    }

    #[test]
    fn tiles_unique() {
        for (i, a) in TILES.iter().enumerate() {
            assert!(TILES[i + 1..].iter().all(|b| b.ch != a.ch && b.art != a.art), "{}", a.art);
        }
    }
}
