// Prova di un programma con la sua libreria, e di `pthread` (thread nati fermi, semafori). Nella cartella `apps/bin`:
// x86_64-w64-mingw32-gcc -Os -s -shared -DDLL -o win-dll-x86_64.dll ../win/dll.c
// x86_64-w64-mingw32-gcc -Os -s -static -o win-dll-x86_64.exe ../win/dll.c win-dll-x86_64.dll -lpthread
#include <stdio.h>
#include <stdlib.h>
#include <windows.h>
#ifdef DLL
static int pronta;
BOOL WINAPI DllMain(HINSTANCE h, DWORD perche, LPVOID x) { if (perche == DLL_PROCESS_ATTACH) pronta = 40; return TRUE; }
__declspec(dllexport) int somma(int a) { return pronta + a; }
__declspec(dllexport) char *testo(void) { char *p = malloc(20); if (p) sprintf(p, "dalla dll %d", pronta); return p; }
#else
#include <pthread.h>
#ifdef _WIN64
#define LIB "win-dll-x86_64.dll"
#else
#define LIB "win-dll-i686.dll"
#endif
__declspec(dllimport) int somma(int);
__declspec(dllimport) char *testo(void);
static pthread_mutex_t m = PTHREAD_MUTEX_INITIALIZER;
static int n;
static __thread int mio;
static void *giro(void *a) {
    for (int i = 0; i < 1000; i++) { pthread_mutex_lock(&m); n++; mio++; pthread_mutex_unlock(&m); }
    return (void *)(size_t)mio;
}
int main(void) {
    char *p = testo();
    int (*g)(int) = (void *)GetProcAddress(GetModuleHandleA(LIB), "somma");
    printf("%s, %d %d\n", p, somma(2), g ? g(3) : -1);
    free(p);
    pthread_t t[4];
    int s = 0;
    for (int i = 0; i < 4; i++) pthread_create(t + i, 0, giro, 0);
    for (int i = 0; i < 4; i++) { void *r; pthread_join(t[i], &r); s += (int)(size_t)r; }
    printf("%d %d\n", n, s);
    return 0;
}
#endif
