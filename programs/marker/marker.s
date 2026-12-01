# Programma di prova: scrive 0x42 nell'ultimo byte della sua pagina e torna.
# Caricato a 0x00400000 dal caricatore ELF, eseguito dal kernel dopo la paginazione.
.section .text
.global _start
_start:
    movb $0x42, 0x400ff0
    ret
