/* Chapter 14: libpong.a's member, which needs back from libping.a. */
int back(int n);

int pong(int n) { return back(n); }
