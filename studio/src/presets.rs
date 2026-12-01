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
    // Corse (race.rs): strada, traguardo, turbo, rampa, scatola oggetti, ghiaccio, barriera, cordolo.
    t(b'a', "asfalto", "Asfalto", false, 0x56585F),
    t(b'F', "traguardo", "Traguardo", false, 0xF2F2F2),
    t(b'>', "turbo", "Turbo", false, 0xFF8A1E),
    t(b'J', "rampa", "Rampa", false, 0xC98A3A),
    t(b'?', "scatola", "Scatola oggetti", false, 0xFFC93C),
    t(b'i', "ghiaccio", "Ghiaccio", false, 0xBFE6F5),
    t(b'B', "barriera", "Barriera", true, 0xD83A3A),
    t(b'e', "cordolo", "Cordolo", false, 0xE04848),
];

/// Tile del simbolo `ch` (sconosciuto = vuoto).
pub fn tile(ch: u8) -> &'static TileP {
    TILES.iter().find(|t| t.ch == ch).or_else(|| TILES.iter().find(|t| t.ch == b'x')).unwrap_or(&TILES[0])
}

pub fn tile_art(art: &str) -> Option<&'static TileP> {
    TILES.iter().find(|t| t.art == art)
}

/// Aspetto predefinito: forma (`umano`, `slime`, `bestia`, `volante`, `spettro`, `drago`, `golem`, `mascotte`)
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
    // Mascotte di HaikuOS (disegno in mascots.rs; colori = i primi tre della mascotte).
    l("fudino", "mascotte", 0xF7F0E1, 0x2A2533, 0xE2452F),
    l("lumi", "mascotte", 0xFFD84A, 0x2D3A6E, 0xD6EBFF),
    l("origa", "mascotte", 0x4A4FB0, 0xF6EEDC, 0xF2A13A),
    l("sgorbio", "mascotte", 0x2E2045, 0xD23C8C, 0xF5D547),
    l("tsubi", "mascotte", 0x1D8A94, 0xFBF3E4, 0xFF6A4D),
    l("bento", "mascotte", 0xC8323C, 0x2A2A33, 0xEDB84A),
    l("ginka", "mascotte", 0x2E6B57, 0xEBB92A, 0xF3CBA5),
    l("furu", "mascotte", 0x67B957, 0xE0902F, 0xF2EBC4),
    l("kaki", "mascotte", 0xF07C2C, 0x4F8B3A, 0x8A6BB4),
    l("tanpo", "mascotte", 0xFBFBF4, 0x7CC453, 0xF6CF3A),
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

/// Bibbia delle mascotte di HaikuOS: personaggi (senza classe: la sceglie il gioco) con look,
/// ruolo, bio, carattere, sagoma, colori e frase tipica, più il documento di lore. Si inserisce
/// con `format::merge`; i look sono preset (disegno in `mascots.rs`).
pub const MASCOTS: &str = r#"
actor fudino "Fudino" look=fudino
  ruolo "Mascotte di HaikuOS e protagonista. Platform, avventura, kart."
  bio "Nato da una goccia d'inchiostro caduta sulla carta di riso mentre qualcuno scriveva il primo haiku di HaikuOS. Dove passa lascia tre righe di poesia."
  carattere "Curioso, gentile, testardo: dice molto con poche parole."
  sagoma "Pallina di carta con un ciuffo-pennello nero che punta al cielo, fascetta di bambù, guance a timbro rosse."
  colori "carta, inchiostro, vermiglio, bambù"
  frase "Cinque, sette, cinque: si parte!"
end
actor lumi "Lumi" look=lumi
  ruolo "Spalla di Fudino: guida, consigli, luce nelle grotte. Vola sempre."
  bio "Lanterna di carta che una notte d'estate ha deciso di volare. La sua pancia accesa fa luce dove Fudino non vede."
  carattere "Allegra e chiacchierona, un po' fifona al buio (anche se il buio lo scaccia lei)."
  sagoma "Lucciola blu notte con la pancia a lampioncino giallo, ali chiare e antenne a pallino."
  colori "giallo lanterna, blu notte, azzurro ala, rosa guance"
  frase "Ci penso io: faccio luce!"
