// Prova di Objective-C (`apps/hmac/src/{objc, runtime, block}.rs`): classi, messaggi, memoria, blocchi, eccezioni. Le dichiarazioni sono
// nostre, dalla documentazione. Ogni riga che non torna viene scritta, e l'uscita è quante sono.
#include "mac.h"
static int bad;
#define T(...) do { if (!(__VA_ARGS__)) { bad++; printf("%d: %s\n", __LINE__, #__VA_ARGS__); } } while (0)
#define nil ((id)0)
typedef signed char BOOL;
@class Protocol;
__attribute__((objc_root_class)) @interface NSObject { Class isa; }
+ (id)alloc; + (id)new; + (Class)class; + (void)initialize; + (void)load; + (BOOL)instancesRespondToSelector:(SEL)s; + (BOOL)resolveInstanceMethod:(SEL)s; + (BOOL)conformsToProtocol:(Protocol *)p;
- (id)init; - (void)dealloc; - (id)retain; - (oneway void)release; - (id)autorelease; - (unsigned long)retainCount; - (Class)class; - (BOOL)isKindOfClass:(Class)c; - (BOOL)respondsToSelector:(SEL)s; - (id)performSelector:(SEL)s; - (id)performSelector:(SEL)s withObject:(id)a; - (id)copy; - (BOOL)isEqual:(id)o; - (id)forwardingTargetForSelector:(SEL)s;
@end
typedef struct method *Method; typedef struct ivar *Ivar; typedef struct prop *Prop;
Class objc_getClass(const char *), objc_allocateClassPair(Class, const char *, size_t), class_getSuperclass(Class); void objc_registerClassPair(Class); SEL sel_registerName(const char *); const char *sel_getName(SEL), *class_getName(Class), *method_getTypeEncoding(Method), *property_getAttributes(Prop), *protocol_getName(Protocol *);
Method class_getInstanceMethod(Class, SEL); void *method_getImplementation(Method); void method_exchangeImplementations(Method, Method); BOOL class_addMethod(Class, SEL, void *, const char *), class_addIvar(Class, const char *, size_t, unsigned char, const char *); Ivar class_getInstanceVariable(Class, const char *), *class_copyIvarList(Class, unsigned *);
long ivar_getOffset(Ivar); Prop class_getProperty(Class, const char *), *class_copyPropertyList(Class, unsigned *); char *property_copyAttributeValue(Prop, const char *), *method_copyArgumentType(Method, unsigned); unsigned method_getNumberOfArguments(Method); size_t class_getInstanceSize(Class);
void objc_setAssociatedObject(id, const void *, id, unsigned long); id objc_getAssociatedObject(id, const void *), object_getIvar(id, Ivar); void *objc_autoreleasePoolPush(void), objc_autoreleasePoolPop(void *); id objc_storeWeak(id *, id), objc_loadWeakRetained(id *); void objc_destroyWeak(id *); int objc_sync_enter(id), objc_sync_exit(id);
void *_Block_copy(const void *), _Block_release(const void *);
typedef struct { double a, b, c, d; } Four; typedef struct { double a, b; } Two;

