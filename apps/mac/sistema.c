// Prova di quello che il Mac ha di suo, sotto e sopra la libreria C: ogni riga che non torna viene scritta, e l'uscita è quante sono.
// Con `libc.c` di `apps/win` la compila `apps/build.sh`. Il programma si collega coi «chained fixups», `libc.c` col modo vecchio.
#include "mac.h"
static int bad;
#define T(x) do { if (!(x)) { bad++; printf("%d: %s (errno %d)\n", __LINE__, #x, errno); } } while (0)
static int born;
__attribute__((constructor)) static void birth(void) { born = 42; }
static _Thread_local int mine = 7;
static _Thread_local char zeros[100];
static int (*const table[])(const char *) = {puts, atoi};

static pthread_mutex_t m = PTHREAD_MUTEX_INITIALIZER; static pthread_cond_t c = PTHREAD_COND_INITIALIZER; static pthread_once_t once = PTHREAD_ONCE_INIT; static pthread_key_t key;
static int count, ready, gone, first;
static void only(void) { first++; }
static void drop(void *p) { __sync_fetch_and_add(&gone, (int)(long)p); }
static void *work(void *p) {
    pthread_once(&once, only);
    pthread_setspecific(key, (void *)1L);
    T(mine == 7 && zeros[50] == 0 && !pthread_main_np()); mine = (int)(long)p; zeros[50] = 1;
    pthread_mutex_lock(&m); while (!ready) pthread_cond_wait(&c, &m); pthread_mutex_unlock(&m);
    for (int i = 0; i < 1000; i++) { pthread_mutex_lock(&m); count++; pthread_mutex_unlock(&m); }
    T(mine == (int)(long)p);
    return (void *)(long)(mine * 2);
}
static void threads(void) {
    pthread_t t[8]; void *r;
    pthread_key_create(&key, drop); mine = 99;
    for (long i = 0; i < 8; i++) T(!pthread_create(&t[i], 0, work, (void *)i));
    usleep(2000); pthread_mutex_lock(&m); ready = 1; pthread_cond_broadcast(&c); pthread_mutex_unlock(&m);
    for (long i = 0; i < 8; i++) { T(!pthread_join(t[i], &r)); T((long)r == i * 2); }
    T(count == 8000 && gone == 8 && first == 1 && mine == 99 && pthread_main_np());
}

// Fermare un thread che dorme (`pthread_cancel`), in ogni attesa: le pulizie girano, e la serratura torna libera.
struct pulizia { void (*f)(void *); void *a; struct pulizia *poi; };
int pthread_cancel(pthread_t), pthread_setcancelstate(int, int *); void pthread_testcancel(void); static int pulite, tubo[2];
static void lascia(void *p) { __sync_fetch_and_add(&pulite, 1); if (p) pthread_mutex_unlock(p); }
static void *dorme(void *p) {
    struct pulizia **su = (struct pulizia **)pthread_self() + 1, h = {lascia, (long)p == 0 ? &m : 0, *su}; int old; char b; *su = &h;
    if ((long)p == 4) { T(!pthread_setcancelstate(0, &old) && old == 1); usleep(3000); __sync_fetch_and_add(&pulite, 100); pthread_setcancelstate(1, &old); T(!old); pthread_testcancel(); }
    if ((long)p == 0) { pthread_mutex_lock(&m); for (;;) pthread_cond_wait(&c, &m); }
    if ((long)p == 1) for (;;) poll(0, 0, -1);
    if ((long)p == 2) for (;;) read(tubo[0], &b, 1);
    for (;;) usleep(1000000000);
}
static void ferma(void) {
    pthread_t t[5]; void *r; pipe(tubo);
    for (int giro = 0; giro < 20; giro++) {
        pulite = 0;
        for (long i = 0; i < 5; i++) T(!pthread_create(&t[i], 0, dorme, (void *)i));
        if (giro % 2) usleep(1000);
        for (int i = 0; i < 5; i++) { T(!pthread_cancel(t[i]) && !pthread_join(t[i], &r) && r == (void *)1); }
        T(pulite == 105); pthread_mutex_lock(&m); pthread_mutex_unlock(&m);
    }
    close(tubo[0]); close(tubo[1]);
}

static sigjmp_buf back; static void *where; static int got;
static void fault(int s, siginfo_t *i, void *u) { where = i->si_addr; got = s; siglongjmp(back, 1); }
static void hello(int s, siginfo_t *i, void *u) { got = s; }
static void signals(void) {
    struct sigaction a = {fault, 0, SA_SIGINFO}; T(!sigaction(SIGSEGV, &a, 0));
    char *p = mmap(0, 8192, 3, 2 | MAP_ANON, -1, 0); T(p != (void *)-1); p[4096] = 1; T(!mprotect(p + 4096, 4096, 1));
    if (!sigsetjmp(back, 1)) { p[4100] = 2; T(0); } else T(got == SIGSEGV && where == p + 4100);
    if (!sigsetjmp(back, 1)) { p[4101] = 2; T(0); } else T(where == p + 4101);
    T(!munmap(p, 8192)); a.sa_sigaction = hello; sigaction(SIGUSR1, &a, 0); kill(getpid(), SIGUSR1); T(got == SIGUSR1);
}

