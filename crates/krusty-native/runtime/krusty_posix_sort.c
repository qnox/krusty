/* krusty native runtime, POSIX layer: <stdlib.h> `qsort`. Heapsort over the elements in place:
   the layer allocates nothing, and the C standard leaves the order of equal elements unspecified.
   Hand-written freestanding C; see krusty_posix.h. */
#include "krusty_posix.h"

static void swap_elements(unsigned char *left, unsigned char *right, size_t width) {
    for (size_t i = 0; i < width; i++) {
        unsigned char byte = left[i];
        left[i] = right[i];
        right[i] = byte;
    }
}

/* Restores the heap below `root` among the first `count` elements. */
static void sift_down(unsigned char *base, size_t width, size_t root, size_t count,
                      int (*compare)(const void *, const void *)) {
    for (;;) {
        size_t child = 2 * root + 1;
        if (child >= count) {
            return;
        }
        if (child + 1 < count &&
            compare(base + child * width, base + (child + 1) * width) < 0) {
            child++;
        }
        if (compare(base + root * width, base + child * width) >= 0) {
            return;
        }
        swap_elements(base + root * width, base + child * width, width);
        root = child;
    }
}

void qsort(void *elements, size_t count, size_t width, int (*compare)(const void *, const void *)) {
    unsigned char *base = (unsigned char *)elements;
    if (count < 2 || width == 0) {
        return;
    }
    for (size_t root = count / 2; root > 0; root--) {
        sift_down(base, width, root - 1, count, compare);
    }
    for (size_t end = count - 1; end > 0; end--) {
        swap_elements(base, base + end * width, width);
        sift_down(base, width, 0, end, compare);
    }
}
