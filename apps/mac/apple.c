// Prova delle librerie di Apple che servono anche senza finestre: CoreFoundation, impronte (CommonCrypto), chiamate al volo (libffi), e con `rete` connessioni sicure.
// Ogni riga che non torna viene scritta, e l'uscita è quante sono. Le dichiarazioni sono nostre, dalla documentazione.
#include "mac.h"
static int bad;
#define T(x) do { if (!(x)) { bad++; printf("%d: %s\n", __LINE__, #x); } } while (0)
typedef const void *Ref; typedef struct { long at, n; } Range; typedef unsigned char Yes;
#define UTF8 0x08000100
extern const struct { long v[6]; } kCFTypeArrayCallBacks, kCFTypeDictionaryKeyCallBacks, kCFTypeDictionaryValueCallBacks;
extern Ref kCFBooleanTrue, kCFLocaleDecimalSeparator, kCFAllocatorNull; extern int __CFConstantStringClassReference[];
Ref CFRetain(Ref), CFStringCreateWithCString(Ref, const char *, unsigned), CFStringCreateWithFormat(Ref, Ref, Ref, ...), CFArrayCreateMutable(Ref, long, const void *), CFArrayGetValueAtIndex(Ref, long), CFNumberCreate(Ref, long, const void *),
    CFDictionaryCreateMutable(Ref, long, const void *, const void *), CFDictionaryGetValue(Ref, Ref), CFDataCreate(Ref, const void *, long), CFURLCreateWithString(Ref, Ref, Ref), CFURLCopyHostName(Ref), CFURLCopyFileSystemPath(Ref, long), CFURLCopyLastPathComponent(Ref),
    CFURLCreateWithFileSystemPath(Ref, Ref, long, Yes), CFURLGetString(Ref), CFStringCreateMutableCopy(Ref, long, Ref), CFLocaleCreate(Ref, Ref), CFLocaleGetValue(Ref, Ref), CFErrorCreate(Ref, Ref, long, Ref), CFErrorCopyDescription(Ref), CFStringCreateArrayBySeparatingStrings(Ref, Ref, Ref), CFStringCreateByCombiningStrings(Ref, Ref, Ref), CFArrayCreate(Ref, const void **, long, const void *);
void CFRelease(Ref), CFArrayAppendValue(Ref, Ref), CFDictionarySetValue(Ref, Ref, Ref), CFDictionaryRemoveValue(Ref, Ref), CFArraySortValues(Ref, Range, long (*)(Ref, Ref, void *), void *), CFStringReplace(Ref, Range, Ref), CFDictionaryGetKeysAndValues(Ref, Ref *, Ref *);
long CFGetRetainCount(Ref), CFStringGetLength(Ref), CFArrayGetCount(Ref), CFDictionaryGetCount(Ref), CFStringGetBytes(Ref, Range, unsigned, Yes, Yes, char *, long, long *), CFStringCompare(Ref, Ref, unsigned long), CFGetTypeID(Ref), CFStringGetTypeID(void), CFErrorGetCode(Ref); Range CFStringFind(Ref, Ref, unsigned long);
Yes CFEqual(Ref, Ref), CFStringGetCString(Ref, char *, long, unsigned), CFNumberGetValue(Ref, long, void *), CFBooleanGetValue(Ref), CFStringHasPrefix(Ref, Ref); const char *CFStringGetCStringPtr(Ref, unsigned); double CFAbsoluteTimeGetCurrent(void);
// Come il compilatore scrive `CFSTR("…")`: lettere semplici, e fuori dall'ASCII in UTF-16.
struct fixed { const void *class; long form; const void *at; long n; };
#define S(t) ((Ref)&(struct fixed){__CFConstantStringClassReference, 0x7C8, t, sizeof t - 1})
static int is(Ref r, const char *t) { char b[400]; return r && CFStringGetCString(r, b, sizeof b, UTF8) && !strcmp(b, t); }
static long order(Ref a, Ref b, void *c) { ++*(int *)c; return CFStringCompare(a, b, 1); }

