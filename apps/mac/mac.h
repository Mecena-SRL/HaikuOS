// Quello che un programma C deve sapere del Mac per usare la sua libreria di sistema: firme, misure e numeri, dalla
// documentazione pubblica. Serve solo a compilare le prove di questa cartella: gli header di Apple non si usano.
#pragma once
#include <limits.h>
#include <stdarg.h>
#include <stddef.h>
#include <stdint.h>
#define D(name) __asm("_" name)
typedef long ssize_t, time_t, off_t, intmax; typedef unsigned mode_t; typedef int pid_t;
#undef EOF
#define EOF (-1)
#define SEEK_SET 0
#define SEEK_CUR 1
#define SEEK_END 2
#define M_PI 3.14159265358979323846
#define INFINITY __builtin_inff()
#define isinf(x) __builtin_isinf(x)
#define LC_ALL 0
#define SIGTERM 15
#define SIGUSR1 30
#define SIGSEGV 11
#define ENOENT 2
#define ERANGE 34
#define EAGAIN 35
int *__error(void);
#define errno (*__error())
typedef struct FILE { unsigned char *_p; int _r, _w; short _flags, _file; struct { unsigned char *_base; int _size; } _bf; int _lbfsize; } FILE; int __swbuf(int, FILE *);
typedef struct ucontext { int uc_onstack; unsigned uc_sigmask; struct { void *ss_sp; size_t ss_size; int ss_flags; } uc_stack; struct ucontext *uc_link; size_t uc_mcsize; void *uc_mcontext; char dentro[1024]; } ucontext_t;
int getcontext(ucontext_t *), setcontext(const ucontext_t *), swapcontext(ucontext_t *, const ucontext_t *); void makecontext(ucontext_t *, void (*)(), int, ...);
typedef struct { unsigned s; int n; } attesa; extern unsigned mach_task_self_; int semaphore_create(unsigned, unsigned *, int, int), semaphore_destroy(unsigned, unsigned), semaphore_signal(unsigned), semaphore_wait(unsigned), semaphore_timedwait(unsigned, attesa);
extern FILE *__stdinp, *__stdoutp, *__stderrp;
#define stdin __stdinp
#define stdout __stdoutp
#define stderr __stderrp
int printf(const char *, ...), fprintf(FILE *, const char *, ...), sprintf(char *, const char *, ...), snprintf(char *, size_t, const char *, ...), sscanf(const char *, const char *, ...), fscanf(FILE *, const char *, ...);
FILE *fopen(const char *, const char *) D("fopen"), *popen(const char *, const char *); int fclose(FILE *), pclose(FILE *), fgetc(FILE *), fputc(int, FILE *), ungetc(int, FILE *), feof(FILE *), setvbuf(FILE *, char *, int, size_t), fflush(FILE *), fputs(const char *, FILE *), puts(const char *), fseek(FILE *, long, int), remove(const char *), rename(const char *, const char *);
long ftell(FILE *); void rewind(FILE *); char *fgets(char *, int, FILE *); size_t fread(void *, size_t, size_t, FILE *), fwrite(const void *, size_t, size_t, FILE *);
void *malloc(size_t), *calloc(size_t, size_t), *realloc(void *, size_t), free(void *); size_t malloc_size(const void *);
void exit(int) __attribute__((noreturn)), _exit(int) __attribute__((noreturn)), abort(void) __attribute__((noreturn)); int atexit(void (*)(void)), abs(int), atoi(const char *), rand(void); void srand(unsigned); double atof(const char *), strtod(const char *, char **);
long strtol(const char *, char **, int); unsigned long strtoul(const char *, char **, int); long long strtoll(const char *, char **, int); char *getenv(const char *); int setenv(const char *, const char *, int);
typedef struct { int quot, rem; } div_t; typedef struct { long long quot, rem; } lldiv_t; div_t div(int, int); lldiv_t lldiv(long long, long long);
void qsort(void *, size_t, size_t, int (*)(const void *, const void *)), *bsearch(const void *, const void *, size_t, size_t, int (*)(const void *, const void *));
void *memmove(void *, const void *, size_t), *memcpy(void *, const void *, size_t), *memset(void *, int, size_t), *memchr(const void *, int, size_t); int memcmp(const void *, const void *, size_t), strcmp(const char *, const char *), strncmp(const char *, const char *, size_t);
size_t strlen(const char *), strspn(const char *, const char *), strcspn(const char *, const char *), wcslen(const wchar_t *); char *strstr(const char *, const char *), *strcat(char *, const char *), *strcpy(char *, const char *), *strncpy(char *, const char *, size_t), *strtok(char *, const char *), *strchr(const char *, int), *strrchr(const char *, int), *strpbrk(const char *, const char *), *strerror(int);
wchar_t *wcschr(const wchar_t *, wchar_t); int wcscmp(const wchar_t *, const wchar_t *); int towupper(int);
int isalpha(int), isspace(int), isxdigit(int), ispunct(int), isprint(int), toupper(int), tolower(int);
struct lconv { char *decimal_point; }; struct lconv *localeconv(void); char *setlocale(int, const char *);
double fabs(double), sin(double), pow(double, double), sqrt(double), floor(double), ceil(double), round(double), fmod(double, double), frexp(double, int *), ldexp(double, int), modf(double, double *), hypot(double, double), cbrt(double), log2(double); long lround(double);
struct tm { int tm_sec, tm_min, tm_hour, tm_mday, tm_mon, tm_year, tm_wday, tm_yday, tm_isdst; long tm_gmtoff; char *tm_zone; };
struct tm *gmtime(const time_t *), *localtime(const time_t *); size_t strftime(char *, size_t, const char *, const struct tm *); time_t mktime(struct tm *), time(time_t *); unsigned long clock(void);
#ifdef __aarch64__
typedef int jmp_buf[48], sigjmp_buf[49];
#else
typedef int jmp_buf[37], sigjmp_buf[38];
#endif
 int setjmp(jmp_buf) __attribute__((returns_twice)), sigsetjmp(sigjmp_buf, int) __attribute__((returns_twice)); void longjmp(jmp_buf, int) __attribute__((noreturn)), siglongjmp(sigjmp_buf, int) __attribute__((noreturn));
