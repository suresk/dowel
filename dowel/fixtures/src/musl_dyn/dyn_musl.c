/* Chapter 22: a program linked against musl's libc.so. Compiled with
   -fno-plt, it calls puts through the GOT (R_X86_64_GLOB_DAT); it reads
   environ directly, so the executable gets a copy of it (R_X86_64_COPY).
   crt1.o's call to __libc_start_main still goes through a PLT (Chapter 23).
   Prints "hi" and exits with 1. */
#include <stdio.h>

extern char **environ;

int main(void) {
    puts("hi");
    return environ != 0;
}
