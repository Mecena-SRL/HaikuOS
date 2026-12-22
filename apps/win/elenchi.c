// Prova di alberi ed elenchi a colonne (apps/huser/src/{tree,view,header}.rs).
// x86_64-w64-mingw32-gcc -Os -s -mwindows -Wl,--build-id=none -o apps/bin/win-elenchi-x86_64.exe apps/win/elenchi.c -lcomctl32 -lgdi32
// Il titolo dice l'ultima cosa successa.
#include <windows.h>
#include <commctrl.h>
#include <stdio.h>

static HWND albero, elenco, tanti;
static int verso = 1, tolti, modo = LVS_REPORT;
static struct { const char *nome; int peso; } dati[] = {{"pera", 30}, {"Mela", 7}, {"uva", 120}, {"arancia", 45}, {"limone", 12}, {"fico", 3}};

static void dice(HWND h, const char *f, int a, int b, const char *t) {
    char s[200];
    snprintf(s, 200, f, a, b, t);
    SetWindowTextA(h, s);
}
static HTREEITEM ramo(HTREEITEM su, const char *t, int n) {
    TVINSERTSTRUCTA i = {su, TVI_LAST, .item = {TVIF_TEXT | TVIF_PARAM | TVIF_CHILDREN, .pszText = (char *)t, .cChildren = n < 0, .lParam = n}};
    return (HTREEITEM)SendMessageA(albero, TVM_INSERTITEMA, 0, (LPARAM)&i);
}
static int CALLBACK confronta(LPARAM a, LPARAM b, LPARAM col) {
    return verso * (col ? dati[a].peso - dati[b].peso : lstrcmpiA(dati[a].nome, dati[b].nome));
}
static const char *scelte(HWND l) {
    static char s[200];
    *s = 0;
    for (int i = -1; (i = ListView_GetNextItem(l, i, LVNI_SELECTED)) >= 0;) {
        char t[40] = "";
        LVITEMA v = {.iSubItem = 0, .pszText = t, .cchTextMax = 40};
        SendMessageA(l, LVM_GETITEMTEXTA, i, (LPARAM)&v);
        strcat(strcat(s, " "), t);
    }
    return s;
}