void (*signal(int, void (*)(int)))(int); int raise(int), kill(pid_t, int);
typedef struct { int si_signo, si_errno, si_code; pid_t si_pid; unsigned si_uid; int si_status; void *si_addr; long pad[8]; } siginfo_t;
struct sigaction { void (*sa_sigaction)(int, siginfo_t *, void *); unsigned sa_mask; int sa_flags; }; int sigaction(int, const struct sigaction *, struct sigaction *);
#define SA_SIGINFO 0x40
// File, processi, memoria.
struct timespec { time_t tv_sec; long tv_nsec; };
struct stat { int st_dev; unsigned short st_mode, st_nlink; uint64_t st_ino; unsigned st_uid, st_gid; int st_rdev; struct timespec st_atimespec, st_mtimespec, st_ctimespec, st_birthtimespec; off_t st_size; int64_t st_blocks; int st_blksize; unsigned st_flags, st_gen; int spare; int64_t qspare[2]; };
int stat(const char *, struct stat *) D("stat$INODE64"), fstat(int, struct stat *) D("fstat$INODE64");
struct dirent { uint64_t d_ino, d_seekoff; uint16_t d_reclen, d_namlen; uint8_t d_type; char d_name[1024]; };
typedef struct DIR DIR; DIR *opendir(const char *) D("opendir$INODE64"); struct dirent *readdir(DIR *) D("readdir$INODE64"); int closedir(DIR *);
#define O_RDWR 2
#define O_NONBLOCK 4
#define O_CREAT 0x200
#define O_EXCL 0x800
#define F_SETFL 4
#define F_GETFL 3
int open(const char *, int, ...), fcntl(int, int, ...), close(int), unlink(const char *), mkdir(const char *, mode_t), rmdir(const char *), pipe(int *), dup2(int, int), chdir(const char *), access(const char *, int), ftruncate(int, off_t); ssize_t read(int, void *, size_t), write(int, const void *, size_t);
char *getcwd(char *, size_t), *realpath(const char *, char *) D("realpath$DARWIN_EXTSN"); pid_t fork(void), waitpid(pid_t, int *, int), getpid(void); int execvp(const char *, char *const *), posix_spawnp(pid_t *, const char *, void *, void *, char *const *, char *const *), system(const char *); unsigned alarm(unsigned);
void *mmap(void *, size_t, int, int, int, off_t); int munmap(void *, size_t), mprotect(void *, size_t, int);
#define MAP_ANON 0x1000
int sysctlbyname(const char *, void *, size_t *, void *, size_t); int usleep(unsigned);
// Thread.
typedef struct opaque *pthread_t; typedef unsigned long pthread_key_t; typedef struct { long sig; char o[56]; } pthread_mutex_t; typedef struct { long sig; char o[40]; } pthread_cond_t; typedef struct { long sig; char o[8]; } pthread_once_t;
#define PTHREAD_MUTEX_INITIALIZER {0x32AAABA7, {0}}
#define PTHREAD_COND_INITIALIZER {0x3CB0B1BB, {0}}
#define PTHREAD_ONCE_INIT {0x30B1BCBA, {0}}
int pthread_create(pthread_t *, const void *, void *(*)(void *), void *), pthread_join(pthread_t, void **), pthread_mutex_lock(pthread_mutex_t *), pthread_mutex_unlock(pthread_mutex_t *), pthread_cond_wait(pthread_cond_t *, pthread_mutex_t *), pthread_cond_broadcast(pthread_cond_t *), pthread_once(pthread_once_t *, void (*)(void)), pthread_key_create(pthread_key_t *, void (*)(void *)), pthread_setspecific(pthread_key_t, const void *); void *pthread_getspecific(pthread_key_t); pthread_t pthread_self(void); int pthread_main_np(void);
// Librerie a programma avviato, attese, espressioni regolari.
void *dlopen(const char *, int), *dlsym(void *, const char *); char *dlerror(void); int _NSGetExecutablePath(char *, unsigned *);
struct kevent { uintptr_t ident; int16_t filter; uint16_t flags; uint32_t fflags; intptr_t data; void *udata; }; int kqueue(void), kevent(int, const struct kevent *, int, struct kevent *, int, const struct timespec *); int socketpair(int, int, int, int *);
struct pollfd { int fd; short events, revents; }; int poll(struct pollfd *, unsigned, int);
typedef struct { int re_magic; size_t re_nsub; const char *re_endp; void *re_g; } regex_t; typedef struct { off_t rm_so, rm_eo; } regmatch_t; int regcomp(regex_t *, const char *, int), regexec(const regex_t *, const char *, size_t, regmatch_t *, int); void regfree(regex_t *);
