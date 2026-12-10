/* Chapter 14: a second member of libping.a, which only pong.o needs. */
int ping(int n);

int back(int n) { return ping(n) + 1; }
