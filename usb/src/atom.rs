//! Catalogo degli atomi di protocollo (docs/atomic-protocols.md, §2).
//! Un atomo fa una sola cosa e dichiara cosa richiede e cosa fornisce. Il compositore
//! (`compose`) li incatena; un piano vale solo se ogni richiesta trova chi la fornisce.

/// Capacità: ciò che un atomo fornisce e un altro richiede.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cap {
    // Tubi (dai trasporti).
    Control,
    BulkIn,
    BulkOut,
    IntIn,
    IntOut,
    IsoIn,
    IsoOut,
    // Fatti dichiarati dai descrittori.
    HidDescriptor,
    BootProtocol,
    CdcUnion,
    // Funzioni (dalle classi).
    Keys,
    Pointer,
    HidReports,
    ScsiTransport,
    Blocks,
    Serial,
    HubPorts,
    AudioStream,
    VideoStream,
    Printing,
    IppHttp,
    Images,
    AdbLink,
    RawPipes,
}

impl Cap {
    pub fn name(&self) -> &'static str {
        match self {
            Cap::Control => "tubo di controllo",
            Cap::BulkIn => "bulk IN",
            Cap::BulkOut => "bulk OUT",
            Cap::IntIn => "interrupt IN",
            Cap::IntOut => "interrupt OUT",
            Cap::IsoIn => "isocrono IN",
            Cap::IsoOut => "isocrono OUT",
            Cap::HidDescriptor => "descrittore HID",
            Cap::BootProtocol => "protocollo boot",
            Cap::CdcUnion => "unione CDC",
            Cap::Keys => "tasti",
            Cap::Pointer => "puntatore",
            Cap::HidReports => "report HID",
            Cap::ScsiTransport => "trasporto SCSI",
            Cap::Blocks => "blocchi",
            Cap::Serial => "seriale",
            Cap::HubPorts => "porte di hub",
            Cap::AudioStream => "flusso audio",
            Cap::VideoStream => "flusso video",
            Cap::Printing => "stampa",
            Cap::IppHttp => "IPP su HTTP",
            Cap::Images => "immagini e oggetti",
            Cap::AdbLink => "collegamento ADB",
            Cap::RawPipes => "tubi grezzi",
        }
    }
}

/// Livello dell'atomo: dal filo al significato.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layer {
    Transport,
    Descriptor,
    Class,
    Protocol,
    Raw,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AtomId {
    // Trasporti, uno per tipo e direzione.
    Control,
    BulkIn,
    BulkOut,
    InterruptIn,
    InterruptOut,
    IsoIn,
    IsoOut,
    // Fatti letti nei descrittori.
    HidDesc,
    BootSubclass,
    CdcUnionDesc,
    // Classi.
    HidBootKeyboard,
    HidBootMouse,
    HidReport,
    MscBot,
    Uas,
    Scsi,
    CdcAcm,
    Hub,
    Audio,
    Video,
    // Riconosciuti qui, formati nei crate `print`, `ptp`, `adb` (docs/peripheral-classes.md).
    Printer,
    IppUsb,
    Ptp,
    Adb,
    // Classe sconosciuta o vendor: endpoint e descrittori, nessun significato.
    Raw,
}

pub struct Atom {
    pub id: AtomId,
    pub name: &'static str,
    pub layer: Layer,
    pub requires: &'static [Cap],
    pub provides: &'static [Cap],
    /// Solo riconosciuto: si descrive, non si attiva (es. audio senza trasporto isocrono pronto).
    pub recognize_only: bool,
}

use AtomId as A;
use Cap as C;
use Layer as L;

const fn atom(id: AtomId, name: &'static str, layer: Layer, requires: &'static [Cap], provides: &'static [Cap]) -> Atom {
    Atom { id, name, layer, requires, provides, recognize_only: false }
}

