/* Chapters 24 and 25: a non-PIE program linked against glibc, as gcc
   -no-pie links it (crt1.o, crtbegin.o). It takes puts's address, which
   GNU ld makes its PLT entry's in every module, so that dlsym finds the
   same; and crti.o's weak __gmon_start__ keeps its GOT entry, which the
   dynamic linker fills in. Prints "equal" and exits with 7. */
#define _GNU_SOURCE
#include <dlfcn.h>
#include <stdio.h>

int main(void) {
    void *here = (void *)puts;
    void *there = dlsym(RTLD_DEFAULT, "puts");
    puts(here == there ? "equal" : "different");
    return here == there ? 7 : 1;
}
