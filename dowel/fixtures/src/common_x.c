int x;             /* COMMON with -fcommon: GNU ld prefers it to a weak definition */
int getx(void);
int main(void) { return getx() + 10; }
