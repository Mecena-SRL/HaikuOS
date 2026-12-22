/* Una pagina: tabelle, codice, e i tre numeri negli ultimi 24 byte. */
VERSION { LINUX_2.6 { global: __vdso_*; local: *; }; }
PHDRS { text PT_LOAD FILEHDR PHDRS FLAGS(5); dynamic PT_DYNAMIC FLAGS(4); }
SECTIONS {
    . = SIZEOF_HEADERS;
    .hash : { *(.hash) } :text
    .gnu.hash : { *(.gnu.hash) }
    .dynsym : { *(.dynsym) }
    .dynstr : { *(.dynstr) }
    .gnu.version : { *(.gnu.version) }
    .gnu.version_d : { *(.gnu.version_d) }
    .dynamic : { *(.dynamic) } :text :dynamic
    .text : { *(.text*) } :text
    . = 4096 - 24;
    .dati : { *(.dati) } :text
    /DISCARD/ : { *(.note*) *(.comment) *(.eh_frame*) *(.data*) *(.bss*) *(.got*) *(.plt*) *(.rela*) }
}