// Le forme di prima del 10.6, che le app Intel vecchie chiamano ancora: 120 byte invece di 144, voci col numero a 32 bit.
int fstat_old(int, void *) D("fstat"); struct { unsigned ino; unsigned short len; unsigned char kind, n; char name[256]; } *readdir_old(DIR *) D("readdir");
static void before(void) {
#ifndef __aarch64__
    int64_t s[17]; s[15] = s[16] = 77; int n = 0, f = open("/", 0); T(!fstat_old(f, s) && (((unsigned short *)s)[4] & 0170000) == 0040000 && s[15] == 77 && s[16] == 77); close(f);
    DIR *d = opendir("mac-prova"); T(d); for (__typeof__(readdir_old(d)) e; (e = readdir_old(d));) if (!strcmp(e->name, "è.txt")) n = e->n == 6 && e->kind == 8; closedir(d); T(n);
#endif
}
static void files(void) {
    struct stat s; char b[2048], r[1024]; int n = 0, seen = 0, f;
    T(!mkdir("mac-prova", 0755) && !stat("mac-prova", &s) && (s.st_mode & 0170000) == 0040000);
    T((f = open("mac-prova/è.txt", O_RDWR | O_CREAT | O_EXCL, 0640)) >= 0 && write(f, "ciao", 4) == 4 && !fstat(f, &s) && s.st_size == 4 && (s.st_mode & 0600) == 0600 && s.st_mtimespec.tv_sec > 1700000000);
    T(open("mac-prova/è.txt", O_RDWR | O_CREAT | O_EXCL, 0640) == -1 && errno == 17);
    char *p = mmap(0, 4096, 1, 1, f, 0); T(p != (void *)-1 && !memcmp(p, "ciao", 5)); munmap(p, 4096); close(f);
    DIR *d = opendir("mac-prova"); T(d); for (struct dirent *e; (e = readdir(d));) { n++; if (!strcmp(e->d_name, "è.txt")) seen = e->d_namlen == 6 && e->d_type == 8; } closedir(d); T(n == 3 && seen); before();
    T(!chdir("mac-prova") && getcwd(b, sizeof b) && !strcmp(strrchr(b, '/'), "/mac-prova") && realpath("../mac-prova/è.txt", r) && !strncmp(r, b, strlen(b)) && !chdir(".."));
    T(rmdir("mac-prova") == -1 && errno == 66 && !unlink("mac-prova/è.txt") && !rmdir("mac-prova"));
}

void *sem_open(const char *, int, ...); int sem_wait(void *), sem_trywait(void *), sem_post(void *), sem_unlink(const char *), lockf(int, int, long long);
static void named(void) {
    void *s = sem_open("/prova", O_CREAT | O_EXCL, 0600, 1), *t = sem_open("/prova", 0); int f;
    T(s != (void *)-1 && t == s && sem_open("/prova", O_CREAT | O_EXCL, 0600, 1) == (void *)-1 && errno == 17 && !sem_wait(s) && sem_trywait(s) == -1 && errno == EAGAIN && !sem_post(t) && !sem_trywait(s) && !sem_unlink("/prova") && sem_unlink("/prova") == -1);
    T((f = open("mac-blocco", O_RDWR | O_CREAT, 0600)) >= 0 && !lockf(f, 2, 0) && !lockf(f, 0, 0) && !close(f) && !unlink("mac-blocco"));
}
static void waits(void) {
    int v[2], q = kqueue(); char b[9]; struct kevent e[4]; struct timespec no = {0, 0}, some = {2, 0};
    T(q >= 0 && !socketpair(1, 1, 0, v));
    T(fcntl(v[0], F_SETFL, O_NONBLOCK) == 0 && (fcntl(v[0], F_GETFL) & O_NONBLOCK) && read(v[0], b, 9) == -1 && errno == EAGAIN);
    struct kevent k = {v[0], -1, 1, 0, 0, "dato"}; T(!kevent(q, &k, 1, 0, 0, 0) && kevent(q, 0, 0, e, 4, &no) == 0);
    write(v[1], "abc", 3); T(kevent(q, 0, 0, e, 4, &some) == 1 && e[0].ident == v[0] && e[0].filter == -1 && e[0].data == 3 && !strcmp(e[0].udata, "dato"));
    struct pollfd p = {v[0], 1, 0}; T(poll(&p, 1, 0) == 1 && p.revents == 1 && read(v[0], b, 9) == 3);
    struct kevent t = {5, -7, 1 | 0x10, 0, 20, 0}; T(kevent(q, &t, 1, e, 4, &some) == 1 && e[0].filter == -7 && e[0].ident == 5 && kevent(q, 0, 0, e, 4, &no) == 0);
    struct kevent u = {1, -10, 1 | 0x20, 0, 0, 0}; T(!kevent(q, &u, 1, 0, 0, 0)); u.fflags = 0x1000000; u.flags = 0; T(!kevent(q, &u, 1, 0, 0, 0) && kevent(q, 0, 0, e, 4, &some) == 1 && e[0].filter == -10);
    close(v[1]); T(kevent(q, 0, 0, e, 4, &some) == 1 && e[0].flags & 0x8000); close(v[0]); T(kevent(q, 0, 0, e, 4, &no) == 0); close(q);
}

