/* Chapter 13: a weak reference to f, which the archive's index lists before
   g. The first pass over libweak.a skips f (only weakly wanted) and loads g's
   member, whose reference to f is strong; GNU ld searches again because it
   loaded a member, and loads f's. Exits with 42. */
extern int f(void) __attribute__((weak));
int g(void);

int (*maybe)(void) = f;

int main(void) {
    return g();
}
