/* Chapter 11: the other half of the merge program (see merge1.c). */
long sys_write(int fd, const void *buf, unsigned long len);

int other(double x) {
    sys_write(1, "Hello, world\n", 13);
    sys_write(1, "A string long enough for GCC to align it to 8 bytes\n", 52);
    return (int)(x * 2.5) + 1;
}
