; Un giochino di prova: modo 13h, sprite mosso con le frecce (INT 9 suo), orologio (INT 1Ch), un file letto e uno scritto.
; Rifare: nasm -f bin -o gioco.com gioco.asm
        org 0x100
        mov ax, 3D00h
        mov dx, nome
        int 21h
        jc fine
        mov bx, ax
        mov ah, 3Fh
        mov cx, 1
        mov dx, colore
        int 21h
        mov ah, 3Eh
        int 21h
        mov ax, 13h
        int 10h
        mov ax, 2509h
        mov dx, tasti
        int 21h
        mov ax, 251Ch
        mov dx, battito
        int 21h
        mov ax, 0A000h
        mov es, ax
giro:
        ; aspetta il ritorno verticale
        mov dx, 3DAh
.a:     in al, dx
        test al, 8
        jnz .a
.b:     in al, dx
        test al, 8
        jz .b
        xor di, di
        xor ax, ax
        mov cx, 32000
        rep stosw
        mov di, [posto]
        mov al, [colore]
        mov bx, 10
.riga:  mov cx, 10
        rep stosb
        add di, 310
        dec bx
        jnz .riga
        cmp byte [esci], 0
        je giro
        mov ah, 3Ch
        xor cx, cx
        mov dx, salva
        int 21h
        mov bx, ax
        mov ah, 40h
        mov cx, 4
        mov dx, posto
        int 21h
        mov ax, 3
        int 10h
        mov ah, 9
        mov dx, ciao
        int 21h
        mov ax, 4C07h
        int 21h
fine:   mov ax, 4C01h
        int 21h
tasti:
        push ax
        in al, 60h
        cmp al, 4Dh             ; destra
        jne .giu
        add word [cs:posto], 10
.giu:   cmp al, 50h
        jne .esc
        add word [cs:posto], 3200
.esc:   cmp al, 1
        jne .via
        mov byte [cs:esci], 1
.via:   mov al, 20h
        out 20h, al
        pop ax
        iret
battito:
        inc word [cs:battiti]
        iret
nome:   db "dati\colore.bin", 0
salva:  db "salva.dat", 0
ciao:   db "Ciao dal DOS$"
posto:  dw 32000
battiti: dw 0
colore: db 0
esci:   db 0
