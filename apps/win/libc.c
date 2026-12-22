// Prova della libreria C (`apps/hcrt`): ogni riga che non torna viene scritta, e l'uscita è quante sono.
// La stessa fonte compilata su Linux (`gcc libc.c -lm`) controlla che le attese siano quelle del C.
// Si rifà con: x86_64-w64-mingw32-gcc -Os -s -D__USE_MINGW_ANSI_STDIO=0 -fno-builtin -o ../bin/win-libc-x86_64.exe libc.c
#include <ctype.h>
#include <errno.h>
#include <limits.h>
#include <locale.h>
#include <math.h>
#include <setjmp.h>
#include <signal.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include <wchar.h>

static int bad;
#define T(x) do { if (!(x)) { bad++; printf("%d: %s\n", __LINE__, #x); } } while (0)
static char b[4096];
#define F(want, ...) do { int n = sprintf(b, __VA_ARGS__); if (strcmp(b, want) || n != (int)strlen(want)) { bad++; printf("%d: «%s» invece di «%s»\n", __LINE__, b, want); } } while (0)

static int up(const void *a, const void *c) { return *(const int *)a - *(const int *)c; }
static int hits;
static void on(int s) { hits += s; }
static jmp_buf jb;
static void deep(int n) { if (n) deep(n - 1); else longjmp(jb, 7); }
static void bye(void) { fputs("fine\n", stdout); }

static void text(void) {
    F("  -42|42   |00042|+42| 42", "%5d|%-5d|%05d|%+d|% d", -42, 42, 42, 42, 42);
    F("ff|FF|0xff|017|4294967295", "%x|%X|%#x|%#o|%u", 255, 255, 255, 15, -1);
    F("00007|     007|", "%.5d|%8.3d|%.0d", 7, 7, 0);
    F("-9223372036854775808 18446744073709551615", "%lld %llu", (long long)INT64_MIN, (unsigned long long)-1);
    F("-1 255 -1 65535", "%hhd %hhu %hd %hu", 255, 255, 65535, 65535);
    F("abc|  abc|abc  |ab|x%", "%s|%5s|%-5s|%.2s|%c%%", "abc", "abc", "abc", "abc", 'x');
    F("   7|7   |3.1", "%*d|%-*d|%.*f", 4, 7, 4, 7, 1, 3.14);
    F("3.141593|3.14|3|3.|1234567.000000", "%f|%.2f|%.0f|%#.0f|%f", M_PI, M_PI, M_PI, M_PI, 1234567.0);
    F("3.141593e+00|1.00E-10|1e+100", "%e|%.2E|%.0e", M_PI, 1e-10, 1e100);
    F("0.0001|1e-05|100000|1e+06|1.5|1.50000", "%g|%g|%g|%g|%g|%#g", 1e-4, 1e-5, 1e5, 1e6, 1.5, 1.5);
    F("0.10000000000000001|-0|0.5", "%.17g|%g|%g", 0.1, -0.0, 0.5);
    F("inf -inf   inf|INF", "%f %f %5f|%F", INFINITY, -INFINITY, INFINITY, INFINITY);
    F("0x1.8p+1|0x1p-2|-0x1.9p+3", "%a|%a|%a", 3.0, 0.25, -12.5);
    F("0002.50|+2.5|0.3|2", "%07.2f|%+.1f|%.1f|%.0f", 2.5, 2.5, 0.25001, 2.5);
    F("è 5", "%ls %d", L"\u00e8", 5);
    T(snprintf(b, 4, "%s", "abcdef") == 6 && !strcmp(b, "abc"));
    T(snprintf(NULL, 0, "%d", 12345) == 5);
    int i = 0, n = 0; unsigned u = 0; double d = 0; float f = 0; char s[32], c = 0; long long l = 0;
    T(sscanf(" 12 0x1f 3.5e2 parola", "%d %x %lf %31s", &i, &u, &d, s) == 4 && i == 12 && u == 31 && d == 350 && !strcmp(s, "parola"));
    T(sscanf("a=5,-7;zz", "a=%d,%lld;%c%n", &i, &l, &c, &n) == 3 && i == 5 && l == -7 && c == 'z' && n == 8);
    T(sscanf("abc123]", "%[a-c]%2d%[^]]", s, &i, b) == 3 && !strcmp(s, "abc") && i == 12 && !strcmp(b, "3"));
    T(sscanf("x", "%d", &i) == 0 && sscanf("", "%d", &i) == -1 && sscanf("1.25", "%f", &f) == 1 && f == 1.25f);
    T(strtol("  -0x1Fz", NULL, 16) == -31 && strtol("077", NULL, 0) == 63 && strtoul("-1", NULL, 10) == ULONG_MAX);
    char *e; errno = 0;
    T(strtoll("99999999999999999999", &e, 10) == INT64_MAX && errno == ERANGE && !*e);
    T(strtod("1e3x", &e) == 1000 && *e == 'x' && strtod(".5", NULL) == .5 && strtod("0x1.8p1", NULL) == 3 && isinf(strtod("-inf", NULL)));
    T(strtod("e5", &e) == 0 && *e == 'e' && strtod("5e", &e) == 5 && *e == 'e' && strtod("179769313486231570e291", NULL) > 1e308);
    T(!strcmp(strstr("uno due", "due"), "due") && !strstr("a", "b") && strspn("aab", "a") == 2 && strcspn("aab", "b") == 2);
    strcpy(b, "a,b;;c"); T(!strcmp(strtok(b, ",;"), "a") && !strcmp(strtok(NULL, ",;"), "b") && !strcmp(strtok(NULL, ",;"), "c") && !strtok(NULL, ",;"));
    strcpy(b, "0123456789"); memmove(b + 2, b, 8); T(!strcmp(b, "0101234567")); memmove(b, b + 2, 8); T(!strcmp(b, "0123456767"));
    memset(s, 'q', 32); strncpy(s, "ab", 5); T(!memcmp(s, "ab\0\0\0q", 6)); T(memcmp("a\xff", "a\x01", 2) > 0 && strcmp("a", "b") < 0 && strncmp("abc", "abd", 2) == 0);
    T(strrchr("a/b/c", '/')[1] == 'c' && strchr("abc", 0)[0] == 0 && memchr("abc", 'c', 3) && !memchr("abc", 'c', 2) && strpbrk("abc", "cb")[0] == 'b');
    T(isalpha('z') && !isalpha('1') && isspace('\t') && isxdigit('F') && ispunct('!') && toupper('a') == 'A' && tolower('Z') == 'z' && !isprint(127) && isprint(' '));
    T(wcslen(L"ciao") == 4 && !wcscmp(wcschr(L"ciao", 'a'), L"ao") && towupper(0xe8) == 0xc8);
    T(!strcmp(localeconv()->decimal_point, "."));
}

