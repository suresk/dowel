/* Chapter 15: the other object of the startup program (see ctors.c). */
void sys_write(int fd, const void *buf, unsigned long len);
void note(char c);

__attribute__((constructor(150))) static void c150(void) { note('x'); }
__attribute__((constructor)) static void plain2(void) { note('y'); }
__attribute__((destructor(101))) static void d101(void) { sys_write(1, "Z", 1); }
