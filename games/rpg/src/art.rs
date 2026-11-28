//! Sagome disegnate a mano: 50 mostri (`ART`), 10 personaggi (`HEROES`), 15 NPC (`PEOPLE`).
//! Griglia 12x12. Legenda: `.` vuoto, `#` contorno, `o` corpo, `l` luce, `d` ombra,
//! `e` occhio, `w` bianco (denti, carta, riflessi). `no_std`.

pub const SIZE: usize = 12;

pub static ART: [[&str; SIZE]; 50] = [
    // 0 FLAMEL: lucertola di fiamma.
    ["....#..#....", "...#lo#ol#..", "..#lloooo#..", "..#ooeooe#..", ".#oooooooo#.", ".#oooooooo#.", "..#oooooo#..", "...#oddo#...", "....#oo#....", "...#o..o#...", "..#dd..dd#..", "............"],
    // 1 AQUO: goccia d'acqua con onde.
    ["....####....", "...#oooo#...", "..#oowwoo#..", "..#ooeoeoo#.", ".#oooooooo#.", ".#oooooooo#.", "..#oooooo#..", "...#oooo#...", "..#o.oo.o#..", "..##....##..", "............", "............"],
    // 2 LEAFO: germoglio con foglie.
    ["..#.....#...", ".#l#...#lo#.", "#lo#.#oo#...", "#oo##oo#....", ".#oooooo#...", "..#oeooe#...", "..#oooo#....", "...#oo#.....", "....#o#.....", "....#o#.....", "...#oo#.....", "............"],
    // 3 RATTO: topo con orecchie e coda.
    ["..#.....#...", ".#o#...#o#..", ".#ooo###oo#.", "#oooooooooo#", "#ooeoooeoo#.", "#oooooooooo#", ".#oooooooo#.", "..#oooooo##.", "...#dddd#..#", "..#.....#..#", ".........##.", "............"],
    // 4 GRANOX: rinoceronte di pietra con corno.
    ["......#.....", ".....#o#....", "....#ooo#...", "..##oooooo#.", ".#oooooeoo#.", "#oooooooooo#", "#oooddddooo#", ".#oooooooo#.", "..#o#..#o#..", "..#d#..#d#..", "............", "............"],
    // 5 PIUMAL: uccellino con piume gialle.
    ["......##....", ".....#ll#...", "....#lloo#..", "...#oooeo#..", "..#oooooo#..", ".#oooooooo#.", "#oooooooooo#", "..#oo.oo##..", "...#o...#...", "..#.#.#.....", "..#....#....", "............"],
    // 6 FORBIZ: granchio con chele a forbice.
    ["#.........#.", "##.......##.", "#o#.....#o#.", "#oo#####oo#.", ".#oooooooo#.", "..#oeooeo#..", "..#oooooo#..", ".#ooooooo#..", ".##.ooo.##..", "....#o#.....", "...#dd#.....", "............"],
    // 7 TOCCAN: tucano col becco grande.
    ["...#########", "..#ooooo#www", "..#oeoo#wwww", ".#oooooo#ww#", ".#oooooooo#.", ".#dddddddd#.", "..#oooooo#..", "..#oooooo#..", "...#o..o#...", "...#d..d#...", "..##....##..", "............"],
    // 8 ROCCIO: masso tondo con crepe.
    ["....######..", "..##oooooo#.", ".#ooodooooo#", "#ooooo#oooo#", "#oooooooooo#", "#oooddoooooo", "#oooooooooo#", "#oo#oooooooo", ".#oooooodd#.", "..#dddddd#..", "............", "............"],
    // 9 CARTOLA: cappello di carta.
    ["...######...", "...#wwww#...", "...#wwww#...", "...#wwww#...", "############", "#wwwwwwwwwww", "..#ooeoeoo#.", "..#ooooooo#.", "...#oooo#...", "..#dddddd#..", "............", "............"],
    // 10 SPINARO: cactus di spinaci con spine.
    ["...#..#..#..", "..#.#.#.#...", "...#oo#oo#..", "#.#oooooo#.#", "..#oooooo#..", "..#oeoeoo#..", "..#oooooo#..", "..#oooooo#..", "...#oooo#...", "...#oooo#...", "....#dd#....", "............"],
    // 11 MACIGNA: massi a cristalli, grigio scuro.
    ["...#.##.#...", "..#oo#oo#...", ".#oooooooo#.", "#oodooooo#..", "#oooooooooo#", "#oooddooooo#", "#ooooooooo#.", ".#oooddooo#.", "..#oooooo#..", "...#dddd#...", "............", "............"],
    // 12 FOGLINO: fogliolina con due occhi.
    ["......#.....", ".....#ll#...", "....#lloo#..", "...#llooo#..", "..#oloooo#..", "..#oeoooo#..", "..#ooooooo#.", "...#oooooo#.", "....#oooo#..", ".....#oo#...", "......##....", "............"],
    // 13 LAMINA: lama di metallo a scatto.
    ["..........##", ".........#wo", "........#wo#", ".......#wo#.", "......#wo#..", ".....#wo#...", "....#wo#....", "...#oo#.....", "..#oo#......", "#oo#........", "##..........", "............"],
    // 14 PIETRIGNO: sasso tondo con occhi.
    ["....####....", "..##oooo##..", ".#ooooooo#..", "#oooeooeoo#.", "#oooooooooo#", "#ooooooooo#.", "#oodddddoo#.", ".#ooooooo#..", "..##ooo##...", "....####....", "............", "............"],
    // 15 FOGLIOBLU: foglia azzurra con nervatura.
    ["........#...", ".......#o#..", "......#ll#..", ".....#llo#..", "....#lloo#..", "...#llooo#..", "..#lloooo#..", ".#oooeoooo#.", "#ooooooooo#.", "#oooooooo#..", ".#oooo##....", "..##........"],
    // 16 FORCIOLO: coleottero con pinze.
    ["#.........#.", "##.#####.##.", "#o#ooooo#o#.", ".#oooooooo#.", "..#oeooeo#..", "..#oooooo#..", "..#oooooo#..", "...#dddd#...", "...#o..o#...", "..#d....d#..", "............", "............"],
    // 17 SABBIONE: mucchio di sabbia con occhi.
    ["............", "....####....", "..##oooo##..", ".#ooooooo#..", "#ooeoooeoo#.", "#oooooooooo#", "#ooooddooo#.", "#ooooooooo##", "##ooooooooo#", ".##dddddd##.", "............", "............"],
    // 18 CARTELLA: cartella con linguetta.
    ["...#####....", "..#wwwww#...", ".#wwwwwww#..", "############", "#wwwwwwwwwww", "#wwwwwwwwwww", "#ooeoooooo#.", "#oooooooooo#", "#oooooooooo#", "#ddddddddddd", "############", "............"],
    // 19 FORBICINO: forbicina giovane con due lame.
    ["#..........#", "##........##", ".##......##.", "..##....##..", "...##..##...", "....####....", "....#oo#....", "...#oooo#...", "..#oeooeo#..", "..#oooooo#..", "...#dddd#...", "............"],
    // 20 MASSO: macigno quadrato.
    ["............", "..##########", ".#oooooooo#.", ".#oodoooooo#", ".#oooooeoo#.", ".#oooooooo#.", ".#oodddooo#.", ".#oooooooo#.", ".#oooddooo#.", ".##########.", "............", "............"],
    // 21 STRAPPO: foglio strappato.
    ["..##..#####.", ".#wwwwwww#..", ".#wwwwww#...", "#wwwwwwww#..", "#wwwweewww#.", "#wwwwwwwww#.", "#wwwwwww#...", "#wwwwww#....", "#wwwww#.....", "#wwww#......", ".###........", "............"],
    // 22 FIAMMOTTO: falena di fuoco.
    ["#.........#.", "##.......##.", "#oo#.#.#oo#.", "#ooo#o#ooo#.", ".#ooooooo#..", "..#oeoeo#...", "...#ooo#....", "..#ooooo#...", ".#ooooooo#..", "#oo.....oo#.", "##.......##.", "............"],
    // 23 BRACIONE: brace di carbone con fiamme.
    ["...#.#.#....", "..#l#l#l#...", "..#lloool#..", ".#oooooooo#.", "#oodooooo#..", "#ooeoeoooo#.", "#oooooooooo#", ".#oooddooo#.", "..#oooooo#..", "...#dddd#...", "............", "............"],
    // 24 PAGINELLA: pagina con gufo.
    ["..##....##..", ".#ww#..#ww#.", ".#wwwwwwww#.", "#wweewwweew#", "#wwwwwwwwww#", "#wwwwwwwwww#", "#wwwwoowwww#", ".#wwwwwwww#.", "..#wwwwww#..", "..#wwwwww#..", "...######...", "............"],
    // 25 TENAGLIA: pinza gialla.
    ["#...#..#....", "#.#.#..#.#..", "##.##..##.#.", "..#oo##oo#..", "...#oooo#...", "....#oo#....", "...#oooo#...", "..#oeooeo#..", "..#oooooo#..", "...#oooo#...", "....#dd#....", "............"],
    // 26 CUOIOSO: bestiola di cuoio con cucitura.
    ["..##....##..", ".#oo#..#oo#.", "#oooo##oooo#", "#ooeooooeoo#", "#oooooooooo#", "#o.o.o.o.oo#", "#oooooooooo#", ".#oooooooo#.", "..#oooooo#..", "..#d.dd.d#..", "............", "............"],
    // 27 PAPIRO: rotolo di papiro.
    ["............", "..#########.", ".#wwwwwwww#.", "#wwwwwwwwww#", "##########ww", "#wwwwwwwww##", "#wwweewwwww#", "#wwwwwwwww#.", "#wwwwwwwww#.", "##########..", "............", "............"],
    // 28 CORNIOLA: piccolo corno d'osso.
    ["...#....#...", "..#o#..#o#..", "..#oo##oo#..", "...#oooooo#.", "..#ooeoeoo#.", "..#oooooooo#", "..#oooooo#..", "...#oooo#...", "....#oo#....", "....#dd#....", "............", "............"],
    // 29 SCOGLIO: scoglio con onde.
    ["....####....", "..##oooo##..", ".#ooodooo#..", "#ooooooooo##", "#oeooooooooo", "#oooooooooo#", "#ooddooooo#.", "##oooooooo##", ".#ww.ww.ww#.", "############", "............", "............"],
    // 30 VELINA: fantasma di velo.
    ["....####....", "...#wwww#...", "..#wwwwww#..", ".#wweewwee#.", ".#wwwwwwww#.", ".#wwwwwwww#.", ".#wwwwwwww#.", "..#wwwwww#..", "..#wwwwww#..", ".#ww.ww.ww#.", "............", "............"],
    // 31 LAMIERA: lamiera piegata.
    ["............", "#####.#####.", "#wwww#wwww#.", "#wwwwwwwwww#", "#ddd#ddd#ddd", "#oo#oo#oo#oo", "#ooeoo#ooeo#", "#oo#oo#oo#oo", "#ooooooooo#.", "#####.#####.", "............", "............"],
    // 32 MOLARE: dente con radici.
    ["...######...", "..#wwwwww#..", ".#wwwwwwww#.", ".#wwewwewww#", ".#wwwwwwww#.", "..#wwwwww#..", "..#wwwwww#..", "...#wwww#...", "...#w..w#...", "..#ww..ww#..", "..##....##..", "............"],
    // 33 QUADERNO: quaderno a spirale.
    ["#.#.#.#.#.#.", "###########.", "#wwwwwwwww#.", "#wwwwwwwww#.", "#wweewwwwww#", "#wwwwwwwwww#", "#wwwwwwwwww#", "#wwwwwwwwww#", "#wwwwwwwwww#", "###########.", "............", "............"],
    // 34 FORCIONE: pinze grandi e forti.
    ["##..........", "#o##.....##.", "#oo#####oo##", "#ooooooooooo", "#oooeooeoooo", "#oooooooooo#", "#oooooooooo#", ".#oooooooo#.", "..#oooooo#..", "...#dddd#...", "............", "............"],
    // 35 ARDESIO: lastra d'ardesia.
    ["............", "############", "#ddddddddddd", "#oooooooooo#", "#ooeoooooeo#", "#oooooooooo#", "#oooodddooo#", "#oooooooooo#", "#ddddddddddd", "############", "............", "............"],
    // 36 SEGATURA: mucchio di trucioli.
    ["............", "...##.##....", "..#ww#ww#...", ".#wwwwwwwww#", "#wweewwwewwo", "#wwwwwwwwwwo", "#wwwwwwwwwwo", ".#wwwwwwwwo#", "..#oooooooo#", "...#oooooo#.", "....######..", "............"],
    // 37 TRAPANO: trapano con punta.
    ["......#.....", ".....#o#....", "....#oo#....", "...#dddd#...", "..#ooooooo#.", "..#ooeoeoo#.", "..#oooooo#..", "...#oooo#...", "....#oo#....", ".....##.....", "......#.....", "............"],
    // 38 DOLMEN: arco di pietra.
    ["............", ".####....###", "#oooo##oooo#", "#oooo##oooo#", "#oodo##odoo#", "#oooo##oooo#", "#oooo##oooo#", "#oeoo##ooeo#", "#oooo##oooo#", "############", "............", "............"],
    // 39 STAMPA: stampante con foglio.
    ["...#wwww#...", "...#wwww#...", "##########..", "#ooooooooo#.", "#ooeoooooo#.", "#oooooooooo#", "#ddddddddd#.", "#oooooooooo#", "##########..", "..#wwwwww#..", "............", "............"],
    // 40 CESOIO: cesoie aperte.
    ["#...........", "##...#.#...#", "#o#...#o#..#", ".#o....#o#.#", "..#o...#o#..", "...#oooo#...", "...#oeoo#...", "..#oooooo#..", "..#oooooo#..", "..#ddddd#...", "............", "............"],
    // 41 MENHIR: pietra alta a menhir.
    ["....####....", "...#oooo#...", "...#ooooo#..", "..#ooodoo#..", "..#oooooo#..", "..#oeoooo#..", "..#ooooddo#.", "...#oooooo#.", "...#ooooo#..", "..#oooooo#..", ".##########.", "............"],
    // 42 BOZZA: foglio di bozza con cancellature.
    ["............", "..##########", "..#wwwwwwww#", "..#wwwwwwww#", "..#wwwwwwww#", "..#wwwwwwdd#", "..#wwwwwwww#", "..#wwwwwwww#", "..#wwwwwwwd#", "..##########", "............", "............"],
    // 43 SCALPELLO: scalpello di pietra.
    ["..........##", ".........#wo", "........#wo#", ".......#wo#.", "......#wo#..", ".....#oo#...", "....#oo#....", "...#oo#.....", "..#dd#......", "..#d#.......", ".#..........", "............"],
    // 44 LITOSFERA: sfera di roccia.
    ["...######...", "..#oooooo#..", ".#oooddooo#.", "#ooddooooo##", "#oooooooooo#", "#oooooddooo#", "#oooooooooo#", ".#ooddoooo#.", "..#oooooo#..", "...######...", "............", "............"],
    // 45 FOGLIAN: foglia di quercia.
    ["..#..#......", ".#o#.#o#....", "#oo#.#oo#...", "#ooo#oooo#..", ".#ooooooo#..", "..#ooeooo#..", "..#oooooo#..", "...#oooo#...", "...#oooo#...", "....#oo#....", ".....##.....", "............"],
    // 46 PENNELLO: pennello con setole.
    ["...........#", "..........#o", ".........#oo", "........#oo#", ".......#oo#.", "......#oo#..", ".....#ll#...", "....#lwl#...", "...#lwwl#...", "..#llll#....", "..#dd#......", "............"],
    // 47 SPADONE: lama larga a forbice.
    ["......##....", ".....#ww#...", "....#ww#....", "...#ww#.....", "..#ww#......", ".#ww#.......", "##ww#.......", "#oo#........", "#ooo#.......", "#.dd#.......", "#...........", "............"],
    // 48 CRISTALLO: cristallo a diamante.
    [".....##.....", "....#ww#....", "...#wlwl#...", "..#wlwlwl#..", ".#wlwlwlwl#.", "#wlwlwlwlwl#", ".#wlwlwlwl#.", "..#wlwlwl#..", "...#wlwl#...", "....#dd#....", "............", "............"],
    // 49 GUFOCARTA: gufo di carta.
    ["#.........#.", "##.#####.##.", "#ww#wwwww#ww", "#wwwwwwwwwww", "#wweewwwewww", "#wwwwwwwwwww", "#wwwwwwwwww#", "..#wwwwwww#.", "..#wwwwwww#.", "...#dddd#...", "............", "............"],
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_sprite_is_12_by_12_and_uses_known_glyphs() {
        for (i, sp) in ART.iter().enumerate() {
            for row in sp.iter() {
                assert_eq!(row.len(), SIZE, "mostro {i}: riga {row:?}");
                assert!(row.bytes().all(|b| b"#.oldew".contains(&b)), "mostro {i}: {row:?}");
            }
        }
    }
}
