// Prova di due programmi che lavorano insieme (cushion/src/win.rs): una memoria e degli eventi con un nome.
// x86_64-w64-mingw32-gcc -Os -s -Wl,--build-id=none -o apps/bin/win-insieme-x86_64.exe apps/win/insieme.c
#include <windows.h>
#include <stdio.h>

int main(int n, char **v) {
    if (n > 1) {
        HANDLE m = OpenFileMappingA(FILE_MAP_ALL_ACCESS, 0, "prova-memoria"), via = OpenEventW(EVENT_ALL_ACCESS, 0, L"Local\\via"), fatto = OpenEventA(EVENT_ALL_ACCESS, 0, "fatto");
        volatile char *p = MapViewOfFile(m, FILE_MAP_WRITE, 0, 0, 0);
        printf("figlio: %s\n", (char *)p);
        // Una pagina che il padre non ha mai toccato, scritta dal programma e dal sistema.
        lstrcpyA((char *)p + 70000, "dal figlio");
        GetEnvironmentVariableA("SALUTO", (char *)p + 80000, 50);
        SetEvent(fatto);
        WaitForSingleObject(via, INFINITE);
        printf("figlio: %s\n", (char *)p);
        return 7;
    }
    HANDLE m = CreateFileMappingW(INVALID_HANDLE_VALUE, 0, PAGE_READWRITE, 0, 100000, L"Local\\prova-memoria");
    DWORD e1 = GetLastError();
    HANDLE m2 = CreateFileMappingA(INVALID_HANDLE_VALUE, 0, PAGE_READWRITE, 0, 100000, "prova-memoria");
    DWORD e2 = GetLastError();
    HANDLE via = CreateEventA(0, 0, 0, "via"), fatto = CreateEventExW(0, L"fatto", 0, EVENT_ALL_ACCESS);
    char *p = MapViewOfFile(m, FILE_MAP_WRITE, 0, 0, 0), *q = MapViewOfFile(m2, FILE_MAP_READ, 0, 65536, 0);
    printf("nuova %lu, già c'era %lu, viste diverse %d\n", e1, e2, p != q);
    strcpy(p, "dal padre");
    SetEnvironmentVariableA("SALUTO", "ciao");
    char riga[MAX_PATH + 20];
    GetModuleFileNameA(0, riga, MAX_PATH);
    strcat(riga, " figlio");
    STARTUPINFOA s = {sizeof s};
    PROCESS_INFORMATION f;
    fflush(stdout);
    if (!CreateProcessA(0, riga, 0, 0, 0, 0, 0, 0, &s, &f)) return printf("non parte: %lu\n", GetLastError());
    WaitForSingleObject(fatto, INFINITE);
    printf("padre: %s, %s, %s\n", p + 70000, q + 70000 - 65536, p + 80000);
    fflush(stdout);
    strcpy(p, "ancora dal padre");
    SetEvent(via);
    WaitForSingleObject(f.hProcess, INFINITE);
    DWORD fine;
    GetExitCodeProcess(f.hProcess, &fine);
    CloseHandle(m), CloseHandle(m2);
    HANDLE viva = OpenFileMappingA(FILE_MAP_READ, 0, "prova-memoria");
    UnmapViewOfFile(p), UnmapViewOfFile(q), CloseHandle(viva);
    HANDLE persa = OpenFileMappingA(FILE_MAP_READ, 0, "prova-memoria");
    DWORD e3 = GetLastError();
    CreateDirectoryA("occhio", 0);
    HANDLE o = FindFirstChangeNotificationA("occhio", 0, FILE_NOTIFY_CHANGE_FILE_NAME);
    int prima = WaitForSingleObject(o, 0) == WAIT_TIMEOUT;
    CloseHandle(CreateFileA("occhio\\nuovo.txt", GENERIC_WRITE, 0, 0, CREATE_NEW, 0, 0));
    int dopo = WaitForSingleObject(o, 0) == WAIT_OBJECT_0;
    FindNextChangeNotification(o), CreateDirectoryA("altrove", 0);
    int poi = WaitForSingleObject(o, 0) == WAIT_TIMEOUT;
    MoveFileA("occhio\\nuovo.txt", "altrove\\nuovo.txt");
    int via2 = WaitForSingleObject(o, 0) == WAIT_OBJECT_0;
    printf("cartella %d %d %d %d %d\n", prima, dopo, poi, via2, FindCloseChangeNotification(o));
    HANDLE uno = CreateMutexA(0, 1, "uno solo"), due = CreateMutexW(0, 1, L"uno solo");
    DWORD e4 = GetLastError();
    printf("finito con %lu, viva %d, persa %d %lu, secondo mutex %lu %d\n", fine, viva != 0, persa != 0, e3, e4, uno && due);
    return 0;
}