static void core(void) {
    char b[64]; long n; int i = 0, calls = 0; double d = 2.5; Ref s = CFStringCreateWithCString(0, "perché 😀", UTF8), k, v;
    static const unsigned short wide[] = {'p', 'e', 'r', 'c', 'h', 0xE9, ' ', 0xD83D, 0xDE00}; struct fixed w = {__CFConstantStringClassReference, 0x7D0, wide, 9};
    T(CFStringGetLength(s) == 9 && CFEqual(s, &w) && is(&w, "perché 😀") && CFGetTypeID(&w) == CFStringGetTypeID() && !CFStringGetCStringPtr(&w, UTF8) && !strcmp(CFStringGetCStringPtr(S("sì"), UTF8), "sì"));
    T(!CFStringGetCString(s, b, 5, UTF8) && !CFStringGetCString(s, b, 64, 0x600) && CFStringGetBytes(s, (Range){4, 5}, UTF8, 0, 0, b, 5, &n) == 3 && n == 4 && !memcmp(b, "hé ", 4) && CFStringGetBytes(s, (Range){0, 9}, 0x600, '?', 0, 0, 0, &n) == 9);
    T(CFStringHasPrefix(s, S("per")) && CFStringFind(s, S("CH"), 1).at == 3 && CFStringFind(s, S("x"), 0).at == -1 && CFStringCompare(S("abc"), S("ABD"), 1) == -1 && CFGetRetainCount(CFRetain(s)) == 2); CFRelease(s);
    Ref a = CFArrayCreateMutable(0, 0, &kCFTypeArrayCallBacks); CFArrayAppendValue(a, S("pera")); CFArrayAppendValue(a, S("Arancia")); CFArrayAppendValue(a, s); T(CFGetRetainCount(s) == 2);
    CFArraySortValues(a, (Range){0, 3}, order, &calls); T(is(CFArrayGetValueAtIndex(a, 0), "Arancia") && CFArrayGetValueAtIndex(a, 2) == s && calls > 1); CFRelease(a); T(CFGetRetainCount(s) == 1);
    Ref m = CFDictionaryCreateMutable(0, 0, &kCFTypeDictionaryKeyCallBacks, &kCFTypeDictionaryValueCallBacks), num = CFNumberCreate(0, 13, &d); CFDictionarySetValue(m, S("uno"), num); CFDictionarySetValue(m, s, kCFBooleanTrue); CFDictionarySetValue(m, S("uno"), s);
    T(CFDictionaryGetCount(m) == 2 && CFGetRetainCount(num) == 1 && CFDictionaryGetValue(m, S("uno")) == s && CFBooleanGetValue(CFDictionaryGetValue(m, &w)) && !CFDictionaryGetValue(m, S("due")));
    CFDictionaryRemoveValue(m, S("uno")); CFDictionaryGetKeysAndValues(m, &k, &v); T(k == s && v == kCFBooleanTrue && CFDictionaryGetCount(m) == 1);
    T(!CFNumberGetValue(num, 9, &i) && i == 2 && CFNumberGetValue(num, 13, &d) && d == 2.5); i = 5; Ref five = CFNumberCreate(0, 9, &i); d = 5; T(CFEqual(five, CFNumberCreate(0, 13, &d)));
    T(is(CFStringCreateWithFormat(0, 0, S("%@-%05.1f-%@-%d %s"), s, 2.25, five, -3, "è"), "perché 😀-002.2-5--3 è"));
    Ref list = CFStringCreateArrayBySeparatingStrings(0, S("a, b, c"), S(", ")); T(CFArrayGetCount(list) == 3 && is(CFStringCreateByCombiningStrings(0, list, S("+")), "a+b+c") && is(CFStringCreateWithFormat(0, 0, S("%@"), list), "(\n    a,\n    b,\n    c\n)"));
    Ref t = CFStringCreateMutableCopy(0, 0, s); CFStringReplace(t, (Range){0, 3}, S("ANZI")); T(is(t, "ANZIché 😀") && is(s, "perché 😀"));
    Ref u = CFURLCreateWithString(0, S("https://io@casa.it:81/a%20b/c.txt?x=1#y"), 0); T(is(CFURLCopyHostName(u), "casa.it") && is(CFURLCopyFileSystemPath(u, 0), "/a b/c.txt") && is(CFURLCopyLastPathComponent(u), "c.txt"));
    T(is(CFURLGetString(CFURLCreateWithFileSystemPath(0, S("/tmp/la mia"), 0, 1)), "file:///tmp/la%20mia/") && is(CFURLGetString(CFURLCreateWithString(0, S("d"), u)), "d") && is(CFURLCopyFileSystemPath(CFURLCreateWithString(0, S("d"), u), 0), "/a b/d"));
    T(is(CFLocaleGetValue(CFLocaleCreate(0, S("it_IT")), kCFLocaleDecimalSeparator), ",") && CFAbsoluteTimeGetCurrent() > 7e8);
    Ref e = CFErrorCreate(0, S("NSPOSIXErrorDomain"), 2, 0); T(CFErrorGetCode(e) == 2 && is(CFErrorCopyDescription(e), "No such file or directory"));
}

