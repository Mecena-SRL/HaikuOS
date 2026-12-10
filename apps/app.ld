/* Comune a tutte le app (PIE, base 0: il kernel sceglie a caso dove metterle, ASLR).
   Codice e costanti nelle prime 4 pagine (sola lettura), dati dalla quinta (non eseguibili):
   prima `.bss.app` (la pagina che il kernel legge), poi il resto. Gli zeri non stanno nel file.
   Se il codice supera 16 KB il collegamento fallisce. */
ENTRY(_start)
/* Segmenti separati: il .bss non finisce nel file anche se dopo c'è .data (GOT compreso). */
PHDRS { text PT_LOAD FLAGS(5); note PT_NOTE FLAGS(4); dyn PT_DYNAMIC FLAGS(6); bss PT_LOAD FLAGS(6); data PT_LOAD FLAGS(6); }
SECTIONS {
    . = 0;
    .text : { *(.text._start) *(.text .text.*) *(.rodata .rodata.*) } :text
    /* PIE: rilocazioni (le applica il kernel a indirizzo casuale) e tabelle dinamiche. */
    .rela.dyn : { *(.rela.dyn) } :text
    .dynsym : { *(.dynsym) } :text
    .gnu.hash : { *(.gnu.hash) } :text
    .hash : { *(.hash) } :text
    .dynstr : { *(.dynstr) } :text
    /* Permessi chiesti (manifest): li legge il kernel, l'utente li concede. */
    .note.haiku : { KEEP(*(.note.haiku)) } :text :note
    . = 0x4000;
    .bss (NOLOAD) : { *(.bss.app) *(.bss .bss.*) *(COMMON) } :bss
    .data : { *(.data .data.*) *(.got .got.*) } :data
    .dynamic : { *(.dynamic) } :data :dyn
    /DISCARD/ : { *(.eh_frame*) *(.comment) *(.note*) }
}
