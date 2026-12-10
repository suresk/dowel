/* Chapter 18: one function main uses, and two things nothing uses. */
long unused_data = 5;                       /* .data.unused_data */

int used_helper(int x) {                    /* .text.used_helper */
    return x * 10;
}

int unused_helper(int x) {                  /* .text.unused_helper */
    return x + (int)unused_data;
}
