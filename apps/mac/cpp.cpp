// Quello che `apps/win/cpp.cpp` non prova: basi a rombo, `static` in una funzione, `new` che non ce la fa, `noexcept`, tipi di puntatori.
#include "cpp.h"
static int bad;
#define T(x) do { if (!(x)) { bad++; printf("%d: %s\n", __LINE__, #x); } } while (0)
struct A { int a = 1; virtual ~A() {} }; struct B : virtual A { int b = 2; }; struct C : virtual A { int c = 3; }; struct Q : B, C { int d = 4; };
struct X : A { int x = 5; }; struct Y : A { int y = 6; }; struct Z : X, Y { int z = 7; }; struct P : private A { int p = 8; };
template <class F, class... R> static int which(F f) { try { f(); } catch (A *) { return 1; } catch (const char *) { return 2; } catch (void *) { return 3; } catch (A &a) { return 10 + a.a; } catch (...) { return 9; } return 0; }
static int made; struct Slow { int v; Slow() { usleep(3000); v = ++made; } }; static int once() { static Slow s; return s.v; }
static void *many(void *) { return (void *)(long)once(); }
static int tries; struct Fragile { Fragile() { if (++tries < 3) throw tries; } }; static void fragile() { static Fragile f; }
static void quiet() noexcept { throw Q(); }
static void last() { puts("fine"); fflush(0); _exit(3); }
int main(int n, char **) {
    Q d; Z z; A *a = &d; X *x = &z;
    T(dynamic_cast<Q *>(a) == &d && dynamic_cast<C *>(a) == static_cast<C *>(&d) && dynamic_cast<B *>(static_cast<C *>(&d)) == static_cast<B *>(&d));
    T(dynamic_cast<Y *>(x) == static_cast<Y *>(&z) && dynamic_cast<Z *>(static_cast<A *>(x)) == &z && !dynamic_cast<Q *>(static_cast<A *>(x)));
    T(which([] { throw Q(); }) == 11 && which([] { throw Z(); }) == 9 && which([] { throw P(); }) == 9 && which([] { throw X(); }) == 11);
    T(which([] { throw new Q(); }) == 1 && which([] { throw "x"; }) == 2 && which([] { throw (char *)0; }) == 2 && which([] { throw new int; }) == 3 && which([] { throw nullptr; }) == 1 && which([] { throw (const int *)0; }) == 9);
    pthread_t t[4]; void *r; for (auto &i : t) pthread_create(&i, 0, many, 0); for (auto &i : t) { pthread_join(i, &r); T(r == (void *)1); }
    for (int i = 0; i < 5; i++) try { fragile(); T(i >= 2); } catch (int k) { T(k == i + 1 && i < 2); } T(tries == 3);
    int got = 0; try { delete[] new char[(size_t)1 << 60]; } catch (std::bad_alloc &e) { got = !strcmp(e.what(), "std::bad_alloc"); } T(got);
    T(!strcmp(typeid(int).name(), "i") && typeid(const char *) == typeid(const char *) && !(typeid(*a) == typeid(A)) && typeid(*a) == typeid(Q));
    { std::string s = std::to_string(12); s.append("34"); T(std::stoi(s, 0, 10) == 1234); s.assign("una parola lunga, che sta fuori dalla stringa"); got = 0; try { std::stoi(s, 0, 10); } catch (std::exception &e) { got = !strcmp(e.what(), "stoi: no conversion"); } T(got); }
    std::cout << 42 << 0.5; std::cout.flush();
    printf(" %d errori\n", bad); fflush(0);
    if (n > 2) quiet();
    if (n > 1) { std::set_terminate(last); quiet(); }
    return bad;
}
