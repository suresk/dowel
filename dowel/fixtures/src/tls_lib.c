/* Chapter 16: the thread-local variables tls_main.c refers to. */
_Thread_local int counter = 40;
_Thread_local char word[8] = "thread\n";
_Thread_local long table[4];

int bump(void) {
    return ++counter;
}
