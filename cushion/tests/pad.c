// Un gioco Linux che cerca un controller come fa SDL senza udev: `/dev/input`, le richieste di evdev, `poll`.
#include <dirent.h>
#include <errno.h>
#include <fcntl.h>
#include <linux/input.h>
#include <poll.h>
#include <stdio.h>
#include <string.h>
#include <sys/ioctl.h>
#include <sys/stat.h>
#include <unistd.h>

int main(void) {
    struct stat s;
    char p[300] = "";
    if (stat("/dev/input", &s) || !S_ISDIR(s.st_mode)) return 1;
    for (int k = 0; !*p && k < 200; k++, usleep(10000)) {
        DIR *d = opendir("/dev/input");
        for (struct dirent *e; (e = readdir(d));) if (!strncmp(e->d_name, "event", 5)) sprintf(p, "/dev/input/%s", e->d_name);
        closedir(d);
    }
    printf("%s\n", p);
    int f = open(p, O_RDWR | O_NONBLOCK | O_CLOEXEC);
    if (f < 0 || fstat(f, &s) || !S_ISCHR(s.st_mode)) return 2;
    struct input_id id;
    char name[64], uniq[64];
    unsigned char ev[4] = {0}, key[KEY_MAX / 8 + 1] = {0}, abs[ABS_MAX / 8 + 1] = {0};
    struct input_absinfo a;
    int n = 0, r = ioctl(f, EVIOCGID, &id);
    ioctl(f, EVIOCGNAME(sizeof name), name);
    ioctl(f, EVIOCGBIT(0, sizeof ev), ev);
    ioctl(f, EVIOCGBIT(EV_KEY, sizeof key), key);
    ioctl(f, EVIOCGBIT(EV_ABS, sizeof abs), abs);
    ioctl(f, EVIOCGEFFECTS, &n);
    printf("%d %04x:%04x %s, eventi %x%02x%02x, sud %d, C %d, assi %02x%02x%02x, effetti %d\n", r, id.vendor, id.product, name, ev[2], ev[1], ev[0],
        key[BTN_SOUTH / 8] >> BTN_SOUTH % 8 & 1, key[BTN_C / 8] >> BTN_C % 8 & 1, abs[2], abs[1], abs[0], n);
    r = ioctl(f, EVIOCGABS(ABS_X), &a);
    printf("%d x %d da %d a %d; uniq %d; toccate %d\n", r, a.value, a.minimum, a.maximum, ioctl(f, EVIOCGUNIQ(64), uniq) < 0 ? errno : 0, ioctl(f, EVIOCGPROP(sizeof key), key));
    struct ff_effect e = { .type = FF_RUMBLE, .id = -1, .replay = { .length = 80 }, .u.rumble = { 0x4000, 0x2000 } };
    r = ioctl(f, EVIOCSFF, &e);
    struct input_event v = { .type = EV_FF, .code = e.id, .value = 1 }, in[8];
    n = write(f, &v, sizeof v);
    printf("%d effetto %d, %d\n", r, e.id, n);
    n = read(f, in, sizeof in);
    printf("vuoto %d %d\n", n, errno == EAGAIN);
    fflush(stdout);
    for (;;) {
        struct pollfd q = { f, POLLIN };
        poll(&q, 1, -1);
        ssize_t k = read(f, in, sizeof in);
        if (k < 0) { printf("fine %d, eventi %x\n", errno == ENODEV, q.revents & (POLLHUP | POLLERR)); return 0; }
        for (int i = 0; i < k / (int)sizeof *in; i++) printf("%d %x %d%s\n", in[i].type, in[i].code, in[i].value, in[i].type ? "" : ".");
        fflush(stdout);
    }
}