end
actor origa "Origa" look=origa
  ruolo "Rivale: sfida Fudino in ogni gara e in ogni torneo."
  bio "Piegata da un foglio indaco in cento pieghe precise, crede che la perfezione valga più della poesia. Quando perde, stringe la zampa all'avversario."
  carattere "Orgogliosa, velocissima, leale."
  sagoma "Volpe di origami tutta angoli: orecchie a triangolo, muso a punta, coda piegata con la punta ambra."
  colori "indaco, crema, ambra, piega scura"
  frase "Una piega in meno e avresti vinto."
end
actor sgorbio "Re Sgorbio" look=sgorbio
  ruolo "Cattivo: vuole macchiare ogni pagina del Foglio. Boss finale."
  bio "Una macchia caduta per sbaglio sul foglio più bello. Nessuno l'ha mai letta, così ha deciso che nessuno leggerà più niente."
  carattere "Superbo, teatrale, in fondo solo."
  sagoma "Grossa macchia d'inchiostro che cola, corona di schizzi magenta, occhi gialli a fessura e sorriso pieno di denti."
  colori "inchiostro viola, magenta, giallo, riflesso lilla"
  frase "Tutto ciò che è scritto si può macchiare!"
end
actor tsubi "Tsubi" look=tsubi
  ruolo "Eroina veloce: platform a scorrimento, corse, consegne."
  bio "Rondine postina che porta gli haiku da un'isola all'altra più veloce del vento. La sciarpa corallo gliel'ha cucita Nonna Kaki."
  carattere "Impaziente e coraggiosa, non sa stare ferma."
  sagoma "Rondine tonda verde acqua con pancia crema, ciuffo all'indietro, coda a forbice e lunga sciarpa corallo."
  colori "verde acqua, crema, corallo, becco oro"
  frase "Già arrivata! ...Dove dovevo andare?"
end
actor bento "Bento" look=bento
  ruolo "Robottino esploratore: mappe, enigmi, strategia."
  bio "Costruito con una vecchia scatola da pranzo laccata. Il furoshiki dorato annodato in testa gli fa da orecchie, un bastoncino da antenna. Disegna la mappa di ogni posto che visita."
  carattere "Metodico, ingenuo, affettuoso; conta tutto."
  sagoma "Scatola rossa con coperchio nero, nodo di stoffa dorata a due orecchie, schermo con occhi luminosi."
  colori "rosso lacca, nero, oro, azzurro schermo"
  frase "Analisi completata: è bellissimo."
end
actor ginka "Ginka" look=ginka
  ruolo "Cavaliera: RPG, difesa del villaggio, duelli."
  bio "Ultima cavaliera dell'Ordine del Ginkgo, l'albero che non muore mai. Combatte con un ombrello di carta chiuso: aperto, para qualunque pioggia."
  carattere "Seria e giusta, ride di rado ma di cuore."
  sagoma "Ragazza dal caschetto prugna, elmo e spallacci a foglia di ginkgo, lancia-ombrello dorata."
  colori "verde bosco, oro ginkgo, pelle, prugna"
  frase "Sotto il mio ombrello nessuno resta solo."
end
actor furu "Furu" look=furu
  ruolo "Saggio: maestro, guida delle missioni, punto di salvataggio."
  bio "Rana monaco che vive accanto al vecchio stagno. Ci si tuffa solo quando ha trovato la parola giusta. Insegna a scrivere a chi ha fretta."
  carattere "Paziente, ironico, dorme parecchio."
  sagoma "Rana larga con gli occhi a cupola, tunica zafferano e rosario di grani di legno."
  colori "verde rana, zafferano, crema, legno"
  frase "Plof. Ecco: ora ascolta il silenzio."
