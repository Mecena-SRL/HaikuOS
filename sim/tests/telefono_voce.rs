//! Chiamate e SMS sul livello AT confinato del SIM7600: righe AT finte, eventi `Voce` tipizzati.

use haiku_alloc_sim::radio::RadioError;
use haiku_alloc_sim::sim7600::{AtPort, Sim7600, Voce};

#[derive(Default)]
struct Porta {
    rx: Vec<u8>,
    tx: Vec<u8>,
}

impl AtPort for Porta {
    fn write(&mut self, b: &[u8]) -> Result<(), RadioError> {
        self.tx.extend_from_slice(b);
        Ok(())
    }
    fn read(&mut self, buf: &mut [u8]) -> usize {
        // A pezzi di 5 byte: le righe arrivano spezzate.
        let n = 5.min(buf.len()).min(self.rx.len());
        buf[..n].copy_from_slice(&self.rx[..n]);
        self.rx.drain(..n);
        n
    }
}

fn modem() -> Sim7600<Porta> {
    Sim7600::new(Porta::default())
}

fn dice(m: &mut Sim7600<Porta>, s: &str) {
    m.port_mut().rx.extend_from_slice(s.as_bytes());
}

fn eventi(m: &mut Sim7600<Porta>) -> Vec<Voce> {
    std::iter::from_fn(|| m.poll_voce()).collect()
}

fn inviato(m: &mut Sim7600<Porta>) -> String {
    String::from_utf8(std::mem::take(&mut m.port_mut().tx)).unwrap()
}

#[test]
fn chiamata_in_uscita_e_chiusura() {
    let mut m = modem();
    m.dial(b"+393331234567").unwrap();
    assert_eq!(inviato(&mut m), "ATD+393331234567;\r");
    dice(&mut m, "\r\nOK\r\n\r\nVOICE CALL: BEGIN\r\n");
    assert_eq!(eventi(&mut m), vec![Voce::InCorso]);
    m.hangup().unwrap();
    assert_eq!(inviato(&mut m), "AT+CHUP\r");
    dice(&mut m, "\r\nVOICE CALL: END: 000012\r\n\r\nOK\r\n");
    assert_eq!(eventi(&mut m), vec![Voce::Fine]);
}

#[test]
fn numeri_non_validi_non_diventano_at() {
    let mut m = modem();
    for n in [&b""[..], b"123;ATH", b"12\r3", b"1+2", b"\"1\"", &[b'1'; 25]] {
        assert_eq!(m.dial(n), Err(RadioError::Transition));
        assert_eq!(m.send_sms(n, b"ciao"), Err(RadioError::Transition));
    }
    assert!(inviato(&mut m).is_empty());
    // Emergenza e codici di servizio passano.
    m.dial(b"112").unwrap();
    m.dial(b"*#06#").unwrap();
}

#[test]
fn chiamata_in_arrivo_risposta_e_occupato() {
    let mut m = modem();
    dice(&mut m, "\r\nRING\r\n\r\n+CLIP: \"+39021234\",145,,,,0\r\n\r\nRING\r\n\r\n+CLIP: \"+39021234\",145,,,,0\r\n");
    let e = eventi(&mut m);
    assert_eq!(e.len(), 1, "un solo squillo per chiamata");
    let Voce::Squillo(n) = e[0] else { panic!("{e:?}") };
    assert_eq!(n.as_bytes(), b"+39021234");
    m.answer().unwrap();
    assert_eq!(inviato(&mut m), "ATA\r");
    dice(&mut m, "\r\nVOICE CALL: BEGIN\r\n\r\nNO CARRIER\r\n");
    assert_eq!(eventi(&mut m), vec![Voce::InCorso, Voce::Fine]);
    // Nuova chiamata, numero nascosto: squilla di nuovo.
    dice(&mut m, "\r\nRING\r\n\r\n+CLIP: \"\",128,,,,1\r\n");
    let e = eventi(&mut m);
    assert!(matches!(e[..], [Voce::Squillo(n)] if n.as_bytes().is_empty()), "{e:?}");
}

#[test]
fn sms_in_uscita_col_prompt() {
    let mut m = modem();
    m.send_sms(b"+393331234567", b"Ciao da HaikuOS!").unwrap();
    assert_eq!(inviato(&mut m), "AT+CMGS=\"+393331234567\"\r");
    assert_eq!(m.send_sms(b"123", b"altro"), Err(RadioError::Full));
    // Prima del prompt nessun altro comando: diventerebbe testo dell'SMS.
    assert_eq!(m.dial(b"112"), Err(RadioError::Full));
    assert_eq!(m.gps(true), Err(RadioError::Full));
    dice(&mut m, "\r\n> ");
    assert!(eventi(&mut m).is_empty());
    assert_eq!(inviato(&mut m), "Ciao da HaikuOS!\u{1a}");
    dice(&mut m, "\r\n+CMGS: 42\r\n\r\nOK\r\n");
    assert_eq!(eventi(&mut m), vec![Voce::SmsInviato]);
    // Ora se ne può spedire un altro; un errore di rete diventa SmsFallito.
    m.send_sms(b"123", b"bis").unwrap();
    dice(&mut m, "\r\n> \r\n+CMS ERROR: 500\r\n");
    assert_eq!(eventi(&mut m), vec![Voce::SmsFallito]);
}

