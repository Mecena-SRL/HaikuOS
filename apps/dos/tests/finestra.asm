; Un programma di Windows 3.1 scritto a mano: intestazione NE, una finestra con testo, rettangolo e MessageBox.
; Esc la chiude ed esce con 5 più il numero riletto da P.INI e quello della libreria. Rifare: nasm -f bin -o finestra.exe finestra.asm
        bits 16
        db 'MZ'
        times 0x3c-2 db 0
        dd ne
        times 0x80-($-$$) db 0

ne:     db 'NE', 5, 1
        dw entries-ne, 2        ; tabella dei punti d'ingresso
        dd 0
        dw 0x0302               ; dati multipli, programma di Windows
        dw 2                    ; il segmento dei dati
        dw 1024, 4096           ; heap e pila
        dw start-code, 1        ; CS:IP
        dw 0, 2                 ; SS:SP
        dw 2, 6                 ; segmenti, moduli
        dw 0
        dw segments-ne, segments_end-ne, names-ne, modules-ne, names-ne
        dd 0
        dw 0, 4, 0              ; spostabili, allineamento di 16 byte, risorse
        db 2, 0
        dw 0, 0, 0, 0x030a
segments:
        dw (code-$$)/16, code_end-code, 0x0100, code_end-code
        dw (data-$$)/16, data_end-data, 0x0001, data_end-data
segments_end:
modules: dw k-names, u-names, g-names, d-names, l-names, m-names
names:  db 0
k:      db 6, 'KERNEL'
u:      db 4, 'USER'
g:      db 3, 'GDI'
d:      db 5, 'DDEML'
l:      db 8, 'LIBRERIA'
m:      db 8, 'MMSYSTEM'
entries: db 0

; Una chiamata a una funzione importata: la correzione mette l'indirizzo al posto di 0:FFFF.
%assign n 0
%macro api 2
        db 0x9a
%%p:    dw 0xffff, 0
%assign n n+1
%xdefine at_%[n] %%p-code
%xdefine mod_%[n] %1
%xdefine ord_%[n] %2
%endmacro

        align 16, db 0
code:
start:  api 1, 91               ; InitTask
        mov [instance-data], di
        push word 0
        api 1, 30               ; WaitEvent
        push di
        api 2, 5                ; InitApp
        mov ax, [instance-data]
        mov [class-data+10], ax
        push ds
        pop es
        mov word [class-data+2], wndproc-code
        mov [class-data+4], cs
        mov word [class-data+22], name-data
        mov [class-data+24], ds
        push ds
        push word class-data
        api 2, 57               ; RegisterClass
        push ds
        push word name-data
        push ds
        push word title-data
        push dword 0x00cf0000
        push word 100
        push word 80
        push word 360
        push word 200
        push word 0
        push word 0
        push word [instance-data]
        push dword 0
        api 2, 41               ; CreateWindow
        mov [hwnd-data], ax
        push ax
        push word 1
        api 2, 42               ; ShowWindow
        push word [hwnd-data]
        api 2, 124              ; UpdateWindow
        push ds                 ; un suono dalla memoria, aspettandone la fine
        push word wav-data
        push word 4
        api 6, 2                ; sndPlaySound
giro:   push ds
        push word msg-data
        push word 0
        push word 0
        push word 0
        api 2, 108              ; GetMessage
        test ax, ax
        jz fine
        push ds
        push word msg-data
        api 2, 113              ; TranslateMessage
        push ds
        push word msg-data
        api 2, 114              ; DispatchMessage
        jmp giro
fine:   push ds                 ; chiede un gruppo e un'icona al Program Manager (DDEML, XTYP_EXECUTE)
        push word dde-data
        push dword dde_end-dde
        push dword 1
        push dword 0
        push word 1
        push word 0x4050
        push dword 1000
        push dword 0
        api 4, 11               ; DdeClientTransaction
        push ds                 ; scrive P.INI, lo rilegge e aggiunge il numero al codice d'uscita
        push word sez-data
        push ds
        push word chiave-data
        push ds
        push word sette-data
        push ds
        push word ini-data
        api 1, 129              ; WritePrivateProfileString
        push ds
        push word sez-data
        push ds
        push word chiave-data
        push word 0
        push ds
        push word ini-data
        api 1, 127              ; GetPrivateProfileInt
        add al, [msg-data+4]
        push ax
        api 5, 1                ; LIBRERIA.1: rende quello che il suo LibMain ha messo nei suoi dati
        mov bx, ax
        pop ax
        add al, bl
        mov ah, 4Ch
        api 1, 102              ; DOS3Call

; hwnd [bp+14], msg [bp+12], wParam [bp+10], lParam [bp+6]
wndproc:
        push bp
        mov bp, sp
        mov ax, [bp+12]
        cmp ax, 0x0f
        je .paint
        cmp ax, 0x102
        je .char
        cmp ax, 2
        je .destroy
        push word [bp+14]
        push ax
        push word [bp+10]
        push dword [bp+6]
        api 2, 107              ; DefWindowProc
        jmp .via
.paint: push word [bp+14]
        push ds
        push word ps-data
        api 2, 39               ; BeginPaint
        mov [hdc-data], ax
        push ax
        push word 16
        push word 16
        push ds
        push word text-data
        push word text_end-text
        api 3, 33               ; TextOut
        push dword 0x0000ffff   ; giallo
        api 3, 66               ; CreateSolidBrush
        push word [hdc-data]
        push ax
        api 3, 45               ; SelectObject
        push word [hdc-data]
        push word 16
        push word 60
        push word 200
        push word 120
        api 3, 27               ; Rectangle
        push word [bp+14]
        push ds
        push word ps-data
        api 2, 40               ; EndPaint
        jmp .zero
.char:  cmp word [bp+10], 27
        je .esc
        push word 0
        push ds
        push word text-data
        push ds
        push word title-data
        push word 0
        api 2, 1                ; MessageBox
        jmp .zero
.esc:   push word [bp+14]
        api 2, 53               ; DestroyWindow
        jmp .zero
.destroy:
        push word 5
        api 2, 6                ; PostQuitMessage
.zero:  xor ax, ax
        xor dx, dx
.via:   pop bp
        retf 10
code_end:
        dw n
%assign i 1
%rep n
        db 3, 1
        dw at_%[i], mod_%[i], ord_%[i]
%assign i i+1
%endrep

        align 16, db 0
data:   times 16 db 0           ; il "task header"
instance: dw 0
hwnd:   dw 0
hdc:    dw 0
class:  dw 3
        dd 0
        dw 0, 0, 0, 0, 0, 0x100 ; il pennello bianco di serie
        dd 0, 0
name:   db 'Prova', 0
title:  db 'Finestra di prova', 0
text:   db 'Ciao da Windows 3.1'
text_end: db 0
sez:    db 'P', 0
chiave: db 'n', 0
sette:  db '7', 0
ini:    db 'P.INI', 0
dde:    db '[CreateGroup(Prove)][AddItem(C:\P\A.EXE -x,"Uno, due",,,,,C:\P)]', 0
dde_end:
wav:    db 'RIFF'
        dd 36+200
        db 'WAVEfmt '
        dd 16
        dw 1, 1
        dd 11025, 11025
        dw 1, 8
        db 'data'
        dd 200
        times 200 db 0xff
msg:    times 18 db 0
ps:     times 32 db 0
data_end:
