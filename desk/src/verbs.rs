//! Elenco dei verbi (Carta e luce, fase 2): una riga di spiegazione e i sinonimi di ogni voce di menu.
//! Una sola fonte per Cerca, aiuto «Che cos'è?», menu e lettore di schermo (docs/carta-e-luce.md §4).
//! Chiave: l'etichetta italiana senza «…»; se manca, la prima parola (verbi generici come «Apri»).

/// (voce, spiegazione, sinonimi separati da spazi), in ordine alfabetico (lo controlla il test).
const VERBS: &[(&str, &str, &str)] = &[
    ("Abbassa volume", "Abbassa l'audio", "volume meno silenzio"),
    ("Affianca", "Mette la finestra su metà schermo", "tiling metà lato dividi"),
    ("Aggiungi", "Aggiunge un elemento", "nuovo inserisci crea"),
    ("Alza volume", "Alza l'audio", "volume più forte"),
    ("Annulla", "Torna indietro di un passo", "undo indietro"),
    ("Anteprima rapida", "Mostra il file senza aprirlo", "guarda vedi spazio"),
    ("Apri", "Apre l'elemento scelto con l'app adatta", "avvia lancia esegui open"),
    ("Apri il terminale qui", "Apre il terminale in questa cartella", "console shell comandi"),
    ("Avanti", "Va al passo seguente", "successivo forward"),
    ("Avvisi e calendario", "Mostra gli avvisi arrivati e il mese", "notifiche centro calendario"),
    ("Barra laterale", "Mostra o nasconde i luoghi e gli elenchi a sinistra", "lato sidebar pannello"),
    ("Blocca schermo", "Chiede la password per tornare al lavoro", "lock blocca pausa"),
    ("Cambia persona", "Torna all'accesso per entrare come un'altra persona", "utente account persona esci logout"),
    ("Cambia sfondo", "Sceglie l'immagine del tavolo", "sfondo wallpaper immagine scrivania"),
    ("Cancella il contenuto", "Svuota le celle scelte; Annulla le riporta", "svuota elimina togli delete clear"),
    ("Cattura", "Fotografa o registra lo schermo, una finestra o una zona", "screenshot istantanea schermata stamp registra video"),
    ("Cerca", "Cerca per nome o nel contenuto", "trova filtra find"),
    ("Cerca un comando", "Trova un comando per nome e lo esegue", "comandi azioni palette esegui"),
    ("Cestino", "Mette nel Cestino ciò che hai scelto; si può riprendere", "elimina cancella butta"),
    ("Che cos'è?", "Spiega l'elemento su cui fai clic", "aiuto help spiega cosa guida"),
    ("Chiudi", "Chiude la finestra o la scheda", "close"),
    ("Chiudi questa metà", "Resta un foglio solo, con l'altra metà", "dividi unisci"),
    ("Compatta", "Mostra tanti file in poco spazio", "elenco colonne"),
    ("Comprimi", "Mette i file scelti in un archivio ZIP accanto a loro", "zip archivio comprimi impacchetta"),
    ("Contrasto alto", "Testo e bordi più netti, per vedere meglio", "accessibilità contrasto vista leggibile"),
    ("Copia", "Copia la scelta negli appunti", "copy appunti"),
    ("Corsivo", "Inclina il testo", "italic"),
    ("Dettagli", "Mostra i file in righe, con data e misura", "elenco tabella righe"),
    ("Dividi", "Affianca due viste nella stessa finestra", "split riquadri affianca"),
    ("Dividi in due", "Due metà nello stesso foglio: due punti di un documento, o due documenti", "split riquadri affianca accanto confronta"),
    ("Dividi la vista", "Mostra due cartelle affiancate, per spostare i file da una all'altra", "doppia split riquadri"),
    ("Duplica", "Fa una copia accanto all'originale", "copia clona"),
    ("Elimina", "Toglie per sempre", "cancella rimuovi delete"),
    ("Esci", "Chiude l'app e tutte le sue finestre", "termina quit"),
    ("Esegui", "Fa partire il programma e mostra sotto che cosa scrive", "run avvia lancia javascript console debug"),
    ("Esporta", "Salva una copia in un altro formato", "converti salva come"),
    ("Estrai qui", "Tira fuori il contenuto dell'archivio accanto a lui", "decomprimi zip archivio unzip"),
    ("Foglio dei tasti", "Elenca i tasti del sistema; una voce si può scegliere", "scorciatoie shortcut tastiera aiuto"),
    ("Grassetto", "Rende il testo più marcato", "bold neretto"),
    ("Icone", "Mostra i file grandi, con la loro figura", "griglia miniature"),
    ("Imposta come sfondo", "Mette la foto sul tavolo, al posto dello sfondo", "sfondo wallpaper scrivania foto"),
    ("Impostazioni di sistema", "Apre le Impostazioni", "preferenze opzioni configura settings"),
    ("Incolla", "Inserisce ciò che è negli appunti", "paste appunti"),
    ("Indice", "App, fogli recenti e comandi, con la ricerca", "applicazioni programmi app avvio start menu"),
    ("Indietro", "Torna al passo precedente", "back"),
    ("Informazioni", "Mostra i dettagli", "info proprietà dettagli"),
    ("Ingrandisci", "Rende più grande", "zoom più"),
    ("Ingrandisci miniature", "Miniature più grandi", "zoom più"),
    ("Invia a", "Manda una copia in un altro posto", "condividi manda copia share"),
    ("Ispettore", "Mostra o nasconde l'aspetto e i dettagli di ciò che hai scelto", "aspetto dettagli pannello inspector"),
    ("Lente: allontana", "Riduce l'ingrandimento dello schermo", "lente zoom meno accessibilità"),
    ("Lente: avvicina", "Ingrandisce lo schermo attorno al puntatore", "lente zoom ingrandisci accessibilità vista"),
    ("Lettore di schermo", "Dice cosa ha il fuoco: voci, fogli, scelte; per ora anche come sottotitolo", "accessibilità narratore voce cieco ipovedente sottotitoli"),
    ("Massimizza", "Allarga la finestra a tutto il tavolo", "ingrandisci zoom"),
    ("Modifica", "Cambia quello che c'è scritto", "edit cambia correggi"),
    ("Modifica la cella", "Scrive nella cella con il cursore nel testo", "edit cambia F2"),
    ("Mostra i file nascosti", "Mostra anche i file che iniziano con il punto", "nascosti punto hidden"),
    ("Mostra nella cartella", "Apre File dove si trova il documento", "trova posizione cartella file"),
    ("Mostra tutte le finestre", "Mostra le finestre dell'app", "finestre panoramica"),
    ("Nascondi", "Toglie l'app dalla vista senza chiuderla", "riduci minimizza"),
    ("Nuova", "Crea un elemento nuovo", "crea aggiungi new"),
    ("Nuova scheda", "Apre una pagina accanto alle altre, nella stessa finestra", "tab linguetta"),
    ("Nuovo", "Crea un elemento nuovo", "crea aggiungi new"),
    ("Nuovo foglio", "Apre un foglio vuoto, che si salva da solo in Documenti", "nuovo documento crea new"),
    ("Oggi", "Torna al giorno di oggi", "adesso data giorno"),
    ("Ordina", "Cambia l'ordine degli elementi", "ordinamento sort"),
    ("Orizzonte con le frecce", "Porta la scelta sull'Orizzonte: frecce per muoversi, Invio apre, Esc torna", "barra applicazioni taskbar tastiera dock tessere"),
    ("Pannello rapido", "Volume, luce, rete, Silenzio e i comandi veloci", "centro controllo impostazioni rapide"),
    ("Pannello sotto", "Apre un'isola sotto l'opera; si tira dal bordo per farla più alta", "terminale console basso"),
    ("Predefiniti", "Rimette le scelte com'erano all'inizio", "ripristina reset"),
    ("Preferito", "Lo tiene in cima, sempre a portata di mano", "stella segnalibro"),
    ("Presenta", "Mostra a tutto schermo; con un altro schermo le note restano qui", "presentazione slide proietta note"),
    ("Proprietà", "Mostra i dettagli", "info informazioni"),
    ("Punto di sosta", "Il programma si ferma a questa riga, e se ne guardano i valori", "breakpoint ferma debug pausa"),
    ("Riavvia", "Spegne e riaccende il computer", "reboot restart"),
    ("Ricarica", "Scarica di nuovo la pagina", "aggiorna reload refresh"),
    ("Riduci", "Posa la finestra sull'Orizzonte", "minimizza nascondi"),
    ("Riduci miniature", "Miniature più piccole", "zoom meno"),
    ("Riempi", "Copia la prima cella nelle altre scelte, coi riferimenti spostati", "copia giù destra serie fill"),
    ("Rinomina", "Cambia il nome", "nome rename"),
    ("Ripeti", "Rifà ciò che hai annullato", "redo rifai"),
    ("Ripristina", "Rimette com'era", "recupera restore"),
    ("Rispondi", "Scrive a chi ti ha scritto, con sotto il suo messaggio", "reply risposta"),
    ("Ruota", "Gira l'immagine", "gira rotate"),
    ("Salta", "Va avanti senza scegliere; si può fare dopo", "dopo ignora"),
    ("Salva", "Salva il documento", "registra save memorizza"),
    ("Schermo intero", "Occupa tutto lo schermo", "fullscreen"),
    ("Scrivi", "Comincia un messaggio nuovo", "componi nuovo messaggio"),
    ("Seleziona tutto", "Sceglie tutti gli elementi", "tutto select"),
    ("Separa dal fascicolo", "Toglie il foglio dal fascicolo e lo rimette da solo", "stacca scheda linguetta separa"),
    ("Sigilla una versione", "Fissa com'è ora il documento: dal glifo si torna a questa versione", "salva versione istantanea save snapshot"),
    ("Somma", "Somma i numeri sopra o a sinistra, come in un foglio di calcolo", "totale automatica sum autosum sigma"),
    ("Sospendi", "Il computer dorme e riprende da dov'era", "sleep standby dormi"),
    ("Spegni", "Spegne il computer", "arresta shutdown"),
    ("Sposta", "Sposta gli elementi scelti", "muovi trasferisci"),
    ("Sposta nel Cestino", "Mette nel Cestino; si può ripristinare", "elimina cancella butta togli rimuovi delete"),
    ("Sposta sulla scrivania successiva", "Porta la finestra sul tavolo seguente", "tavolo spazio"),
    ("Svuota il Cestino", "Elimina per sempre ciò che è nel Cestino", "elimina cancella pulisci"),
    ("Taglia", "Toglie la scelta e la mette negli appunti", "cut sposta"),
    ("Tavoli", "Mostra tutti i tavoli e le loro finestre", "scrivanie spazi panoramica desktop virtuali"),
    ("Tavolo successivo", "Porta il foglio sul tavolo seguente", "sposta tavolo spazio scrivania"),
    ("Termina", "Chiude subito il foglio, senza Annulla", "forza chiudi uccidi kill bloccata"),
    ("Terminale", "Mostra il terminale nella cartella", "console shell comandi"),
    ("Togli", "Toglie dall'elenco", "rimuovi"),
    ("Trova", "Cerca un testo nella pagina e lo mostra", "cerca find testo"),
    ("Trova nella pagina", "Cerca una parola in questa pagina", "cerca find testo"),
    ("Un foglio solo", "Toglie la divisione e lascia la metà dove si scrive", "dividi unisci metà split"),
    ("Una metà accanto all'altra", "Le due metà fianco a fianco", "dividi verticale colonne split"),
    ("Una metà sotto l'altra", "Le due metà una sopra l'altra", "dividi orizzontale righe split"),
    ("Unisci al foglio dietro", "Fa un fascicolo con il foglio che sta dietro", "fascicolo schede unisci raggruppa"),
    ("Uscita forzata dalle applicazioni", "Chiude un'app che non risponde", "forza termina bloccata kill"),
    ("Vassoio degli appunti", "Le ultime cose copiate: una scelta si incolla", "appunti clipboard cronologia incolla copiati"),
    ("Versioni", "Com'era il documento, che cosa è cambiato, e come tornare lì", "cronologia storia prima history time machine"),
    ("Zoom", "Allarga la finestra", "ingrandisci massimizza"),
    ("Zoom avanti", "Ingrandisce la vista", "ingrandisci più"),
    ("Zoom indietro", "Rimpicciolisce la vista", "riduci meno"),
];

/// Nessun verbo nell'elenco (e nessuna direzione nella rosa).
pub const NONE: u8 = u8::MAX;

/// Verbi del sistema (§4) e loro posto fisso nel menu di un oggetto, come in Windows 11: 0 «Apri» in
/// cima e in grassetto; 1-6 nella fila di segni sopra la lista (Taglia, Copia, Incolla, Rinomina,
/// Invia a, Sposta nel Cestino); 7 «Togli» e 8 «Informazioni» in fondo.
pub fn dir(label: &str) -> u8 {
    match label.trim_end_matches('…') {
        "Apri" | "Nuova finestra" => 0,
        "Taglia" => 1,
        "Copia" => 2,
        "Incolla" => 3,
        "Rinomina" => 4,
        "Invia a" => 5,
        "Sposta nel Cestino" => 6,
        "Chiudi" | "Togli dai Luoghi" | "Togli dall'Orizzonte" => 7,
        "Informazioni" | "Proprietà" => 8,
        _ => NONE,
    }
}

/// Indice del verbo per l'etichetta (prima intera, poi la prima parola).
pub fn find(label: &str) -> u8 {
    let l = label.trim_end_matches('…');
    let at = |k: &str| VERBS.binary_search_by(|v| v.0.cmp(k)).ok();
    at(l).or_else(|| at(l.split(' ').next()?)).map_or(NONE, |i| i as u8)
}

/// Il nome del verbo nell'elenco, in italiano: la chiave della sua figura (`figure.rs`).
pub fn nome(v: u8) -> &'static str {
    VERBS.get(v as usize).map_or("", |e| e.0)
}

/// Spiegazione e sinonimi del verbo (vuoti se non c'è).
pub fn of(v: u8) -> (&'static str, &'static str) {
    VERBS.get(v as usize).map_or(("", ""), |e| (e.1, e.2))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ordinati_e_trovati() {
        assert!(VERBS.windows(2).all(|w| w[0].0 < w[1].0), "VERBS in ordine alfabetico");
        assert!(VERBS.len() < NONE as usize);
        assert_eq!(of(find("Rinomina…")).0, "Cambia il nome");
        assert_eq!(of(find("Apri con Anteprima")).0, of(find("Apri")).0);
        assert_eq!(of(find("Riduci miniature")).0, "Miniature più piccole");
        assert_eq!(find("Casa"), NONE);
        assert_eq!((dir("Proprietà"), dir("Rinomina…"), dir("Apri con Anteprima"), dir("Copia nell'altra vista")), (8, 4, NONE, NONE));
    }
}
