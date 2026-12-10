/* Chapter 16: thread-local variables, defined here and in tls_lib.c. Compiled
   as a PIE (GCC's default), the extern ones are read through initial exec
   (R_X86_64_GOTTPOFF) and the local ones through local exec
   (R_X86_64_TPOFF32); with -fPIC, through general dynamic (R_X86_64_TLSGD)
   and local dynamic (R_X86_64_TLSLD and R_X86_64_DTPOFF32). */
int sys_write(int fd, const void *buf, long len);

extern _Thread_local int counter;       /* 40, in tls_lib.c's .tdata */
extern _Thread_local char word[8];      /* "thread\n", likewise */
extern _Thread_local long table[4];     /* zero: tls_lib.c's .tbss */
static _Thread_local int hits = 3;      /* .tdata */
static _Thread_local long scratch[2];   /* .tbss */
int bump(void);

int main(void) {
    hits += 1;                          /* 4 */
    scratch[1] = 5;
    table[2] = scratch[1] + hits;       /* 9 */
    sys_write(1, word, 7);
    return bump() + table[2] + scratch[0];  /* 41 + 9 + 0 */
}
