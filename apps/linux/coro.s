# Programma Linux x86-64 senza libc: quattro thread contano, ogni 4096 nella stessa casella, ognuno anche sulla sua pila e
# nei suoi registri. Se due core si pestassero i piedi, o uno riprendesse coi registri di un altro, i conti non tornerebbero.
.intel_syntax noprefix
.set GIRI, 4096 * 1000
.globl _start
_start:
    mov r12d, 3
1:  mov eax, 56                 # clone(VM|FS|FILES|SIGHAND|THREAD|SYSVSEM, pila)
    mov edi, 0x50f00
    lea rsi, [rip + pile]
    mov ecx, r12d
    shl ecx, 12
    add rsi, rcx
    xor edx, edx
    xor r10d, r10d
    xor r8d, r8d
    syscall
    test eax, eax
    js 9f
    jz thread
    dec r12d
    jnz 1b
    call conta
2:  mov esi, [rip + finiti]     # futex(finiti, WAIT, quanti)
    cmp esi, 3
    je 3f
    mov edx, esi
    lea rdi, [rip + finiti]
    mov esi, 0
    xor r10d, r10d
    mov eax, 202
    syscall
    jmp 2b
3:  cmp qword ptr [rip + somma], 4 * GIRI / 4096
    jne 9f
    cmp dword ptr [rip + sbagli], 0
    jne 9f
    mov eax, 1
    mov edi, 1
    lea rsi, [rip + msg]
    mov edx, OFFSET msg_len
    syscall
    xor edi, edi
    jmp 10f
9:  mov edi, 1
10: mov eax, 231                # exit_group
    syscall
thread:
    call conta
    lock inc dword ptr [rip + finiti]
    lea rdi, [rip + finiti]     # futex(finiti, WAKE, 1)
    mov esi, 1
    mov edx, 1
    mov eax, 202
    syscall
    xor edi, edi
    mov eax, 60                 # exit
    syscall
conta:
    mov ebx, GIRI
    xor eax, eax
    push rax
    pxor xmm5, xmm5
    mov eax, 1
    movd xmm6, eax
1:  inc qword ptr [rsp]
    paddd xmm5, xmm6
    test ebx, 4095
    jnz 4f
    lock inc qword ptr [rip + somma]
4:  dec ebx
    jnz 1b
    pop rax
    movd ecx, xmm5
    cmp rax, GIRI
    jne 2f
    cmp ecx, GIRI
    je 3f
2:  lock inc dword ptr [rip + sbagli]
3:  ret
msg: .ascii "quattro contano insieme\n"
.set msg_len, . - msg
.bss
.balign 4096
pile: .skip 4 * 4096
.balign 64
somma: .skip 64
finiti: .skip 4
sbagli: .skip 4
