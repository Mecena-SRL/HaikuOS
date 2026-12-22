// Prova della rete in un programma con le finestre (apps/hcrt/src/ws.rs) e dei tasti letti senza TranslateMessage.
// x86_64-w64-mingw32-gcc -Os -s -mwindows -Wl,--build-id=none -o apps/bin/win-chiama-x86_64.exe apps/win/chiama.c -lws2_32
// C chiama prova.test e aspetta le risposte come messaggi. Il titolo dice quante chiamate e com'è andata.
#include <winsock2.h>
#include <windows.h>
#include <stdio.h>

static int n, letti;
static char buf[100];

static void dice(HWND h, const char *s, int e) {
    char b[200];
    sprintf(b, "%d: %s %d", n, s, e);
    SetWindowTextA(h, b);
}

static void chiama(HWND h) {
    struct sockaddr_in a = {AF_INET, htons(80)};
    SOCKET s = socket(AF_INET, SOCK_STREAM, 0);
    n++, letti = 0;
    if (s == INVALID_SOCKET) { dice(h, "no", WSAGetLastError()); return; }
    a.sin_addr = *(struct in_addr *)gethostbyname("prova.test")->h_addr;
    WSAAsyncSelect(s, h, WM_APP, FD_CONNECT | FD_READ | FD_CLOSE);
    if (connect(s, (struct sockaddr *)&a, sizeof a) == 0 || WSAGetLastError() != WSAEWOULDBLOCK) dice(h, "strano", WSAGetLastError());
}

static LRESULT CALLBACK fa(HWND h, UINT m, WPARAM w, LPARAM l) {
    BYTE k[256];
    WCHAR c[4];
    switch (m) {
    case WM_KEYDOWN:
    case WM_KEYUP:
        GetKeyboardState(k);
        if (ToUnicode(w, HIWORD(l) & (KF_UP | KF_EXTENDED | 0xFF), k, c, 4, 0) == 1 && c[0] == 'c') chiama(h);
        return 0;
    case WM_APP:
        if (WSAGETSELECTERROR(l)) dice(h, "errore", WSAGETSELECTERROR(l));
        else if (WSAGETSELECTEVENT(l) == FD_CONNECT) send(w, "ciao\n", 5, 0);
        else if (WSAGETSELECTEVENT(l) == FD_READ) {
            int r = recv(w, buf + letti, sizeof buf - 1 - letti, 0);
            if (r > 0) buf[letti += r] = 0;
        } else {
            closesocket(w);
            dice(h, buf, letti);
        }
        return 0;
    case WM_DESTROY:
        PostQuitMessage(0);
    }
    return DefWindowProcA(h, m, w, l);
}

int WINAPI WinMain(HINSTANCE i, HINSTANCE p, LPSTR a, int s) {
    WNDCLASSA c = {0, fa, 0, 0, i, 0, LoadCursor(0, IDC_ARROW), (HBRUSH)(COLOR_WINDOW + 1), 0, "chiama"};
    WSADATA d;
    MSG m;
    WSAStartup(MAKEWORD(2, 2), &d);
    RegisterClassA(&c);
    CreateWindowA("chiama", "pronto", WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_VISIBLE, CW_USEDEFAULT, 0, 420, 200, 0, 0, i, 0);
    while (GetMessageA(&m, 0, 0, 0) > 0) DispatchMessageA(&m);
    return 0;
}