static void numbers(void) {
    int v[] = {5, 3, 9, -1, 3, 0, 12, 7}, k = 9;
    qsort(v, 8, sizeof *v, up);
    for (int i = 1; i < 8; i++) T(v[i - 1] <= v[i]);
    T(*(int *)bsearch(&k, v, 8, sizeof *v, up) == 9); k = 4; T(!bsearch(&k, v, 8, sizeof *v, up));
    int e; double w;
    T(fabs(sin(1) - 0.8414709848078965) < 1e-15 && fabs(pow(2, .5) - sqrt(2)) < 1e-15 && floor(-1.5) == -2 && ceil(-1.5) == -1 && round(2.5) == 3 && fmod(7, 3) == 1);
    T(frexp(8, &e) == .5 && e == 4 && ldexp(1, 10) == 1024 && modf(-3.25, &w) == -.25 && w == -3 && hypot(3, 4) == 5 && fabs(cbrt(27) - 3) < 1e-15 && log2(8) == 3 && lround(-2.5) == -3);
    T(div(-7, 2).quot == -3 && div(-7, 2).rem == -1 && lldiv(-7, 2).rem == -1 && abs(-3) == 3 && atoi("-12a") == -12 && atof("2.5") == 2.5);
    srand(1); int a = rand(); srand(1); T(a == rand());
    time_t t = 951782400; struct tm *g = gmtime(&t);
    T(g->tm_year == 100 && g->tm_mon == 1 && g->tm_mday == 29 && g->tm_wday == 2 && g->tm_yday == 59);
    T(strftime(b, 99, "%Y-%m-%d %H:%M:%S %a %b %j %%", g) == 33 && !strcmp(b, "2000-02-29 00:00:00 Tue Feb 060 %"));
    struct tm m = {.tm_year = 125, .tm_mon = 13, .tm_mday = 31}; mktime(&m); T(m.tm_year == 126 && m.tm_mon == 2 && m.tm_mday == 3);
    T(time(NULL) > 1700000000 && clock() >= 0);
}

