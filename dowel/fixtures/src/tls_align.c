/* Chapter 16: a thread-local variable aligned more strictly than the others.
   GNU ld gives the whole TLS block, and so its first section, the strictest
   alignment of any of them, and rounds the block's size up to it. */
_Thread_local char one = 1;                                  /* .tdata */
_Thread_local char two[3] __attribute__((aligned(64)));     /* .tbss */

int main(void) {
    two[0] = 2;
    return one + two[0];
}
