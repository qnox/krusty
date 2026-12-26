/* `<stdio.h>` formatted output through the POSIX layer: the text each conversion writes is what
   glibc writes, a buffer is cut at its size with the full length returned, and a stream receives
   the same text. The expected strings are glibc's own answers. */
#include "driver_posix.h"

#include <stdarg.h>
#include <stdio.h>

static char buffer[64];
/* Written at run time, so the compiler cannot check the malformed format. */
static char unknown[3];

#define CHECK_FORMAT(expected, ...)                                                                \
    do {                                                                                           \
        int count = snprintf(buffer, sizeof buffer, __VA_ARGS__);                                  \
        DRIVER_CHECK(count == (int)strlen(expected) && strcmp(buffer, expected) == 0,              \
                     "snprintf " #__VA_ARGS__);                                                    \
    } while (0)

static void check_conversions(void) {
    CHECK_FORMAT("plain", "plain");
    CHECK_FORMAT("100%", "100%%");
    CHECK_FORMAT("ab-7", "%s-%d", "ab", 7);
    CHECK_FORMAT("(null)", "%s", (char *)0);
    CHECK_FORMAT("-42|+42| 42", "%d|%+d|% d", -42, 42, 42);
    CHECK_FORMAT("  42|42  |00042", "%4d|%-4d|%05d", 42, 42, 42);
    CHECK_FORMAT("-0042", "%05d", -42);
    CHECK_FORMAT("   007", "%6.3d", 7);
    CHECK_FORMAT("", "%.0d", 0);
    CHECK_FORMAT("4294967295|-2147483648", "%u|%d", 4294967295u, (int)-2147483647 - 1);
    CHECK_FORMAT("9223372036854775807|-9223372036854775808", "%ld|%lld", 9223372036854775807L,
                 (-9223372036854775807LL - 1));
    CHECK_FORMAT("255|ff|FF|0xff|377|0377", "%hhu|%x|%X|%#x|%o|%#o", 255, 255, 255, 255, 255, 255);
    CHECK_FORMAT("0x10|(nil)", "%p|%p", (void *)0x10, (void *)0);
    CHECK_FORMAT("a|  b|c  ", "%c|%3c|%-3c", 'a', 'b', 'c');
    CHECK_FORMAT("  hello|hel|hello   ", "%7s|%.3s|%-8s", "hello", "hello", "hello");
    CHECK_FORMAT("   12|12   ", "%*d|%-*d", 5, 12, 5, 12);
    CHECK_FORMAT("65535|-1", "%hu|%hd", 65535, 65535);
    CHECK_FORMAT("123456789", "%zu", (size_t)123456789);
}

static void check_truncation(void) {
    char small[6];
    int count = snprintf(small, sizeof small, "%s", "truncated text");
    DRIVER_CHECK(count == 14 && strcmp(small, "trunc") == 0, "snprintf cuts at the size");
    count = snprintf(NULL, 0, "%d items", 12);
    DRIVER_CHECK(count == 8, "snprintf with no buffer counts");
    count = sprintf(buffer, "%s=%d", "k", 3);
    DRIVER_CHECK(count == 3 && strcmp(buffer, "k=3") == 0, "sprintf");
}

/* `vsnprintf` takes its format as a value, so the compiler does not check it. */
static int format_with(const char *format, ...) {
    va_list arguments;
    va_start(arguments, format);
    int count = vsnprintf(buffer, sizeof buffer, format, arguments);
    va_end(arguments);
    return count;
}

static void check_streams_and_errors(void) {
    int count = fprintf(stdout, "%s\n", "OK");
    DRIVER_CHECK(count == 3, "fprintf counts what it writes");
    count = printf("%s", "");
    DRIVER_CHECK(count == 0, "printf of nothing");
    memcpy(unknown, "%q", 3);
    errno = 0;
    DRIVER_CHECK(format_with(unknown) == -1 && errno == EINVAL,
                 "an unknown conversion fails with EINVAL");
}

void kt_program_entry(void) {
    check_conversions();
    check_truncation();
    check_streams_and_errors();
}