static char order[64]; static int born, dead;
@protocol Greets - (int)greet:(int)n; @optional - (void)maybe; @end
@protocol Loud <Greets> @end
@interface Animal : NSObject <Greets> { int legs; char small; id friend; }
@property(nonatomic, retain) id mate; @property(copy) id tag; @property(assign, getter=isWild) BOOL wild;
- (id)initWithLegs:(int)n; - (int)legs; - (Four)four:(double)x; - (Two)two; - (double)add:(double)a and:(float)b many:(int)n, ...; - (long)sum:(long)a :(long)b :(long)c :(long)d :(long)e :(long)f :(long)g;
@end
@interface Dog : Animal { short nose; double weight; } @end
@interface Cat : Animal @end
@interface Late : NSObject @end
@implementation Animal
@synthesize mate, tag, wild;
+ (void)load { strcat(order, "A"); }
+ (void)initialize { if (self == [Animal class]) strcat(order, "a"); }
- (id)initWithLegs:(int)n { if ((self = [super init])) { legs = n; small = 7; born++; } return self; }
- (void)dealloc { dead++; [mate release]; [tag release]; [super dealloc]; }
- (int)legs { return legs; }
- (int)greet:(int)n { return n + legs; }
- (Four)four:(double)x { return (Four){x, legs, small, 4}; }
- (Two)two { return (Two){1.5, legs}; }
- (double)add:(double)a and:(float)b many:(int)n, ... { va_list v; va_start(v, n); double r = a + b; while (n--) r += va_arg(v, double); va_end(v); return r; }
- (long)sum:(long)a :(long)b :(long)c :(long)d :(long)e :(long)f :(long)g { return a + b * 2 + c * 3 + d * 4 + e * 5 + f * 6 + g * 7; }
@end
@implementation Dog
+ (void)load { strcat(order, "D"); }
+ (void)initialize { strcat(order, "d"); }
- (int)greet:(int)n { nose = 3; weight = 2.5; return [super greet:n] * 10 + nose; }
- (Four)four:(double)x { Four f = [super four:x]; f.d = weight; return f; }
- (BOOL)isEqual:(id)o { return [o isKindOfClass:[Dog class]]; }
@end
@implementation Cat @end
@interface Animal (More) - (int)legsTwice; @end
@implementation Animal (More)
+ (void)load { strcat(order, "M"); }
- (int)legsTwice { return legs * 2; }
- (int)legs { return legs + 100; }
@end
@interface NSObject (Ours) - (int)everyone; @end
@implementation NSObject (Ours) - (int)everyone { return 42; } @end
static int added(id o, SEL s, int n) { return n * 3; }
@interface Late (Dynamic) - (int)made:(int)n; - (int)legsTwice; - (int)nobody; @end
@implementation Late
+ (BOOL)resolveInstanceMethod:(SEL)s { if (s == @selector(made:)) return class_addMethod(self, s, added, "i@:i"); return [super resolveInstanceMethod:s]; }
- (id)forwardingTargetForSelector:(SEL)s { static id a; if (s == @selector(legsTwice)) return a ? a : (a = [[Animal alloc] initWithLegs:6]); return [super forwardingTargetForSelector:s]; }
@end

