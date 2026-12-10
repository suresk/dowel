int shared;        /* COMMON when compiled with -fcommon */
int grow(void);
int main(void) { shared = 3; return shared + grow(); }
