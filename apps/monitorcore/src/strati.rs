//! Chi è chi nel sistema, detto in parole semplici: gli strati di `docs/architecture.md`, dall'hardware alle app, e i
//! pezzi di ognuno. I numeri li dà la lettura, qui ci sono solo i nomi e che cosa fanno.
use super::foto::{luogo, Tipo, LUOGO};
use haiku_testo::draw::{S_ARCHIVIO, S_CARTELLA, S_CHIAVE, S_COMANDI, S_CRUSCOTTO, S_ELENCO, S_FINESTRA, S_FUMETTO, S_GLOBO, S_INVIA, S_MEMORIA, S_PROCESSORE, S_SCHEDA, S_SCUDO, S_VASSOIO, S_WIFI};

/// Segni senza nome in `haiku_testo::draw` (`SEGNI` di `iso.rs`).
const S_VOLUME: u8 = 12;
const S_GALLERIA: u8 = 30;
const S_MUSICA: u8 = 31;

#[derive(Clone, Copy, PartialEq, Eq, Debug, PartialOrd, Ord)]
pub enum Strato {
    App,
    Servizi,
    Kernel,
    Micro,
    Hardware,
}

pub const STRATI: [Strato; 5] = [Strato::App, Strato::Servizi, Strato::Kernel, Strato::Micro, Strato::Hardware];

impl Strato {
    pub fn nome(self) -> &'static str {
        ["App", "Servizi", "Kernel", "Microkernel", "Hardware"][self as usize]
    }
    /// Accanto al nome, nella mappa.
    pub fn breve(self) -> &'static str {
        [
            "quello che usi, ognuna chiusa nel suo guscio",
            "lavori che il sistema fa per tutti",
            "l'unico che può dire sì o no",
            "un piccolo motore per ogni pezzo della macchina",
            "i pezzi veri del computer",
        ][self as usize]
    }
    pub fn spiega(self) -> &'static str {
        [
            "Ogni app vive in un guscio suo, un piccolo microkernel che la separa dalle altre: non vede la loro memoria e non tocca la macchina. Per ogni cosa chiede al kernel.",
            "Disegnare le finestre, tenere i file, parlare con la rete, mescolare i suoni: li fa il sistema una volta sola, così le app restano piccole.",
            "Il cuore del sistema, tenuto piccolo apposta. Fa solo quattro cose: conta, controlla i permessi, porta i messaggi, dà e toglie risorse. Non entra nel lavoro delle app.",
            "Uno per ogni pezzo della macchina, separati fra loro. Se uno si blocca il kernel lo riavvia e gli altri continuano a lavorare.",
            "Processore, memoria, scheda grafica, dischi, rete e suono. Li toccano solo i loro microkernel.",
        ][self as usize]
    }
}

/// Le colonne della mappa: ogni risorsa attraversa gli strati, dal servizio al pezzo di hardware.
pub const COLONNE: [&str; 6] = ["Processore", "Memoria", "Grafica", "Dischi", "Rete", "Suono"];
pub const C_CPU: u8 = 0;
pub const C_RAM: u8 = 1;
pub const C_GPU: u8 = 2;
pub const C_DISCO: u8 = 3;
pub const C_RETE: u8 = 4;
pub const C_SUONO: u8 = 5;
/// Fuori dalla mappa: sta solo negli elenchi.
pub const C_NO: u8 = 255;

pub struct Pezzo {
    pub strato: Strato,
    pub col: u8,
    /// Quella delle righe `srv` e `mk` della lettura.
    pub sigla: &'static str,
    pub nome: &'static str,
    pub segno: u8,
    pub breve: &'static str,
    pub spiega: &'static str,
}

const fn p(strato: Strato, col: u8, sigla: &'static str, nome: &'static str, segno: u8, breve: &'static str, spiega: &'static str) -> Pezzo {
    Pezzo { strato, col, sigla, nome, segno, breve, spiega }
}

