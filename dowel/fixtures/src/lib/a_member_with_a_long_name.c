/* Chapter 13: a member whose name is too long for the 16 bytes of an ar
   member header, so it goes in the archive's table of long names, "//". */
int long_named(void) { return 3; }
