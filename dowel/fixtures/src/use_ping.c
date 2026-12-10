/* Chapter 14: ping and pong call each other across two archives. Exits with
   ping(4), which is 8. */
int ping(int n);

int main(void) { return ping(4); }
