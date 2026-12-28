// Prova della rete (apps/hcrt/src/ws.rs): nomi, collegamento che aspetta, `select`, eventi, rifiuti. Dall'altra parte c'è chi
// ripete quello che riceve e saluta alla fine (cushion/tests/win.rs). In `apps/bin`:
// x86_64-w64-mingw32-gcc -Os -s -o win-rete-x86_64.exe ../win/rete.c -lws2_32
#include <stdio.h>
#include <winsock2.h>
#include <ws2tcpip.h>
static struct addrinfo *ai;
static SOCKET apre(int lento) {
    SOCKET s = socket(ai->ai_family, SOCK_STREAM, IPPROTO_TCP);
    u_long no = !lento;
    ioctlsocket(s, FIONBIO, &no);
    int r = connect(s, ai->ai_addr, (int)ai->ai_addrlen);
    if (lento != (r == 0) || !lento && WSAGetLastError() != WSAEWOULDBLOCK) printf("connect %d %d\n", r, WSAGetLastError());
    return s;
}
int main(void) {
    char b[70000], c[64];
    WSADATA d;
    int r = WSAStartup(MAKEWORD(2, 2), &d);
    printf("%d %x\n", r, d.wVersion);
    struct addrinfo h = {.ai_family = AF_UNSPEC, .ai_socktype = SOCK_STREAM};
    r = getaddrinfo("prova.test", "http", &h, &ai);
    int q = getaddrinfo("altro.test", "80", &h, &(struct addrinfo *){0});
    if (r) return printf("senza rete: %d, socket %d\n", r, socket(AF_INET, SOCK_STREAM, 0) == INVALID_SOCKET ? WSAGetLastError() : 0), 1;
    getnameinfo(ai->ai_addr, (int)ai->ai_addrlen, b, 100, c, 20, NI_NUMERICHOST);
    printf("%s:%s, %d, %s\n", b, c, q, inet_ntoa(*(struct in_addr *)gethostbyname("prova.test")->h_addr));

    // Aspettando.
    SOCKET s = apre(1);
    struct sockaddr_in a;
    int n = sizeof a, t = 0;
    getpeername(s, (void *)&a, &n);
    memset(b, 'x', sizeof b);
    r = send(s, b, sizeof b, 0);
    shutdown(s, SD_SEND);
    while ((n = recv(s, b, sizeof b, 0)) > 0) t += n, *c = b[n - 1];
    printf("%d %d, %d %d, %c\n", ntohs(a.sin_port), a.sin_family, r, t, *c);
    closesocket(s);

    // Con `select`.
    s = apre(0);
    fd_set w, l;
    w = (fd_set){1, {s}};
    r = select(0, 0, &w, 0, 0);
    n = recv(s, b, 9, 0) < 0 ? WSAGetLastError() : 0;
    send(s, "eco", 3, 0);
    l = (fd_set){1, {s}};
    t = select(0, &l, 0, 0, &(struct timeval){5, 0});
    u_long pronti;
    ioctlsocket(s, FIONREAD, &pronti);
    printf("%d %d %d %lu", r, n == WSAEWOULDBLOCK, t, pronti);
    r = recv(s, b, 99, 0), l = (fd_set){1, {s}};
    t = select(0, &l, 0, 0, &(struct timeval){0, 20000});
    printf(", %.*s %d\n", r, b, t);
    closesocket(s);

    // Con gli eventi: collegato, si scrive, si legge, chiuso.
    s = socket(AF_INET, SOCK_STREAM, 0);
    WSAEVENT e = WSACreateEvent();
    WSAEventSelect(s, e, FD_CONNECT | FD_READ | FD_WRITE | FD_CLOSE);
    connect(s, ai->ai_addr, (int)ai->ai_addrlen);
    char detto[99] = "";
    for (int fine = 0; !fine;) {
        WSANETWORKEVENTS v;
        if (WSAWaitForMultipleEvents(1, &e, FALSE, 5000, FALSE) != WSA_WAIT_EVENT_0) return printf("fermo\n"), 1;
        WSAEnumNetworkEvents(s, e, &v);
        if (v.lNetworkEvents & FD_CONNECT) printf("collegato %d", v.iErrorCode[FD_CONNECT_BIT]);
        if (v.lNetworkEvents & FD_WRITE) printf(", scrive %d", send(s, "ciao", 4, 0)), shutdown(s, SD_SEND);
        if (v.lNetworkEvents & FD_READ) while ((n = recv(s, b, 3, 0)) > 0) strncat(detto, b, n);
        if (v.lNetworkEvents & FD_CLOSE) printf(", %s, chiuso\n", detto), fine = 1;
    }
    closesocket(s);

    // Rifiutato, in tutti e due i modi.
    a.sin_port = htons(99);
    s = socket(AF_INET, SOCK_STREAM, 0);
    r = connect(s, (void *)&a, sizeof a) ? WSAGetLastError() : 0;
    closesocket(s);
    s = socket(AF_INET, SOCK_STREAM, 0);
    WSAEventSelect(s, e, FD_CONNECT);
    connect(s, (void *)&a, sizeof a);
    WSANETWORKEVENTS v;
    WSAWaitForMultipleEvents(1, &e, FALSE, 5000, FALSE);
    WSAEnumNetworkEvents(s, e, &v);
    printf("rifiutato %d %d\n", r, v.iErrorCode[FD_CONNECT_BIT]);
    closesocket(s);

    // Messaggi sciolti (UDP): collegarsi riesce subito anche a chi non aspetta; verso fuori non partono, e si sa.
    s = socket(AF_INET, SOCK_DGRAM, 0);
    ioctlsocket(s, FIONBIO, &(u_long){1});
    a.sin_port = htons(443);
    r = connect(s, (void *)&a, sizeof a), n = send(s, "x", 1, 0);
    printf("sciolto %d, %d %d\n", r, n, WSAGetLastError());
    freeaddrinfo(ai);
    return WSACleanup();
}
