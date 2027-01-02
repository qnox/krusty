/* krusty native runtime, POSIX layer: the C library's heap. `malloc`, `calloc`, `realloc` and
   `free` are served from the native memory `kotlinx.cinterop.malloc` allocates (krusty_lang.c), so a
   pointer one hands out the other frees: a C helper in a cinterop library allocates what Kotlin
   code releases through `nativeHeap`, as it does against a real C library. Blocks are 16-byte
   aligned, as glibc's are on 64-bit targets. Hand-written freestanding C; see krusty_posix.h. */
#include "krusty_posix.h"

void *malloc(size_t size) {
    void *block = Kotlin_interop_malloc((long)size, 16);
    if (block == NULL) {
        *__errno_location() = KT_ENOMEM;
    }
    return block;
}

void free(void *address) { Kotlin_interop_free(address); }

/* The mapping is zero-filled, so a fresh block needs no clearing. A count and size whose product
   does not fit `size_t` is an allocation that cannot succeed. */
void *calloc(size_t count, size_t size) {
    size_t bytes;
    if (__builtin_mul_overflow(count, size, &bytes)) {
        *__errno_location() = KT_ENOMEM;
        return NULL;
    }
    return malloc(bytes);
}

/* A block stays where it is while it still holds the new size, as glibc's does when it can. A
   failed `realloc` leaves the old block alone; `realloc(NULL, n)` is `malloc(n)`; `realloc(p, 0)`
   frees `p` and answers NULL, glibc's behavior. */
void *realloc(void *address, size_t size) {
    if (address == NULL) {
        return malloc(size);
    }
    if (size == 0) {
        free(address);
        return NULL;
    }
    size_t capacity = kt_interop_block_capacity(address);
    if (size <= capacity) {
        return address;
    }
    void *grown = malloc(size);
    if (grown == NULL) {
        return NULL;
    }
    memcpy(grown, address, capacity);
    free(address);
    return grown;
}
