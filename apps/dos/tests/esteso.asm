; Entra in modo protetto col DPMI, prende un blocco oltre il megabyte, ci calcola 2x2 col coprocessore e esce con 4.
; Rifare: nasm -f bin -o esteso.com esteso.asm
        org 0x100
        mov ax, 1687h
        int 2Fh
        mov [ingresso], di
        mov [ingresso+2], es
        push cs
        pop es
        xor ax, ax
        call far [ingresso]
        jc male
        mov ax, 501h            ; 64 KB: indirizzo in BX:CX
        mov bx, 1
        xor cx, cx
        int 31h
        jc male
        push bx
        push cx
        xor ax, ax              ; un descrittore
        mov cx, 1
        int 31h
        mov bx, ax
        pop dx
        pop cx
        mov ax, 7               ; base
        int 31h
        mov ax, 8               ; limite 64 KB
        xor cx, cx
        mov dx, 0FFFFh
        int 31h
        mov es, bx
        fld1
        fld1
        faddp st1, st0
        fmul st0, st0
        fistp word [es:10]
        mov dl, [es:10]
        add dl, '0'
        mov ah, 2
        int 21h
        mov al, [es:10]
        mov ah, 4Ch
        int 21h
male:   mov ax, 4C01h
        int 21h
ingresso: dd 0