typedef unsigned char *Sum(const void *, unsigned, unsigned char *); Sum CC_MD5, CC_SHA1, CC_SHA224, CC_SHA256, CC_SHA384, CC_SHA512; void CCHmac(unsigned, const void *, size_t, const void *, size_t, void *), CCHmacInit(void *, unsigned, const void *, size_t), CCHmacUpdate(void *, const void *, size_t), CCHmacFinal(void *, void *);
int CCKeyDerivationPBKDF(unsigned, const char *, size_t, const char *, size_t, unsigned, unsigned, unsigned char *, size_t), OSAtomicAdd32Barrier(int, int *); _Bool OSAtomicCompareAndSwap32(int, int, int *);
int CC_SHA256_Init(void *), CC_SHA256_Update(void *, const void *, unsigned), CC_SHA256_Final(void *, void *);
static int sum(const unsigned char *o, const char *want) { char b[129]; int n = (int)strlen(want) / 2; for (int i = 0; i < n; i++) sprintf(b + i * 2, "%02x", o[i]); return !strcmp(b, want); }
static void sums(void) {
    unsigned char o[64]; char long_[1000]; unsigned c[26]; memset(long_, 'a', 1000);
    T(sum(CC_MD5("abc", 3, o), "900150983cd24fb0d6963f7d28e17f72") && sum(CC_MD5("", 0, o), "d41d8cd98f00b204e9800998ecf8427e") && sum(CC_SHA1("abc", 3, o), "a9993e364706816aba3e25717850c26c9cd0d89d"));
    T(sum(CC_SHA224("abc", 3, o), "23097d223405d8228642a477bda255b32aadbce4bda0b3f7e36c9da7") && sum(CC_SHA256("abc", 3, o), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"));
    T(sum(CC_SHA384("abc", 3, o), "cb00753f45a35e8bb5a03d699ac65007272c32ab0eded1631a8b605a43ff5bed8086072ba1e7cc2358baeca134c825a7"));
    T(sum(CC_SHA512("abc", 3, o), "ddaf35a193617abacc417349ae20413112e6fa4e89a97ea20a9eeee64b55d39a2192992a274fc1a836ba3c23a3feebbd454d4423643ce80e2a9ac94fa54ca49f"));
    // Un pezzo per volta, di ogni misura, dà lo stesso di tutto insieme.
    unsigned char w[32]; CC_SHA256(long_, 1000, w); CC_SHA256_Init(c); for (int i = 0, k = 1; i < 1000; i += k, k = k % 90 + 1) CC_SHA256_Update(c, long_ + i, k < 1000 - i ? k : 1000 - i); CC_SHA256_Final(o, c); T(!memcmp(o, w, 32));
    CCHmac(2, "key", 3, "The quick brown fox jumps over the lazy dog", 43, o); T(sum(o, "f7bc83f430538424b13298e6aa6fb143ef4d59a14946175997479dbc2d1a3cd8"));
    unsigned long h[48]; CCHmacInit(h, 2, "key", 3); CCHmacUpdate(h, "The quick brown fox ", 20); CCHmacUpdate(h, "jumps over the lazy dog", 23); CCHmacFinal(h, o); T(sum(o, "f7bc83f430538424b13298e6aa6fb143ef4d59a14946175997479dbc2d1a3cd8"));
    T(!CCKeyDerivationPBKDF(2, "password", 8, "salt", 4, 1, 3, o, 50) && sum(o, "6b4e26125c25cf21ae35ead955f479ea2e71f6ff9e400029f04810eece31355533bb2ed348e604da707cc4562f85fe120c5c") && !CCKeyDerivationPBKDF(2, "password", 8, "salt", 4, 5, 50, o, 64) && sum(o, "0872259b55ef1e4baed06e960abdc6bd0cbf2b9e6aae84a525f0f74656feaa67998696d459e0ec24a91b9dfe4a9223dfa313fc8abed5467bc92c8e2ca61e0778"));
    int q = 5; T(OSAtomicAdd32Barrier(3, &q) == 8 && !OSAtomicCompareAndSwap32(5, 6, &q) && OSAtomicCompareAndSwap32(8, 6, &q) && q == 6);
}

typedef struct kind { size_t size; unsigned short align, kind; struct kind **parts; } Kind; typedef struct { int abi; unsigned n; Kind **args, *ret; unsigned bytes, flags; } Call;
// Il modo di chiamare di ogni processore, per libffi.
#ifdef __aarch64__
#define ABI 1
#else
#define ABI 2
#endif
extern Kind ffi_type_void, ffi_type_sint32, ffi_type_uint8, ffi_type_sint8, ffi_type_double, ffi_type_float, ffi_type_sint64, ffi_type_pointer, ffi_type_longdouble; int ffi_prep_cif(Call *, int, unsigned, Kind *, Kind **), ffi_prep_closure_loc(void *, Call *, void (*)(Call *, void *, void **, void *), void *, void *);
void ffi_call(Call *, void *, void *, void **), *ffi_closure_alloc(size_t, void **), ffi_closure_free(void *);
typedef struct { double x; int n; } Mix; typedef struct { long v[3]; } Big; typedef struct { float a, b, c; } Three;
static double many(char a, double b, Mix m, long c, long d, long e, long f, long g, Big h, float i) { return a + b * 2 + m.x * 3 + m.n * 4 + c * 5 + d * 6 + e * 7 + f * 8 + g * 9 + h.v[2] * 10 + i * 11; }
static Mix mix(int n) { return (Mix){n + .5, -n}; } static Big big(long n) { return (Big){{n, n + 1, n + 2}}; } static Three three(Three t) { return (Three){t.c, t.b, t.a}; } static long double ld(long double a, int b) { return a * b; } static signed char tiny(void) { return -5; }
static void hook(Call *c, void *ret, void **a, void *with) { if (c->ret == &ffi_type_double) *(double *)ret = *(int *)a[0] + *(double *)a[1] + ((Mix *)a[2])->n + ((Big *)a[3])->v[1] + *(long *)a[9] + *(long *)with; else { Big *b = ret; b->v[0] = 1; b->v[2] = *(int *)a[0]; } }
static void calls(void) {
    Kind *p1[] = {&ffi_type_double, &ffi_type_sint32, 0}, *p2[] = {&ffi_type_sint64, &ffi_type_sint64, &ffi_type_sint64, 0}, *p3[] = {&ffi_type_float, &ffi_type_float, &ffi_type_float, 0}, kmix = {0, 0, 13, p1}, kbig = {0, 0, 13, p2}, kthree = {0, 0, 13, p3}, *L = &ffi_type_sint64;
    char a = -1; double b = 1.5, r; Mix m = {2.5, 3}; long l[5] = {1, 2, 3, 4, 5}; Big h = {{7, 8, 9}}; float i = .5f; Call c, q; long back; int n = 6;
    Kind *t[] = {&ffi_type_sint8, &ffi_type_double, &kmix, L, L, L, L, L, &kbig, &ffi_type_float}; void *v[] = {&a, &b, &m, l, l + 1, l + 2, l + 3, l + 4, &h, &i};
    T(!ffi_prep_cif(&c, ABI, 10, &ffi_type_double, t) && kmix.size == 16 && kbig.size == 24); ffi_call(&c, many, &r, v); T(r == many(a, b, m, 1, 2, 3, 4, 5, h, i));
    Kind *one[] = {&ffi_type_sint32}; void *vn[] = {&n}; Mix rm; T(!ffi_prep_cif(&c, ABI, 1, &kmix, one)); ffi_call(&c, mix, &rm, vn); T(rm.x == 6.5 && rm.n == -6);
    Kind *ol[] = {L}; void *vl[] = {l + 4}; Big rb; T(!ffi_prep_cif(&c, ABI, 1, &kbig, ol)); ffi_call(&c, big, &rb, vl); T(rb.v[0] == 5 && rb.v[2] == 7);
    Kind *th[] = {&kthree}; Three x = {1, 2, 3}, y; void *vt[] = {&x}; T(!ffi_prep_cif(&c, ABI, 1, &kthree, th)); ffi_call(&c, three, &y, vt); T(y.a == 3 && y.b == 2 && y.c == 1);
    Kind *dl[] = {&ffi_type_longdouble, &ffi_type_sint32}; long double z = 1.25L, rz; void *vz[] = {&z, &n}; T(!ffi_prep_cif(&c, ABI, 2, &ffi_type_longdouble, dl)); ffi_call(&c, ld, &rz, vz); T(rz == 7.5L);
    T(!ffi_prep_cif(&c, ABI, 0, &ffi_type_sint8, 0)); ffi_call(&c, tiny, &back, 0); T(back == -5);
    void *f, *g; long with = 1000; void *k = ffi_closure_alloc(64, &f), *j = ffi_closure_alloc(64, &g); Kind *ht[] = {&ffi_type_sint32, &ffi_type_double, &kmix, &kbig, L, L, L, L, L, L};
    T(k && j && f != g && !ffi_prep_cif(&c, ABI, 10, &ffi_type_double, ht) && !ffi_prep_closure_loc(k, &c, hook, &with, f) && !ffi_prep_cif(&q, ABI, 1, &kbig, one) && !ffi_prep_closure_loc(j, &q, hook, 0, g));
    T(((double (*)(int, double, Mix, Big, long, long, long, long, long, long))f)(1, .5, m, h, 1, 2, 3, 4, 5, 60) == 1 + .5 + 3 + 8 + 60 + 1000); Big o = ((Big (*)(int))g)(77); T(o.v[0] == 1 && o.v[2] == 77); ffi_closure_free(k); ffi_closure_free(j);
}

// Una connessione sicura (SecureTransport) con un server di prova che si firma da solo: prima rifiutata, poi accettata perché lo diciamo noi.
int socket(int, int, int), connect(int, const void *, unsigned), SSLSetIOFuncs(Ref, void *, void *), SSLSetConnection(Ref, void *), SSLSetPeerDomainName(Ref, const char *, long), SSLSetSessionOption(Ref, int, int), SSLHandshake(Ref), SSLCopyPeerTrust(Ref, Ref *),
    SSLWrite(Ref, const void *, long, long *), SSLRead(Ref, void *, long, long *), SSLClose(Ref), SSLGetNegotiatedProtocolVersion(Ref, int *), SecTrustSetPolicies(Ref, Ref), SecTrustSetAnchorCertificates(Ref, Ref); _Bool SecTrustEvaluateWithError(Ref, Ref *);
Ref SSLCreateContext(Ref, int, int), SecPolicyCreateSSL(_Bool, Ref), SecTrustCopyCertificateChain(Ref), SecCertificateCopySubjectSummary(Ref), SecCertificateCopyData(Ref), SecCertificateCreateWithData(Ref, Ref);
static int carry(long s, char *p, long *n, int out) { long want = *n, k; for (*n = 0; *n < want; *n += k) if ((k = out ? write(s, p + *n, want - *n) : read(s, p + *n, want - *n)) <= 0) return -9806; return 0; }
static int get(void *s, void *p, long *n) { return carry((long)s, p, n, 0); }
static int put(void *s, void *p, long *n) { return carry((long)s, p, n, 1); }
static long s;
static Ref line(const char *name, int mine) {
    unsigned char a[16] = {16, 2, 0, 80, 10, 1, 2, 3}; s = socket(2, 1, 0); T(!connect(s, a, 16));
    Ref c = SSLCreateContext(0, 1, 0); T(!SSLSetIOFuncs(c, get, put) && !SSLSetConnection(c, (void *)s) && !SSLSetPeerDomainName(c, name, strlen(name)) && !SSLSetSessionOption(c, 0, mine)); return c;
}
static void secure(void) {
    Ref c = line("prova.test", 0), t, e = 0, v, d; T(SSLHandshake(c) == -9812 && !SSLClose(c) && !close(s)); CFRelease(c);
    c = line("prova.test", 1); T(SSLHandshake(c) == -9841 && !SSLCopyPeerTrust(c, &t) && t && !SecTrustEvaluateWithError(t, &e) && CFErrorGetCode(e) == -67843); CFRelease(e);
    T(CFArrayGetCount(v = SecTrustCopyCertificateChain(t)) == 1 && is(SecCertificateCopySubjectSummary(CFArrayGetValueAtIndex(v, 0)), "prova.test") && CFEqual(d = SecCertificateCreateWithData(0, SecCertificateCopyData(CFArrayGetValueAtIndex(v, 0))), CFArrayGetValueAtIndex(v, 0)));
    T(!SecTrustSetAnchorCertificates(t, v) && SecTrustEvaluateWithError(t, &e)); T(!SecTrustSetPolicies(t, SecPolicyCreateSSL(1, S("altro.test"))) && !SecTrustEvaluateWithError(t, &e) && CFErrorGetCode(e) == -67602); CFRelease(d); CFRelease(v); CFRelease(t);
    char *b = malloc(70000), *g = malloc(70000); long n, k = 0; int w; memset(b, 'x', 70000); T(!SSLHandshake(c) && !SSLGetNegotiatedProtocolVersion(c, &w) && w == 8); T(!SSLWrite(c, b, 70000, &n) && n == 70000);
    while (k < 70000 && !SSLRead(c, g + k, 70000 - k, &n)) k += n; T(k == 70000 && !memcmp(b, g, k)); T(!SSLClose(c)); CFRelease(c); free(b); free(g);
}

int main(int n, char **v) { core(); sums(); calls(); if (n > 1) secure(); printf("%d errori\n", bad); return bad; }
