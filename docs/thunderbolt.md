# Thunderbolt sui Mac

Stato: scritto per i MacBook Pro 13" del 2013 (Cactus Ridge e Falcon Ridge), **mai provato su un Mac vero**.

Sui Mac non è il firmware ma il sistema a fare da «connection manager». All'avvio, prima dei driver dei dischi
(`x86/kernel/src/tbolt.rs`, solo su Mac):

1. si parla col controller (NHI) sull'anello 0 (`tbolt/src/lib.rs`);
2. si riconoscono il router del Mac e ciò che gli è attaccato direttamente;
3. si scrivono i quattro passi del percorso PCIe e si accendono le due porte;
4. a ciò che compare si danno bus e indirizzi dentro quelli riservati dal firmware (`tbolt/src/pci.rs`).

Limiti: solo ciò che è collegato all'accensione; un solo livello di catena; nessun monitor (DisplayPort) né
Thunderbolt-to-Thunderbolt; non si sa se il firmware del Mac riserva bus e memoria quando parte un sistema non
Apple; il driver del dispositivo deve esistere (dischi AHCI e NVMe, xHCI, reti già supportate).

Prove: `cargo test` in `tbolt/`, con un controller e un albero PCI finti. Verificano la coerenza col formato
studiato in Linux (`drivers/thunderbolt`, solo studiato), non col silicio.
