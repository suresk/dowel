/* Chapter 14: libping.a's member, which needs pong from libpong.a. */
int pong(int n);

int ping(int n) { return n <= 0 ? 0 : 1 + pong(n - 1); }
