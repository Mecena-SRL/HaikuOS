// Prova dei controlli di comctl32 (apps/huser/src/{bars,tabs,tools,tips,common}.rs).
// x86_64-w64-mingw32-gcc -Os -s -mwindows -Wl,--build-id=none -o apps/bin/win-barre-x86_64.exe apps/win/barre.c -lcomctl32 -lgdi32
// Il titolo dice l'ultima cosa successa.
#include <windows.h>
#include <commctrl.h>
#include <stdio.h>

static HWND barra, stato, schede, avanza, cursore, casella, frecce, sotto;
static HIMAGELIST figure;

// Un quadrato e un tondo, sul magenta che diventa trasparente.
static HBITMAP disegna(HWND h) {
    HDC d = GetDC(h), m = CreateCompatibleDC(d);
    HBITMAP b = CreateCompatibleBitmap(d, 32, 16);
    SelectObject(m, b);
    HBRUSH f = CreateSolidBrush(RGB(255, 0, 255)), r = CreateSolidBrush(RGB(220, 60, 60));
    FillRect(m, &(RECT){0, 0, 32, 16}, f);
    FillRect(m, &(RECT){2, 2, 14, 14}, r);
    SelectObject(m, r);
    Ellipse(m, 17, 1, 31, 15);
    DeleteDC(m), ReleaseDC(h, d), DeleteObject(f), DeleteObject(r);
    return b;
}

// Le maiuscole diventano minuscole prima di arrivare alla casella.
static LRESULT CALLBACK filtro(HWND h, UINT m, WPARAM w, LPARAM l, UINT_PTR id, DWORD_PTR dato) {
    if (m == WM_CHAR && w >= 'A' && w <= 'Z') w += dato;
    if (m == WM_NCDESTROY) RemoveWindowSubclass(h, filtro, id);
    return DefSubclassProc(h, m, w, l);
}

