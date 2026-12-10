/* Chapter 11: both files print the same string, this one prints its tail
   too, and both multiply by the same constant, 2.5. */
long sys_write(int fd, const void *buf, unsigned long len);
int other(double x);

double input = 4.0;

int scaled(double x) { return (int)(x * 2.5); }

int main(void) {
    sys_write(1, "Hello, world\n", 13);
    sys_write(1, "world\n", 6);
    sys_write(1, "A string long enough for GCC to align it to 8 bytes\n", 52);
    return scaled(input) + other(input);
}