// Un figlio atteso con `kqueue` (Node), un descrittore passato in un socket, uno stack che finisce dove dice (V8).
struct iov { void *p; size_t n; }; struct msg { void *name; unsigned nlen; struct iov *v; int n; void *ctl; unsigned clen; int flags; };
long sendmsg(int, const struct msg *, int), recvmsg(int, struct msg *, int); int socketpair(int, int, int, int *); void *pthread_get_stackaddr_np(void *);
static void *top(void *a) { return (void *)((char *)pthread_get_stackaddr_np(pthread_self()) > (char *)__builtin_frame_address(0)); }
static void kids(void) {
    int q = kqueue(), g[2], s[2], p[2], w = 0; pid_t k; struct kevent e[2]; char b[8] = ""; pthread_t t; void *r = 0; struct timespec some = {5, 0};
    T(!pipe(g)); if (!(k = fork())) { read(g[0], b, 1); _exit(3); }
    struct kevent c = {k, -5, 1 | 0x10, 0x80000000u, 0, "figlio"}; T(!kevent(q, &c, 1, 0, 0, 0)); write(g[1], "x", 1);
    T(kevent(q, 0, 0, e, 2, &some) == 1 && e[0].ident == k && e[0].filter == -5 && e[0].fflags & 0x80000000u && !strcmp(e[0].udata, "figlio") && waitpid(k, &w, 0) == k && w == 3 << 8);
    c.ident = 1 << 22; T(kevent(q, &c, 1, 0, 0, 0) == -1 && errno == 3); close(q); close(g[0]); close(g[1]);
    unsigned h[4] = {16, 0xFFFF, 1, 0}, i[4] = {0}; struct iov v = {"c", 1}, u = {b, 8}; T(!socketpair(1, 1, 0, s) && !pipe(p)); h[3] = p[0];
    struct msg o = {0, 0, &v, 1, h, 16, 0}, n = {0, 0, &u, 1, i, 16, 0}; T(sendmsg(s[0], &o, 0) == 1 && recvmsg(s[1], &n, 0) == 1 && n.clen == 16 && i[0] == 16 && i[1] == 0xFFFF && i[2] == 1 && i[3] != p[0]);
    write(p[1], "vivo", 4); T(read(i[3], b, 8) == 4 && !memcmp(b, "vivo", 4)); close(i[3]); close(p[0]); close(p[1]); close(s[0]); close(s[1]);
    T(!pthread_create(&t, 0, top, 0) && !pthread_join(t, &r) && r && top(0));
}
static void processes(char *self) {
    int p[2], s = 0; char b[64] = ""; pid_t k; extern char ***_NSGetEnviron(void);
    T(!pipe(p)); if (!(k = fork())) { dup2(p[1], 1); close(p[0]); execvp(self, (char *[]){self, "figlio", 0}); _exit(9); }
    close(p[1]); T(read(p[0], b, 63) == 5 && !strcmp(b, "sono\n") && waitpid(k, &s, 0) == k && s == 7 << 8); close(p[0]);
    T(!posix_spawnp(&k, self, 0, 0, (char *[]){self, "muto", 0}, *_NSGetEnviron()) && waitpid(k, &s, 0) == k && s == 5 << 8);
    if (!(k = fork())) abort(); T(waitpid(k, &s, 0) == k && (s & 127) == 6);
}

static void machine(void) {
    int n = 0; size_t z = sizeof n; long m = 0; unsigned u = 1024; char b[1024];
    T(!sysctlbyname("hw.ncpu", &n, &z, 0, 0) && n > 0 && z == 4); z = 8; T(!sysctlbyname("hw.memsize", &m, &z, 0, 0) && m > 1 << 20); T(sysctlbyname("non.esiste", &n, &z, 0, 0) == -1 && errno == ENOENT);
    T(!_NSGetExecutablePath(b, &u) && b[0] == '/' && !access(b, 1));
    int (*f)(const char *) = dlsym((void *)-2, "atoi"); T(f && f("12") == 12 && table[1]("7") == 7); T(!dlopen("/non/esiste.dylib", 2) && dlerror()); T(!dlsym((void *)-2, "non_esiste"));
}

