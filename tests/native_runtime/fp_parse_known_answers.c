/* Kotlin/Native `FloatingPointParser` decimal parsing seams (`kt_parse_double_impl` and
   `kt_parse_float_impl`), verified against exact IEEE-754 bit patterns. */
#include "krusty_rt.h"
#include "krusty_sys.h"

#include <limits.h>
#include <stddef.h>
#include <stdint.h>

typedef struct {
    const char *digits;
    kt_int exponent;
    uint64_t expected;
} DoubleParseCase;

typedef struct {
    const char *digits;
    kt_int exponent;
    uint32_t expected;
} FloatParseCase;

static const DoubleParseCase double_cases[] = {
    {"", 0, 0x0000000000000000ull},
    {"0", 0, 0x0000000000000000ull},
    {"00000", -20, 0x0000000000000000ull},
    {"1", 2, 0x4059000000000000ull},          /* 100.0 */
    {"15", -1, 0x3FF8000000000000ull},        /* 1.5 */
    {"25", -2, 0x3FD0000000000000ull},        /* 0.25 */
    {"1", -1, 0x3FB999999999999Aull},         /* 0.1 */
    {"2019", 0, 0x409F8C0000000000ull},       /* 2019.0 */
    /* Exact halfway tie-to-even at 1.0: 1 + 2^-53 -> even; 1 + 3*2^-53 -> odd+1; >halfway -> odd */
    {"100000000000000011102230246251565404236316680908203125", -53, 0x3FF0000000000000ull},
    {"100000000000000033306690738754696212708950042724609375", -53, 0x3FF0000000000002ull},
    {"100000000000000011102230246251565404236316680908203126", -53, 0x3FF0000000000001ull},
    /* Double finite max, overflow, min normal, max subnormal, subnormal->normal boundary */
    {"17976931348623157", 292, 0x7FEFFFFFFFFFFFFFull},
    {"17976931348623159", 292, 0x7FF0000000000000ull},
    {"22250738585072014", -324, 0x0010000000000000ull},
    {"2225073858507201", -323, 0x000FFFFFFFFFFFFFull},
    {"22250738585072012", -324, 0x0010000000000000ull},
    /* Subnormal underflow and 0.5*MIN_VALUE / 1.5*MIN_VALUE boundaries */
    {"49", -325, 0x0000000000000001ull},
    {"24703282292062327", -340, 0x0000000000000000ull},
    {"24703282292062328", -340, 0x0000000000000001ull},
    {"7410984687618698", -339, 0x0000000000000001ull},
    {"7410984687618699", -339, 0x0000000000000002ull},
    {"1", INT_MAX, 0x7FF0000000000000ull},
    {"1", INT_MIN, 0x0000000000000000ull},
};

static const FloatParseCase float_cases[] = {
    {"", 0, 0x00000000u},
    {"0", 0, 0x00000000u},
    {"000", 5, 0x00000000u},
    {"25", -1, 0x40200000u},                  /* 2.5f */
    {"35", -1, 0x40600000u},                  /* 3.5f */
    {"1", -1, 0x3DCCCCCDu},                   /* 0.1f */
    /* Exact halfway tie-to-even at 1.0f: 1 + 2^-24, 1 + 3*2^-24, >halfway */
    {"1000000059604644775390625", -24, 0x3F800000u},
    {"1000000178813934326171875", -24, 0x3F800002u},
    {"1000000059604644775390626", -24, 0x3F800001u},
    /* Float max finite, overflow, min normal, max subnormal, min subnormal */
    {"34028235", 31, 0x7F7FFFFFu},
    {"34028236", 31, 0x7F800000u},
    {"117549435", -46, 0x00800000u},
    {"11754942", -45, 0x007FFFFFu},
    {"14", -46, 0x00000001u},
    {"7006492321624085", -61, 0x00000000u},
    {"7006492321624086", -61, 0x00000001u},
    {"21019476964872256", -61, 0x00000001u},
    {"21019476964872257", -61, 0x00000002u},
    {"1", INT_MAX, 0x7F800000u},
    {"1", INT_MIN, 0x00000000u},
};

static uint64_t bits_of_double(kt_double value) {
    union { kt_double value; uint64_t bits; } pun = {value};
    return pun.bits;
}

static uint32_t bits_of_float(kt_float value) {
    union { kt_float value; uint32_t bits; } pun = {value};
    return pun.bits;
}

static kt_int str_len(const char *s) {
    kt_int n = 0;
    while (s[n] != '\0') n++;
    return n;
}

static void write_hex(uint64_t bits, int nibbles) {
    char hex[16];
    for (int i = 0; i < nibbles; i++) {
        hex[i] = "0123456789ABCDEF"[(bits >> (4 * (nibbles - 1 - i))) & 15];
    }
    kt_sys_write(2, hex, (size_t)nibbles);
}

static void fail_case(const char *kind, const char *digits, kt_int exp, uint64_t got, uint64_t want, int nibbles) {
    if (got == want) return;
    kt_sys_write(2, kind, (size_t)str_len(kind));
    kt_sys_write(2, digits, (size_t)str_len(digits));
    kt_sys_write(2, ": got 0x", 8);
    write_hex(got, nibbles);
    kt_sys_write(2, ", want 0x", 9);
    write_hex(want, nibbles);
    (void)exp;
    KT_SYS_FAIL("\n");
}

void kt_program_entry(void) {
    for (size_t i = 0; i < sizeof double_cases / sizeof double_cases[0]; i++) {
        const DoubleParseCase *c = &double_cases[i];
        KRef text = kt_string_utf8(c->digits, str_len(c->digits));
        uint64_t got = bits_of_double(kt_parse_double_impl(text, c->exponent));
        fail_case("parseDouble ", c->digits, c->exponent, got, c->expected, 16);
    }
    for (size_t i = 0; i < sizeof float_cases / sizeof float_cases[0]; i++) {
        const FloatParseCase *c = &float_cases[i];
        KRef text = kt_string_utf8(c->digits, str_len(c->digits));
        uint32_t got = bits_of_float(kt_parse_float_impl(text, c->exponent));
        fail_case("parseFloat ", c->digits, c->exponent, got, c->expected, 8);
    }

    /* Sticky bit beyond 770 significant digits: 1 + 2^-53 + 1e-800 must round up to odd bit 1. */
    char long_digits[802];
    const char *prefix = "100000000000000011102230246251565404236316680908203125";
    for (size_t i = 0; i < 800; i++) {
        long_digits[i] = i < 54 ? prefix[i] : '0';
    }
    long_digits[800] = '1';
    long_digits[801] = '\0';
    KRef long_text = kt_string_utf8(long_digits, 801);
    fail_case(
        "parseDouble sticky ",
        "1+2^-53+1e-800",
        -800,
        bits_of_double(kt_parse_double_impl(long_text, -800)),
        0x3FF0000000000001ull,
        16
    );

    kt_sys_write(1, "OK\n", 3);
}
