// Prova del suono (apps/huser/src/mix.rs): «w» un la con `waveOut` a pezzi, 440 Hz a 44100 mono; «d» un secondo suono con
// DirectSound, 1000 Hz a 22050 stereo, che gira da sé solo a destra; «f» li ferma. Il titolo dice i pezzi finiti e gli avvisi.
// x86_64-w64-mingw32-gcc -Os -s -mwindows -Wl,--build-id=none -o apps/bin/win-suono-x86_64.exe apps/win/suono.c -lwinmm -ldsound -ldxguid
#include <windows.h>
#include <mmsystem.h>
#include <dsound.h>
#include <stdio.h>

#define PEZZI 4
#define LUNGO 1102
static HWAVEOUT onda;
static WAVEHDR pezzo[PEZZI];
static short campioni[PEZZI][LUNGO];
static IDirectSound8 *ds;
static IDirectSoundBuffer *giro;
static HANDLE avviso;
static DWORD fase;
static int finiti, avvisi;

// Una quasi sinusoide senza `math.h`: due parabole.
static short tono(DWORD i, DWORD hz, DWORD rate) {
    int x = (int)((unsigned long long)i * hz % rate * 65536 / rate) - 32768;
    return (short)(x * (32768 - (x < 0 ? -x : x)) / 32768 * 3 / 4);
}

static void dai(int k) {
    for (int i = 0; i < LUNGO; i++) campioni[k][i] = tono(fase++, 440, 44100);
    pezzo[k].lpData = (char *)campioni[k];
    pezzo[k].dwBufferLength = sizeof campioni[k];
    waveOutPrepareHeader(onda, &pezzo[k], sizeof pezzo[k]);
    waveOutWrite(onda, &pezzo[k], sizeof pezzo[k]);
}

static void dice(HWND h) {
    char t[64];
    sprintf(t, "%d %d", finiti, avvisi);
    SetWindowText(h, t);
}

static void gira(HWND h) {
    WAVEFORMATEX f = { WAVE_FORMAT_PCM, 2, 22050, 88200, 4, 16, 0 };
    DSBUFFERDESC d = { sizeof d, DSBCAPS_GETCURRENTPOSITION2 | DSBCAPS_CTRLVOLUME | DSBCAPS_CTRLPOSITIONNOTIFY, 88200, 0, &f };
    void *p, *q;
    DWORD n, m;
    IDirectSoundNotify *a;
    if (DirectSoundCreate8(0, &ds, 0) || ds->lpVtbl->SetCooperativeLevel(ds, h, DSSCL_PRIORITY) || ds->lpVtbl->CreateSoundBuffer(ds, &d, &giro, 0)) return;
    // A cavallo della fine: due pezzi.
    if (giro->lpVtbl->Lock(giro, 44100, 88200, &p, &n, &q, &m, 0) || n != 44100 || m != 44100) return;
    for (DWORD i = 0; i < 22050; i++) {
        short *s = i < 11025 ? (short *)q + 2 * i : (short *)p + 2 * (i - 11025);
        s[0] = 0;
        s[1] = tono(i, 1000, 22050);
    }
    giro->lpVtbl->Unlock(giro, p, n, q, m);
    avviso = CreateEvent(0, 0, 0, 0);
    if (giro->lpVtbl->QueryInterface(giro, &IID_IDirectSoundNotify, (void **)&a)) return;
    DSBPOSITIONNOTIFY v = { 44100, avviso };
    a->lpVtbl->SetNotificationPositions(a, 1, &v);
    a->lpVtbl->Release(a);
    giro->lpVtbl->Play(giro, 0, 0, DSBPLAY_LOOPING);
}

static LRESULT CALLBACK proc(HWND h, UINT m, WPARAM w, LPARAM l) {
    switch (m) {
    case MM_WOM_DONE:
        if (!onda) return 0;
        finiti++;
        dai((int)((WAVEHDR *)l - pezzo));
        dice(h);
        return 0;
    case WM_TIMER:
        if (avviso && WaitForSingleObject(avviso, 0) == WAIT_OBJECT_0) { avvisi++; dice(h); }
        return 0;
    case WM_CHAR:
        if (w == 'w') {
            WAVEFORMATEX f = { WAVE_FORMAT_PCM, 1, 44100, 88200, 2, 16, 0 };
            if (waveOutOpen(&onda, WAVE_MAPPER, &f, (DWORD_PTR)h, 0, CALLBACK_WINDOW)) return 0;
            for (int k = 0; k < PEZZI; k++) dai(k);
        }
        if (w == 'd') gira(h);
        if (w == 'f') {
            DWORD s = 9;
            HWAVEOUT o = onda;
            fase = 0;
            waveOutReset(o);
            onda = 0;
            if (giro) { giro->lpVtbl->Stop(giro); giro->lpVtbl->GetStatus(giro, &s); giro->lpVtbl->Release(giro); ds->lpVtbl->Release(ds); }
            char t[32];
            sprintf(t, "fermo %d %d", waveOutClose(o), (int)s);
            SetWindowText(h, t);
        }
        return 0;
    case WM_DESTROY: PostQuitMessage(0); return 0;
    }
    return DefWindowProc(h, m, w, l);
}

int WINAPI WinMain(HINSTANCE i, HINSTANCE p, LPSTR a, int s) {
    WNDCLASS c = { 0, proc, 0, 0, i, 0, LoadCursor(0, IDC_ARROW), (HBRUSH)(COLOR_WINDOW + 1), 0, "suono" };
    RegisterClass(&c);
    HWND h = CreateWindow("suono", "pronto", WS_OVERLAPPEDWINDOW, 100, 100, 300, 200, 0, 0, i, 0);
    ShowWindow(h, s);
    SetTimer(h, 1, 50, 0);
    MSG m;
    while (GetMessage(&m, 0, 0, 0) > 0) { TranslateMessage(&m); DispatchMessage(&m); }
    return 0;
}
