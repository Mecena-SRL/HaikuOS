; Loader Multiboot2 per la ISO: GRUB carica questo ELF e il kernel come modulo.
; Copia il kernel a 0x100000, scrive le info grafiche a 0x600 (formato di fb.rs),
; copia l'eventuale modulo firmware "nvfw" (solo ISO di prova nv-ce) a FW_DST con info a 0x630,
; attiva paging identità (1 GB + 3..4 GB per il framebuffer) e long mode, salta al kernel.
; CPU senza long mode ma con PAE, NX e SSE2: copia il modulo "kernel32" e salta in modo protetto.
bits 32

FW_DST equ 0x03000000                              ; firmware a 48 MB (mem.rs non lo dà all'allocatore)
FW_MAX equ 0x00800000                              ; 8 MB, come in mem.rs
IN_DST equ 0x06400000                              ; archivio d'installazione a 100 MB (tra framebuffer e heap grande)
IN_MAX equ 0x01800000

section .text
align 8
mb2_start:
    dd 0xE85250D6                                  ; magic Multiboot2
    dd 0                                           ; architettura i386
    dd mb2_end - mb2_start
    dd -(0xE85250D6 + 0 + (mb2_end - mb2_start))
    align 8
    dw 5, 1                                        ; framebuffer (opzionale): richiesta 1920x1080x32 (GRUB 2.12 ignora gfxpayload con 0,0,0)
    dd 20
    dd 1920, 1080, 32
    align 8
    dw 0, 0                                        ; fine tag
    dd 8
mb2_end:

global _start
_start:
    cli
    mov esp, 0x90000
    push ebx                                       ; ebx = info Multiboot, la CPUID lo sovrascrive
    ; Controllo CPU: CPUID presente, SSE2; poi long mode, oppure PAE + NX (kernel i686).
    pushfd
    pop eax
    mov ecx, eax
    xor eax, 1 << 21                               ; il bit ID deve poter cambiare
    push eax
    popfd
    pushfd
    pop eax
    push ecx
    popfd
    xor eax, ecx
    jz nocpu
    mov eax, 0x80000000
    cpuid
    cmp eax, 0x80000001                            ; foglia estesa massima
    jb nocpu
    mov eax, 1
    cpuid
    test edx, 1 << 26                              ; SSE2
    jz nocpu
    mov esi, edx
    mov eax, 0x80000001
    cpuid
    test edx, 1 << 29                              ; LM
    jnz .cpu_ok
    test edx, 1 << 20                              ; NX
    jz nocpu
    test esi, 1 << 6                               ; PAE
    jz nocpu
    mov byte [mode32], 1
.cpu_ok:
    pop ebx
    mov esi, ebx                                   ; ebx = puntatore alle info Multiboot
    add esi, 8                                     ; salta total_size e reserved
    mov edi, [ebx]
    add edi, ebx                                   ; fine delle info
    xor ebp, ebp                                   ; ebp = 1 se trovato il modulo
    mov dword [0x600], 0                           ; niente grafica finché non trovata
    mov dword [0x630], 0                           ; niente firmware finché non copiato
    mov dword [0x640], 0                           ; niente RSDP finché non trovata
    mov dword [0x680], 0                           ; niente archivio d'installazione
    mov dword [0x690], 0                           ; driver delle schede grafiche accesi
    mov dword [fw_start], 0
    mov dword [in_start], 0
    mov dword [in_end], 0
    mov dword [fw_end], 0
.tag:
    cmp esi, edi
    jae .tags_done
    mov eax, [esi]
    cmp eax, 0
    je .tags_done
    cmp eax, 6                                     ; mappa memoria: copiata a 0x0A00 in formato E820 (UEFI)
    je .mmap
    cmp eax, 3                                     ; modulo: start @8, end @12, nome @16
    jne .not_mod
    cmp dword [esi + 16], 'kern'                   ; kernel i686: nome esatto "kernel32"
    jne .fw_mod
    cmp dword [esi + 20], 'el32'
    jne .fw_mod
    cmp byte [esi + 24], 0
    jne .fw_mod
    mov eax, [esi + 8]
    mov [k32_start], eax
    mov eax, [esi + 12]
    mov [k32_end], eax
    jmp .next
.fw_mod:
    cmp dword [esi + 16], 'inst'                   ; archivio d'installazione: nome esatto "inst"
    jne .fw_mod2
    cmp byte [esi + 20], 0
    jne .next
    mov eax, [esi + 8]
    mov [in_start], eax
    mov eax, [esi + 12]
    mov [in_end], eax
    jmp .next
.fw_mod2:
    cmp dword [esi + 16], 'nvfw'                   ; modulo firmware: nome esatto "nvfw"
    jne .kmod
    cmp byte [esi + 20], 0
    jne .next
    mov eax, [esi + 8]
    mov [fw_start], eax
    mov eax, [esi + 12]
    mov [fw_end], eax
    jmp .next
.kmod:
    cmp ebp, 1                                     ; il primo altro modulo è il kernel x86-64
    je .next
    mov eax, [esi + 8]
    mov [mod_start], eax
    mov eax, [esi + 12]
    mov [mod_end], eax
    mov ebp, 1
    jmp .next
.not_mod:
    cmp eax, 1                                     ; riga di comando "base": grafica di base (drivers.rs)
    jne .not_cmd
    cmp dword [esi + 8], 'base'
    jne .next
    mov dword [0x690], 'BASE'
    jmp .next
.not_cmd:
    cmp eax, 14                                    ; RSDP ACPI 1.0 (14) o 2.0 (15) da UEFI: copiata a 0x648
    je .rsdp
    cmp eax, 15
    je .rsdp
    cmp eax, 8                                     ; framebuffer: addr @8, pitch @16, w @20, h @24, bpp @28
    jne .next
    mov eax, [esi + 8]                             ; layout di fb.rs: base @8, w @12, h @16, pitch @20, bpp @24
    mov [0x608], eax
    mov eax, [esi + 12]                            ; base sopra 4 GB (GPU con BAR a 64 bit): parte alta @0x24
    mov [0x624], eax
    mov eax, [esi + 20]
    mov [0x60C], eax
    mov eax, [esi + 24]
    mov [0x610], eax
    mov eax, [esi + 16]
    mov [0x614], eax
    movzx eax, byte [esi + 28]
    mov [0x618], eax
    mov al, [esi + 29]                             ; tipo: 1 = RGB (fb.rs accetta solo questo)
    mov [0x622], al
    mov eax, [esi + 32]                            ; rpos, rsize, gpos, gsize (0x61C..0x61F)
    mov [0x61C], eax
    mov ax, [esi + 36]                             ; bpos, bsize (0x620..0x621)
    mov [0x620], ax
    mov dword [0x600], 0x56424531                 ; magic VBE (riconosciuto da fb.rs)
    jmp .next
.rsdp:
    push esi
    push edi
    add esi, 8
    mov edi, 0x648
    mov ecx, 36
    rep movsb
    mov dword [0x640], 'RSDP'
    pop edi
    pop esi
    jmp .next
; tag 6: entry_size @8 (24), voci da @16 (base u64, len u64, tipo u32, riservato u32)
.mmap:
    push edi
    push esi
    cmp dword [esi + 8], 24
    jne .mmap_end
    mov eax, [esi + 4]
    sub eax, 16
    xor edx, edx
    mov ecx, 24
    div ecx                                        ; eax = numero di voci
    cmp eax, 63                                    ; UEFI dà molte voci: 63 entrano fino a 0x1000
    jbe .mmap_n
    mov eax, 63
.mmap_n:
    mov [0x0A00], eax                              ; COUNT
    mov ecx, eax
    imul ecx, ecx, 24
    lea esi, [esi + 16]
    mov edi, 0x0A10
    rep movsb
.mmap_end:
    pop esi
    pop edi
.next:
    mov eax, [esi + 4]
    add eax, 7
    and eax, 0xFFFFFFF8
    add esi, eax
    jmp .tag
.tags_done:
    cmp byte [mode32], 1
    je boot32
    cmp ebp, 1
    jne halt

    ; archivio d'installazione per primo, solo se la destinazione non tocca l'origine del
    ; kernel né quella del firmware; info a 0x680: 'INST', indirizzo, byte
    mov esi, [in_start]
    mov ecx, [in_end]
    sub ecx, esi
    jbe .noin
    cmp ecx, IN_MAX
    ja .noin
    lea eax, [ecx + IN_DST]
    cmp eax, [mod_start]
    jbe .in_fw
    cmp dword [mod_end], IN_DST
    ja .noin
.in_fw:
    cmp eax, [fw_start]
    jbe .in_copy
    cmp dword [fw_end], IN_DST
    ja .noin
.in_copy:
    mov [0x688], ecx
    mov edi, IN_DST
    call memmove
    mov dword [0x684], IN_DST
    mov dword [0x680], 'INST'
.noin:
    ; firmware prima del kernel (la copia del kernel può coprirne l'origine), solo se la
    ; destinazione non tocca l'origine del kernel; info a 0x630: 'NVFW', indirizzo, byte
    mov esi, [fw_start]
    mov ecx, [fw_end]
    sub ecx, esi
    jbe .nofw
    cmp ecx, FW_MAX
    ja .nofw
    lea eax, [ecx + FW_DST]
    cmp eax, [mod_start]
    jbe .fw_copy
    cmp dword [mod_end], FW_DST
    ja .nofw
.fw_copy:
    mov [0x638], ecx
    mov edi, FW_DST
    call memmove
    mov dword [0x634], FW_DST
    mov dword [0x630], 'NVFW'
.nofw:
    ; copia del kernel: da mod_start a 0x100000
    mov esi, [mod_start]
    mov edi, 0x100000
    mov ecx, [mod_end]
    sub ecx, esi                                   ; ecx = dimensione
    call memmove

    ; tabelle di pagina: PML4 0x1000, PDPT 0x2000, PD 0x3000..0x6FFF.
    ; Identità su 0..4 GB con pagine da 2 MB (copre il framebuffer, es. QEMU/OVMF a 0x80000000).
    mov edi, 0x1000
    mov ecx, 6144                  ; 6 pagine da 4 KB, in dword
    xor eax, eax
    rep stosd
    mov dword [0x1000], 0x2003
    mov dword [0x2000], 0x3003
    mov dword [0x2008], 0x4003
    mov dword [0x2010], 0x5003
    mov dword [0x2018], 0x6003
    mov edi, 0x3000
    mov eax, 0x83                  ; presente, scrivibile, pagina da 2 MB
    mov ecx, 2048
.pd:
    mov [edi], eax
    add eax, 0x200000
    add edi, 8
    loop .pd

    lgdt [gdt_desc]
    jmp 0x08:reload
reload:
    mov ax, 0x10
    mov ds, ax
    mov es, ax
    mov ss, ax
    mov eax, 0x1000
    mov cr3, eax
    mov eax, cr4
    or eax, 0x20                                   ; PAE
    mov cr4, eax
    mov ecx, 0xC0000080
    rdmsr
    or eax, 0x100                                  ; LME
    wrmsr
    mov eax, cr0
    or eax, 0x80000000                             ; PG
    mov cr0, eax
    jmp 0x18:lm64

; kernel i686: copia a 0x100000, GDT piatta, paging spento (lo accende il kernel con PAE e NX)
boot32:
    mov esi, [k32_start]
    mov ecx, [k32_end]
    sub ecx, esi
    jbe halt
    mov edi, 0x100000
    call memmove
    lgdt [gdt_desc]
    jmp 0x08:.cs32
.cs32:
    mov ax, 0x10
    mov ds, ax
    mov es, ax
    mov ss, ax
    mov esp, 0x90000
    mov eax, 0x100000
    jmp eax

halt:
    hlt
    jmp halt

; copia ecx byte da esi a edi, all'indietro se le aree si sovrappongono
memmove:
    cmp edi, esi
    jbe .fwd
    lea eax, [esi + ecx]
    cmp edi, eax
    jae .fwd
    lea esi, [esi + ecx - 1]
    lea edi, [edi + ecx - 1]
    std
    rep movsb
    cld
    ret
.fwd:
    cld
    rep movsb
    ret

nocpu:                                            ; messaggio su VGA testo e seriale COM1, poi stop
    mov edi, 0xB8000
    mov esi, nocpu_msg
.pr:
    lodsb
    test al, al
    jz halt
    mov bl, al
    mov ah, 0x4F
    stosw
    mov dx, 0x3FD                                  ; attende THR libero (LSR bit 5)
.w:
    in al, dx
    test al, 0x20
    jz .w
    mov al, bl
    mov dx, 0x3F8
    out dx, al
    jmp .pr

bits 64
lm64:
    mov ax, 0x10
    mov ds, ax
    mov es, ax
    mov ss, ax
    mov rsp, 0x90000
    mov rax, 0x100000
    jmp rax

section .data
nocpu_msg: db "HAIKUOS: CPU NON SUPPORTATA (serve SSE2 e x86-64, oppure PAE + NX)", 0
mode32: db 0
align 8
gdt:
    dq 0
    dq 0x00CF9A000000FFFF                          ; 0x08: codice 32 bit
    dq 0x00CF92000000FFFF                          ; 0x10: dati piatti
    dq 0x00AF9A000000FFFF                          ; 0x18: codice 64 bit
gdt_end:
gdt_desc:
    dw gdt_end - gdt - 1
    dd gdt

section .bss
align 4
mod_start: resd 1
mod_end:   resd 1
fw_start:  resd 1
fw_end:    resd 1
k32_start: resd 1
k32_end:   resd 1
in_start:  resd 1
in_end:    resd 1