end
actor kaki "Nonna Kaki" look=kaki
  ruolo "Bottegaia del villaggio: negozio, ricette, pettegolezzi."
  bio "Tiene la bottega del villaggio: cachi secchi, inchiostro, carta e consigli non richiesti. Ha cresciuto mezzo villaggio, Tsubi compresa."
  carattere "Burbera, generosa, ricorda tutto di tutti."
  sagoma "Caco maturo con il calice di foglie in testa, scialle viola, occhialini d'oro e bastone."
  colori "arancio caco, verde foglia, viola, oro"
  frase "Mangia, che sei tutto carta!"
end
actor tanpo "Tanpo" look=tanpo
  ruolo "Creatura: compagno da collezionare, mascotte delle avventure con creature."
  bio "Soffione di tarassaco che cammina su due radichette. Quando è felice o spaventato perde qualche seme, e da ogni seme nasce un altro Tanpo."
  carattere "Timido e affettuoso, segue chi gli fa ombra."
  sagoma "Palla di piumino bianco su uno stelo verde, foglie per braccia, un fiorellino giallo in testa."
  colori "bianco piumino, verde stelo, giallo fiore, ombra lilla"
  frase "Fuuu..."
end
doc mascotte "Le mascotte di HaikuOS" kind=lore
  Il mondo delle mascotte è il Foglio: un'enorme pagina di carta di riso dove ciò che viene scritto prende vita.
  Ogni creatura è nata da una parola, da una piega o da una goccia d'inchiostro.
  Un haiku è una poesia di tre righe (cinque, sette, cinque sillabe): poche parole, tutto l'essenziale. È lo spirito di HaikuOS e dei suoi personaggi.
  Per questo il protagonista è Fudino, un pennello vivente: un foglio e un pennello bastano per scrivere qualunque storia.
  Re Sgorbio, la macchia nata per errore, vuole coprire il Foglio d'inchiostro finché nessuno potrà più leggere.
  Fudino e Lumi viaggiano per rimettere a posto le poesie macchiate; Origa li sfida a ogni tappa; Tsubi porta i messaggi; Bento disegna le mappe; Ginka difende i villaggi; Furu insegna; Nonna Kaki sfama tutti; i Tanpo seguono chiunque sia gentile.
  Stile: corpi tondi, contorno a inchiostro, tre o quattro colori piatti, sagome che si riconoscono anche a 16 pixel.
  Pose pronte: fermo, cammina e corre in 4 direzioni, salta, esulta, ferito, kart (da dietro e di 3/4), ritratto con espressioni normale, felice, triste, arrabbiato.
  Nei dialoghi: say "Fudino:felice" "Ce l'abbiamo fatta!" sceglie l'espressione del ritratto.
end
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
    ("centro", r#"map {id} "Casa del tè" kind=edificio
  |##########
  |#===kk===#
  |#==dddd==#
  |#========#
  |#l======l#
  |#========#
  |####+#####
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
    // Circuito da corsa: mappa Mode 7 più la sua pista (partenza sul traguardo, giro orario).
    ("pista", r#"map {id} "Pista" kind=regione view=mode7
  |................................
  |....eeeeeeeeeeeeeeeeeeeeeeee....
  |...eeaaaaaaaaaaaaaaaaaaaaaaee...
  |..eeaaaaaaaaaaaa?aaaaaaaaaaaee..
  |.eeaaaaaaaaaaaaaaaaaaaaaaaaaaee.
  |.eaaaaaaaaaaaaaa?aaaaaaaaaaaaae.
  |.eaaaaaaaaaaaaaaaaaaaaaaaaaaaae.
  |.eaaaaaaaaeeeeeeeeeeeeaaaaaaaae.
  |.eaaaaaaaee..........eeaaaaaaae.
  |.eaaaaaaee.T..........eeaaaaaae.
  |.eaa?aaee.....T~~......eea>aaae.
  |.eaaa?aee......~~T.....eea>aaae.
  |.eaaaaaaee..........T.eeaaaaaae.
  |.eaaaaaaaee..........eeaaaaaaae.
  |.eaaaaaaaaeeeeeeeeeeeeaaaaaaaae.
  |.eaaaaaaaaaaaaaFaaaaaaaaaaaaaae.
  |.eaaaaaaaaaaaaaFaaaaaaaaaaaaaae.
  |.eeaaaaaaaaaaaaFaaaaaaaaaaaaaee.
  |..eeaaaaaaaaaaaFaaaaaaaaaaaaee..
  |...eeaaaaaaaaaaFaaaaaaaaaaaee...
  |....eeeeeeeeeeeeeeeeeeeeeeee....
  |................................
end
track {id} "Pista" map={id} laps=3 sky=giorno
  start 15 17 dir=270
  check 8 17
  check 4 10
  check 10 4
  check 22 4
  check 27 10
  check 22 17
end"#),
];

/// Database del preset di battaglia `mostri` (`game ... battle=mostri`): 10 elementi originali,
/// mosse con elemento e PP, cartigli e cure, 18 creature (oggetti del Foglio presi vita, disegnati a
/// parametri, più Tanpo che è una mascotte), due allenatori d'esempio.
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
skill botta "Spintarella" kind=physical mp=0 power=40 pp=35
skill graffio "Pennellata" kind=physical mp=0 power=45 pp=30
skill carica "Rincorsa" kind=physical mp=0 power=60 pp=20
skill scintilla "Favilla" kind=physical mp=0 power=40 element=brace pp=25 effect=brucia chance=10
skill vampata "Falò" kind=physical mp=0 power=70 element=brace pp=15 effect=brucia chance=20
skill spruzzo "Pioggerella" kind=physical mp=0 power=40 element=marea pp=25
skill ondata "Maretta" kind=physical mp=0 power=70 element=marea pp=15
skill frustata "Tralcio" kind=physical mp=0 power=45 element=linfa pp=25
skill polline "Ninnananna di polline" kind=physical mp=0 power=0 element=linfa pp=15 effect=sonno chance=70
skill radici "Radici profonde" kind=physical mp=0 power=70 element=linfa pp=15
skill rugiada "Rugiada" kind=heal mp=0 power=40 element=linfa pp=10
skill folata "Folata" kind=physical mp=0 power=40 element=vento pp=30
skill mulinello "Girandola" kind=physical mp=0 power=70 element=vento pp=15
skill sassata "Scheggia" kind=physical mp=0 power=45 element=pietra pp=25
skill frana "Smottamento" kind=physical mp=0 power=75 element=pietra pp=10
skill brezza "Fiato di brina" kind=physical mp=0 power=40 element=brina pp=25
skill cristalli "Ghiaccioli" kind=physical mp=0 power=70 element=brina pp=15
skill bagliore "Lucciolata" kind=physical mp=0 power=40 element=lume pp=25
skill raggio "Luce di lanterna" kind=physical mp=0 power=75 element=lume pp=10
skill morso_ombra "Morso d'ombra" kind=physical mp=0 power=45 element=ombra pp=25
skill incubo "Brutto sogno" kind=physical mp=0 power=0 element=ombra pp=15 effect=sonno chance=60
skill strillo "Tintinnio" kind=physical mp=0 power=40 element=eco pp=25
skill rimbombo "Rimbombo" kind=physical mp=0 power=70 element=eco pp=15
skill puntura "Spillo" kind=physical mp=0 power=40 element=spora pp=25 effect=veleno chance=30
skill spore "Nube di spore" kind=physical mp=0 power=0 element=spora pp=20 effect=veleno chance=85
item cartiglio "Cartiglio" kind=catch power=10 price=20 desc="Striscia di carta: ci scrivi il nome della creatura e lei ci entra."
item cartiglio_oro "Cartiglio d'oro" kind=catch power=20 price=60 desc="Carta dorata: cattura con il doppio delle probabilità."
item caco "Caco secco" kind=heal power=20 price=10 desc="Ricetta di Nonna Kaki. Cura 20 PV."
item te "Tè forte" kind=heal power=50 price=30 desc="Cura 50 PV."
item erba_amara "Erba amara" kind=cure power=0 price=10 desc="Toglie veleno, sonno e bruciature."
item inchiostro "Inchiostro fresco" kind=mana power=10 price=40 desc="Ridà 10 usi a ogni mossa."
item piuma "Piuma vivace" kind=revive power=50 price=60 desc="Rialza una creatura esausta."
creature cocciolo "Cocciolo" element=brace hp=39 atk=56 def=43 spd=65 evolve=fornace@14 learn=botta@1,graffio@3,scintilla@6,carica@11,vampata@16 catch=45 xp=62 body=blob color=#c8643a,#f2c9a0,#2a1a10 parts=bordo,fiamma desc="Vasetto di terracotta dimenticato vicino al forno del vasaio: dentro cova una brace che non si spegne mai."
creature fornace "Fornace" element=brace hp=58 atk=78 def=58 spd=80 learn=vampata@14 catch=45 xp=140 body=roccia color=#9c4a2c,#f2b27a,#2a1a10 parts=bordo,fiamma desc="Forno di mattoni che cammina. Cuoce il pane del villaggio e sbuffa scintille quando si arrabbia."
creature barchetto "Barchetto" element=marea hp=44 atk=48 def=62 spd=43 evolve=vascello@14 learn=botta@1,spruzzo@6,carica@11,ondata@16 catch=45 xp=63 body=barca color=#f4f0e6,#9ec4e8,#1d3a6e desc="Barchetta di carta lasciata al fiume da un bambino: ha imparato a nuotare da sola."
creature vascello "Vascello" element=marea hp=64 atk=68 def=80 spd=58 learn=ondata@14 catch=45 xp=142 body=barca color=#3c78c8,#dcebfa,#102040 parts=vela desc="Piegato e ripiegato dalla corrente, ora ha una vela: le onde che alza sembrano righe scritte."
creature bambolo "Bambolo" element=linfa hp=45 atk=49 def=49 spd=45 evolve=bambusone@14 learn=botta@1,frustata@5,polline@8,rugiada@12,radici@16 catch=45 xp=64 body=germoglio color=#8bbf4a,#e8d9a8,#203010 parts=foglia desc="Germoglio di bambù spuntato dopo la pioggia. Cresce di un dito ogni volta che qualcuno gli sorride."
creature bambusone "Bambusone" element=linfa hp=64 atk=64 def=70 spd=58 learn=radici@14 catch=45 xp=142 body=germoglio color=#4e8f3a,#d8c890,#1a2a10 parts=foglia,cresta desc="Le sue guaine sono dure come legno. Quando il vento lo piega, non si spezza."
creature ventolo "Ventolo" element=vento hp=40 atk=45 def=40 spd=56 evolve=ventaglione@12 learn=botta@1,folata@4,carica@12,mulinello@15 catch=200 xp=50 body=bird color=#2e5e8a,#f2e6c8,#e2452f parts=ali,coda desc="Le sue ali si aprono e si chiudono come ventagli di carta."
creature ventaglione "Ventaglione" element=vento hp=60 atk=62 def=55 spd=78 learn=mulinello@15 catch=90 xp=122 body=bird color=#1f3f6a,#f6e9c0,#ebb92a parts=ali,coda,cresta desc="Un colpo d'ala e i fogli volano via dalle scrivanie di tutta la valle."
creature ciottolo "Ciottolo" element=pietra hp=40 atk=70 def=90 spd=20 evolve=pietrone@16 learn=botta@1,sassata@5,frana@14 catch=180 xp=60 body=roccia color=#8d9a94,#c5cfc8,#202020 desc="Sasso di fiume levigato. Tiene il conto delle onde e non perde mai il segno."
creature pietrone "Pietrone" element=pietra hp=70 atk=95 def=110 spd=25 learn=frana@16 catch=90 xp=150 body=roccia color=#6a7670,#a9b5ae,#e2452f parts=foglia,spine desc="Sulla sua schiena cresce il muschio di cent'anni. Pesa quanto un carro carico."
creature brinello "Brinello" element=brina hp=50 atk=50 def=50 spd=60 learn=botta@1,brezza@5,cristalli@15 catch=120 xp=66 body=germoglio color=#a8d8f0,#ffffff,#1d3a5a parts=spine desc="Ghiacciolo caduto da una grondaia in una notte senza luna. Dove passa, le pozzanghere diventano specchi."
creature lucciolo "Lucciolo" element=lume hp=35 atk=45 def=40 spd=70 learn=botta@1,bagliore@4,raggio@16 catch=190 xp=54 body=bug color=#2d3a2e,#e8f070,#f2d040 parts=ali,antenne desc="Di notte i boschi brillano per i suoi sciami. Lumi dice che sono suoi cugini."
creature sgorbietto "Sgorbietto" element=ombra hp=45 atk=60 def=40 spd=72 learn=graffio@1,morso_ombra@5,incubo@9 catch=120 xp=68 body=blob color=#2e2045,#6a4e9a,#f5d547 parts=cresta desc="Goccia d'inchiostro scappata dal mantello di Re Sgorbio. Ruba le parole dai cartelli."
creature tintinno "Tintinno" element=eco hp=40 atk=50 def=40 spd=65 learn=botta@1,strillo@4,rimbombo@15 catch=170 xp=56 body=blob color=#bfe3ee,#ffffff,#1d3a5a parts=striscia desc="Campanella di vetro con un biglietto appeso: col vento suona la poesia scritta sopra."
creature muffolo "Muffolo" element=spora hp=50 atk=45 def=55 spd=30 learn=botta@1,puntura@4,spore@8 catch=190 xp=55 body=blob color=#f4e0c0,#6a4e9a,#3a2020 parts=cappello desc="Il cappello rilascia spore quando starnutisce."
creature spinello "Spinello" element=spora hp=45 atk=55 def=60 spd=40 learn=graffio@1,puntura@5 catch=160 xp=58 body=quad color=#8a5a2a,#e8d0a0,#202020 parts=spine desc="Riccio di castagna con le zampe: rotola giù dai pendii in autunno."
creature paguretto "Paguretto" element=marea hp=45 atk=65 def=75 spd=35 learn=graffio@1,spruzzo@5,ondata@15 catch=150 xp=62 body=bug color=#4aa59a,#e8f4e0,#202020 parts=guscio,chele,antenne desc="Si porta dietro una conchiglia di carta piegata e la cambia quando la sa a memoria."
creature tanpo "Tanpo" element=vento hp=48 atk=42 def=48 spd=62 learn=botta@1,folata@4,polline@7,mulinello@15 catch=90 xp=70 body=tanpo desc="Soffione di tarassaco su due radichette. Segue chi gli fa ombra; da ogni seme nasce un altro Tanpo."
trainer tito "Tito il pescatore" team=ventolo:4,paguretto:4 reward=60 look=marinaio lose="Il fiume mi aspetta."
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
        assert!(p.race.track("pista").is_some());
        assert!(crate::race::check(&p).is_empty(), "{:?}", crate::race::check(&p));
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
    fn mascots_bible() {
        let mut p = parse(&starter("Prova")).unwrap();
        merge(&mut p, MASCOTS).unwrap();
        let n = p.actors.iter().filter(|a| crate::mascots::get(&a.look).is_some()).count();
        assert_eq!(n, crate::mascots::MASCOTTE.len());
        for a in &p.actors {
            assert!(look(&a.look).is_some(), "{}", a.id);
        }
        assert!(p.docs.iter().any(|d| d.id == "mascotte" && d.kind == "lore"));
        let issues = crate::check::check(&p);
        assert!(issues.iter().all(|i| i.level != crate::check::Level::Error), "{issues:?}");
        assert_eq!(parse(&crate::format::write(&p)).unwrap(), p);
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
