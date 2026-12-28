/* Server (gestore del contesto) e cliente sopra /dev/binder, con le strutture vere di Linux. */
#include <fcntl.h>
#include <linux/android/binder.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/ioctl.h>
#include <sys/mman.h>
#include <sys/wait.h>
#include <unistd.h>

#define CHECK(x) do { if (!(x)) { printf("riga %d\n", __LINE__); exit(1); } } while (0)

static int fd;
static void say(uint32_t cmd, const void *arg, size_t len) {
    char b[128];
    struct binder_write_read w = { .write_size = 4 + len, .write_buffer = (uintptr_t)b };
    memcpy(b, &cmd, 4);
    if (len) memcpy(b + 4, arg, len);
    CHECK(ioctl(fd, BINDER_WRITE_READ, &w) == 0 && w.write_consumed == 4 + len);
}

/* Legge finché arriva un messaggio o una risposta. */
static struct binder_transaction_data wait_for(uint32_t want) {
    for (;;) {
        char b[256];
        struct binder_write_read w = { .read_size = sizeof b, .read_buffer = (uintptr_t)b };
        CHECK(ioctl(fd, BINDER_WRITE_READ, &w) == 0);
        for (size_t at = 0; at < w.read_consumed;) {
            uint32_t cmd;
            struct binder_transaction_data t;
            memcpy(&cmd, b + at, 4);
            at += 4;
            if (cmd == want) {
                memcpy(&t, b + at, sizeof t);
                return t;
            }
            CHECK(cmd == BR_NOOP || cmd == BR_TRANSACTION_COMPLETE || cmd == BR_SPAWN_LOOPER);
            at += _IOC_SIZE(cmd);
        }
    }
}

static void open_binder(void) {
    struct binder_version v;
    fd = open("/dev/binder", O_RDWR | O_CLOEXEC);
    CHECK(fd >= 0 && ioctl(fd, BINDER_VERSION, &v) == 0 && v.protocol_version == BINDER_CURRENT_PROTOCOL_VERSION);
    CHECK(mmap(0, 1 << 20, PROT_READ, MAP_PRIVATE, fd, 0) != MAP_FAILED);
}

int main(void) {
    int ready[2];
    char c = 0;
    setvbuf(stdout, 0, _IONBF, 0);
    CHECK(pipe(ready) == 0);
    pid_t child = fork();
    if (child == 0) {
        CHECK(read(ready[0], &c, 1) == 1);
        open_binder();
        int p[2];
        CHECK(pipe(p) == 0);
        struct { struct binder_fd_object o; char text[8]; } msg = { .o = { .hdr.type = BINDER_TYPE_FD, .fd = p[1] }, .text = "ciao" };
        binder_size_t off = 0;
        struct binder_transaction_data t = { .code = 42, .flags = TF_ACCEPT_FDS, .data_size = sizeof msg, .offsets_size = 8, .data.ptr = { (uintptr_t)&msg, (uintptr_t)&off } };
        say(BC_TRANSACTION, &t, sizeof t);
        struct binder_transaction_data r = wait_for(BR_REPLY);
        printf("risposta %.*s\n", (int)r.data_size, (char *)(uintptr_t)r.data.ptr.buffer);
        say(BC_FREE_BUFFER, &r.data.ptr.buffer, 8);
        char got[16] = { 0 };
        CHECK(read(p[0], got, sizeof got - 1) > 0);
        printf("dal descrittore %s\n", got);
        return 0;
    }
    open_binder();
    CHECK(ioctl(fd, BINDER_SET_CONTEXT_MGR, 0) == 0);
    say(BC_ENTER_LOOPER, 0, 0);
    CHECK(write(ready[1], &c, 1) == 1);
    struct binder_transaction_data t = wait_for(BR_TRANSACTION);
    const struct binder_fd_object *o = (void *)(uintptr_t)t.data.ptr.buffer;
    printf("codice %u da %s: %s\n", t.code, t.sender_pid == child ? "figlio" : "?", (const char *)(o + 1));
    CHECK(write(o->fd, "passato", 7) == 7);
    say(BC_FREE_BUFFER, &t.data.ptr.buffer, 8);
    struct binder_transaction_data r = { .data_size = 6, .data.ptr = { (uintptr_t)"eccomi", 0 } };
    say(BC_REPLY, &r, sizeof r);
    int status;
    CHECK(waitpid(child, &status, 0) == child);
    return WEXITSTATUS(status);
}
