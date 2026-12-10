/* Un solo segmento R+X nella pagina del codice dell'app (0x8000000000). */
ENTRY(_start)
PHDRS { text PT_LOAD FLAGS(5); }
SECTIONS { . = 0x8000000000; .text : { *(.text*) *(.rodata*) } :text /DISCARD/ : { *(.note*) *(.comment) } }
