/* Chapter 13: a weak reference doesn't load an archive member, so unused
   stays undefined (0) and the program exits with 2. */
extern int unused(void) __attribute__((weak));

int main(void) { return unused ? 1 : 2; }
