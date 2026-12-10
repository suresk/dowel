/* Chapter 15: constructors with and without priorities, a .preinit_array
   entry, and destructors. Each constructor adds a letter to a log, which
   main prints; each destructor prints its letter. With ctors2.c, the
   program prints "abxcdy\n" and then "PQZ". */
void sys_write(int fd, const void *buf, unsigned long len);

char ctor_log[16];
int ctor_count;

void note(char c) { ctor_log[ctor_count++] = c; }

static void early(void) { note('a'); }
__attribute__((section(".preinit_array"), used))
static void (*preinit)(void) = early;

__attribute__((constructor(200))) static void c200(void) { note('c'); }
__attribute__((constructor(101))) static void c101(void) { note('b'); }
__attribute__((constructor)) static void plain(void) { note('d'); }

__attribute__((destructor(150))) static void d150(void) { sys_write(1, "Q", 1); }
__attribute__((destructor)) static void dplain(void) { sys_write(1, "P", 1); }

int main(void) {
    note('\n');
    sys_write(1, ctor_log, ctor_count);
    return ctor_count;
}
