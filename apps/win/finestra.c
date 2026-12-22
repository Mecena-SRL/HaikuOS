// Prova delle finestre (apps/huser): una finestra che disegna, un riquadro suo, tastiera, mouse, timer, misura.
// Col tasto destro apre un riquadro sopra di sé (un clic lo chiude), con F2 una seconda finestra a misura fissa.
// x86_64-w64-mingw32-gcc -Os -s -mwindows -Wl,--build-id=none -o apps/bin/win-finestra-x86_64.exe apps/win/finestra.c
// Con un argomento scrive su un file `finestra.txt` ogni messaggio che conta.
#include <windows.h>
#include <windowsx.h>
#include <stdio.h>

static wchar_t testo[64];
static int scatti, colpi, punti;
static POINT riga[64];
static FILE *f;

static LRESULT CALLBACK riquadro(HWND h, UINT m, WPARAM w, LPARAM l) {
    static int dentro;
    switch (m) {
    case WM_LBUTTONDOWN:
        colpi++;
        SetCapture(h);
        dentro = 1;
        InvalidateRect(h, 0, TRUE);
        return 0;
    case WM_LBUTTONUP:
        ReleaseCapture();
        dentro = 0;
        InvalidateRect(h, 0, TRUE);
        SendMessageW(GetParent(h), WM_COMMAND, GetDlgCtrlID(h), (LPARAM)h);
        return 0;
    case WM_PAINT: {
        PAINTSTRUCT p;
        RECT r;
        wchar_t b[32];
        HDC d = BeginPaint(h, &p);
        GetClientRect(h, &r);
        FillRect(d, &r, GetSysColorBrush(dentro ? COLOR_HIGHLIGHT : COLOR_BTNFACE));
        DrawEdge(d, &r, dentro ? EDGE_SUNKEN : EDGE_RAISED, BF_RECT);
        SetBkMode(d, TRANSPARENT);
        SetTextColor(d, GetSysColor(dentro ? COLOR_HIGHLIGHTTEXT : COLOR_BTNTEXT));
        SelectObject(d, GetStockObject(DEFAULT_GUI_FONT));
        wsprintfW(b, L"Colpi: %d", colpi);
        DrawTextW(d, b, -1, &r, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
        EndPaint(h, &p);
        return 0;
    }
    }
    return DefWindowProcW(h, m, w, l);
}

static void disegna(HWND h, HDC d) {
    RECT r;
    wchar_t b[96];
    GetClientRect(h, &r);
    HFONT t = CreateFontW(-24, 0, 0, 0, FW_BOLD, 0, 0, 0, DEFAULT_CHARSET, 0, 0, CLEARTYPE_QUALITY, 0, L"Segoe UI");
    HGDIOBJ v = SelectObject(d, t);
    SetTextColor(d, RGB(20, 60, 160));
    TextOutW(d, 16, 12, L"Perché no? Àèìòù €", 18);
    SelectObject(d, GetStockObject(DEFAULT_GUI_FONT));
    SetTextColor(d, 0);
    int n = wsprintfW(b, L"Scritto: %s|  scatti %s  misura %dx%d", testo, scatti > 2 ? L"sì" : L"no", (int)r.right, (int)r.bottom);
    TextOutW(d, 16, 48, b, n);

    HPEN pen = CreatePen(PS_SOLID, 3, RGB(200, 40, 40));
    HBRUSH br = CreateSolidBrush(RGB(250, 210, 80)), hb = CreateHatchBrush(HS_DIAGCROSS, RGB(0, 130, 60));
    SelectObject(d, pen);
    SelectObject(d, br);
    Rectangle(d, 16, 80, 96, 140);
    Ellipse(d, 110, 80, 190, 140);
    SelectObject(d, hb);
    RoundRect(d, 204, 80, 284, 140, 20, 20);
    POINT p[5] = {{320, 80}, {345, 140}, {296, 104}, {344, 104}, {297, 140}};
    SelectObject(d, GetStockObject(BLACK_PEN));
    SelectObject(d, br);
    SetPolyFillMode(d, WINDING);
    Polygon(d, p, 5);
    Pie(d, 360, 80, 420, 140, 420, 110, 390, 80);

    // Un disegno in memoria, poi copiato grande e con l'inversione.
    HDC mem = CreateCompatibleDC(d);
    BITMAPINFO i = {{sizeof(BITMAPINFOHEADER), 32, -32, 1, 32, BI_RGB}};
    DWORD *px;
    HBITMAP bm = CreateDIBSection(d, &i, DIB_RGB_COLORS, (void **)&px, 0, 0);
    HGDIOBJ vb = SelectObject(mem, bm);
    for (int y = 0; y < 32; y++)
        for (int x = 0; x < 32; x++) px[y * 32 + x] = RGB(y * 8, 128, x * 8);
    GdiFlush();
    BitBlt(d, 16, 152, 32, 32, mem, 0, 0, SRCCOPY);
    StretchBlt(d, 56, 152, 64, 64, mem, 0, 0, 32, 32, SRCCOPY);
    BitBlt(d, 130, 152, 32, 32, mem, 0, 0, NOTSRCCOPY);
    PatBlt(d, 24, 160, 16, 16, DSTINVERT);
    SelectObject(mem, vb);
    DeleteDC(mem);
    DeleteObject(bm);

    if (punti > 1) Polyline(d, riga, punti);
    RECT q = {180, 152, 420, 216};
    DrawTextW(d, L"Un testo lungo che va a capo da solo quando non ci sta tutto nella riga, e poi finisce.", -1, &q, DT_WORDBREAK);
    FrameRect(d, &q, GetStockObject(GRAY_BRUSH));
    SelectObject(d, v);
    SelectObject(d, GetStockObject(WHITE_BRUSH));
    DeleteObject(t);
    DeleteObject(pen);
    DeleteObject(br);
    DeleteObject(hb);
}

static LRESULT CALLBACK principale(HWND h, UINT m, WPARAM w, LPARAM l) {
    switch (m) {
    case WM_CREATE:
        CreateWindowExW(0, L"Riquadro", L"", WS_CHILD | WS_VISIBLE, 16, 230, 120, 32, h, (HMENU)7, ((CREATESTRUCTW *)l)->hInstance, 0);
        SetTimer(h, 1, 10, 0);
        return 0;
    case WM_TIMER:
        if (++scatti == 3) {
            KillTimer(h, 1);
            InvalidateRect(h, 0, TRUE);
        }
        return 0;
    case WM_CHAR: {
        size_t n = wcslen(testo);
        if (w == 8 && n) testo[n - 1] = 0;
        else if (w >= 32 && n < 60) testo[n] = w, testo[n + 1] = 0;
        RECT r = {0, 40, 10000, 72};
        InvalidateRect(h, &r, TRUE);
        return 0;
    }
    case WM_KEYDOWN:
        if (w == VK_ESCAPE) DestroyWindow(h);
        if (w == VK_F2) CreateWindowExW(0, L"Riquadro", L"Seconda", WS_CAPTION | WS_SYSMENU | WS_VISIBLE, CW_USEDEFAULT, 0, 260, 120, 0, 0, 0, 0);
        if (f) fprintf(f, "tasto %d\n", (int)w);
        return 0;
    case WM_RBUTTONDOWN: {
        POINT p = {GET_X_LPARAM(l), GET_Y_LPARAM(l)};
        ClientToScreen(h, &p);
        CreateWindowExW(0, L"Riquadro", L"", WS_POPUP | WS_VISIBLE, p.x, p.y, 120, 32, h, 0, 0, 0);
        return 0;
    }
    case WM_LBUTTONDOWN: punti = 0;
    case WM_MOUSEMOVE:
        if ((w & MK_LBUTTON) && punti < 64) {
            riga[punti++] = (POINT){GET_X_LPARAM(l), GET_Y_LPARAM(l)};
            HDC d = GetDC(h);
            if (punti > 1) {
                MoveToEx(d, riga[punti - 2].x, riga[punti - 2].y, 0);
                LineTo(d, riga[punti - 1].x, riga[punti - 1].y);
            }
            ReleaseDC(h, d);
        }
        return 0;
    case WM_COMMAND:
        if (f) fprintf(f, "comando %d\n", LOWORD(w));
        SetWindowTextW(h, L"Cliccato");
        if (!LOWORD(w)) DestroyWindow((HWND)l);
        return 0;
    case WM_SIZE:
        if (f) fprintf(f, "misura %d %d\n", LOWORD(l), HIWORD(l));
        return 0;
    case WM_SETFOCUS:
        if (f) fprintf(f, "davanti\n");
        return 0;
    case WM_PAINT: {
        PAINTSTRUCT p;
        disegna(h, BeginPaint(h, &p));
        EndPaint(h, &p);
        return 0;
    }
    case WM_CLOSE:
        if (f) fprintf(f, "chiusa\n");
        DestroyWindow(h);
        return 0;
    case WM_DESTROY:
        PostQuitMessage(5);
        return 0;
    }
    return DefWindowProcW(h, m, w, l);
}

int WINAPI WinMain(HINSTANCE i, HINSTANCE p, LPSTR riga_comando, int come) {
    if (*riga_comando) f = fopen(riga_comando, "w");
    WNDCLASSEXW c = {sizeof c, CS_HREDRAW | CS_VREDRAW, principale, 0, 0, i, LoadIconW(0, (LPCWSTR)IDI_APPLICATION), LoadCursorW(0, (LPCWSTR)IDC_ARROW), (HBRUSH)(COLOR_WINDOW + 1), 0, L"Principale", 0};
    WNDCLASSW r = {0, riquadro, 0, 0, i, 0, LoadCursorW(0, (LPCWSTR)IDC_HAND), 0, 0, L"Riquadro"};
    if (!RegisterClassExW(&c) || !RegisterClassW(&r)) return 1;
    RECT q = {0, 0, 440, 280};
    AdjustWindowRect(&q, WS_OVERLAPPEDWINDOW, FALSE);
    HWND h = CreateWindowExW(0, L"Principale", L"Prova delle finestre", WS_OVERLAPPEDWINDOW, CW_USEDEFAULT, 0, q.right - q.left, q.bottom - q.top, 0, 0, i, 0);
    if (!h) return 2;
    ShowWindow(h, come);
    UpdateWindow(h);
    MSG m;
    while (GetMessageW(&m, 0, 0, 0) > 0) {
        TranslateMessage(&m);
        DispatchMessageW(&m);
    }
    if (f) fclose(f);
    return m.wParam;
}
