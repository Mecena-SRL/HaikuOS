//! Valori standard dell'interfaccia, in un punto solo (docs/interfaccia-di-sistema.md §0).
//! Le app di sistema li leggono da qui: cambiarli cambia tutte, senza toccarle.
use crate::theme::Theme;

/// Distanza delle isole (barra laterale, ispettore) dai bordi del foglio, e angoli concentrici ai suoi.
pub const ISOLA: i32 = 6;
/// Colonna della barra laterale e dell'ispettore.
pub const LATO: i32 = 220;
pub const ISPETTORE: i32 = 280;
/// Il posto sotto non è mai più basso di così; `INTERO` = a tutta altezza.
pub const SOTTO_MIN: i32 = 120;
pub const INTERO: i32 = 4095;
/// Foglio più stretto di così: la barra laterale non sta a fianco (si apre sopra il contenuto, F9).
pub const LATO_MIN: i32 = 560;
/// Contenuto minimo che deve restare accanto all'ispettore.
pub const CONTENUTO_MIN: i32 = 320;
/// Margine del testo dentro l'isola (occhielli, fili) e della riga dal bordo dell'isola.
pub const MARGINE_TESTO: i32 = 14;
pub const MARGINE_RIGA: i32 = 6;
/// Spazio tra due righe d'elenco e tra gruppi (filo).
pub const SPAZIO_RIGHE: i32 = 2;
pub const FILO: i32 = 8;
/// Il segno nudo e la tessera dentro una riga.
pub const SEGNO_MARGINE: i32 = 8;

/// Premendo e spostandosi di 4 punti si comincia a portare (o a scegliere una zona), non prima.
pub fn mosso(dx: i32, dy: i32) -> bool {
    dx.abs().max(dy.abs()) >= 4
}

/// La barra laterale sta a fianco in un foglio largo `w`.
pub fn lato_a_fianco(w: i32) -> bool {
    w >= LATO_MIN
}
/// Riga d'elenco a una riga, a due righe, fitta.
pub fn riga(th: &Theme) -> i32 {
    th.row_h + 2
}
pub fn riga_doppia(th: &Theme) -> i32 {
    th.fs * 5 / 2 + 14
}
pub fn riga_fitta(th: &Theme) -> i32 {
    th.row_h
}

/// Ogni menu (tasto destro, isola dell'app, ☰, sottomenu, Apri con) è carta con la curva delle isole
/// (`Theme::radius`) e `MARGINE_MENU` di margine; righe `riga`; la voce sotto il puntatore è una
/// capsula di luce piena con le parole bianche.
pub const MARGINE_MENU: i32 = 6;

/// Scala dei testi (una per tutto il sistema): `corpo` è tutto ciò che si legge come contenuto o nome
/// (nome della finestra, testo della ricerca, nomi dei file, righe della barra laterale e dell'albero,
/// voci dei menu); `nota` è ciò che accompagna (occhielli, stati, seconde righe, tasti). Titoli di pagina
/// (`Theme::fs_title`) solo dentro il contenuto. Il nome è in grassetto, la parola dell'app e le note
/// in inchiostro 2 o 3.
pub fn corpo(th: &Theme) -> i32 {
    th.fs
}
pub fn nota(th: &Theme) -> i32 {
    th.fs_small
}

/// Curve (Ivan 21/12/2026): tutto ciò che sta su una riga (tasti, campi, selettori, caselle, voci scelte)
/// è una **capsula** (angolo = metà dell'altezza); i contenitori sono concentrici: foglio 20, isole e
/// menu 14 (`Theme::radius`), riquadri dentro le isole 8.
pub const CURVA_RIQUADRO: i32 = 8;
