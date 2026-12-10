/* One symbol of each kind a C compiler writes into a relocatable object. */
int defined_data = 1;                      /* GLOBAL OBJECT in .data */
int zeroed;                                /* GLOBAL OBJECT in .bss (COMMON with -fcommon) */
const int read_only = 7;                   /* GLOBAL OBJECT in .rodata */
static int file_local = 2;                 /* LOCAL OBJECT */
__attribute__((weak)) int weak_data = 3;   /* WEAK OBJECT */
__attribute__((visibility("hidden"))) int hidden_data = 4;
_Thread_local int per_thread = 5;          /* GLOBAL TLS in .tdata */
extern int elsewhere;                      /* undefined */
extern int maybe(void) __attribute__((weak)); /* WEAK undefined */

static int helper(int x) { return x * file_local; }

__attribute__((weak)) int overridable(void) { return 1; }

int use_everything(void) {
    return helper(defined_data) + zeroed + read_only + weak_data + hidden_data
        + per_thread + elsewhere + (maybe ? maybe() : 0) + overridable();
}
