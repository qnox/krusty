/* krusty: glibc removed <xlocale.h> in 2.26, and Kotlin/Native's posix.def still names it. Its
   content moved to these headers, which declare `locale_t` and `struct __locale_struct`. */
#include <bits/types/locale_t.h>
