// Prova della rete come la usano i programmi Go e .NET (apps/hcrt/src/ws.rs): operazioni sovrapposte, finite in una coda o
// con un evento, annullate, rifiutate. Dall'altra parte c'è l'eco di `rete.c`. In `apps/bin`:
// x86_64-w64-mingw32-gcc -Os -s -o win-coda-x86_64.exe ../win/coda.c -lws2_32
#include <winsock2.h>
#include <mswsock.h>
#include <stdio.h>
static HANDLE coda;
static LPFN_CONNECTEX collega;
static char b[200000];
static void finita(const char *cosa) {
    DWORD n = 0;
    ULONG_PTR k = 0;
    OVERLAPPED *o = NULL;
    BOOL ok = GetQueuedCompletionStatus(coda, &n, &k, &o, 5000);
    int e = ok ? 0 : GetLastError();
    printf("%s %d %lu %d %d\n", cosa, ok, n, (int)k, e);
}
static SOCKET apre(int chiave) {
    SOCKET s = WSASocketW(AF_INET, SOCK_STREAM, IPPROTO_TCP, NULL, 0, WSA_FLAG_OVERLAPPED);
    struct sockaddr_in a = {AF_INET};
    bind(s, (void *)&a, sizeof a);
    CreateIoCompletionPort((HANDLE)s, coda, chiave, 0);
    return s;
}
int main(void) {
    WSADATA d;
    WSAStartup(MAKEWORD(2, 2), &d);
    // Le librerie di sistema che Go vuole appena parte.
    HMODULE m = LoadLibraryExW(L"bcryptprimitives.dll", NULL, LOAD_LIBRARY_SEARCH_SYSTEM32);
    printf("%d %d\n", m != NULL, GetProcAddress(m, "ProcessPrng") != NULL);
    coda = CreateIoCompletionPort(INVALID_HANDLE_VALUE, NULL, 0, 0);
    SOCKET s = apre(7);
    if (s == INVALID_SOCKET) return printf("senza rete %d\n", WSAGetLastError());
    GUID g = WSAID_CONNECTEX;
    DWORD n, f = 0;
    printf("%d\n", WSAIoctl(s, SIO_GET_EXTENSION_FUNCTION_POINTER, &g, sizeof g, &collega, sizeof collega, &n, NULL, NULL));
    struct sockaddr_in a = {AF_INET, htons(80)};
    a.sin_addr.s_addr = inet_addr("10.1.2.3");
    OVERLAPPED o = {0}, l = {0}, w = {0};
    // Si collega e intanto manda cinque lettere.
    BOOL r = collega(s, (void *)&a, sizeof a, "prima", 5, NULL, &o);
    printf("collega %d %d\n", r, WSAGetLastError());
    finita("collegato");
    printf("%d\n", setsockopt(s, SOL_SOCKET, SO_UPDATE_CONNECT_CONTEXT, NULL, 0));
    WSABUF v[2] = {{2, b}, {3, b + 2}};
    WSARecv(s, v, 2, NULL, &f, &l, NULL);
    finita("letto");
    printf("%.5s\n", b);
    // Una lettura che aspetta, poi i dati.
    WSABUF x = {sizeof b, b}, y = {150000, b};
    int e = WSARecv(s, &x, 1, NULL, &f, &l, NULL);
    printf("legge %d %d, ", e, WSAGetLastError());
    e = WSAGetOverlappedResult(s, &l, &n, FALSE, &f);
    printf("%d %d\n", e, WSAGetLastError());
    WSASend(s, &(WSABUF){4, "ciao"}, 1, &n, 0, &w, NULL);
    finita("mandato");
    finita("letto");
    // Tanti dati: la scrittura può aspettare che l'altro legga, e le letture arrivano a pezzi.
    WSASend(s, &y, 1, NULL, 0, &w, NULL);
    long tot = 0;
    int mandati = 0;
    WSARecv(s, &(WSABUF){40000, b + 150000}, 1, NULL, &f, &l, NULL);
    while (tot < 150000 || !mandati) {
        ULONG_PTR k;
        OVERLAPPED *q;
        if (!GetQueuedCompletionStatus(coda, &n, &k, &q, 5000)) break;
        if (q == &w) { mandati = n; continue; }
        tot += n;
        if (tot < 150000) WSARecv(s, &(WSABUF){40000, b + 150000}, 1, NULL, &f, &l, NULL);
    }
    printf("tanti %d %ld\n", mandati, tot);
    // Con un evento, senza coda (il primo bit).
    HANDLE ev = CreateEventW(NULL, TRUE, FALSE, NULL);
    l.hEvent = (HANDLE)((ULONG_PTR)ev | 1);
    WSARecv(s, &x, 1, NULL, &f, &l, NULL);
    printf("evento %lu ", WaitForSingleObject(ev, 20));
    send(s, "uno", 3, 0);
    printf("%lu ", WaitForSingleObject(ev, 5000));
    e = WSAGetOverlappedResult(s, &l, &n, TRUE, &f);
    printf("%d %lu\n", e, n);
    // Annullata: finisce lo stesso, con il suo errore.
    l.hEvent = NULL;
    WSARecv(s, &x, 1, NULL, &f, &l, NULL);
    printf("annulla %d ", CancelIoEx((HANDLE)s, &l));
    printf("%d\n", CancelIoEx((HANDLE)s, NULL));
    finita("annullato");
    // L'altro saluta e chiude: gli ultimi dati, poi zero.
    shutdown(s, SD_SEND);
    for (n = 1; n;) {
        WSARecv(s, &x, 1, NULL, &f, &l, NULL);
        finita("fine");
        n = (DWORD)l.InternalHigh;
    }
    closesocket(s);
    // Nessuno risponde.
    s = apre(9);
    a.sin_addr.s_addr = inet_addr("127.0.0.1");
    a.sin_port = htons(1);
    ZeroMemory(&o, sizeof o);
    if (collega(s, (void *)&a, sizeof a, NULL, 0, NULL, &o) || WSAGetLastError() == WSA_IO_PENDING) finita("rifiutato");
    else printf("rifiutato 0 0 9 %d\n", WSAGetLastError());
    // Una maniglia doppia, e la vecchia chiusa insieme.
    HANDLE p, q, h;
    CreatePipe(&p, &q, NULL, 0);
    r = DuplicateHandle(GetCurrentProcess(), q, GetCurrentProcess(), &h, 0, FALSE, DUPLICATE_SAME_ACCESS | DUPLICATE_CLOSE_SOURCE);
    printf("doppia %d ", r);
    r = DuplicateHandle(GetCurrentProcess(), h, 0, NULL, 0, FALSE, DUPLICATE_CLOSE_SOURCE);
    printf("%d ", r);
    r = ReadFile(p, b, 1, &n, NULL);
    printf("%d %lu\n", r, GetLastError());
    // Indirizzi scritti con la porta, e nelle forme di una volta.
    HMODULE nt = GetModuleHandleA("ntdll.dll");
    long (WINAPI *v4)(const char *, char, void *, unsigned short *) = (void *)GetProcAddress(nt, "RtlIpv4StringToAddressExA");
    long (WINAPI *v6)(const char *, void *, unsigned long *, unsigned short *) = (void *)GetProcAddress(nt, "RtlIpv6StringToAddressExA");
    unsigned char i[16];
    unsigned short k;
    unsigned long z;
    const char *q4[] = {"10.1.2.3:8080", "10.1.2.3", "127.1", "0x7f.1.2.3", "10.1.2.300", "10.1.2.3:", "it.wikipedia.org"};
    for (n = 0; n < 14; n++)
        if (v4(q4[n / 2], n % 2, i, &k)) printf("no ");
        else printf("%d.%d.%d.%d:%d ", i[0], i[1], i[2], i[3], ntohs(k));
    const char *q6[] = {"::1", "[fe80::2%7]:443", "[::1]", "::1]:4", "10.1.2.3"};
    for (n = 0; n < 5; n++)
        if (v6(q6[n], i, &z, &k)) printf("no ");
        else printf("%d,%d,%lu,%d ", i[0], i[15], z, ntohs(k));
    printf("%lx\n", inet_addr("127.1"));
    return 0;
}
