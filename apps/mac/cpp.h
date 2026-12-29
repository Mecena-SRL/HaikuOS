// Quel poco che `apps/win/cpp.cpp` usa di Windows e della libreria C++, scritto da noi: così la stessa prova delle eccezioni gira
// anche sul Mac. I tipi di `std` sono quelli della libreria di sistema (`apps/hmac/src/cxx.rs`), qui ci sono solo le firme.
#pragma once
extern "C" {
#include "mac.h"
}
#define __declspec(x) __attribute__((x))
#define WINAPI
#define CALLBACK
#define INFINITE 0
#define EXCEPTION_ACCESS_VIOLATION SIGSEGV
#define EXCEPTION_CONTINUE_SEARCH 0
#define EXCEPTION_CONTINUE_EXECUTION (-1)
typedef int LONG; typedef void *DWORD; typedef pthread_t HANDLE; typedef unsigned long ULONG_PTR;
struct EXCEPTION_RECORD { int ExceptionCode; ULONG_PTR ExceptionInformation[2]; };
#ifdef __aarch64__
struct CONTEXT { ULONG_PTR Rax, altri[31], Rip; };    // x0, x1-x30 e la pila, pc
#else
struct CONTEXT { ULONG_PTR Rax, altri[15], Rip; };
#endif
struct EXCEPTION_POINTERS { EXCEPTION_RECORD *ExceptionRecord; CONTEXT *ContextRecord; };
static LONG (*gestore)(EXCEPTION_POINTERS *);
// Il contesto di un segnale: al byte 48 il puntatore ai registri, dopo 16 byte di dati dell'errore.
static void segnale(int s, siginfo_t *i, void *u) { EXCEPTION_RECORD r = {s, {0, (ULONG_PTR)i->si_addr}}; EXCEPTION_POINTERS e = {&r, (CONTEXT *)(*(char **)((char *)u + 48) + 16)}; if (gestore(&e) != EXCEPTION_CONTINUE_EXECUTION) abort(); }
static void *AddVectoredExceptionHandler(int, LONG (*f)(EXCEPTION_POINTERS *)) { gestore = f; struct sigaction a = {segnale, 0, SA_SIGINFO}; sigaction(SIGSEGV, &a, 0); return 0; }
static void RemoveVectoredExceptionHandler(void *) { signal(SIGSEGV, 0); }
static pthread_t CreateThread(void *, long, void *(*f)(void *), void *a, int, void *) { pthread_t t; pthread_create(&t, 0, f, a); return t; }
static void WaitForSingleObject(pthread_t t, int) { pthread_join(t, 0); }
void *operator new(size_t), *operator new[](size_t); void operator delete(void *) noexcept, operator delete(void *, size_t) noexcept, operator delete[](void *) noexcept;
namespace std {
class type_info { protected: const char *n; public: virtual ~type_info(); const char *name() const { return (const char *)((unsigned long)n << 1 >> 1); } bool operator==(const type_info &o) const { return n == o.n || !strcmp(name(), o.name()); } };
class exception { public: exception() noexcept {} virtual ~exception() noexcept; virtual const char *what() const noexcept; };
class bad_alloc : public exception { public: ~bad_alloc() noexcept override; const char *what() const noexcept override; };
void terminate() noexcept __attribute__((noreturn)); void (*set_terminate(void (*)()) noexcept)();
}
// Da qui in giù le cose stanno in `libc++` (quella di LLVM, in `apps/hmac/libc++`): bastano le firme.
namespace std { inline namespace __1 {
template <class C> struct char_traits; template <class T> class allocator;
template <class C, class T, class A> class basic_string { size_t dentro[3]; public: basic_string(const basic_string &); ~basic_string(); basic_string &append(const C *); basic_string &assign(const C *); };
template <class C, class T> class basic_ostream { public: basic_ostream &operator<<(int), &operator<<(double), &flush(); };
typedef basic_string<char, char_traits<char>, allocator<char>> string; string to_string(int); int stoi(const string &, size_t *, int); extern basic_ostream<char, char_traits<char>> cout;
} class logic_error : public exception { void *testo; public: ~logic_error() noexcept override; const char *what() const noexcept override; }; class invalid_argument : public logic_error { public: ~invalid_argument() noexcept override; }; }
