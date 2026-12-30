; Loader Multiboot2 per la ISO: GRUB carica questo ELF e il kernel come modulo.
; Copia il kernel a 0x100000 (se è compresso LZ4, come in ISO, disco installato e aggiornamenti, lo scioglie lì),
; scrive le info grafiche a 0x600 (formato di fb.rs),
; copia il modulo coi firmware delle schede, "nvfw", a FW_DST con info a 0x630,
; copia l'eventuale archivio del microcodice "ucod" a UC_DST con info a 0x6A0 (docs/microcode.md),
; attiva paging identità (1 GB + 3..4 GB per il framebuffer) e long mode, salta al kernel.
; CPU senza long mode ma con PAE, NX e SSE2: copia il modulo "kernel32" e salta in modo protetto.
bits 32

K_TOP equ 0x04400000                               ; 68 MB: qui sta il loader (-Ttext), il kernel finisce prima
LZ4_MAGIC equ 0x184C2102                           ; `lz4 -l`: poi blocchi (u32 byte, dati)
FW_DST equ 0x04800000                              ; firmware a 72 MB (mem.rs non lo dà all'allocatore)
FW_MAX equ 0x01000000
UC_DST equ 0x05800000                              ; microcodice a 88 MB (mem.rs lo tiene fuori dall'allocatore)
UC_MAX equ 0x00800000                              ; fino al buffer video a 96 (fb.rs)
IN_DST equ 0x08400000                              ; archivio d'installazione a 132 MB, fino all'heap grande a 160
IN_MAX equ 0x01c00000
K32_DST equ 0x06000000                             ; chiavetta live a 32 bit: kernel32 compresso a 96 MB
K32_MAX equ 0x02000000
TMP_MIN equ 0x0a000000                             ; oltre le destinazioni di tutti i moduli
STACK equ 0x8f000                                  ; verso il basso: la pagina sopra è del firmware per il risveglio da S3 (Mac)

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
    mov esp, STACK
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
    mov dword [0x0A00], 0                          ; niente mappa della memoria finché non trovata
    mov dword [0x690], 0                           ; driver delle schede grafiche accesi
    mov dword [0x694], 0                           ; protezione DMA (IOMMU) spenta
    mov byte [0x6D0], 0                            ; niente riga di comando
    mov dword [0x6A0], 0                           ; niente microcodice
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
    cmp dword [esi + 16], 'ucod'                   ; microcodice della CPU: nome esatto "ucod"
    jne .fw_mod3
    cmp byte [esi + 20], 0
    jne .next
    mov eax, [esi + 8]
    mov [uc_start], eax
    mov eax, [esi + 12]
    mov [uc_end], eax
    jmp .next
.fw_mod3:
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
    push esi                                       ; copiata a 0x6D0 (47 caratteri e lo zero): in fondo c'è il
    push edi                                       ; GUID della partizione da cui si è partiti (hotdisk.rs)
    add esi, 8
    mov edi, 0x6D0
    mov ecx, 47
.cmd_copy:
    lodsb
    stosb
    test al, al
    loopnz .cmd_copy
    mov byte [edi], 0
    pop edi
    pop esi
    cmp dword [esi + 8], 'iomm'                    ; "iommu": protezione DMA (iommu.rs)
    jne .cmd_base
    mov dword [0x694], 'IOMU'
    jmp .next
.cmd_base:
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
    mov dword [0x6C0], 0                           ; kernel i686: pacco dei file (indirizzo, byte)
    mov dword [0x6C4], 0
    cmp byte [mode32], 1
    jne .only64
    ; Senza archivio d'installazione (disco installato) si avvia subito; la chiavetta live mette
    ; a posto i moduli come sul 64 bit, per l'installer.
    cmp dword [in_start], 0
    je boot32
    cmp ebp, 1
    jne boot32
    jmp .kernel
.only64:
    mov dword [k32_start], 0                       ; sul 64 bit kernel32 non si sposta
    mov dword [k32_end], 0
    cmp ebp, 1
    jne halt
.kernel:

    ; Kernel compresso: non va a 0x100000 ma subito sotto il loader, e da lì si scioglie in basso.
    ; L'immagine sciolta (fino a ~50 MB) non raggiunge i byte compressi.
    mov esi, [mod_start]
    cmp dword [esi], LZ4_MAGIC
    jne mods
    ; In coda può esserci il pacco dei file (sistema/), non compresso: pacco, lunghezza, 'PAKT'.
    mov eax, [mod_end]
    cmp dword [eax - 4], 'PAKT'
    jne .no_pak
    mov ecx, [eax - 8]
    sub eax, 8
    sub eax, ecx
    cmp eax, esi
    jbe .no_pak
    cmp dword [eax], 'HPAK'
    jne .no_pak
    mov [pak_len], ecx
.no_pak:
    mov eax, K_TOP
    sub eax, [mod_end]
    add eax, esi                                   ; K_TOP - byte compressi
    and eax, 0xFFFFF000
    mov [k_dst], eax

    ; Copia dei moduli. GRUB li mette dove vuole: una copia aspetta finché la sua destinazione tocca
    ; l'origine di un'altra ancora da fare. Se si aspettano a vicenda, il primo della tabella passa da una
    ; zona libera sopra 160 MB; senza zona si rinuncia a lui. Il kernel, ultimo, non si salta mai.
mods:
    xor ebp, ebp                                   ; ebp = copie fatte in questo giro
    xor edx, edx                                   ; edx = primo in attesa da spostare (1: nessuno da spostare)
    mov ebx, mod_tab
.item:
    mov ecx, [ebx + 4]
    sub ecx, [ebx]                                 ; ecx = byte (0: assente o già fatto)
    jz .skip
    jb .drop
    cmp ecx, [ebx + 12]
    ja .drop
    mov eax, [ebx + 8]                             ; [eax, eax + ecx) = destinazione
    mov esi, mod_tab
.other:
    cmp esi, ebx
    je .next_mod
    mov edi, [esi]
    cmp edi, [esi + 4]
    jae .next_mod                                      ; quest'altro non c'è più
    cmp eax, [esi + 4]
    jae .next_mod
    sub edi, ecx                                   ; destinazione + byte > origine dell'altro?
    jbe .wait
    cmp eax, edi
    ja .wait
.next_mod:
    add esi, 24
    cmp esi, mod_end_tab
    jb .other
    mov esi, [ebx]
    mov edi, [ebx + 8]
    mov eax, [ebx + 16]                            ; info per il kernel: nome, indirizzo, byte
    test eax, eax
    jz .copy
    mov [eax + 4], edi
    mov [eax + 8], ecx
    push dword [ebx + 20]
    pop dword [eax]
.copy:
    cmp ebx, mod_start
    jne .move
    mov [k_len], ecx
.move:
    call memmove
    inc ebp
.drop:
    mov dword [ebx], 0
    mov dword [ebx + 4], 0
    jmp .skip
.wait:
    cmp edx, 1
    ja .skip
    mov edx, 1                                     ; qualcuno aspetta, ma è già in una zona libera
    cmp dword [ebx], TMP_MIN
    jae .skip
    mov edx, ebx
.skip:
    add ebx, 24
    cmp ebx, mod_end_tab
    jb .item
    test edx, edx
    jz .done
    test ebp, ebp
    jnz mods
    cmp edx, 1
    je .done
    ; tutti in attesa: edx va in una zona di RAM libera (mappa a 0x0A00) che non tocchi altre origini
    mov ecx, [edx + 4]
    sub ecx, [edx]
    mov esi, 0x0A10
    mov ebp, [0x0A00]
.zone:
    test ebp, ebp
    jz .give_up
    cmp dword [esi + 16], 1                        ; RAM usabile, che comincia sotto 4 GB
    jne .zone_next
    cmp dword [esi + 4], 0
    jne .zone_next
    mov edi, [esi]
    mov eax, edi
    add eax, [esi + 8]                             ; eax = fine, non oltre 4 GB
    jc .zone_top
    cmp dword [esi + 12], 0
    je .zone_lo
.zone_top:
    mov eax, 0xFFFFF000
.zone_lo:
    cmp edi, TMP_MIN
    jae .fit
    mov edi, TMP_MIN
.fit:
    cmp eax, edi
    jbe .zone_next
    mov ebx, eax
    sub ebx, edi
    cmp ebx, ecx
    jb .zone_next
    mov ebx, mod_tab
.src:
    cmp edi, [ebx + 4]
    jae .src_next
    push edi
    add edi, ecx
    cmp edi, [ebx]
    pop edi
    jbe .src_next
    mov edi, [ebx + 4]                             ; tocca un'origine: si riprova dopo la sua fine
    add edi, 15
    and edi, 0xFFFFFFF0
    jmp .fit
.src_next:
    add ebx, 24
    cmp ebx, mod_end_tab
    jb .src
    mov esi, [edx]
    mov [edx], edi
    lea eax, [edi + ecx]
    mov [edx + 4], eax
    call memmove
    jmp mods
.zone_next:
    add esi, 24
    dec ebp
    jmp .zone
.give_up:
    mov dword [edx], 0
    mov dword [edx + 4], 0
    jmp mods
.done:
    cmp byte [mode32], 1
    jne .done64
    ; Il kernel a 64 bit resta compresso dov'è: all'installer serve il pacco che ha in coda.
    mov eax, [pak_len]
    test eax, eax
    jz .k32
    mov [0x6C4], eax
    mov eax, [k_dst]
    add eax, [k_len]
    sub eax, 8
    sub eax, [pak_len]
    mov [0x6C0], eax
.k32:
    mov esi, [k32_info + 4]
    mov ebp, esi
    add ebp, [k32_info + 8]                        ; ebp = fine dei dati compressi
    test esi, esi
    jz halt
    cmp dword [esi], LZ4_MAGIC
    jne halt
    add esi, 4
    mov edi, 0x100000
    call unlz4
    jmp boot32.go
.done64:
    mov esi, [k_dst]
    cmp esi, 0x100000
    je .paged
    mov ebp, esi
    add ebp, [k_len]                               ; ebp = fine dei dati compressi
    cmp dword [pak_len], 0
    je .lz4
    sub ebp, [pak_len]
    sub ebp, 8
.lz4:
    add esi, 4
    mov edi, 0x100000
    call unlz4
    mov ecx, [pak_len]                             ; esi = pacco, edi = fine del kernel sciolto
    call memmove
.paged:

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
    cmp dword [esi], LZ4_MAGIC
    jne .raw
    ; Compresso, come quello a 64 bit: subito sotto il loader, poi si scioglie in basso.
    mov edi, K_TOP
    sub edi, ecx
    and edi, ~0xfff
    mov ebp, edi
    add ebp, ecx
    push edi
    call memmove
    pop esi
    add esi, 4
    mov edi, 0x100000
    call unlz4
    jmp .go
.raw:
    call memmove
.go:
    lgdt [gdt_desc]
    jmp 0x08:.cs32
.cs32:
    mov ax, 0x10
    mov ds, ax
    mov es, ax
    mov ss, ax
    mov esp, STACK
    mov eax, 0x100000
    jmp eax

halt:
    hlt
    jmp halt

; LZ4 "legacy": da esi (dopo il magic) a edi, fino a ebp. Un blocco è una fila di sequenze:
; token, letterali, poi (se il blocco non è finito) distanza a 16 bit e lunghezza della copia.
unlz4:
    cld
.block:
    cmp esi, ebp
    jae .ret
    lodsd
    lea ebx, [esi + eax]                           ; ebx = fine del blocco
.seq:
    xor eax, eax
    lodsb
    mov edx, eax                                   ; token
    shr eax, 4
    call .len
    rep movsb
    cmp esi, ebx
    jae .block
    xor eax, eax
    lodsw
    push eax                                       ; distanza
    mov eax, edx
    and eax, 15
    call .len
    add ecx, 4
    pop eax
    push esi
    mov esi, edi
    sub esi, eax
    rep movsb
    pop esi
    jmp .seq
.len:                                              ; eax = mezzo token -> ecx = lunghezza
    mov ecx, eax
    cmp al, 15
    jne .ret
.more:
    xor eax, eax
    lodsb
    add ecx, eax
    cmp al, 255
    je .more
.ret:
    ret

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
    mov rsp, STACK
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

; moduli da copiare: inizio, fine, destinazione, byte massimi, dove lasciare le info, nome
align 4
mod_tab:
uc_start:  dd 0
uc_end:    dd 0, UC_DST, UC_MAX, 0x6A0, 'UCOD'
in_start:  dd 0
in_end:    dd 0, IN_DST, IN_MAX, 0x680, 'INST'
fw_start:  dd 0
fw_end:    dd 0, FW_DST, FW_MAX, 0x630, 'NVFW'
k32_start: dd 0
k32_end:   dd 0, K32_DST, K32_MAX, k32_info, 'K32 '
mod_start: dd 0
mod_end:   dd 0
k_dst:     dd 0x100000, 0x7fffffff, 0, 0
mod_end_tab:

section .bss
align 4
k32_info:  resd 3
pak_len:   resd 1
k_len:     resd 1