use Strato::*;
pub const PEZZI: [Pezzo; 28] = [
    p(Servizi, C_CPU, "programmi", "Programmi", S_COMANDI, "Linux, Windows e Mac", "Fa girare i programmi nati per altri sistemi: traduce le loro richieste in quelle di HaikuOS, senza una macchina finta in mezzo. Ognuno resta chiuso nel suo guscio."),
    p(Servizi, C_NO, "ia", "Assistente", S_FUMETTO, "l'IA che gira qui dentro", "Il modello che risponde alle domande. Gira tutto su questo computer e niente esce. Prende memoria quando serve e la restituisce quando ha finito."),
    p(Servizi, C_RAM, "scrivania", "Scrivania", S_FINESTRA, "tiene insieme le finestre", "Decide dove stanno le finestre, legge mouse, tastiera e dita, mostra barre e avvisi e compone l'immagine finale. L'app dice che cosa mostrare, il resto lo fa lei: per questo si somigliano tutte."),
    p(Servizi, C_GPU, "grafica", "Libreria grafica", S_GALLERIA, "disegna per tutti", "Trasforma quel che un'app vuole mostrare (testi, forme, immagini, scene in 3D) in pixel, con la scheda grafica quando conviene e col processore quando basta. Un'app non disegna mai da sola: chiede qui."),
    p(Servizi, C_DISCO, "file", "File", S_CARTELLA, "tiene i tuoi documenti", "Il nostro file system, Kintsugi: scrive e rilegge i file, controlla che siano sani e tiene le versioni di prima."),
    p(Servizi, C_RETE, "rete", "Rete", S_GLOBO, "collega le app a Internet", "Trova gli indirizzi dei siti, tiene aperti i collegamenti e li cifra. Le app non toccano la scheda di rete: chiedono qui."),
    p(Servizi, C_SUONO, "suono", "Suono", S_MUSICA, "prepara i suoni di tutti", "Apre brani e voci, li decodifica, tiene il volume di ogni app e sa dove devono uscire. Quel che è pronto lo passa al microkernel dell'audio."),
    p(Servizi, C_NO, "messaggi", "Rete dei Messaggi", S_INVIA, "riceve anche a finestra chiusa", "Tiene il collegamento con i tuoi contatti di Messaggi e avvisa quando arriva qualcosa."),
    p(Servizi, C_NO, "vpn", "VPN", S_CHIAVE, "rete protetta", "Fa passare la rete dentro un canale cifrato verso il server che hai scelto."),
    p(Servizi, C_NO, "nas", "Condivisione dei file", S_ARCHIVIO, "le cartelle per gli altri", "Mostra agli altri computer di casa le cartelle che hai deciso di condividere."),
    p(Servizi, C_NO, "aggiorna", "Aggiornamenti", S_SCUDO, "controlla se c'è una versione nuova", "Una volta al giorno chiede se è uscita una versione nuova, ne controlla la firma e la prepara."),
    p(Servizi, C_NO, "usb", "Chiavette e dispositivi", S_VASSOIO, "si accorge di quel che colleghi", "Riconosce chiavette, telefoni e fotocamere appena li colleghi e ne mostra i file."),
    p(Kernel, 0, "conti", "Conti", S_ELENCO, "sa quanto usa ognuno", "Il registro di quanto processore, grafica e memoria ha ogni app. Una parte, fino a un decimo, non la dà mai a nessuno: così il computer risponde sempre."),
    p(Kernel, 1, "permessi", "Permessi", S_SCUDO, "decide chi può fare cosa", "Ogni richiesta viene confrontata con una regola scritta. Se la regola non c'è, la risposta è no. Vale per i file, la rete, il microfono, la posizione."),
    p(Kernel, 2, "posta", "Messaggi", S_INVIA, "porta le richieste", "Le app non si toccano fra loro. Scrivono messaggi corti e il kernel li porta al posto giusto, controllando da chi arrivano."),
    p(Kernel, 3, "quote", "Quote", S_CRUSCOTTO, "dà e toglie risorse", "Un'app parte con il minimo. Se chiede di più e ce n'è, il kernel gliene dà; quando smette di usarla se la riprende. Così un'app impazzita non blocca le altre."),
    p(Micro, C_CPU, "cpu", "Processori", S_PROCESSORE, "sceglie il core per ogni lavoro", "Uno per ogni processore. Sa quali core sono veloci e quali risparmiano, sposta i lavori mentre girano e tiene spenti i core che non servono."),
    p(Micro, C_RAM, "mem", "Memoria", S_MEMORIA, "RAM, scheda grafica e disco insieme", "Quando la RAM si riempie comprime quel che non usi, poi lo mette nella memoria libera della scheda grafica e solo alla fine sul disco. Per ora lavora dentro il kernel."),
    p(Micro, C_GPU, "gpu", "Grafica", S_SCHEDA, "parla con la scheda grafica", "Prende disegni e calcoli e li divide fra le schede che ci sono. Se una si blocca la mette da parte, e intanto disegna il processore."),
    p(Micro, C_DISCO, "disco", "Dischi", S_ARCHIVIO, "legge e scrive i blocchi", "Parla con i dischi interni e con le chiavette. Riceve in prestito solo il pezzo di memoria su cui lavorare, e solo per quel lavoro."),
    p(Micro, C_RETE, "rete", "Rete", S_WIFI, "manda e riceve i pacchetti", "Parla con la scheda di rete. Se i core bastano ne ha uno tutto suo, così scaricare non rallenta il resto."),
    p(Micro, C_SUONO, "audio", "Audio", S_VOLUME, "fa suonare la scheda", "Mille volte al secondo mescola i suoni pronti e li consegna alla scheda, sempre in tempo, anche quando il computer è occupato."),
    p(Micro, C_NO, "driver", "Driver dei produttori", S_SCUDO, "chiusi in una stanza a parte", "I driver che esistono solo chiusi, fatti dai produttori, girano fuori dal kernel: vedono solo la loro scheda, e se si rompono non cade niente altro."),
    p(Hardware, C_CPU, "cpu", "Processore", S_PROCESSORE, "fa i calcoli", "Il cervello. I core sono lavoratori affiancati: più sono, più cose si fanno nello stesso momento."),
    p(Hardware, C_RAM, "ram", "Memoria", S_MEMORIA, "tiene quel che è aperto", "Il tavolo di lavoro: qui sta tutto ciò che è aperto adesso. È velocissima e si svuota quando spegni."),
    p(Hardware, C_GPU, "gpu", "Scheda grafica", S_SCHEDA, "disegna", "Fa migliaia di calcoli semplici tutti insieme: finestre, giochi, video, e anche i conti dell'IA."),
    p(Hardware, C_DISCO, "disco", "Disco", S_ARCHIVIO, "conserva i file", "Conserva tutto anche a computer spento. È più lento della memoria, per questo si legge il meno possibile."),
    p(Hardware, C_RETE, "rete", "Scheda di rete", S_WIFI, "parla con il mondo", "Il cavo o il Wi-Fi che ti collega alla rete di casa e a Internet."),
];