static LRESULT CALLBACK proc(HWND h, UINT m, WPARAM w, LPARAM l) {
    char b[128];
    switch (m) {
    case WM_CREATE: {
        figure = ImageList_Create(16, 16, ILC_COLOR24 | ILC_MASK, 2, 0);
        HBITMAP i = disegna(h);
        ImageList_AddMasked(figure, i, RGB(255, 0, 255));
        DeleteObject(i);
        barra = CreateWindowA(TOOLBARCLASSNAMEA, 0, WS_CHILD | WS_VISIBLE | TBSTYLE_FLAT | TBSTYLE_TOOLTIPS, 0, 0, 0, 0, h, (HMENU)1, 0, 0);
        SendMessageA(barra, TB_BUTTONSTRUCTSIZE, sizeof(TBBUTTON), 0);
        TBADDBITMAP std = {HINST_COMMCTRL, IDB_STD_SMALL_COLOR};
        SendMessageA(barra, TB_ADDBITMAP, 0, (LPARAM)&std);
        TBBUTTON t[] = {
            {STD_FILENEW, 100, TBSTATE_ENABLED, BTNS_BUTTON}, {STD_FILEOPEN, 101, TBSTATE_ENABLED, BTNS_BUTTON}, {STD_FILESAVE, 102, 0, BTNS_BUTTON}, {0, 0, 0, BTNS_SEP},
            {STD_CUT, 103, TBSTATE_ENABLED, BTNS_CHECK}, {STD_COPY, 104, TBSTATE_ENABLED | TBSTATE_CHECKED, BTNS_CHECKGROUP}, {STD_PASTE, 105, TBSTATE_ENABLED, BTNS_CHECKGROUP}, {0, 0, 0, BTNS_SEP},
            {STD_FIND, 106, TBSTATE_ENABLED, BTNS_BUTTON}, {STD_PRINT, 107, TBSTATE_ENABLED, BTNS_BUTTON}, {STD_HELP, 108, TBSTATE_ENABLED, BTNS_BUTTON},
        };
        SendMessageA(barra, TB_ADDBUTTONSA, 11, (LPARAM)t);
        stato = CreateStatusWindowA(WS_CHILD | WS_VISIBLE | SBARS_SIZEGRIP, "Pronto", h, 2);
        SendMessageA(stato, SB_SETPARTS, 3, (LPARAM)(int[]){200, 300, -1});
        SendMessageA(stato, SB_SETTEXTA, 1, (LPARAM)"Riga 1");
        SendMessageA(stato, SB_SETTEXTA, 2, (LPARAM)"\t\ta destra");
        schede = CreateWindowA(WC_TABCONTROLA, 0, WS_CHILD | WS_VISIBLE | WS_TABSTOP, 10, 45, 420, 150, h, (HMENU)3, 0, 0);
        SendMessageA(schede, WM_SETFONT, (WPARAM)GetStockObject(DEFAULT_GUI_FONT), 0);
        TabCtrl_SetImageList(schede, figure);
        for (int k = 0; k < 3; k++) {
            TCITEMA c = {TCIF_TEXT | TCIF_IMAGE | TCIF_PARAM, .pszText = (char *[]){"Generale", "Colori", "Avanzate"}[k], .iImage = k - 1, .lParam = 70 + k};
            SendMessageA(schede, TCM_INSERTITEMA, k, (LPARAM)&c);
        }
        avanza = CreateWindowA(PROGRESS_CLASSA, 0, WS_CHILD | WS_VISIBLE, 25, 90, 380, 16, h, (HMENU)4, 0, 0);
        SendMessageA(avanza, PBM_SETPOS, 40, 0);
        cursore = CreateWindowA(TRACKBAR_CLASSA, 0, WS_CHILD | WS_VISIBLE | WS_TABSTOP | TBS_AUTOTICKS, 20, 115, 250, 32, h, (HMENU)5, 0, 0);
        SendMessageA(cursore, TBM_SETRANGE, 1, MAKELPARAM(0, 10));
        SendMessageA(cursore, TBM_SETPOS, 1, 4);
        casella = CreateWindowExA(WS_EX_CLIENTEDGE, "EDIT", "", WS_CHILD | WS_VISIBLE | WS_TABSTOP, 300, 118, 80, 26, h, (HMENU)6, 0, 0);
        frecce = CreateWindowA(UPDOWN_CLASSA, 0, WS_CHILD | WS_VISIBLE | UDS_AUTOBUDDY | UDS_SETBUDDYINT | UDS_ALIGNRIGHT | UDS_ARROWKEYS, 0, 0, 0, 0, h, (HMENU)7, 0, 0);
        SendMessageA(frecce, UDM_SETRANGE32, 0, 2000);
        SendMessageA(frecce, UDM_SETPOS32, 0, 999);
        sotto = CreateWindowExA(WS_EX_CLIENTEDGE, "EDIT", "", WS_CHILD | WS_VISIBLE, 25, 155, 200, 26, h, (HMENU)8, 0, 0);
        SetWindowSubclass(sotto, filtro, 1, 'a' - 'A');
        return 0;
    }
    case WM_SIZE:
        SendMessageA(barra, TB_AUTOSIZE, 0, 0);
        SendMessageA(stato, WM_SIZE, 0, 0);
        return 0;
    case WM_COMMAND:
        if (l == (LPARAM)barra) {
            sprintf(b, "comando %d, %d%d%d", LOWORD(w), (int)SendMessageA(barra, TB_ISBUTTONCHECKED, 103, 0), (int)SendMessageA(barra, TB_ISBUTTONCHECKED, 104, 0), (int)SendMessageA(barra, TB_ISBUTTONCHECKED, 105, 0));
            SetWindowTextA(h, b);
            SendMessageA(avanza, PBM_DELTAPOS, 10, 0);
        }
        return 0;
    case WM_HSCROLL:
        sprintf(b, "cursore %d", (int)SendMessageA(cursore, TBM_GETPOS, 0, 0));
        SetWindowTextA(h, b);
        return 0;
    case WM_NOTIFY: {
        NMHDR *n = (NMHDR *)l;
        if (n->code == TCN_SELCHANGE) {
            TCITEMA c = {TCIF_PARAM};
            SendMessageA(schede, TCM_GETITEMA, TabCtrl_GetCurSel(schede), (LPARAM)&c);
            sprintf(b, "scheda %d", (int)c.lParam);
            SetWindowTextA(h, b);
        } else if (n->code == UDN_DELTAPOS) {
            sprintf(b, "frecce %d%+d", ((NMUPDOWN *)n)->iPos, ((NMUPDOWN *)n)->iDelta);
            SetWindowTextA(h, b);
        } else if (n->code == TTN_GETDISPINFOA) {
            sprintf(((NMTTDISPINFOA *)n)->szText, "Comando %d", (int)n->idFrom);
        }
        return 0;
    }
    case WM_LBUTTONDOWN:
        GetWindowTextA(sotto, b, 64);
        strcat(b, "|");
        GetWindowTextA(casella, b + strlen(b), 32);
        SetWindowTextA(h, b);
        return 0;
    case WM_DESTROY:
        ImageList_Destroy(figure);
        PostQuitMessage(0);
        return 0;
    }
    return DefWindowProcA(h, m, w, l);
}

int WINAPI WinMain(HINSTANCE i, HINSTANCE p, LPSTR c, int s) {
    InitCommonControlsEx(&(INITCOMMONCONTROLSEX){sizeof(INITCOMMONCONTROLSEX), ICC_WIN95_CLASSES});
    WNDCLASSA k = {.lpfnWndProc = proc, .hInstance = i, .hCursor = LoadCursor(0, IDC_ARROW), .hbrBackground = (HBRUSH)(COLOR_BTNFACE + 1), .lpszClassName = "Barre"};
    RegisterClassA(&k);
    HWND h = CreateWindowA("Barre", "Barre", WS_OVERLAPPEDWINDOW | WS_VISIBLE, 0, 0, 440, 230, 0, 0, i, 0);
    MSG m;
    while (GetMessageA(&m, 0, 0, 0) > 0)
        if (!IsDialogMessageA(h, &m)) TranslateMessage(&m), DispatchMessageA(&m);
    return 0;
}
