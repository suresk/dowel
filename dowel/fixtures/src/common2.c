int shared;
long wide[4];      /* the larger of two commons wins */
int grow(void) { wide[3] = 4; return (int)wide[3]; }