#[test]
fn testo_sms_non_puo_chiudere_il_comando() {
    let mut m = modem();
    for t in [&b""[..], b"ciao\x1a", b"a\rAT+CFUN=0", b"\x1b", &[b'a'; 161]] {
        assert_eq!(m.send_sms(b"123", t), Err(RadioError::Transition));
    }
    m.send_sms(b"123", &[b'a'; 160]).unwrap();
}

#[test]
fn sms_in_arrivo() {
    let mut m = modem();
    dice(&mut m, "\r\n+CMT: \"+393339876543\",,\"26/12/02,10:15:00+04\"\r\nCiao, ci sei?\r\n");
    let e = eventi(&mut m);
    let [Voce::Sms { da, testo }] = e[..] else { panic!("{e:?}") };
    assert_eq!(da.as_bytes(), b"+393339876543");
    assert_eq!(testo.as_bytes(), b"Ciao, ci sei?");
}

#[test]
fn connessione_dati_fino_a_ppp() {
    let mut m = modem();
    assert_eq!(m.dati(b"web\";ATH"), Err(RadioError::Transition));
    m.dati(b"ibox.tim.it").unwrap();
    assert_eq!(inviato(&mut m), "AT+CGDCONT=1,\"IP\",\"ibox.tim.it\"\r");
    dice(&mut m, "\r\nOK\r\n");
    assert!(eventi(&mut m).is_empty());
    assert_eq!(inviato(&mut m), "ATD*99#\r");
    dice(&mut m, "\r\nCONNECT 150000000\r\n");
    assert_eq!(eventi(&mut m), vec![Voce::Dati]);
    // Byte PPP sulla porta: non vengono letti come AT.
    dice(&mut m, "\r\nRING\r\n");
    assert!(eventi(&mut m).is_empty());
    m.port_mut().rx.clear();
    m.fine_dati();
    // Senza copertura: NO CARRIER chiude il tentativo, non una chiamata.
    m.dati(b"web").unwrap();
    dice(&mut m, "\r\nOK\r\n\r\nNO CARRIER\r\n");
    assert_eq!(eventi(&mut m), vec![Voce::DatiFallito]);
}

#[test]
fn gps_del_modulo() {
    let mut m = modem();
    m.gps(true).unwrap();
    assert_eq!(inviato(&mut m), "AT+CGPS=1;+CGPSINFO=2\r");
    dice(&mut m, "\r\n+CGPSINFO: ,,,,,,,,\r\n\r\n+CGPSINFO: 4527.588000,N,00911.130000,E,021226,140005.0,122.1,1.5,90.0\r\n");
    let e = eventi(&mut m);
    let [Voce::Posizione(f)] = e[..] else { panic!("{e:?}") };
    assert_eq!((f.lat_e7, f.lon_e7, f.quota_cm, f.velocita_cms), (454_598_000, 91_855_000, Some(12_210), Some(77)));
    m.gps(false).unwrap();
    assert_eq!(inviato(&mut m), "AT+CGPSINFO=0;+CGPS=0\r");
}

#[test]
fn reti_visibili() {
    let mut m = modem();
    m.operatori().unwrap();
    assert_eq!(inviato(&mut m), "AT+COPS=?\r");
    dice(&mut m, "\r\n+COPS: (2,\"TIM\",\"TIM\",\"22201\",7),(1,\"vodafone IT\",\"voda IT\",\"22210\",7),(3,\"Iliad\",\"Iliad\",\"22250\",2),,(0,1,2,3,4),(0,1,2)\r\n\r\nOK\r\n");
    let e: Vec<_> = eventi(&mut m)
        .into_iter()
        .map(|v| match v {
            Voce::Operatore { nome, codice, stato, tecnologia } => {
                (String::from_utf8_lossy(nome.as_bytes()).into_owned(), String::from_utf8_lossy(codice.as_bytes()).into_owned(), stato, tecnologia)
            }
            x => panic!("{x:?}"),
        })
        .collect();
    assert_eq!(
        e,
        vec![("TIM".into(), "22201".into(), 2, 7), ("vodafone IT".into(), "22210".into(), 1, 7), ("Iliad".into(), "22250".into(), 3, 2)]
    );
}

#[test]
fn audio_della_chiamata() {
    let mut m = modem();
    m.audio(true, 9).unwrap();
    assert_eq!(inviato(&mut m), "AT+CSDVC=3;+CLVL=5\r");
    m.audio(false, 2).unwrap();
    assert_eq!(inviato(&mut m), "AT+CSDVC=1;+CLVL=2\r");
    m.microfono_muto(true).unwrap();
    assert_eq!(inviato(&mut m), "AT+CMUT=1\r");
}
