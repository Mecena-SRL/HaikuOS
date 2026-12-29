// Eccezioni e tipi del C++ nel layer Windows (apps/hcrt/src/{seh,cxx}.rs). Lo stesso file con due compilatori:
// x86_64-w64-mingw32-g++ -O2 -s -static -o apps/bin/win-cpp-x86_64.exe apps/win/cpp.cpp
// e nella forma di Visual C++, con clang e senza intestazioni di Microsoft: apps/win/cpp-ms.sh 3|4|32 (win-cpp3, win-cpp4, e a 32 bit)
#ifdef MS
#include "cpp-ms.h"
#else
#include <cstdio>
#include <cstring>
#include <exception>
#include <typeinfo>
#include <windows.h>
#endif

static int errori, passo;
#define VERO(x) do { if (!(x)) { errori++; printf("errore alla riga %d: %s\n", __LINE__, #x); } } while (0)

struct Traccia { int n; Traccia(int n) : n(n) {} ~Traccia() { passo = passo * 10 + n; } };
struct Base { int b = 1; virtual ~Base() {} virtual int chi() { return 1; } };
struct Lato { int l = 7; virtual ~Lato() {} };
struct Figlia : Base, Lato { int f = 2; int chi() override { return 2; } };
struct Virtuale : virtual Base { int v = 9; };
struct Contata { static int vive; int n; Contata(int n) : n(n) { vive++; } Contata(const Contata &c) : n(c.n) { vive++; } ~Contata() { vive--; } };
int Contata::vive;

__declspec(noinline) void lancia(int che) {
    Traccia t(1);
    switch (che) {
    case 0: throw 42;
    case 1: throw "testo";
    case 2: throw Figlia();
    case 3: throw Contata(5);
    case 4: throw new Figlia();
    case 5: throw 2.5;
    case 6: throw Virtuale();
    case 7: throw std::exception();
    }
}
__declspec(noinline) int prendi(int che) {
    Traccia t(2);
    try {
        Traccia u(3);
        lancia(che);
    } catch (int n) { return n;
    } catch (const char *s) { return strcmp(s, "testo") == 0 ? 100 : -1;
    } catch (Lato &l) { return l.l + 200;
    } catch (Contata c) { return c.n + 300 + 10 * Contata::vive;
    } catch (Lato *l) { int n = l->l + 400; delete l; return n;
    } catch (Base &b) { return b.b + 500;
    } catch (std::exception &e) { return e.what() ? 600 : -1;
    } catch (...) { return 700; }
    return 0;
}
// Un'eccezione da dentro un `catch`, e `throw;`.
__declspec(noinline) int annidate() {
    int r = 0;
    try {
        try {
            Traccia t(4);
            lancia(3);
        } catch (Contata &c) {
            r = c.n;
            try { Traccia t(5); throw; } catch (Contata &d) { r = r * 10 + d.n; }
            try { lancia(0); } catch (int n) { r += n; }
            Traccia t(6);
            throw Contata(c.n + 1);
        }
    } catch (Contata &c) { r = r * 10 + c.n; }
    return r;
}
__declspec(noinline) int ciclo() {
    int s = 0;
    for (int i = 0; i < 2000; i++) {
        try { if (i % 2) throw i; s++; } catch (int n) { s += n % 3; continue; }
    }
    return s;
}
__declspec(noinline) double numeri(double a, double b) {
    double c = a * b, d = a + b, e = a - b, f = a / b;
    try { lancia(5); } catch (double x) { return c + d * x + e + f; }
    return 0;
}

