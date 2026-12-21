//! App telefono, messaggi e rubrica di HaikuOS (prototipo host, schermo piccolo).
//! Moduli: `telephony` (astrazione del modem), `phone` (stato e logica),
//! `layout` (geometria touch 480x800). Vedi `docs/phone.md`.

pub mod at;
pub mod draw;
pub mod layout;
pub use haiku_phonecore::{contacts, phone, telephony};
pub mod ui;

pub use phone::{CallState, Phone, PhoneError, Sms};
pub use telephony::{Event, Modem, ModemError, SimModem};
pub use ui::Ui;