/// La scheda audio non ha numeri suoi: sta solo sulla mappa.
pub const AUDIO: Pezzo = p(Hardware, C_SUONO, "audio", "Scheda audio", S_VOLUME, "suona", "Trasforma i numeri in suono per casse e cuffie, e il microfono in numeri.");

/// I pezzi di uno strato (l'ultimo è la scheda audio).
pub fn di(s: Strato) -> impl Iterator<Item = &'static Pezzo> {
    PEZZI.iter().chain([&AUDIO]).filter(move |p| p.strato == s)
}

/// Il luogo dei conti di un pezzo; i quattro del kernel ne hanno uno solo.
pub fn luogo_di(z: &Pezzo) -> Option<usize> {
    let t = match z.strato {
        Servizi => Tipo::Srv,
        Micro => Tipo::Mk,
        Kernel => return Some(luogo::KERNEL),
        _ => return None,
    };
    LUOGO.iter().position(|l| *l == (t, z.sigla))
}

/// Il pezzo che lavora in un luogo: nessuno per il codice dell'app e per il kernel.
pub fn del_luogo(l: usize) -> Option<&'static Pezzo> {
    let s = match LUOGO.get(l)?.0 {
        Tipo::Srv => Servizi,
        Tipo::Mk => Micro,
        _ => return None,
    };
    pezzo(s, LUOGO[l].1)
}

pub fn pezzo(s: Strato, sigla: &str) -> Option<&'static Pezzo> {
    di(s).find(|p| p.sigla == sigla)
}
