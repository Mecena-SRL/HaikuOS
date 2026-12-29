// Un programma a 64 bit con la libreria C intera: l'interprete deve dare la stessa uscita del processore vero.
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <signal.h>
#include <unistd.h>
#include <math.h>
#include <pthread.h>
#include <sys/wait.h>
#include <setjmp.h>
static int cmp(const void *a, const void *b) { return *(const int*)a - *(const int*)b; }
static void *th(void *p) { int *v = p; for (int i = 0; i < 1000; i++) *v += i; return 0; }
static jmp_buf j;
static void h(int s) { longjmp(j, s); }
int main(void) {
    char *p = malloc(3 << 20);
    memset(p, 'a', 3 << 20);
    memmove(p + 1, p, (3 << 20) - 1);
    printf("%c %zu %d\n", p[12345], strlen(memcpy(p, "ciao mondo", 11)), strcmp(p, "ciao mondi") > 0);
    long long s = 0;
    for (long long i = 1; i < 300000; i++) s += i * i / 7;
    double d = 2.0 / 3, q = sqrt(2.0) * 1e20;
    printf("%lld %.6f %g %.3e %d %a\n", s, d, q, -1.5e-7, (int)(d * 1000), d);
    printf("%f %.17g\n", strtod("3.14159265358979", 0), strtod("1e-10", 0) * 3);
    int v[1000]; for (int i = 0; i < 1000; i++) v[i] = (i * 7919) % 1000;
    qsort(v, 1000, sizeof *v, cmp);
    printf("%d %d %d\n", v[0], v[500], v[999]);
    char t[64]; snprintf(t, sizeof t, "%08x|%-6s|%05d|%c", 0xbeef, "ab", -42, 'z'); puts(t);
    pthread_t id[4]; int r[4] = {0};
    for (int i = 0; i < 4; i++) pthread_create(&id[i], 0, th, &r[i]);
    for (int i = 0; i < 4; i++) { pthread_join(id[i], 0); printf("%d ", r[i]); }
    signal(SIGSEGV, h);
    int k = setjmp(j);
    if (!k) *(volatile int *)8 = 1;
    printf("\nsegnale %d\n", k);
    fflush(stdout);
    if (!fork()) { puts("figlio"); exit(7); }
    int st; wait(&st);
    printf("stato %d\n", WEXITSTATUS(st));
    return 0;
}
