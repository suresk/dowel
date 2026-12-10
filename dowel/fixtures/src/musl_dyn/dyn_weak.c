/* Chapter 22: malloc is weak in musl's libc.so, but the executable's
   reference is strong, so its .dynsym entry is GLOBAL; and the table of
   pointers, in .data.rel.ro.local, needs no R_X86_64_RELATIVE unless the
   executable is a PIE. Prints "b" and exits with 4. */
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static const char *const names[] = {"a", "b", "c"};

int main(int argc, char **argv) {
    (void)argv;
    char *copy = malloc(8);
    strcpy(copy, names[argc]);
    puts(copy);
    free(copy);
    return 4;
}
