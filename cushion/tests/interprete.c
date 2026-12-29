// Senza libreria C: `gcc -m32 -nostdlib -static`, gira anche dove non c'è quella a 32 bit.
static int sys(int n, int a, int b, int c, int d, int e) {
    int r;
    __asm__ volatile("int $0x80" : "=a"(r) : "a"(n), "b"(a), "c"(b), "d"(c), "S"(d), "D"(e) : "memory");
    return r;
}
#define N (40 * 4096)

void _start(void) {
    // mmap2: pagine che arrivano solo quando si toccano, quindi le istruzioni ripetute si fermano a metà.
    int b, step = 1;
    __asm__ volatile("push %%ebp; xor %%ebp, %%ebp; int $0x80; pop %%ebp" : "=a"(b) : "a"(192), "b"(0), "c"(2 * N), "d"(3), "S"(0x22), "D"(-1));
    char *p = (char *)b;
    int d0, d1, d2;
    __asm__ volatile("rep stosb" : "=D"(d0), "=c"(d1) : "D"(p), "c"(N), "a"(7) : "memory");
    __asm__ volatile("rep movsb" : "=S"(d0), "=D"(d1), "=c"(d2) : "S"(p), "D"(p + N), "c"(N) : "memory");
    int sum = 0;
    for (int i = 0; i < 2 * N; i++) sum += p[i];
    if (sum != 7 * 2 * N) goto out;
    step++;
    // CMPXCHG, XADD, CMOVcc.
    int x = 5, old = 5, add = 3;
    __asm__ volatile("lock cmpxchgl %2, %1" : "+a"(old), "+m"(x) : "r"(9));
    __asm__ volatile("lock xaddl %0, %1" : "+r"(add), "+m"(x));
    __asm__ volatile("cmp $9, %1; cmove %2, %0" : "+r"(old) : "r"(add), "r"(100));
    if (x != 12 || add != 9 || old != 100) goto out;
    step++;
    // FUCOMI e FCMOV.
    int bigger;
    __asm__ volatile("fld1; fldpi; fldz; fucomi %%st(1), %%st; fcmovb %%st(1), %%st; fucomip %%st(2), %%st; seta %%al; movzbl %%al, %0; fstp %%st(0); fstp %%st(0)" : "=a"(bigger));
    if (bigger != 1) goto out;
    step++;
    // Un figlio con la sua copia della memoria.
    int pid = sys(2, 0, 0, 0, 0, 0), status = 0;
    if (pid == 0) { p[0] = 42; sys(1, p[0], 0, 0, 0, 0); }
    sys(7, pid, (int)&status, 0, 0, 0);
    if (status != 42 << 8 || p[0] != 7) goto out;
    sys(4, 1, (int)"interprete ok\n", 14, 0, 0);
    step = 0;
out:
    sys(252, step, 0, 0, 0, 0);
}
