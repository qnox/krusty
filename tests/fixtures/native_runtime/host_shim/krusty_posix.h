/* Stands in for the runtime's freestanding krusty_posix.h when krusty_posix_iconv.c is built on the
   host beside the host C library, to compare it with glibc's iconv. */
#include <errno.h>
#include <stddef.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>

#define KT_EINVAL 22
#define KT_EBADF 9