#ifdef MS
// `__try` del C, con un errore vero della CPU.
// clang mette nelle tabelle solo le chiamate: l'errore sta in una funzione a parte.
__declspec(noinline) int leggi(volatile int *p, int d) { return *p / d; }
static DWORD dove(EXCEPTION_POINTERS *e, ULONG_PTR *a) { *a = e->ExceptionRecord->ExceptionInformation[1]; return e->ExceptionRecord->ExceptionCode == EXCEPTION_ACCESS_VIOLATION; }
__declspec(noinline) int con_try(volatile int *p, int d) {
    int r = 0;
    ULONG_PTR a = 0;
    __try {
        __try { r = leggi(p, d); } __finally { r += AbnormalTermination() ? 1000 : 1; }
    } __except (GetExceptionCode() == EXCEPTION_INT_DIVIDE_BY_ZERO ? EXCEPTION_EXECUTE_HANDLER : dove(GetExceptionInformation(), &a)) {
        r += GetExceptionCode() == EXCEPTION_INT_DIVIDE_BY_ZERO ? 5 : (int)a;
    }
    return r;
}
#endif

#ifdef __i386__
#define Rip Eip
#define Rax Eax
#endif
static volatile int visti;
static LONG CALLBACK ripara(EXCEPTION_POINTERS *e) {
    if (e->ExceptionRecord->ExceptionCode == EXCEPTION_ACCESS_VIOLATION && e->ExceptionRecord->ExceptionInformation[1] == 0x1234) {
        visti++;
#ifdef __aarch64__
        e->ContextRecord->Rip += 4;    // un'istruzione
#else
        e->ContextRecord->Rip += 2;    // `mov eax, [rcx]`
#endif
        e->ContextRecord->Rax = 77;
        return EXCEPTION_CONTINUE_EXECUTION;
    }
    return EXCEPTION_CONTINUE_SEARCH;
}
#ifdef __aarch64__
__attribute__((noinline)) int storto(ULONG_PTR a) { return *(volatile int *)a; }
#else
__declspec(noinline) int storto(ULONG_PTR a) { int r; __asm__ volatile("mov (%1), %0" : "=a"(r) : "c"(a)); return r; }
#endif

static DWORD WINAPI filo(void *p) { *(int *)p = prendi(2) + annidate(); return 0; }

int main(int argc, char **) {
    int attesi[] = {42, 100, 207, 325, 407, 700, 501, 600};
    for (int i = 0; i < 8; i++) {
        passo = 0;
        int r = prendi(i);
        if (r != attesi[i] || passo != 132) { errori++; printf("lancio %d: %d, distruttori %d\n", i, r, passo); }
    }
    VERO(Contata::vive == 0);
    passo = 0;
    int r = annidate();
    VERO(r == 976);
    VERO(passo == 14516);
    VERO(Contata::vive == 0);
    VERO(ciclo() == 2000);
    VERO(numeri(3, 4) == 12 + 7 * 2.5 - 1 + 0.75);
    Figlia f;
    Virtuale v;
    Base *b = &f;
    Lato *l = &f;
    VERO(dynamic_cast<Figlia *>(b) == &f && dynamic_cast<Figlia *>(l) == &f && dynamic_cast<Lato *>(b) == l && dynamic_cast<Virtuale *>(b) == nullptr);
    b = &v;
    VERO(dynamic_cast<Virtuale *>(b) == &v && dynamic_cast<void *>(l) == &f && typeid(*l) == typeid(Figlia));
    int preso = 0;
    try { preso = dynamic_cast<Figlia &>(*b).f; } catch (std::exception &e) { preso = e.what() ? -1 : 0; }
    VERO(preso == -1);
#ifdef MS
    int uno = 12;
    VERO(con_try(&uno, 4) == 4);
    VERO(con_try(&uno, 0) == 1005);
    VERO(con_try((int *)0x40, 1) == 1064);
#endif
    void *h = AddVectoredExceptionHandler(1, ripara);
    VERO(storto(0x1234) == 77 && visti == 1);
    RemoveVectoredExceptionHandler(h);
    int esiti[4];
    HANDLE t[4];
    for (int i = 0; i < 4; i++) t[i] = CreateThread(0, 0, filo, esiti + i, 0, 0);
    for (int i = 0; i < 4; i++) { WaitForSingleObject(t[i], INFINITE); VERO(esiti[i] == 207 + 976); }
    printf("eccezioni: %d errori\n", errori);
    fflush(stdout);
    if (argc > 1) try { throw 1; } catch (long) {}
    return 0;
}
