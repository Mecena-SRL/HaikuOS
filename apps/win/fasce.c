// Prova delle fasce e del menu a tendina con le figure (apps/huser/src/band.rs).
// x86_64-w64-mingw32-gcc -Os -s -mwindows -Wl,--build-id=none -o apps/bin/win-fasce-x86_64.exe apps/win/fasce.c -lcomctl32 -lgdi32
// Il titolo dice le cose successe, in fila.
#include <windows.h>
#include <commctrl.h>
#include <shellapi.h>
#include <stdio.h>

static HWND finestra, fasce, barra, menu, sotto;
static char titolo[300];

static void dice(const char *t) {
    strncat(titolo, t, sizeof titolo - strlen(titolo) - 1);
    SetWindowTextA(finestra, titolo);
}

static void fascia(HWND h, UINT stile, int minimo, int alta, int larga, char *testo) {
    REBARBANDINFOA b = {sizeof b, RBBIM_STYLE | RBBIM_CHILD | RBBIM_CHILDSIZE | RBBIM_SIZE | RBBIM_ID};
    b.fStyle = stile, b.hwndChild = h, b.cxMinChild = minimo, b.cyMinChild = alta, b.cx = larga, b.wID = 50 + SendMessageA(fasce, RB_GETBANDCOUNT, 0, 0);
    if (testo) b.fMask |= RBBIM_TEXT, b.lpText = testo;
    SendMessageA(fasce, RB_INSERTBANDA, -1, (LPARAM)&b);
}