static void memory(void) {
    unsigned char *p[200];
    for (int r = 0; r < 3; r++) {
        for (int i = 0; i < 200; i++) { size_t n = (size_t)i * i + 1; p[i] = malloc(n); T(p[i] && !((uintptr_t)p[i] & 15)); memset(p[i], i, n); }
        for (int i = 0; i < 200; i += 2) { size_t n = (size_t)i * i + 1; p[i] = realloc(p[i], n * 2); T(p[i][0] == i && p[i][n - 1] == i); }
        for (int i = 0; i < 200; i++) { T(p[i][(size_t)i * i] == i); free(p[i]); }
    }
    char *z = calloc(1000, 3); int s = 0; for (int i = 0; i < 3000; i++) s |= z[i]; T(!s); free(z); free(NULL);
    T(!malloc((size_t)-100) && !calloc((size_t)-1, 2));
}

static void files(void) {
    const char *n = "hcrt-prova.txt";
    FILE *f = fopen(n, "wb"); T(f); if (!f) return;
    T(fprintf(f, "uno %d\n", 1) == 6 && fputs("due\n", f) >= 0 && fputc('t', f) == 't' && fwrite("re\n\n", 1, 4, f) == 4 && ftell(f) == 15);
    T(!fclose(f)); f = fopen(n, "r"); T(f && fgets(b, 99, f) && !strcmp(b, "uno 1\n") && ftell(f) == 6);
    T(fgetc(f) == 'd' && ungetc('D', f) == 'D' && fgetc(f) == 'D' && fgetc(f) == 'u'); T(!fseek(f, -2, SEEK_END) && fgetc(f) == '\n' && fgetc(f) == '\n' && !feof(f) && fgetc(f) == EOF && feof(f));
    rewind(f); int k = 0; char s[9]; T(!feof(f) && fscanf(f, "%8s %d", s, &k) == 2 && k == 1 && !strcmp(s, "uno")); fclose(f);
    f = fopen(n, "r+b"); T(f && fread(b, 1, 3, f) == 3 && !fseek(f, 0, SEEK_CUR) && fputc('!', f) == '!' && !fseek(f, 0, SEEK_SET) && fread(b, 1, 99, f) == 15 && !memcmp(b, "uno!1\ndue", 9)); fclose(f);
    f = fopen(n, "a"); fputs("coda", f); fclose(f); f = fopen(n, "rb"); T(!fseek(f, 0, SEEK_END) && ftell(f) == 19); fclose(f);
    f = fopen(n, "wb"); for (int i = 0; i < 30000; i++) fprintf(f, "%d\n", i); fclose(f);
    f = fopen(n, "r"); k = 0; while (fgets(b, 99, f)) T(atoi(b) == k++); T(k == 30000); fclose(f);
#ifdef _WIN32
    f = fopen(n, "wb"); fputs("a\r\nb\rc\r\n", f); fclose(f); f = fopen(n, "r"); T(fread(b, 1, 99, f) == 6 && !memcmp(b, "a\nb\rc\n", 6)); fclose(f);
#endif
    T(!rename(n, "hcrt-altro.txt") && !fopen(n, "r") && errno == ENOENT && !remove("hcrt-altro.txt") && remove("hcrt-altro.txt"));
    T(!strcmp(strerror(ENOENT), "No such file or directory"));
}

int main(int c, char **v) {
#ifndef _WIN32
    setlocale(LC_ALL, "C.UTF-8");
#endif
    atexit(bye);
    text(); numbers(); memory(); files();
    int r = setjmp(jb); if (!r) deep(5); T(r == 7);
    signal(SIGTERM, on); raise(SIGTERM); T(hits == SIGTERM);
    T(getenv("PATH") && !getenv("NON_ESISTE_"));
    for (int i = 1; i < c; i++) printf("[%s]", v[i]);
    printf("\n%d errori\n", bad);
    return bad > 99 ? 99 : bad;
}
