/* Codice e costanti nelle prime 4 pagine (sola lettura), dati dalla quinta (non eseguibili):
   prima `.bss.app` (la pagina che il kernel legge), poi il resto. Gli zeri non stanno nel file.
   Se il codice supera 16 KB il collegamento fallisce. */
ENTRY(_start)
/* Segmenti separati: il .bss non finisce nel file anche se dopo c'è .data (GOT compreso). */
PHDRS { text PT_LOAD FLAGS(5); note PT_NOTE FLAGS(4); bss PT_LOAD FLAGS(6); data PT_LOAD FLAGS(6); }
SECTIONS {
    . = BASE;
    .text : { *(.text._start) *(.text .text.*) *(.rodata .rodata.*) } :text
    /* Permessi chiesti (manifest): li legge il kernel, l'utente li concede. */
    .note.haiku : { KEEP(*(.note.haiku)) } :text :note
    . = BASE + 0x4000;
    .bss (NOLOAD) : { *(.bss.app) *(.bss .bss.*) *(COMMON) } :bss
    .data : { *(.data .data.*) *(.got .got.*) } :data
    /DISCARD/ : { *(.eh_frame*) *(.comment) *(.note*) }
}