static void patterns(void) {
    static const struct { const char *p, *t; int f; const char *want; } v[] = {{"a*b", "xaaab", 0, "1-5"}, {"\\(ab\\)*c", "ababc", 0, "0-5 2-4"}, {"(a|ab)(c|bcd)", "abcd", 1, "0-4 0-1 1-4"}, {"^[[:alpha:]]+ ([0-9]{2,3})$", "ciao 123", 1, "0-8 5-8"}, {"\\(a.\\)\\1", "abab", 0, "0-4 0-2"},
        {"HELLO", "say hello", 3, "4-9"}, {"[^a-c]+", "abcdef", 1, "3-6"}, {"a{2}", "aaa", 1, "0-2"}, {"(", "x", 1, "err 8"}, {"[a", "x", 1, "err 7"}, {"(a*)*", "aaab", 1, "0-3 0-3"}, {"^b", "a\nb", 9, "2-3"}, {"f.!", "caffè!", 1, "3-7"}, {"\\.txt$", "uno.txt", 0, "3-7"}, {"(a|b|c)*d", "abcabcd", 1, "0-7 5-6"}, {"x", "abc", 1, "err 1"}, {"[[:<:]]due", "undue due", 1, "6-9"}};
    for (unsigned i = 0; i < sizeof v / sizeof *v; i++) {
        regex_t r; regmatch_t g[3]; char b[99] = ""; int e = regcomp(&r, v[i].p, v[i].f);
        if (!e) { e = regexec(&r, v[i].t, 3, g, 0); regfree(&r); }
        if (e) sprintf(b, "err %d", e); else for (int k = 0; k < 3 && g[k].rm_so >= 0; k++) sprintf(b + strlen(b), "%s%ld-%ld", k ? " " : "", g[k].rm_so, g[k].rm_eo);
        if (strcmp(b, v[i].want)) { bad++; printf("%s: «%s» invece di «%s»\n", v[i].p, b, v[i].want); }
    }
}

// `putc` com'è negli header del Mac, la scrittura diretta della libreria `fmt`, i semafori di Mach, le pile di `ucontext.h`.
static int sputc(int c, FILE *f) { return --f->_w >= 0 || (f->_w >= f->_lbfsize && c != 10) ? (*f->_p++ = c) : __swbuf(c, f); }
static ucontext_t home, away, end; static int steps; static void hop(int a, int b) { steps = a * 10 + b; swapcontext(&away, &home); steps++; } static void after(void) { steps += 100; setcontext(&home); }
static void *lift(void *s) { usleep(2000); semaphore_signal(*(unsigned *)s); return 0; }
static void direct(void) {
    char b[9000], *n = "/tmp/hmac-direct"; FILE *f = fopen(n, "w+"); int k = 0;
    for (int i = 0; i < 6000; i++) k += sputc('a' + i % 26, f) != 'a' + i % 26;
    fputs("-mezzo-", f); sputc(0, f); --f->_p; ++f->_w; memcpy(f->_p, "fmt", 3); f->_p += 3; f->_w -= 3; T(!k && ftell(f) == 6010); fprintf(f, "%d", 7); sputc('\n', f);
    rewind(f); T(fread(b, 1, 9000, f) == 6012 && !memcmp(b + 6000, "-mezzo-fmt7\n", 12) && b[27] == 'b'); fclose(f); remove(n);
    unsigned s; pthread_t t; T(!semaphore_create(mach_task_self_, &s, 0, 0)); T(semaphore_timedwait(s, (attesa){0, 1000000}) == 49); pthread_create(&t, 0, lift, &s); T(!semaphore_wait(s)); pthread_join(t, 0); semaphore_destroy(mach_task_self_, s);
    static char one[65536], two[65536]; getcontext(&away); getcontext(&end); away.uc_stack.ss_sp = one; end.uc_stack.ss_sp = two; away.uc_stack.ss_size = end.uc_stack.ss_size = 65536; away.uc_link = &end; end.uc_link = 0;
    makecontext(&away, (void (*)())hop, 2, 4, 2); makecontext(&end, after, 0); swapcontext(&home, &away); T(steps == 42); swapcontext(&home, &away); T(steps == 143);
}

int main(int n, char **v) {
    if (n > 1) { if (v[1][0] == 'f') puts("sono"); return v[1][0] == 'f' ? 7 : 5; }
    T(born == 42);
    threads(); ferma(); signals(); files(); named(); waits(); kids(); processes(v[0]); machine(); patterns(); direct();
    printf("%d errori\n", bad);
    return bad > 99 ? 99 : bad;
}
