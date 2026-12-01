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

/// Blocchi pronti: id, nome, righe del terreno, righe del livello sopra (`' '` = lascia; le
/// righe sopra possono essere meno di quelle del terreno). Tetti e chiome stanno in parte sopra:
/// chi passa dietro una casa o sotto un albero ci sparisce sotto.
pub const PIECES: &[(&str, &str, &[&str], &[&str])] = &[
    ("casetta", "Casetta", &["    ", "rrrr", "hhhh", "h+hh"], &["rrrr"]),
    ("casa", "Casa grande", &["      ", "rrrrrr", "hhhhhh", "hhhhhh", "hh+hhh"], &["rrrrrr"]),
    ("albero_grande", "Albero grande", &["    ", "    ", " TT "], &[" TT ", "TTTT", " TT "]),
    ("boschetto", "Boschetto", &["TT.T", "T.TT", ".TT."], &[]),
    ("viale", "Viale alberato", &["T,T", "T,T", "T,T"], &[" T ", " T ", " T "]),
    ("laghetto", "Laghetto", &[" ~~ ", "~~~~", "~~~~", " ~~ "], &[]),
    ("pozzo", "Pozzo", &["o"], &[]),
    ("ponte", "Ponte", &["~~~", "bbb", "~~~"], &[]),
    ("ponte_lungo", "Ponte lungo", &["~~~~~~~", "~~~~~~~", "bbbbbbb", "~~~~~~~", "~~~~~~~"], &[]),
    ("recinto", "Recinto", &["####", "#..#", "#..#", "##,#"], &[]),
    ("piazza", "Piazza", &[",,,,,", ",fff,", ",fof,", ",fff,", ",,,,,"], &[]),
    ("mercato", "Mercato", &[",,,,,,,", ",d,d,d,", ",,,,,,,"], &[" r r r "]),
    ("faro", "Faro", &["   ", " # ", " # ", " # ", "#+#", " , "], &[" r ", " * "]),
    ("cimitero", "Cimitero", &["#######", "#.....#", "#.#.#.#", "#.....#", "#.#.#.#", "###,###"], &[]),
    ("grotta_ingresso", "Ingresso di grotta", &["^^^^^", "^^g^^", "^.g.^", " .,. "], &[]),
    ("stanza", "Stanza", &["#####", "#===#", "#===#", "##+##"], &[]),
    ("camera", "Camera da letto", &["#####", "#lwk#", "#www#", "#d=w#", "##+##"], &[]),
    ("negozio", "Bancone", &["kkkk", "dddd", "===="], &[]),
    ("altare", "Altare", &["g*g", "ggg"], &[]),
    ("arco", "Arco di pietra", &["#.#", "#.#"], &["###"]),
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
    t(b'"', "erba_alta", "Erba alta", false, 0x3E9A3A),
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
    ("percorso", r##"map {id} "Percorso" kind=regione
  |TTTTTTTTT,,TTTTTTTTT
  |T.......,,.......""T
  |T.""""..,,..f..."""T
  |T.""""..,,.....""""T
  |T.""""..,,.........T
  |T.......,,,,,,.....T
  |T..f.........,.....T
  |T""".....TT..,..f..T
  |T""""....TT..,.....T
  |T""""........,.""""T
  |T.......f....,.""""T
  |TTTTTTTTTTTTT,,TTTTT
end"##),
    ("centro", r#"map {id} "Centro cura" kind=edificio
  |##########
  |#===kk===#
  |#==dddd==#
  |#========#
  |#l======l#
  |#========#
  |####+#####
end"#),
];

/// Database del preset di battaglia `mostri` (`game ... battle=mostri`): 10 elementi originali,
/// mosse con elemento e PP, sfere e cure, 17 creature disegnate a parametri, due allenatori d'esempio.
pub const MOSTRI: &str = r##"
class allenatore "Allenatore" hp=20 mp=0 atk=5 def=5 mag=1 spd=5
element brace "Brace" strong=linfa,brina,spora weak=marea,pietra color=#e8602c
element marea "Marea" strong=brace,pietra weak=linfa,brina color=#3c8ce0
element linfa "Linfa" strong=marea,pietra weak=brace,vento,spora color=#4caf50
element vento "Vento" strong=linfa,spora weak=pietra,brina color=#9ad0e0
element pietra "Pietra" strong=brace,vento,brina weak=marea,linfa color=#a08a6a
element brina "Brina" strong=linfa,vento weak=brace,pietra color=#a8e8ff
element lume "Lume" strong=ombra,spora weak=eco color=#f2d040
element ombra "Ombra" strong=eco weak=lume color=#6a4a8a
element eco "Eco" strong=lume,pietra weak=ombra color=#d07ab0
element spora "Spora" strong=linfa,marea weak=brace,vento,lume color=#b0508a
skill botta "Botta" kind=physical mp=0 power=40 pp=35
skill graffio "Graffio" kind=physical mp=0 power=45 pp=30
skill carica "Carica" kind=physical mp=0 power=60 pp=20
skill scintilla "Scintilla" kind=physical mp=0 power=40 element=brace pp=25 effect=brucia chance=10
skill vampata "Vampata" kind=physical mp=0 power=70 element=brace pp=15 effect=brucia chance=20
skill spruzzo "Spruzzo" kind=physical mp=0 power=40 element=marea pp=25
skill ondata "Ondata" kind=physical mp=0 power=70 element=marea pp=15
skill frustata "Frustata" kind=physical mp=0 power=45 element=linfa pp=25
skill polline "Polline" kind=physical mp=0 power=0 element=linfa pp=15 effect=sonno chance=70
skill radici "Radici" kind=physical mp=0 power=70 element=linfa pp=15
skill rugiada "Rugiada" kind=heal mp=0 power=40 element=linfa pp=10
skill folata "Folata" kind=physical mp=0 power=40 element=vento pp=30
skill mulinello "Mulinello" kind=physical mp=0 power=70 element=vento pp=15
skill sassata "Sassata" kind=physical mp=0 power=45 element=pietra pp=25
skill frana "Frana" kind=physical mp=0 power=75 element=pietra pp=10
skill brezza "Brezza gelida" kind=physical mp=0 power=40 element=brina pp=25
skill cristalli "Cristalli" kind=physical mp=0 power=70 element=brina pp=15
skill bagliore "Bagliore" kind=physical mp=0 power=40 element=lume pp=25
skill raggio "Raggio" kind=physical mp=0 power=75 element=lume pp=10
skill morso_ombra "Morso d'ombra" kind=physical mp=0 power=45 element=ombra pp=25
skill incubo "Incubo" kind=physical mp=0 power=0 element=ombra pp=15 effect=sonno chance=60
skill strillo "Strillo" kind=physical mp=0 power=40 element=eco pp=25
skill rimbombo "Rimbombo" kind=physical mp=0 power=70 element=eco pp=15
skill puntura "Puntura" kind=physical mp=0 power=40 element=spora pp=25 effect=veleno chance=30
skill spore "Spore tossiche" kind=physical mp=0 power=0 element=spora pp=20 effect=veleno chance=85
item sfera "Sfera" kind=catch power=10 price=20 desc="Cattura le creature selvatiche."
item sfera_oro "Sfera d'oro" kind=catch power=20 price=60 desc="Cattura con il doppio delle probabilità."
item bacca "Bacca dolce" kind=heal power=20 price=10 desc="Cura 20 PV."
item tonico "Tonico" kind=heal power=50 price=30 desc="Cura 50 PV."
item erba_amara "Erba amara" kind=cure power=0 price=10 desc="Toglie veleno, sonno e bruciature."
item elisir "Elisir" kind=mana power=10 price=40 desc="Ridà 10 PP a ogni mossa."
item piuma "Piuma vivace" kind=revive power=50 price=60 desc="Rialza una creatura esausta."
creature scintillo "Scintillo" element=brace hp=39 atk=56 def=43 spd=65 evolve=braciere@14 learn=botta@1,graffio@3,scintilla@6,carica@11,vampata@16 catch=45 xp=62 body=quad color=#e8602c,#ffd9a0,#2a1a10 parts=coda,fiamma,orecchie desc="La punta della coda brucia più forte quando è felice."
creature braciere "Braciere" element=brace hp=58 atk=78 def=58 spd=80 learn=vampata@14 catch=45 xp=140 body=quad color=#c8401c,#ffcf6a,#2a1a10 parts=coda,fiamma,corna,cresta desc="Le sue corna diventano rosse prima di una lotta."
creature gocciolo "Gocciolo" element=marea hp=44 atk=48 def=62 spd=43 evolve=marosso@14 learn=botta@1,spruzzo@6,carica@11,ondata@16 catch=45 xp=63 body=blob color=#3c8ce0,#bfe6ff,#102040 parts=pinne,cresta desc="Gocciola sempre, anche quando dorme."
creature marosso "Marosso" element=marea hp=64 atk=68 def=80 spd=58 learn=ondata@14 catch=45 xp=142 body=biped color=#2160b0,#9fd8ff,#102040 parts=pinne,cresta,coda desc="Con la coda fa onde alte quanto un uomo."
creature semino "Semino" element=linfa hp=45 atk=49 def=49 spd=45 evolve=radicone@14 learn=botta@1,frustata@5,polline@8,rugiada@12,radici@16 catch=45 xp=64 body=quad color=#5aae4b,#d8f0a0,#203010 parts=foglia desc="Prende il sole per ore senza muoversi."
creature radicone "Radicone" element=linfa hp=64 atk=64 def=70 spd=58 learn=radici@14 catch=45 xp=142 body=quad color=#3d8a36,#e0c070,#203010 parts=foglia,spine,corna desc="Le radici lo tengono fermo anche nelle bufere."
creature frullo "Frullo" element=vento hp=40 atk=45 def=40 spd=56 evolve=raffica@12 learn=botta@1,folata@4,carica@12,mulinello@15 catch=200 xp=50 body=bird color=#c8a070,#f4e4c8,#e85a2b parts=ali,cresta,coda desc="Vola in cerchio per scaldarsi le ali."
creature raffica "Raffica" element=vento hp=60 atk=62 def=55 spd=78 learn=mulinello@15 catch=90 xp=122 body=bird color=#8a6a50,#f4e4c8,#e8c02b parts=ali,cresta,coda desc="Il battito delle sue ali piega l'erba."
creature sassolo "Sassolo" element=pietra hp=40 atk=70 def=90 spd=20 evolve=macigno@16 learn=botta@1,sassata@5,frana@14 catch=180 xp=60 body=roccia color=#8d8070,#b8ac9c,#202020 parts=corna desc="Rotola giù dai pendii per divertimento."
creature macigno "Macigno" element=pietra hp=70 atk=95 def=110 spd=25 learn=frana@16 catch=90 xp=150 body=roccia color=#6d6458,#a89c8c,#ff6020 parts=corna,spine desc="Pesa quanto un carro carico."
creature brinello "Brinello" element=brina hp=50 atk=50 def=50 spd=60 learn=botta@1,brezza@5,cristalli@15 catch=120 xp=66 body=serpe color=#a8e0ff,#ffffff,#2050a0 parts=cresta,spine desc="Dove passa, l'erba si copre di brina."
creature lucciolo "Lucciolo" element=lume hp=35 atk=45 def=40 spd=70 learn=botta@1,bagliore@4,raggio@16 catch=190 xp=54 body=bug color=#f2d040,#fff6c0,#3a3020 parts=ali,antenne desc="Di notte i boschi brillano per i suoi sciami."
creature ombrino "Ombrino" element=ombra hp=45 atk=60 def=40 spd=72 learn=graffio@1,morso_ombra@5,incubo@9 catch=120 xp=68 body=quad color=#5a3d7a,#9a7aba,#ffd23b parts=orecchie,coda desc="Si nasconde nell'ombra degli alberi."
creature echetto "Echetto" element=eco hp=40 atk=50 def=40 spd=65 learn=botta@1,strillo@4,rimbombo@15 catch=170 xp=56 body=biped color=#7a6a9a,#d0c0e0,#ff4060 parts=orecchie,ali desc="Ripete ogni suono che sente, ma più forte."
creature muffolo "Muffolo" element=spora hp=50 atk=45 def=55 spd=30 learn=botta@1,puntura@4,spore@8 catch=190 xp=55 body=blob color=#f4e0c0,#e05a5a,#3a2020 parts=cappello desc="Il cappello rilascia spore quando starnutisce."
creature spinello "Spinello" element=spora hp=45 atk=55 def=60 spd=40 learn=graffio@1,puntura@5 catch=160 xp=58 body=quad color=#8a6a3a,#e0d0b0,#202020 parts=spine,orecchie desc="Le spine pungono e fanno prudere per giorni."
creature granchiolo "Granchiolo" element=marea hp=45 atk=65 def=75 spd=35 learn=graffio@1,spruzzo@5,ondata@15 catch=150 xp=62 body=bug color=#e06a4a,#f8d0b0,#202020 parts=guscio,chele,antenne desc="Cammina di lato per non perdere di vista il mare."
trainer tito "Tito il pescatore" team=frullo:4,granchiolo:4 reward=60 look=marinaio lose="Il mare mi aspetta."
trainer lina "Lina l'esploratrice" team=muffolo:6,lucciolo:6 reward=90 look=eroina lose="Torno a esplorare."
"##;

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
    fn pieces_ok() {
        for (id, _, rows, over) in PIECES {
            let b = piece(id).unwrap();
            assert_eq!(b.tiles.len(), b.w as usize * b.h as usize, "{id}");
            assert!(over.len() <= rows.len() && rows.iter().all(|r| r.len() == b.w as usize), "{id}");
            // Ogni simbolo è una tile preset (o vuoto).
            for &c in b.tiles.iter().chain(b.over.iter()) {
                assert!(c == b' ' || TILES.iter().any(|t| t.ch == c), "{id}: '{}'", c as char);
            }
        }
        assert!(PIECES.iter().enumerate().all(|(i, a)| PIECES[i + 1..].iter().all(|b| b.0 != a.0)));
    }

    #[test]
    fn tiles_unique() {
        for (i, a) in TILES.iter().enumerate() {
            assert!(TILES[i + 1..].iter().all(|b| b.ch != a.ch && b.art != a.art), "{}", a.art);
        }
    }
}

/// Suoni e canzoni pronti (originali), in testo `.hgame`: si inseriscono con `format::merge`.
/// `Project::sound`/`Project::song` ci cadono sopra se il progetto non ha la voce.
pub const AUDIO: &str = r#"
# Effetti: onda, frequenza che scivola da freq a to in ms, volume 0-15.
sound passo wave=noise freq=300 to=120 ms=35 vol=4
sound ok wave=square freq=880 to=1320 ms=70 vol=7
sound annulla wave=square freq=660 to=330 ms=90 vol=7
sound cursore wave=pulse freq=1200 ms=25 vol=5
sound colpo wave=noise freq=900 to=80 ms=120 vol=10
sound magia wave=sine freq=400 to=1600 ms=350 vol=9
sound cura wave=triangle freq=523 to=1046 ms=400 vol=9
sound porta wave=noise freq=180 to=60 ms=220 vol=7
sound forziere wave=square freq=784 to=1568 ms=160 vol=8
sound scale wave=triangle freq=300 to=900 ms=300 vol=8
sound vittoria_breve wave=square freq=523 to=1046 ms=300 vol=9
sound sconfitta wave=saw freq=400 to=100 ms=700 vol=8
sound cattura wave=pulse freq=300 to=1200 ms=250 vol=8
sound motore wave=saw freq=90 to=140 ms=400 vol=6
sound sorpasso wave=square freq=600 to=1400 ms=180 vol=7
sound costruzione wave=noise freq=1500 to=400 ms=150 vol=8
sound raccolta wave=sine freq=1046 to=1568 ms=120 vol=8
# Canzoni: un passo = un sedicesimo; `.` pausa, `-` tiene. Ogni traccia gira sulla sua lunghezza.
song titolo "Titolo" bpm=100
  track pulse vol=9 "E5 - - - G5 - - - C6 - - - B5 - G5 - A5 - - - - - E5 - A5 - B5 - C6 - - - A5 - - - F5 - - - C6 - - - A5 - F5 - G5 - - - - - - - D5 - E5 - F5 - D5 -"
  track square vol=4 "C4 - - - - - - - E4 - - - - - - - C4 - - - - - - - E4 - - - - - - - A3 - - - - - - - C4 - - - - - - - B3 - - - - - - - D4 - - - - - - -"
  track triangle vol=10 "C3 - C3 - G3 - C3 - C3 - G3 - C4 - G3 - A2 - A2 - E3 - A2 - A2 - E3 - A3 - E3 - F2 - F2 - C3 - F2 - F2 - C3 - F3 - C3 - G2 - G2 - D3 - G2 - G2 - D3 - G3 - B2 -"
  track noise vol=4 "C2 . . . G5 . . . C2 . C2 . G5 . . ."
end
song villaggio "Villaggio" bpm=112
  track square vol=8 "C5 - A4 - C5 - F5 - - - E5 - D5 - C5 - D5 - - - Bb4 - D5 - F5 - - - D5 - - - E5 - - - C5 - E5 - G5 - - - F5 - E5 - F5 - - - - - - - . . C5 - A4 - - -"
  track triangle vol=10 "F2 - . - C3 - . - F2 - . - C3 - . - Bb2 - . - F2 - . - Bb2 - . - F2 - . - C3 - . - G2 - . - C3 - . - G2 - . - F2 - . - C3 - . - F2 - A2 - C3 - . -"
  track noise vol=3 "C2 . . . . . G5 . C2 . . . . . G5 ."
end
song foresta "Foresta" bpm=90
  track sine vol=9 "E5 - - - - - D5 - C5 - - - B4 - - - D5 - - - - - - - G4 - - - - - - - C5 - - - A4 - C5 - F5 - - - E5 - - - B4 - - - - - - - - - - - . . . ."
  track pulse vol=3 "A3 - E4 - C4 - E4 - A3 - E4 - C4 - E4 - G3 - D4 - B3 - D4 - G3 - D4 - B3 - D4 - F3 - C4 - A3 - C4 - F3 - C4 - A3 - C4 - E3 - B3 - G3 - B3 - E3 - B3 - G3 - B3 -"
  track triangle vol=9 "A2 - - - - - - - - - - - - - - - G2 - - - - - - - - - - - - - - - F2 - - - - - - - - - - - - - - - E2 - - - - - - - - - - - - - - -"
  track noise vol=2 "G5 . . . . . . . G5 . . . . . G5 ."
end
song dungeon "Dungeon" bpm=80
  track pulse vol=5 "D4 - - - . . F4 - E4 - - - . . A3 - Bb3 - - - . . A3 - C#4 - - - - - - -"
  track sine vol=4 "D3 - - - - - - - - - - - - - - - F3 - - - - - - - E3 - - - - - - -"
  track triangle vol=10 "D2 - - - - - - - D2 - - - C2 - - - Bb1 - - - - - - - A1 - - - - - - -"
  track noise vol=2 ". . . . . . . . . . . . G6 . . ."
end
song battaglia "Battaglia" bpm=150
  track square vol=8 "E5 - - - B4 - E5 - G5 - - - F#5 - E5 - E5 - - - G5 - - - C6 - - - B5 - G5 - A5 - - - F#5 - D5 - A5 - - - G5 - F#5 - F#5 - - - - - - - D#5 - - - F#5 - B5 -"
  track pulse vol=4 "G4 - - - - - - - - - - - - - - - E4 - - - - - - - - - - - - - - - F#4 - - - - - - - - - - - - - - - D#4 - - - - - - - - - - - - - - -"
  track triangle vol=10 "E2 E3 E2 E3 E2 E3 E2 E3 E2 E3 E2 E3 E2 E3 E2 E3 C2 C3 C2 C3 C2 C3 C2 C3 C2 C3 C2 C3 C2 C3 C2 C3 D2 D3 D2 D3 D2 D3 D2 D3 D2 D3 D2 D3 D2 D3 D2 D3 B1 B2 B1 B2 B1 B2 B1 B2 B1 B2 B1 B2 B1 B2 B1 B2"
  track noise vol=5 "C2 . G5 . C2 C2 G5 . C2 . G5 . C2 C2 G5 G5"
end
song boss "Boss" bpm=140
  track square vol=8 "C5 - - - - - G4 - C5 - Eb5 - D5 - - - C5 - - - - - - - Ab4 - - - G4 - - - C5 - - - Eb5 - G5 - F5 - Eb5 - D5 - Eb5 - D5 - - - - - - - B4 - - - - - - -"
  track pulse vol=4 "C4 . . . C4 . . . Eb4 . . . D4 . . ."
  track saw vol=6 "C2 - C2 - C2 - C2 - Eb2 - Eb2 - D2 - D2 - C2 - C2 - C2 - C2 - Ab1 - Ab1 - G1 - G1 - C2 - C2 - C2 - C2 - Eb2 - Eb2 - D2 - D2 - C2 - C2 - C2 - C2 - B1 - B1 - B1 - G1 -"
  track noise vol=6 "C2 . G5 C2 C2 . G5 . C2 . G5 C2 C2 G5 G5 G5"
end
song vittoria "Vittoria" bpm=132 loop=no
  track square vol=9 "G4 - C5 - E5 - G5 - - - E5 - G5 - - - C6 - - - - - - - - - - - . . . ."
  track pulse vol=5 "E4 - G4 - C5 - E5 - - - C5 - E5 - - - G5 - - - - - - - - - - - . . . ."
  track triangle vol=10 "C3 - - - C3 - - - G2 - - - G2 - - - C3 - - - - - - - - - - - . . . ."
  track noise vol=4 "C2 . . . C2 . . . C2 . G5 . C2 . G5 . G5 . . . . . . . . . . . . . . ."
end
song faro "Faro" bpm=84
  track sine vol=9 "D5 - - - B4 - - - G4 - - - B4 - D5 - E5 - - - - - D5 - B4 - - - - - - - C5 - - - E5 - - - G5 - - - E5 - C5 - D5 - - - - - - - - - - - . . . ."
  track pulse vol=3 "G3 - D4 - B3 - D4 - G3 - D4 - B3 - D4 - E3 - B3 - G3 - B3 - E3 - B3 - G3 - B3 - C4 - G4 - E4 - G4 - C4 - G4 - E4 - G4 - D4 - A4 - F#4 - A4 - D4 - A4 - F#4 - A4 -"
  track triangle vol=9 "G2 - - - - - - - - - - - - - - - E2 - - - - - - - - - - - - - - - C2 - - - - - - - - - - - - - - - D2 - - - - - - - - - - - - - - -"
end
song corsa "Corsa" bpm=160
  track pulse vol=8 "A5 - E5 - C#5 - E5 - A5 - B5 - C#6 - B5 - A5 - F#5 - A5 - C#6 - B5 - - - G#5 - E5 -"
  track triangle vol=10 "A2 A3 A2 A3 A2 A3 A2 A3 E2 E3 E2 E3 E2 E3 E2 E3 F#2 F#3 F#2 F#3 F#2 F#3 F#2 F#3 D2 D3 D2 D3 E2 E3 E2 E3"
  track saw vol=3 "A1 - - - - - - - E1 - - - - - - - F#1 - - - - - - - D1 - - - E1 - - -"
  track noise vol=5 "C2 . G5 . C2 . G5 . C2 . G5 . C2 G5 G5 G5"
end
song citta "Città" bpm=120
  track square vol=7 "F#5 - A5 - F#5 - D5 - E5 - F#5 - - - D5 - D5 - - - B4 - D5 - F#5 - E5 - D5 - B4 - B4 - D5 - G5 - - - F#5 - E5 - D5 - - - E5 - - - C#5 - - - A4 - B4 - C#5 - E5 -"
  track triangle vol=10 "D3 - A2 - D3 - A2 - D3 - A2 - F#2 - A2 - B2 - F#2 - B2 - F#2 - B2 - F#2 - D3 - F#2 - G2 - D3 - G2 - D3 - G2 - D3 - B2 - D3 - A2 - E3 - A2 - E3 - A2 - E3 - C#3 - E3 -"
  track noise vol=3 "C2 . . G5 . . C2 . . . C2 . G5 . . ."
end
song avventura "Avventura" bpm=124
  track square vol=8 "G4 - - B4 D5 - - - G5 - - - F#5 - E5 - E5 - - - C5 - - - E5 - G5 - E5 - C5 - D5 - - - A4 - - - D5 - F#5 - A5 - - - G5 - - - D5 - B4 - G4 - - - . . . ."
  track pulse vol=4 "B3 - - - D4 - - - B3 - - - D4 - - - C4 - - - E4 - - - C4 - - - E4 - - - A3 - - - D4 - - - F#4 - - - D4 - - - B3 - - - D4 - - - B3 - - - . . . ."
  track triangle vol=10 "G2 - . - D3 - . - G2 - . - D3 - . - C3 - . - G2 - . - C3 - . - G2 - . - D3 - . - A2 - . - D3 - . - A2 - . - G2 - . - D3 - . - G2 - G2 - G2 - . -"
  track noise vol=4 "C2 . . . G5 . . . C2 . C2 . G5 . . G5"
end
"#;

/// Effetto preset `id`.
pub fn sound(id: &str) -> Option<crate::model::Sound> {
    let p = crate::format::parse(AUDIO).ok()?;
    crate::model::get(&p.sounds, id).cloned()
}

/// Canzone preset `id`.
pub fn song(id: &str) -> Option<crate::model::Song> {
    let p = crate::format::parse(AUDIO).ok()?;
    crate::model::get(&p.songs, id).cloned()
}

/// Musica delle battaglie se il gioco non ne sceglie una.
pub const BATTLE_MUSIC: &str = "battaglia";
