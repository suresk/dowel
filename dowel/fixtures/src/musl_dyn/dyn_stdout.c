/* Chapter 22: musl's stdout is a constant pointer (FILE *const), which
   libc.so keeps in its RELRO segment, so the executable's copy of it goes
   in .data.rel.ro, not .bss. Prints "out" and exits with 2. */
#include <stdio.h>

int main(void) {
    fputs("out\n", stdout);
    return 2;
}
