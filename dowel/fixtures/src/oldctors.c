/* Chapter 15: constructors in the old .ctors sections, which GNU ld's script
   puts in .init_array: .ctors.65434 (priority 101) sorts with
   .init_array.00150 by priority, and plain .ctors goes with plain
   .init_array. Prints "bxd" and exits with 4. */
void sys_write(int fd, const void *buf, unsigned long len);

static char log[8];
static int n;

static void b(void) { log[n++] = 'b'; }
static void x(void) { log[n++] = 'x'; }
static void d(void) { log[n++] = 'd'; }

__attribute__((section(".ctors.65434"), used)) static void (*pb)(void) = b;
__attribute__((section(".init_array.00150"), used)) static void (*px)(void) = x;
__attribute__((section(".ctors"), used)) static void (*pd)(void) = d;

int main(void) {
    log[n++] = '\n';
    sys_write(1, log, n);
    return n;
}