static LRESULT CALLBACK proc(HWND h, UINT m, WPARAM w, LPARAM l) {
    switch (m) {
    case WM_CREATE: {
        HINSTANCE q = GetModuleHandle(0);
        HFONT f = GetStockObject(DEFAULT_GUI_FONT);
        albero = CreateWindowExA(WS_EX_CLIENTEDGE, WC_TREEVIEWA, "", WS_CHILD | WS_VISIBLE | WS_TABSTOP | TVS_HASBUTTONS | TVS_LINESATROOT | TVS_EDITLABELS | TVS_SHOWSELALWAYS, 10, 10, 180, 130, h, (HMENU)1, q, 0);
        elenco = CreateWindowExA(WS_EX_CLIENTEDGE, WC_LISTVIEWA, "", WS_CHILD | WS_VISIBLE | WS_TABSTOP | LVS_REPORT | LVS_EDITLABELS | LVS_SHOWSELALWAYS, 200, 10, 320, 130, h, (HMENU)2, q, 0);
        tanti = CreateWindowExA(WS_EX_CLIENTEDGE, WC_LISTVIEWA, "", WS_CHILD | WS_VISIBLE | WS_TABSTOP | LVS_REPORT | LVS_OWNERDATA | LVS_SINGLESEL, 10, 150, 510, 110, h, (HMENU)3, q, 0);
        SendMessageA(albero, WM_SETFONT, (WPARAM)f, 0), SendMessageA(elenco, WM_SETFONT, (WPARAM)f, 0), SendMessageA(tanti, WM_SETFONT, (WPARAM)f, 0);
        HTREEITEM a = ramo(TVI_ROOT, "Documenti", 1), b = ramo(TVI_ROOT, "Musica", -2);
        ramo(a, "Lettere", 3), ramo(a, "Conti", 4);
        (void)b;
        ListView_SetExtendedListViewStyle(elenco, LVS_EX_FULLROWSELECT | LVS_EX_CHECKBOXES);
        for (int i = 0; i < 2; i++) {
            HIMAGELIST g = ImageList_Create(32 >> i, 32 >> i, ILC_COLOR32 | ILC_MASK, 1, 0);
            ImageList_ReplaceIcon(g, -1, LoadIcon(0, IDI_INFORMATION));
            ListView_SetImageList(elenco, g, i);
        }
        ListView_SetExtendedListViewStyle(tanti, LVS_EX_GRIDLINES | LVS_EX_FULLROWSELECT);
        LVCOLUMNA c = {LVCF_TEXT | LVCF_WIDTH | LVCF_FMT, LVCFMT_LEFT, 150, "Nome"};
        SendMessageA(elenco, LVM_INSERTCOLUMNA, 0, (LPARAM)&c), SendMessageA(tanti, LVM_INSERTCOLUMNA, 0, (LPARAM)&c);
        c.fmt = LVCFMT_RIGHT, c.cx = 90, c.pszText = "Peso";
        SendMessageA(elenco, LVM_INSERTCOLUMNA, 1, (LPARAM)&c), SendMessageA(tanti, LVM_INSERTCOLUMNA, 1, (LPARAM)&c);
        for (int i = 0; i < 6; i++) {
            char s[16];
            LVITEMA v = {LVIF_TEXT | LVIF_PARAM | LVIF_IMAGE, i, 0, .pszText = i == 2 ? LPSTR_TEXTCALLBACKA : (char *)dati[i].nome, .lParam = i};
            SendMessageA(elenco, LVM_INSERTITEMA, 0, (LPARAM)&v);
            sprintf(s, "%d g", dati[i].peso);
            v.iSubItem = 1, v.pszText = s;
            SendMessageA(elenco, LVM_SETITEMTEXTA, i, (LPARAM)&v);
        }
        ListView_SetItemCount(tanti, 100000);
        return 0;
    }
    case WM_NOTIFY: {
        NMHDR *n = (NMHDR *)l;
        NMLISTVIEW *v = (NMLISTVIEW *)l;
        NMTREEVIEWA *t = (NMTREEVIEWA *)l;
        switch (n->code) {
        case LVN_GETDISPINFOA: {
            LVITEMA *i = &((NMLVDISPINFOA *)l)->item;
            if (i->mask & LVIF_TEXT) n->hwndFrom == elenco ? lstrcpynA(i->pszText, dati[i->lParam].nome, i->cchTextMax) : (void)snprintf(i->pszText, i->cchTextMax, i->iSubItem ? "%d g" : "voce %d", i->iItem);
            return 0;
        }
        case LVN_COLUMNCLICK:
            ListView_SortItems(elenco, confronta, v->iSubItem);
            verso = -verso;
            { char s[40]; LVITEMA i = {.pszText = s, .cchTextMax = 40}; SendMessageA(elenco, LVM_GETITEMTEXTA, 0, (LPARAM)&i); dice(h, "colonna %d, prima %.0d%s", v->iSubItem, 0, s); }
            return 0;
        case LVN_ITEMCHANGED:
            if (v->uNewState & LVIS_STATEIMAGEMASK && IsWindowVisible(h)) dice(h, "spunta %d: %d", (int)v->lParam, ListView_GetCheckState(elenco, v->iItem), 0);
            else if ((v->uNewState ^ v->uOldState) & LVIS_SELECTED) dice(h, "scelte %d%.0d:%s", ListView_GetSelectedCount(n->hwndFrom), 0, scelte(n->hwndFrom));
            return 0;
        case NM_DBLCLK:
            if (n->hwndFrom == elenco) dice(h, "doppio %d %d", ((NMITEMACTIVATE *)l)->iItem, ((NMITEMACTIVATE *)l)->iSubItem, 0);
            return 0;
        case LVN_KEYDOWN:
            if (((NMLVKEYDOWN *)l)->wVKey == VK_F5) {
                // Icone, colonne, icone piccole, in fila.
                RECT r;
                SetWindowLong(elenco, GWL_STYLE, (GetWindowLong(elenco, GWL_STYLE) & ~LVS_TYPEMASK) | (modo = (modo + 1) % 4));
                ListView_GetItemRect(elenco, 3, &r, LVIR_BOUNDS);
                dice(h, "modo %d%.0d: %s", modo, 0, r.top == 0 && r.left > 100 ? "a destra" : r.top > 0 && r.left == 0 ? "sotto" : "altrove");
            }
            if (((NMLVKEYDOWN *)l)->wVKey == VK_DELETE) for (int i; (i = ListView_GetNextItem(elenco, -1, LVNI_SELECTED)) >= 0;) ListView_DeleteItem(elenco, i), dice(h, "restano %d, tolti %d", ListView_GetItemCount(elenco), tolti, 0);
            return 0;
        case LVN_DELETEITEM: tolti += 1 + v->lParam; return 0;
        case LVN_ENDLABELEDITA: { LVITEMA *i = &((NMLVDISPINFOA *)l)->item; dice(h, "nome %d%.0d: %s", i->iItem, 0, i->pszText ? i->pszText : "no"); return 1; }
        // I più pesanti in rosso.
        case NM_CUSTOMDRAW:
            if (n->hwndFrom != elenco) return CDRF_DODEFAULT;
            if (((NMLVCUSTOMDRAW *)l)->nmcd.dwDrawStage == CDDS_PREPAINT) return CDRF_NOTIFYITEMDRAW;
            if (dati[((NMLVCUSTOMDRAW *)l)->nmcd.lItemlParam].peso > 40) ((NMLVCUSTOMDRAW *)l)->clrText = RGB(200, 30, 30);
            return CDRF_DODEFAULT;
        // Il ramo «Musica» si riempie quando si apre.
        case TVN_ITEMEXPANDINGA:
            if (t->action == TVE_EXPAND && t->itemNew.lParam == -2 && !TreeView_GetChild(albero, t->itemNew.hItem)) ramo(t->itemNew.hItem, "Dischi", 5), ramo(t->itemNew.hItem, "Cori", 6), TreeView_SortChildren(albero, t->itemNew.hItem, 0);
            return 0;
        case TVN_SELCHANGEDA: { char s[40]; TVITEMA i = {TVIF_TEXT | TVIF_HANDLE, t->itemNew.hItem, .pszText = s, .cchTextMax = 40}; SendMessageA(albero, TVM_GETITEMA, 0, (LPARAM)&i); dice(h, "ramo %d di %d: %s", (int)t->itemNew.lParam, TreeView_GetCount(albero), s); return 0; }
        case TVN_ENDLABELEDITA: { TVITEMA *i = &((NMTVDISPINFOA *)l)->item; dice(h, "ramo %d%.0d ora %s", (int)i->lParam, 0, i->pszText ? i->pszText : "no"); return 1; }
        }
        return 0;
    }
    case WM_DESTROY: PostQuitMessage(0); return 0;
    }
    return DefWindowProcA(h, m, w, l);
}

int WINAPI WinMain(HINSTANCE i, HINSTANCE p, LPSTR c, int s) {
    InitCommonControlsEx(&(INITCOMMONCONTROLSEX){sizeof(INITCOMMONCONTROLSEX), ICC_WIN95_CLASSES});
    WNDCLASSA k = {.lpfnWndProc = proc, .hInstance = i, .hCursor = LoadCursor(0, IDC_ARROW), .hbrBackground = (HBRUSH)(COLOR_BTNFACE + 1), .lpszClassName = "Elenchi"};
    RegisterClassA(&k);
    HWND h = CreateWindowA("Elenchi", "Elenchi", WS_OVERLAPPEDWINDOW | WS_VISIBLE, 0, 0, 530, 270, 0, 0, i, 0);
    MSG m;
    while (GetMessage(&m, 0, 0, 0) > 0)
        if (!IsDialogMessage(h, &m)) TranslateMessage(&m), DispatchMessage(&m);
    return 0;
}
