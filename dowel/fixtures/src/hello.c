long sys_write(int fd, const void *buf, unsigned long len);

int main(void) {
    sys_write(1, "Hello from dowel\n", 17);
    return 0;
}
