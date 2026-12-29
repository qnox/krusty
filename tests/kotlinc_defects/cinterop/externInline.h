/* `getpid` has a symbol the C library defines; the `extern inline` body is only the header's own
   copy of it. */
extern int getpid(void);
extern inline int getpid(void) { return 1; }
