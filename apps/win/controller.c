// Prova dei controller di gioco: XInput per nome e per numero, i tasti uno per volta, le vibrazioni, e `joyGetPosEx`.
// x86_64-w64-mingw32-gcc -Os -s -Wl,--build-id=none -o apps/bin/win-controller-x86_64.exe apps/win/controller.c -lxinput1_4 -lwinmm
#include <windows.h>
#include <mmsystem.h>
#include <xinput.h>
#include <stdio.h>

int main(void) {
    XINPUT_STATE s;
    XINPUT_CAPABILITIES c;
    XINPUT_VIBRATION v = { 0x1234, 0x5678 };
    XINPUT_KEYSTROKE k;
    XINPUT_BATTERY_INFORMATION b;
    printf("posti %lu %lu\n", XInputGetState(0, &s), XInputGetState(4, &s));
    fflush(stdout);
    while (XInputGetState(0, &s)) Sleep(5);
    DWORD e = XInputGetCapabilities(0, XINPUT_FLAG_GAMEPAD, &c), f = XInputGetBatteryInformation(0, BATTERY_DEVTYPE_GAMEPAD, &b);
    printf("c'e' %lu, tipo %d.%d, pulsanti %x, pila %lu %d %d\n", e, c.Type, c.SubType, c.Gamepad.wButtons, f, b.BatteryType, b.BatteryLevel);
    printf("vibra %lu\n", XInputSetState(0, &v));
    fflush(stdout);
    while (XInputGetState(0, &s) || !s.Gamepad.wButtons) Sleep(5);
    printf("%x %d %d, %d %d, %d %d\n", s.Gamepad.wButtons, s.Gamepad.bLeftTrigger, s.Gamepad.bRightTrigger, s.Gamepad.sThumbLX, s.Gamepad.sThumbLY, s.Gamepad.sThumbRX, s.Gamepad.sThumbRY);
    while (!XInputGetKeystroke(XUSER_INDEX_ANY, 0, &k)) printf("tasto %x %d di %d\n", k.VirtualKey, k.Flags, k.UserIndex);
    DWORD (WINAPI *ex)(DWORD, XINPUT_STATE *) = (void *)GetProcAddress(LoadLibraryA("xinput1_3.dll"), (char *)100);
    e = ex(0, &s);
    printf("col centrale %lu %x\n", e, s.Gamepad.wButtons);
    JOYINFOEX j = { sizeof j, JOY_RETURNALL };
    JOYCAPS q;
    UINT r = joyGetDevCaps(0, &q, sizeof q);
    printf("joy %u %s %u %u; ", r, q.szPname, q.wNumButtons, q.wXmax);
    r = joyGetPosEx(JOYSTICKID1, &j);
    printf("%u %lu %lu %lu %lx %lu; %u\n", r, j.dwXpos, j.dwYpos, j.dwZpos, j.dwButtons, j.dwPOV, joyGetPosEx(JOYSTICKID2, &j));
    fflush(stdout);
    while (!XInputGetState(0, &s)) Sleep(5);
    puts("staccato");
    return 0;
}
