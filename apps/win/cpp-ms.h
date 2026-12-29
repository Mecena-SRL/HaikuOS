// Quel poco che `cpp.cpp` usa di Windows e della libreria C++, scritto da noi: serve a compilarlo nella forma di
// Visual C++ senza le intestazioni di Microsoft (`cpp-ms.sh`).
typedef unsigned long DWORD;
typedef long LONG;
typedef void *HANDLE;
typedef __SIZE_TYPE__ ULONG_PTR;
#define WINAPI __stdcall
#define CALLBACK __stdcall
#define INFINITE 0xFFFFFFFF
#define EXCEPTION_ACCESS_VIOLATION 0xC0000005
#define EXCEPTION_INT_DIVIDE_BY_ZERO 0xC0000094
#define EXCEPTION_EXECUTE_HANDLER 1
#define EXCEPTION_CONTINUE_SEARCH 0
#define EXCEPTION_CONTINUE_EXECUTION (-1)
#define GetExceptionCode _exception_code
#define GetExceptionInformation() ((EXCEPTION_POINTERS *)_exception_info())
#define AbnormalTermination _abnormal_termination
struct EXCEPTION_RECORD { DWORD ExceptionCode, Flags; void *Next, *Address; DWORD N; ULONG_PTR ExceptionInformation[15]; };
#ifdef __i386__
struct CONTEXT { char prima[0xB0]; DWORD Eax, Ebp, Eip; };
#else
struct CONTEXT { char prima[0x78]; ULONG_PTR Rax, altri[15], Rip; };
#endif
struct EXCEPTION_POINTERS { EXCEPTION_RECORD *ExceptionRecord; CONTEXT *ContextRecord; };
extern "C" {
unsigned long __cdecl _exception_code(void);
void *__cdecl _exception_info(void);
int __cdecl _abnormal_termination(void);
__declspec(dllimport) HANDLE WINAPI CreateThread(void *, ULONG_PTR, DWORD(WINAPI *)(void *), void *, DWORD, DWORD *);
__declspec(dllimport) DWORD WINAPI WaitForSingleObject(HANDLE, DWORD);
__declspec(dllimport) void *WINAPI AddVectoredExceptionHandler(DWORD, LONG(CALLBACK *)(EXCEPTION_POINTERS *));
__declspec(dllimport) DWORD WINAPI RemoveVectoredExceptionHandler(void *);
int printf(const char *, ...);
int strcmp(const char *, const char *);
int fflush(void *);
void *malloc(size_t);
void free(void *);
void exit(int);
int __std_type_info_compare(const void *, const void *);
int _fltused = 1;
}
#define stdout nullptr
class type_info {
public:
    virtual ~type_info();
    bool operator==(const type_info &o) const { return __std_type_info_compare(&p, &o.p) == 0; }
    void *p;
    char d[1];
};
type_info::~type_info() {}
// La tabella delle sue funzioni, che i descrittori dei tipi nominano: clang 18 si rompe a scriverla da sé.
__asm__(".section .rdata,\"dr\"\n.globl \"??_7type_info@@6B@\"\n\"??_7type_info@@6B@\":\n.quad 0\n.text\n");
namespace std {
using ::type_info;
class exception {
public:
    const char *w = "eccezione";
    bool f = false;
    virtual ~exception() {}
    virtual const char *what() const { return w; }
};
}
void *operator new(size_t n) { return malloc(n); }
void operator delete(void *p) noexcept { free(p); }
void operator delete(void *p, size_t) noexcept { free(p); }
int main(int, char **);
extern "C" void avvio() { exit(main(1, nullptr)); }