static LRESULT CALLBACK proc(HWND h, UINT m, WPARAM w, LPARAM l) {
    char b[400];
    switch (m) {
    case WM_CREATE: {
        finestra = h;
        fasce = CreateWindowA(REBARCLASSNAMEA, 0, WS_CHILD | WS_VISIBLE | RBS_VARHEIGHT | CCS_NODIVIDER, 0, 0, 0, 0, h, (HMENU)1, 0, 0);
        barra = CreateWindowA(TOOLBARCLASSNAMEA, 0, WS_CHILD | WS_VISIBLE | TBSTYLE_FLAT | CCS_NOPARENTALIGN | CCS_NODIVIDER, 0, 0, 0, 0, h, (HMENU)2, 0, 0);
        SendMessageA(barra, TB_BUTTONSTRUCTSIZE, sizeof(TBBUTTON), 0);
        SendMessageA(barra, TB_LOADIMAGES, IDB_VIEW_SMALL_COLOR, (LPARAM)HINST_COMMCTRL);
        TBBUTTON t[] = {{VIEW_PARENTFOLDER, 100, TBSTATE_ENABLED, BTNS_BUTTON}, {VIEW_LIST, 101, TBSTATE_ENABLED, BTNS_BUTTON}, {VIEW_DETAILS, 102, TBSTATE_ENABLED, BTNS_BUTTON}};
        SendMessageA(barra, TB_ADDBUTTONSA, 3, (LPARAM)t);
        menu = CreateWindowExA(0, WC_COMBOBOXEXA, 0, WS_CHILD | WS_VISIBLE | WS_VSCROLL | CBS_DROPDOWN | CBS_AUTOHSCROLL, 0, 0, 100, 300, h, (HMENU)3, 0, 0);
        SHFILEINFOA f;
        for (int k = 0; k < 3; k++) {
            char *nome = (char *[]){"C:\\cartella", "uno.txt", "due.zip"}[k];
            HIMAGELIST i = (HIMAGELIST)SHGetFileInfoA(nome, k ? FILE_ATTRIBUTE_NORMAL : FILE_ATTRIBUTE_DIRECTORY, &f, sizeof f, SHGFI_USEFILEATTRIBUTES | SHGFI_SYSICONINDEX | SHGFI_SMALLICON);
            if (!k) SendMessageA(menu, CBEM_SETIMAGELIST, 0, (LPARAM)i);
            COMBOBOXEXITEMA c = {CBEIF_TEXT | CBEIF_IMAGE | CBEIF_SELECTEDIMAGE | CBEIF_INDENT | CBEIF_LPARAM, -1, nome, 0, f.iIcon, f.iIcon, 0, k, 70 + k};
            SendMessageA(menu, CBEM_INSERTITEMA, 0, (LPARAM)&c);
        }
        SIZE s;
        SendMessageA(barra, TB_GETMAXSIZE, 0, (LPARAM)&s);
        fascia(barra, 0, s.cx, s.cy, s.cx, 0);
        fascia(menu, 0, 100, 24, 200, "Dove");
        sotto = CreateWindowA("EDIT", "sotto", WS_CHILD | WS_VISIBLE | WS_BORDER | WS_TABSTOP, 0, 0, 0, 0, h, (HMENU)4, 0, 0);
        RECT r;
        SendMessageA(fasce, RB_GETRECT, 1, (LPARAM)&r);
        sprintf(b, "%d fasce %d riga %d ", (int)SendMessageA(fasce, RB_GETBANDCOUNT, 0, 0), (int)SendMessageA(fasce, RB_GETROWCOUNT, 0, 0), (int)SendMessageA(fasce, RB_IDTOINDEX, 51, 0));
        dice(b);
        return 0;
    }
    case WM_SIZE: {
        SendMessageA(fasce, WM_SIZE, w, l);
        int y = SendMessageA(fasce, RB_GETBARHEIGHT, 0, 0);
        MoveWindow(sotto, 0, y, LOWORD(l), HIWORD(l) - y, 1);
        return 0;
    }
    case WM_COMMAND:
        if ((HWND)l == barra) sprintf(b, "barra%d ", LOWORD(w)), dice(b);
        if ((HWND)l == menu && HIWORD(w) == CBN_SELENDOK) {
            char t[100];
            COMBOBOXEXITEMA c = {CBEIF_TEXT | CBEIF_LPARAM, SendMessageA(menu, CB_GETCURSEL, 0, 0), t, 100};
            SendMessageA(menu, CBEM_GETITEMA, 0, (LPARAM)&c);
            sprintf(b, "scelta %s %d ", t, (int)c.lParam), dice(b);
        }
        return 0;
    case WM_NOTIFY:
        if (((NMHDR *)l)->code == CBEN_ENDEDITA) {
            NMCBEENDEDITA *e = (void *)l;
            if (e->iWhy == CBENF_RETURN) sprintf(b, "scritto %s %d %d ", e->szText, e->fChanged, e->iNewSelection), dice(b);
            if (e->iWhy == CBENF_ESCAPE) {
                COMBOBOXEXITEMA c = {CBEIF_TEXT, -1, "lasciato"};
                SendMessageA(menu, CBEM_SETITEMA, 0, (LPARAM)&c);
                dice("esc ");
            }
        }
        return 0;
    case WM_DESTROY:
        PostQuitMessage(0);
    }
    return DefWindowProcA(h, m, w, l);
}

int WINAPI WinMain(HINSTANCE i, HINSTANCE p, LPSTR a, int s) {
    InitCommonControlsEx(&(INITCOMMONCONTROLSEX){8, ICC_COOL_CLASSES | ICC_USEREX_CLASSES | ICC_BAR_CLASSES});
    WNDCLASSA c = {0, proc, 0, 0, i, 0, 0, (HBRUSH)(COLOR_BTNFACE + 1), 0, "fasce"};
    RegisterClassA(&c);
    CreateWindowA("fasce", "Fasce", WS_OVERLAPPEDWINDOW | WS_VISIBLE, CW_USEDEFAULT, 0, 440, 260, 0, 0, i, 0);
    MSG m;
    while (GetMessageA(&m, 0, 0, 0)) TranslateMessage(&m), DispatchMessageA(&m);
    return 0;
}
