use haiku_desk::fornitori::{aggiungi, Fornitore, Richiesta};

#[test]
fn il_primo_che_conosce_il_file_risponde_e_si_ferma() {
    static mut FERMATI: u32 = 0;
    aggiungi(Fornitore {
        avvia: |n, _| n.ends_with(".dwg").then_some(7),
        prendi: |_| Some(b"non e' un'immagine".to_vec()),
        // SAFETY: una prova sola, un thread.
        lascia: |id| unsafe { FERMATI = id },
    });
    assert!(Richiesta::nuova("nota.txt", b"").is_none());
    let r = Richiesta::nuova("casa.dwg", b"x").unwrap();
    // Risposta che non è un'immagine: niente anteprima, senza guasti.
    assert!(r.pronta().is_some_and(|b| b.is_none()));
    drop(r);
    // SAFETY: come sopra.
    assert_eq!(unsafe { *core::ptr::addr_of!(FERMATI) }, 7);
}