static void classes(void) {
    T(!strcmp(order, "ADM")); Animal *a = [[Animal alloc] initWithLegs:4]; T(!strcmp(order, "ADMa")); T([a legs] == 104 && [a legsTwice] == 8 && [a greet:1] == 5 && [a everyone] == 42);
    Dog *d = [[Dog alloc] initWithLegs:4]; T(!strcmp(order, "ADMad")); T([d greet:1] == 53 && [d legsTwice] == 8); Four f = [d four:9]; T(f.a == 9 && f.b == 4 && f.c == 7 && f.d == 2.5); Two t = [d two]; T(t.a == 1.5 && t.b == 4);
    T([a add:1 and:2.5f many:3, 1.0, 2.0, 3.0] == 9.5); T([d sum:1 :2 :3 :4 :5 :6 :7] == 140); id none = nil; T([none legs] == 0 && [none add:1 and:1 many:0] == 0); f = [none four:1]; T(f.a == 0 && f.d == 0);
    T([d isKindOfClass:[Animal class]] && ![a isKindOfClass:[Dog class]] && [d isEqual:d] && ![d isEqual:a] && [d respondsToSelector:@selector(legsTwice)] && ![d respondsToSelector:@selector(made:)] && [Animal instancesRespondToSelector:sel_registerName("greet:")]);
    T([Dog conformsToProtocol:@protocol(Greets)] && ![Dog conformsToProtocol:@protocol(Loud)]); T([a performSelector:@selector(mate)] == nil);
    T(class_getSuperclass([Dog class]) == [Animal class] && !strcmp(class_getName([d class]), "Dog") && objc_getClass("Cat") == [Cat class] && !objc_getClass("Bird")); Late *l = [Late new]; T([l made:5] == 15 && [l made:6] == 18 && [l legsTwice] == 12);
    unsigned n; Ivar *v = class_copyIvarList([Dog class], &n); T(n == 2 && ivar_getOffset(v[0]) + 0 >= 40 && class_getInstanceSize([Dog class]) > class_getInstanceSize([Animal class])); free(v);
    Method m = class_getInstanceMethod([Dog class], @selector(greet:)); T(method_getNumberOfArguments(m) == 3); char *c = method_copyArgumentType(m, 2); T(!strcmp(c, "i")); free(c);
    Prop p = class_getProperty([Dog class], "wild"); T(p); c = property_copyAttributeValue(p, "G"); T(c && !strcmp(c, "isWild")); free(c);
    method_exchangeImplementations(class_getInstanceMethod([Animal class], @selector(legs)), class_getInstanceMethod([Animal class], @selector(legsTwice))); T([a legs] == 8 && [d legsTwice] == 104); method_exchangeImplementations(class_getInstanceMethod([Animal class], @selector(legs)), class_getInstanceMethod([Animal class], @selector(legsTwice)));
    Class k = objc_allocateClassPair([Dog class], "Puppy", 0); T(class_addIvar(k, "age", 8, 3, "q") && class_addMethod(k, @selector(greet:), added, "i@:i")); objc_registerClassPair(k); Dog *y = [[k alloc] initWithLegs:3]; T([y greet:7] == 21 && [y legs] == 103 && objc_getClass("Puppy") == k && ivar_getOffset(class_getInstanceVariable(k, "age")) % 8 == 0);
    [y release]; [d release]; [a release]; [l release]; T(born == 4 && dead == 3);
}
static void memory(void) {
    born = dead = 0; Animal *a = [[Animal alloc] initWithLegs:1], *b = [[Cat alloc] initWithLegs:2]; a.mate = b; T([b retainCount] == 2); [b release]; T(a.mate == b); a.mate = nil; T(dead == 1);
    void *p = objc_autoreleasePoolPush(); b = [[[Animal alloc] initWithLegs:3] autorelease]; void *q = objc_autoreleasePoolPush(); [[b retain] autorelease]; objc_autoreleasePoolPop(q); T(dead == 1); a.mate = b; objc_autoreleasePoolPop(p); T(dead == 1 && [b retainCount] == 1);
    id w = nil; objc_storeWeak(&w, b); id s = objc_loadWeakRetained(&w); T(s == b && [b retainCount] == 2); [s release]; a.mate = nil; T(dead == 2 && w == nil && objc_loadWeakRetained(&w) == nil); objc_destroyWeak(&w);
    static char key; b = [[Animal alloc] initWithLegs:5]; objc_setAssociatedObject(a, &key, b, 1); [b release]; T(objc_getAssociatedObject(a, &key) == b && dead == 2); T(!objc_getAssociatedObject(a, &dead)); [a release]; T(dead == 4);
}
static int twice(int (^f)(int)) { return f(f(1)); }
static void blocks(void) {
    born = dead = 0; int k = 10; __block int n = 0; Animal *a = [[Animal alloc] initWithLegs:4]; int (^f)(int) = ^(int x) { n++; return x + k + [a greet:0]; }; T(twice(f) == 29 && n == 2); int (^g)(int) = _Block_copy(f); T([a retainCount] == 2); k = 0; T(g(1) == 15 && n == 3); id h = [(id)g copy]; T(h == (id)g); [h release]; T([a retainCount] == 2); [(id)g release]; T([a retainCount] == 1); [a release]; T(dead == 1); T(twice(^(int x) { return x * 3; }) == 9);
}
static int climbs(int k) {
    int r = 0; Animal *a = [[Animal alloc] initWithLegs:k];
    @try { @try { if (k == 0) @throw [Dog new]; if (k == 1) @throw [Animal new]; if (k == 2) @throw [NSObject new]; r += 1; } @catch (Dog *d) { r += 10; @throw; } @catch (Animal *x) { r += [x legs]; } @finally { r += 1000; } } @catch (id o) { r += [o isKindOfClass:[Dog class]] ? 20000 : 50000; }
    @synchronized(a) { @synchronized(a) { r += 100000; } } [a release]; return r;
}
static void *other(void *o) { @synchronized((id)o) { strcat(order, "2"); } return 0; }
int main(void) {
    classes(); memory(); blocks(); T(climbs(3) == 101001); T(climbs(0) == 121010); T(climbs(1) == 101100); T(climbs(2) == 151000);
    id o = [NSObject new]; pthread_t t; order[0] = 0; @synchronized(o) { pthread_create(&t, 0, other, o); usleep(20000); strcat(order, "1"); } pthread_join(t, 0); T(!strcmp(order, "12"));
    printf("%d errori\n", bad); return bad;
}
