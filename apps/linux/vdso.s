# vDSO: l'ora senza una chiamata di sistema, come su Linux (Go la chiede milioni di volte). Una pagina sola, che ogni
# programma vede in lettura. In fondo tre numeri scritti dal cuscinetto (`Session::clock`): cicli da aggiungere al TSC,
# nanosecondi per ciclo per 2^32, e quanto manca all'ora vera.
.intel_syntax noprefix
.globl __vdso_clock_gettime, __vdso_gettimeofday
.type __vdso_clock_gettime, @function
.type __vdso_gettimeofday, @function
__vdso_clock_gettime:           # (orologio, timespec)
    cmp edi, 7
    ja 1f
    mov eax, 0b11110011         # vera, monotona, grezza, le due grossolane, dall'avvio
    bt eax, edi
    jnc 1f
    call ora
    test edi, ~5                # 0 e 5: ora vera
    jnz 2f
    cmp edi, 1
    je 2f
    cmp edi, 4
    je 2f
    add rax, [rip + vera]
2:  mov ecx, 1000000000
    xor edx, edx
    div rcx
    mov [rsi], rax
    mov [rsi + 8], rdx
    xor eax, eax
    ret
1:  mov eax, 228                # le altre le sa il sistema
    syscall
    ret

__vdso_gettimeofday:            # (timeval, _)
    test rdi, rdi
    jz 3f
    call ora
    add rax, [rip + vera]
    mov ecx, 1000
    xor edx, edx
    div rcx
    mov ecx, 1000000
    xor edx, edx
    div rcx
    mov [rdi], rax
    mov [rdi + 8], rdx
3:  xor eax, eax
    ret

ora:                            # nanosecondi dall'avvio in rax
    lfence
    rdtsc
    shl rdx, 32
    or rax, rdx
    add rax, [rip + cicli]
    mul qword ptr [rip + passo]
    shrd rax, rdx, 32
    ret

.section .dati, "a"
cicli: .quad 0
passo: .quad 0
vera: .quad 0
