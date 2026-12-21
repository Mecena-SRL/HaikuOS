# Avvio delle app: ISA nativa e CPU ospite

Il selettore Rust `no_std` in `mk/src/cpu_runtime.rs` separa la scelta
dell'esecuzione dal manifesto dei permessi e dalle quote di
[`AppLayer`](app-sandbox.md). Non alloca e non è un interprete.

1. Un pacchetto HaikuOS ha una versione di ABI, un manifesto di sandbox e una o
   più immagini ordinate per preferenza. Ogni immagine dichiara ISA e
   istruzioni richieste. La prima variante nativa compatibile vince sempre,
   anche se è elencata dopo una variante per un'altra ISA.
2. Se manca un percorso nativo compatibile, il selettore prova un backend
   ospite registrato dal sistema che copra sia il profilo richiesto in
   ingresso sia quello disponibile sull'host. Non lo può registrare l'app.
   Senza un backend adatto, restituisce un errore esplicito.
3. Entrambi i percorsi devono usare lo stesso manifesto per
   `Sandboxes::launch`. Il backend ospite non riceve accesso diretto
   alle risorse dell'host; le chiamate devono attraversare gli stessi
   controlli di autorizzazione, quota e memoria. Il selettore non alloca
   risorse né scavalca il caricatore.

I profili distinguono AMD64, i686, ARM64 e ARMv7. Un profilo nativo va
pubblicato solo quando sia la CPU sia il kernel (loader e stato CPU
abilitato) lo supportano. Per esempio, un bit CPUID non garantisce da solo
che AVX sia utilizzabile. Un host AMD64 non implica un percorso i686 già
disponibile. Il firmware e il boot restano indipendenti da questa ABI.

**Limite attuale:** questa è la politica comune, non una nuova compatibilità
binaria. I loader x86-64/ARM64 esistenti non vengono sostituiti; il selettore
non è ancora collegato ai loro punti di avvio, non valida i segmenti ELF e
non c'è un motore ospite qui. Il loader dovrà verificare formato, ISA,
permessi delle pagine e ingresso; una dichiarazione delle estensioni non
è una prova che il codice non ne usi altre.

Primo collaudo dopo l'integrazione: lo stesso ELF di `Ciao` ARM64 sul
percorso nativo ARM64 e su quello ospite AMD64, stesso risultato,
stessi permessi e restituzione delle risorse al termine. I test
`cargo test -p haiku-mk --test cpu_runtime` coprono oggi selezione,
errori e parità dei controlli di sandbox nel percorso simulato.
