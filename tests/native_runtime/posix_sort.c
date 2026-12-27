/* `qsort` through the POSIX layer: integers in any starting order, with duplicates, one element and
   none, and elements wider than a word. */
#include "driver_posix.h"

void qsort(void *elements, size_t count, size_t width, int (*compare)(const void *, const void *));

static int compare_ints(const void *left, const void *right) {
    int a = *(const int *)left;
    int b = *(const int *)right;
    return (a > b) - (a < b);
}

struct wide {
    long key;
    char payload[40];
};

static int compare_wide(const void *left, const void *right) {
    long a = ((const struct wide *)left)->key;
    long b = ((const struct wide *)right)->key;
    return (a > b) - (a < b);
}

static void check_ints(void) {
    int shuffled[] = {5, 3, 9, 1, 3, 7, -2, 0, 9, 4, 8, 6, 2};
    int sorted[] = {-2, 0, 1, 2, 3, 3, 4, 5, 6, 7, 8, 9, 9};
    qsort(shuffled, sizeof shuffled / sizeof shuffled[0], sizeof shuffled[0], compare_ints);
    DRIVER_CHECK(memcmp(shuffled, sorted, sizeof sorted) == 0, "integers with duplicates");
    qsort(shuffled, sizeof shuffled / sizeof shuffled[0], sizeof shuffled[0], compare_ints);
    DRIVER_CHECK(memcmp(shuffled, sorted, sizeof sorted) == 0, "already sorted integers");
    int reversed[] = {9, 8, 7, 6, 5, 4, 3, 2, 1, 0};
    int ascending[] = {0, 1, 2, 3, 4, 5, 6, 7, 8, 9};
    qsort(reversed, 10, sizeof reversed[0], compare_ints);
    DRIVER_CHECK(memcmp(reversed, ascending, sizeof ascending) == 0, "reversed integers");
}

static void check_edges(void) {
    int one[] = {42};
    qsort(one, 1, sizeof one[0], compare_ints);
    DRIVER_CHECK(one[0] == 42, "one element");
    int none[] = {7, 6};
    qsort(none, 0, sizeof none[0], compare_ints);
    DRIVER_CHECK(none[0] == 7 && none[1] == 6, "no elements");
}

static void check_wide_elements(void) {
    struct wide items[5];
    long keys[] = {4, 2, 5, 1, 3};
    for (int i = 0; i < 5; i++) {
        items[i].key = keys[i];
        memset(items[i].payload, 'a' + (int)keys[i], sizeof items[i].payload);
    }
    qsort(items, 5, sizeof items[0], compare_wide);
    for (int i = 0; i < 5; i++) {
        DRIVER_CHECK(items[i].key == i + 1 && items[i].payload[0] == 'a' + i + 1 &&
                         items[i].payload[39] == 'a' + i + 1,
                     "wide elements move with their payloads");
    }
}

void kt_program_entry(void) {
    check_ints();
    check_edges();
    check_wide_elements();
    driver_say("OK\n");
}