pub static CATALOG: [Atom; 25] = [
    atom(A::Control, "controllo", L::Transport, &[], &[C::Control]),
    atom(A::BulkIn, "bulk-in", L::Transport, &[C::Control], &[C::BulkIn]),
    atom(A::BulkOut, "bulk-out", L::Transport, &[C::Control], &[C::BulkOut]),
    atom(A::InterruptIn, "interrupt-in", L::Transport, &[C::Control], &[C::IntIn]),
    atom(A::InterruptOut, "interrupt-out", L::Transport, &[C::Control], &[C::IntOut]),
    atom(A::IsoIn, "isocrono-in", L::Transport, &[C::Control], &[C::IsoIn]),
    atom(A::IsoOut, "isocrono-out", L::Transport, &[C::Control], &[C::IsoOut]),
    atom(A::HidDesc, "descrittore-hid", L::Descriptor, &[], &[C::HidDescriptor]),
    atom(A::BootSubclass, "sottoclasse-boot", L::Descriptor, &[], &[C::BootProtocol]),
    atom(A::CdcUnionDesc, "unione-cdc", L::Descriptor, &[], &[C::CdcUnion]),
    atom(A::HidBootKeyboard, "hid-tastiera-boot", L::Class, &[C::Control, C::IntIn, C::BootProtocol], &[C::Keys]),
    atom(A::HidBootMouse, "hid-mouse-boot", L::Class, &[C::Control, C::IntIn, C::BootProtocol], &[C::Pointer]),
    atom(A::HidReport, "hid-report", L::Class, &[C::Control, C::IntIn, C::HidDescriptor], &[C::HidReports]),
    atom(A::MscBot, "msc-bulk-only", L::Class, &[C::Control, C::BulkIn, C::BulkOut], &[C::ScsiTransport]),
    atom(A::Uas, "uas", L::Class, &[C::Control, C::BulkIn, C::BulkOut], &[C::ScsiTransport]),
    atom(A::Scsi, "scsi", L::Protocol, &[C::ScsiTransport], &[C::Blocks]),
    atom(A::CdcAcm, "cdc-acm", L::Class, &[C::Control, C::CdcUnion, C::BulkIn, C::BulkOut], &[C::Serial]),
    atom(A::Hub, "hub", L::Class, &[C::Control, C::IntIn], &[C::HubPorts]),
    Atom { id: A::Audio, name: "audio", layer: L::Class, requires: &[C::Control], provides: &[C::AudioStream], recognize_only: true },
    atom(A::Video, "video-uvc", L::Class, &[C::Control, C::IsoIn], &[C::VideoStream]),
    // Il canale di ritorno manca nelle stampanti unidirezionali (protocollo 1): basta bulk OUT.
    atom(A::Printer, "stampante", L::Class, &[C::Control, C::BulkOut], &[C::Printing]),
    atom(A::IppUsb, "ipp-usb", L::Class, &[C::Control, C::BulkIn, C::BulkOut], &[C::IppHttp]),
    atom(A::Ptp, "ptp", L::Class, &[C::Control, C::BulkIn, C::BulkOut], &[C::Images]),
    atom(A::Adb, "adb", L::Class, &[C::Control, C::BulkIn, C::BulkOut], &[C::AdbLink]),
    atom(A::Raw, "grezzo", L::Raw, &[C::Control], &[C::RawPipes]),
];

pub fn get(id: AtomId) -> &'static Atom {
    // Il catalogo copre ogni AtomId (verificato dal test).
    CATALOG.iter().find(|a| a.id == id).unwrap_or(&CATALOG[CATALOG.len() - 1])
}

/// Atomo di trasporto per un endpoint.
pub fn transport(e: &crate::desc::Endpoint) -> AtomId {
    use crate::desc::Transfer;
    match (e.transfer(), e.is_in()) {
        (Transfer::Bulk, true) => A::BulkIn,
        (Transfer::Bulk, false) => A::BulkOut,
        (Transfer::Interrupt, true) => A::InterruptIn,
        (Transfer::Interrupt, false) => A::InterruptOut,
        (Transfer::Isochronous, true) => A::IsoIn,
        (Transfer::Isochronous, false) => A::IsoOut,
        (Transfer::Control, _) => A::Control,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalogo_completo_e_coerente() {
        let all = [
            A::Control, A::BulkIn, A::BulkOut, A::InterruptIn, A::InterruptOut, A::IsoIn, A::IsoOut, A::HidDesc,
            A::BootSubclass, A::CdcUnionDesc, A::HidBootKeyboard, A::HidBootMouse, A::HidReport, A::MscBot, A::Uas, A::Scsi,
            A::CdcAcm, A::Hub, A::Audio, A::Video, A::Printer, A::IppUsb, A::Ptp, A::Adb, A::Raw,
        ];
        assert_eq!(all.len(), CATALOG.len());
        for id in all {
            assert_eq!(get(id).id, id);
        }
        // Ogni capacità richiesta è fornita da almeno un atomo del catalogo.
        for a in CATALOG.iter() {
            for r in a.requires {
                assert!(CATALOG.iter().any(|b| b.provides.contains(r)), "{} richiede {:?}", a.name, r);
            }
        }
    }
}
