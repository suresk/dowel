/* Chapter 24: a non-PIE executable takes the address of a library's
   function (compiled -fno-pie, an R_X86_64_32 against puts). GNU ld makes
   the PLT entry the function's address everywhere, by giving puts that
   address in .dynsym, so the pointer equals what dlsym finds. Prints
   "equal" and exits with 6. */
#define _GNU_SOURCE
#include <dlfcn.h>
#include <stdio.h>

int main(void) {
    void *here = (void *)puts;
    void *there = dlsym(RTLD_DEFAULT, "puts");
    puts(here == there ? "equal" : "different");
    return here == there ? 6 : 1;
}
