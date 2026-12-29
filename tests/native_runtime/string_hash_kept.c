/* A string's hash is computed once, whatever it is: zero is a hash like any other, so text that
   hashes to it is not scanned again on every call. ASCII text keeps the hash in the string, and
   non-ASCII text too long to be scanned cheaply keeps it beside the string's index table.

   The driver changes a byte of a string's own text after the first call, which shows whether a
   later call read the text again. */
#include "driver_support.h"

/* `é![}sw.0` hashes to zero, so any number of copies of it does too. */
#define ZERO_UNIT "\xC3\xA9![}sw.0"
#define UNIT_BYTES (sizeof(ZERO_UNIT) - 1)
#define COPIES 64
#define LONG_BYTES (COPIES * UNIT_BYTES)

static char zero_ascii[] = "ARcZguv";
static char zero_long[LONG_BYTES];
static char other_long[LONG_BYTES];

/* A string's text, which a driver changes to see whether it is read again. */
static char *kt_string_text(KRef string) {
    kt_int length = 0;
    return (char *)driver_text(string, &length);
}

static void repeat_zero_unit(char *out) {
    for (size_t at = 0; at < LONG_BYTES; at++) {
        out[at] = ZERO_UNIT[at % UNIT_BYTES];
    }
}

void kt_program_entry(void) {
    DRIVER_BEGIN();

    KRef ascii = kt_string_utf8(zero_ascii, (kt_int)sizeof(zero_ascii) - 1);
    DRIVER_CHECK(kt_hash_code(ascii) == 0, "\"ARcZguv\".hashCode() is 0");
    kt_string_text(ascii)[0] = 'B';
    DRIVER_CHECK(kt_hash_code(ascii) == 0, "an ASCII string keeps a zero hash");

    repeat_zero_unit(zero_long);
    KRef zero = kt_string_utf8(zero_long, (kt_int)LONG_BYTES);
    DRIVER_CHECK(kt_hash_code(zero) == 0, "the repeated unit hashes to 0");
    kt_string_text(zero)[2] = '?';
    DRIVER_CHECK(kt_hash_code(zero) == 0, "a long non-ASCII string keeps a zero hash");

    /* Indexing first builds the table the hash is then kept in, and lookups read past it. */
    repeat_zero_unit(other_long);
    other_long[LONG_BYTES - 1] = '1';
    KRef other = kt_string_utf8(other_long, (kt_int)LONG_BYTES);
    kt_int units = kt_string_length(other);
    DRIVER_CHECK(kt_string_get(other, units / 2 + 1) == '!', "a lookup far from both ends");
    kt_int hash = kt_hash_code(other);
    DRIVER_CHECK(hash == 1, "the last unit is one above the zero-hash text's");
    kt_string_text(other)[2] = '?';
    DRIVER_CHECK(kt_hash_code(other) == hash, "a long non-ASCII string keeps its hash");
    DRIVER_CHECK(kt_string_get(other, units - 1) == '1', "the last unit after hashing");
    DRIVER_CHECK(kt_string_get(other, units / 4 + 1) == '!', "a second lookup after hashing");

    kt_sys_write(1, "OK\n", 3);
}
