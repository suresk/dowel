/* Chapter 16: thread-local variables in a program linked with musl, whose
   startup code (__init_tls) copies the PT_TLS image for the main thread. */
#include <stdio.h>

_Thread_local int calls = 7;
_Thread_local char tag[16] = "per thread";
static _Thread_local long total;

static void count(long n) {
    calls++;
    total += n;
}

int main(void) {
    count(20);
    count(22);
    printf("%s: %d calls, total %ld\n", tag, calls, total);
    return calls;
}
